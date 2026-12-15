//! Relay server: checks the password, then forwards every client's Opus
//! packets to all other clients. Clients decode and mix locally.

use crate::protocol::*;
use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::mpsc};
use tokio_tungstenite::tungstenite::Message;

struct Peer {
    name: String,
    tx: mpsc::Sender<Message>,
}

#[derive(Default)]
struct State {
    peers: Mutex<HashMap<u16, Peer>>,
    next_id: Mutex<u16>,
}

pub async fn run(addr: SocketAddr, password: String) -> Result<()> {
    run_until(addr, password, std::future::pending()).await
}

/// Runs until `shutdown` resolves (the UI's Leave button).
pub async fn run_until(addr: SocketAddr, password: String, shutdown: impl std::future::Future<Output = ()>) -> Result<()> {
    let listener = TcpListener::bind(addr).await?;
    eprintln!("[server] listening on {addr}");
    serve(listener, password, shutdown).await
}

/// Serve on an already-bound listener (lets the caller report a busy port first).
pub async fn serve(listener: TcpListener, password: String, shutdown: impl std::future::Future<Output = ()>) -> Result<()> {
    let state = Arc::new(State::default());
    let password = Arc::new(password);
    tokio::pin!(shutdown);
    loop {
        let (stream, remote) = tokio::select! {
            r = listener.accept() => r?,
            _ = &mut shutdown => return Ok(()),
        };
        let _ = stream.set_nodelay(true);
        let (state, password) = (state.clone(), password.clone());
        tokio::spawn(async move {
            if let Err(e) = handle(stream, state, password).await {
                eprintln!("[server] {remote}: {e}");
            }
        });
    }
}

fn same(a: &str, b: &str) -> bool {
    // constant-time-ish compare so the password can't be guessed by timing
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn ctl(c: &Ctl) -> Message {
    Message::Text(serde_json::to_string(c).unwrap().into())
}

fn broadcast_peers(state: &State) {
    let peers = state.peers.lock();
    let list = Ctl::Peers {
        peers: peers.iter().map(|(id, p)| PeerInfo { id: *id, name: p.name.clone() }).collect(),
    };
    let msg = ctl(&list);
    for p in peers.values() {
        let _ = p.tx.try_send(msg.clone());
    }
}

async fn handle(stream: tokio::net::TcpStream, state: Arc<State>, password: Arc<String>) -> Result<()> {
    let ws = tokio_tungstenite::accept_async(stream).await?;
    let (mut sink, mut rx_ws) = ws.split();

    let first = tokio::time::timeout(Duration::from_secs(10), rx_ws.next()).await;
    let name = match first {
        Ok(Some(Ok(Message::Text(t)))) => match serde_json::from_str::<Ctl>(&t) {
            Ok(Ctl::Hello { name, pass, .. }) if same(&pass, &password) => name,
            Ok(Ctl::Hello { .. }) => {
                sink.send(ctl(&Ctl::Error { msg: "wrong password".into() })).await?;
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
    sink.send(ctl(&Ctl::Welcome { id })).await?;
    state.peers.lock().insert(id, Peer { name: name.clone(), tx });
    eprintln!("[server] + {id} {name}");
    broadcast_peers(&state);

    // writer: queued messages + keepalive pings (tunnels drop idle links)
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(15));
        loop {
            tokio::select! {
                m = out_rx.recv() => match m {
                    Some(m) => if sink.send(m).await.is_err() { break },
                    None => break,
                },
                _ = ping.tick() => if sink.send(Message::Ping(Vec::new().into())).await.is_err() { break },
            }
        }
    });

    while let Some(msg) = rx_ws.next().await {
        match msg {
            Ok(Message::Binary(b)) if !b.is_empty() && b.len() <= MAX_PACKET => {
                let mut out = Vec::with_capacity(b.len() + 2);
                out.extend_from_slice(&id.to_be_bytes());
                out.extend_from_slice(&b);
                let out = Message::Binary(out.into());
                for (pid, p) in state.peers.lock().iter() {
                    if *pid != id {
                        let _ = p.tx.try_send(out.clone()); // slow peer: drop, never stall others
                    }
                }
            }
            Ok(Message::Close(_)) | Err(_) => break,
            _ => {}
        }
    }

    state.peers.lock().remove(&id);
    writer.abort();
    eprintln!("[server] - {id} {name}");
    broadcast_peers(&state);
    Ok(())
}
