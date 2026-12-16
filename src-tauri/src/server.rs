//! Relay server: checks the password, then forwards every client's Opus
//! packets to all other clients. Clients decode and mix locally.
//! The client holding the host key may remove people or mute them for everyone.

use crate::protocol::*;
use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::{Notify, mpsc}};
use tokio_tungstenite::tungstenite::Message;

struct Peer {
    name: String,
    host: bool,
    muted: bool,
    tx: mpsc::Sender<Message>,
    kick: Arc<Notify>,
}

struct State {
    peers: Mutex<HashMap<u16, Peer>>,
    next_id: Mutex<u16>,
    password: String,
    admin: Option<String>,
    room: String,
}

pub async fn run(addr: SocketAddr, password: String) -> Result<()> {
    let listener = TcpListener::bind(addr).await?;
    eprintln!("[server] listening on {addr}");
    serve(listener, password, None, String::new(), std::future::pending()).await
}

/// Serve on an already-bound listener until `shutdown` resolves.
pub async fn serve(
    listener: TcpListener,
    password: String,
    admin: Option<String>,
    room: String,
    shutdown: impl std::future::Future<Output = ()>,
) -> Result<()> {
    let state = Arc::new(State { peers: Mutex::default(), next_id: Mutex::new(0), password, admin, room });
    tokio::pin!(shutdown);
    loop {
        let (stream, remote) = tokio::select! {
            r = listener.accept() => r?,
            _ = &mut shutdown => return Ok(()),
        };
        let _ = stream.set_nodelay(true);
        let state = state.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(stream, state).await {
                eprintln!("[server] {remote}: {e}");
            }
        });
    }
}

fn same(a: &str, b: &str) -> bool {
    // constant-time-ish compare so secrets can't be guessed by timing
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn ctl(c: &Ctl) -> Message {
    Message::Text(serde_json::to_string(c).unwrap().into())
}

fn broadcast_peers(state: &State) {
    let peers = state.peers.lock();
    let list = Ctl::Peers {
        peers: peers
            .iter()
            .map(|(id, p)| PeerInfo { id: *id, name: p.name.clone(), host: p.host, muted: p.muted })
            .collect(),
    };
    let msg = ctl(&list);
    for p in peers.values() {
        let _ = p.tx.try_send(msg.clone());
    }
}

async fn handle(stream: tokio::net::TcpStream, state: Arc<State>) -> Result<()> {
    let ws = tokio_tungstenite::accept_async(stream).await?;
    let (mut sink, mut rx_ws) = ws.split();

    let first = tokio::time::timeout(Duration::from_secs(10), rx_ws.next()).await;
    let (name, host) = match first {
        Ok(Some(Ok(Message::Text(t)))) => match serde_json::from_str::<Ctl>(&t) {
            Ok(Ctl::Hello { name, pass, admin, .. }) if same(&pass, &state.password) => {
                let host = matches!((&admin, &state.admin), (Some(a), Some(b)) if same(a, b));
                (name, host)
            }
            Ok(Ctl::Hello { .. }) => {
                sink.send(ctl(&Ctl::Error { msg: "wrong password".into() })).await?;
                return Ok(());
            }
            Ok(Ctl::Probe) => {
                let people = state.peers.lock().len();
                sink.send(ctl(&Ctl::Info { room: state.room.clone(), people })).await?;
                let _ = sink.send(Message::Close(None)).await;
                return Ok(());
            }
            _ => return Ok(()),
        },
        _ => return Ok(()),
    };
    let name: String = name.chars().take(32).collect();

    let id = {
        let mut n = state.next_id.lock();
        *n = n.wrapping_add(1).max(1);
        *n
    };
    let (tx, mut out_rx) = mpsc::channel::<Message>(512);
    let kick = Arc::new(Notify::new());
    sink.send(ctl(&Ctl::Welcome { id, admin: host })).await?;
    state.peers.lock().insert(id, Peer { name: name.clone(), host, muted: false, tx, kick: kick.clone() });
    eprintln!("[server] + {id} {name}{}", if host { " (host)" } else { "" });
    broadcast_peers(&state);

    // writer: queued messages + keepalive pings (proxies drop idle links; clients use them to notice we're gone).
    // Ends when this peer leaves the map (its sender is dropped), after flushing.
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(3));
        loop {
            tokio::select! {
                m = out_rx.recv() => match m {
                    Some(m) => if sink.send(m).await.is_err() { return },
                    None => break,
                },
                _ = ping.tick() => if sink.send(Message::Ping(Vec::new().into())).await.is_err() { return },
            }
        }
        let _ = sink.send(Message::Close(None)).await;
    });

    loop {
        // every client answers our pings, so 10 s of nothing means it's gone (asleep, offline)
        let msg = tokio::select! {
            m = tokio::time::timeout(Duration::from_secs(10), rx_ws.next()) => m,
            _ = kick.notified() => break,
        };
        let Ok(Some(msg)) = msg else { break };
        match msg {
            Ok(Message::Binary(b)) if !b.is_empty() && b.len() <= MAX_PACKET => {
                let peers = state.peers.lock();
                if peers.get(&id).is_some_and(|p| p.muted) {
                    continue; // muted by the host: nobody hears this person
                }
                let mut out = Vec::with_capacity(b.len() + 2);
                out.extend_from_slice(&id.to_be_bytes());
                out.extend_from_slice(&b);
                let out = Message::Binary(out.into());
                for (pid, p) in peers.iter() {
                    if *pid != id {
                        let _ = p.tx.try_send(out.clone()); // slow peer: drop, never stall others
                    }
                }
            }
            Ok(Message::Text(t)) if host => match serde_json::from_str::<Ctl>(&t) {
                Ok(Ctl::Kick { id: who }) if who != id => {
                    let target = state.peers.lock().get(&who).map(|p| (p.tx.clone(), p.kick.clone()));
                    if let Some((ttx, tkick)) = target {
                        let _ = ttx.try_send(ctl(&Ctl::Error { msg: KICKED.into() }));
                        tkick.notify_one();
                    }
                }
                Ok(Ctl::Mute { id: who, muted }) if who != id => {
                    if let Some(p) = state.peers.lock().get_mut(&who) {
                        p.muted = muted;
                    }
                    broadcast_peers(&state);
                }
                _ => {}
            },
            Ok(Message::Close(_)) | Err(_) => break,
            _ => {}
        }
    }

    state.peers.lock().remove(&id);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
    eprintln!("[server] - {id} {name}");
    broadcast_peers(&state);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
    type Ws = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

    async fn join(port: u16, name: &str, admin: Option<&str>) -> Ws {
        let (mut ws, _) = connect_async(format!("ws://127.0.0.1:{port}")).await.unwrap();
        let hello = Ctl::Hello { name: name.into(), pass: "pw".into(), v: 1, admin: admin.map(Into::into) };
        ws.send(ctl(&hello)).await.unwrap();
        ws
    }

    /// Next message that matches, or None after `ms`.
    async fn next_where(ws: &mut Ws, ms: u64, f: impl Fn(&Message) -> bool) -> Option<Message> {
        let until = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            match tokio::time::timeout_at(until, ws.next()).await {
                Ok(Some(Ok(m))) if f(&m) => return Some(m),
                Ok(Some(Ok(_))) => continue,
                _ => return None,
            }
        }
    }

    fn text(m: &Message) -> Option<Ctl> {
        if let Message::Text(t) = m { serde_json::from_str(t).ok() } else { None }
    }

    #[tokio::test]
    async fn host_can_mute_and_remove() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(serve(l, "pw".into(), Some("key".into()), "Han".into(), std::future::pending()));

        let mut host = join(port, "host", Some("key")).await;
        let w = next_where(&mut host, 2000, |m| matches!(text(m), Some(Ctl::Welcome { .. }))).await.unwrap();
        assert!(matches!(text(&w), Some(Ctl::Welcome { admin: true, .. })), "host key grants host");

        let mut guest = join(port, "guest", Some("wrong")).await;
        let w = next_where(&mut guest, 2000, |m| matches!(text(m), Some(Ctl::Welcome { .. }))).await.unwrap();
        let Some(Ctl::Welcome { id: gid, admin }) = text(&w) else { panic!() };
        assert!(!admin, "a wrong key is just a guest");

        // guest is heard
        guest.send(Message::Binary(vec![1, 2, 3].into())).await.unwrap();
        assert!(next_where(&mut host, 2000, |m| m.is_binary()).await.is_some());

        // a guest can't mute the host
        guest.send(ctl(&Ctl::Mute { id: 1, muted: true })).await.unwrap();

        // host mutes guest: everyone is told, audio stops
        host.send(ctl(&Ctl::Mute { id: gid, muted: true })).await.unwrap();
        let p = next_where(&mut guest, 2000, |m| matches!(text(m), Some(Ctl::Peers { peers }) if peers.iter().any(|p| p.muted))).await;
        let Some(Ctl::Peers { peers }) = p.as_ref().and_then(text) else { panic!("no muted peer list") };
        assert!(peers.iter().find(|p| p.id == gid).unwrap().muted);
        assert!(!peers.iter().find(|p| p.host).unwrap().muted, "host stays unmuted");
        guest.send(Message::Binary(vec![4, 5, 6].into())).await.unwrap();
        assert!(next_where(&mut host, 500, |m| m.is_binary()).await.is_none(), "muted audio is dropped");

        // host removes guest: guest is told why and disconnected
        host.send(ctl(&Ctl::Kick { id: gid })).await.unwrap();
        let e = next_where(&mut guest, 2000, |m| matches!(text(m), Some(Ctl::Error { .. }))).await;
        assert!(matches!(e.as_ref().and_then(text), Some(Ctl::Error { msg }) if msg == KICKED));
        let closed = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match guest.next().await {
                    None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                    _ => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "guest connection closes");
        let p = next_where(&mut host, 2000, |m| matches!(text(m), Some(Ctl::Peers { peers }) if peers.len() == 1)).await;
        assert!(p.is_some(), "host sees the room without the guest");
    }

    #[tokio::test]
    async fn probe_answers_without_joining() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(serve(l, "pw".into(), None, "Han".into(), std::future::pending()));
        let mut a = join(port, "a", None).await;
        next_where(&mut a, 2000, |m| matches!(text(m), Some(Ctl::Welcome { .. }))).await.unwrap();
        assert_eq!(crate::client::probe(&format!("127.0.0.1:{port}"), None).await.unwrap(), ("Han".to_string(), 1));
        // the probe never showed up as a person
        assert!(next_where(&mut a, 500, |m| matches!(text(m), Some(Ctl::Peers { peers }) if peers.len() != 1)).await.is_none());
    }
}
