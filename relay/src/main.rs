//! connext-relay: lets anyone join a Workify Connext room by its name, even when
//! the host is behind CGNAT or a firewall.
//!
//! Rooms still run on the host computers. A host keeps one outgoing link here
//! under its name. When someone asks for that name, the relay tells the host,
//! the host opens a second outgoing connection for that person, and the relay
//! joins the two and passes bytes through untouched. LAN and internet guests
//! therefore share one room, and when a host goes offline its name simply
//! stops answering.
//!
//! Everything is HTTP/1.1 Upgrade on one port, so it can sit behind a TLS
//! proxy such as Caddy:
//!   GET /<name>                      a guest (a normal WebSocket handshake for the room)
//!   GET /_host/<name>?key=<secret>   a host's control link, then lines:
//!                                    relay -> host "CONN <id>", "PING"; host -> relay "PING", "PONG"
//!   GET /_attach/<id>                a host's connection for one guest
//!
//! A name belongs to the first host that uses it (its key is kept, hashed, in
//! the names file); later the same key can take it back from any machine.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

struct Host {
    tx: mpsc::UnboundedSender<String>,
    link: u64, // which link this is, so a stale one can't remove a newer one
}

#[derive(Default)]
struct State {
    hosts: HashMap<String, Host>,
    waiting: HashMap<u64, oneshot::Sender<TcpStream>>,
    next: u64,
    names: HashMap<String, String>, // name -> sha256(key)
    names_file: Option<PathBuf>,
}

type Shared = Arc<Mutex<State>>;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("connext-relay [--listen 0.0.0.0:7780] [--names /var/lib/connext-relay/names.txt]");
        return Ok(());
    }
    let listen = opt("--listen").unwrap_or_else(|| "0.0.0.0:7780".into());
    let names_file = opt("--names").map(PathBuf::from);
    let mut st = State { names_file: names_file.clone(), ..Default::default() };
    if let Some(f) = &names_file {
        if let Ok(text) = std::fs::read_to_string(f) {
            for line in text.lines() {
                if let Some((n, h)) = line.split_once(' ') {
                    st.names.insert(n.to_string(), h.to_string());
                }
            }
        }
    }
    let l = TcpListener::bind(&listen).await?;
    eprintln!("[relay] listening on {listen}");
    serve(l, Arc::new(Mutex::new(st))).await
}

async fn serve(l: TcpListener, st: Shared) -> std::io::Result<()> {
    loop {
        let (s, peer) = l.accept().await?;
        let _ = s.set_nodelay(true);
        let st = st.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(s, st).await {
                eprintln!("[relay] {peer}: {e}");
            }
        });
    }
}

/// Read the request head (up to the blank line) without consuming anything after it.
async fn read_head(s: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16 * 1024 {
            return Err(std::io::Error::other("request too large"));
        }
        if tokio::time::timeout(Duration::from_secs(10), s.read(&mut b)).await.map_err(|_| std::io::Error::other("timed out"))?? == 0 {
            return Err(std::io::Error::other("closed"));
        }
        head.push(b[0]);
    }
    Ok(head)
}

fn hash(key: &str) -> String {
    Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 32 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

async fn reply(s: &mut TcpStream, status: &str) -> std::io::Result<()> {
    s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await
}

const SWITCH: &[u8] = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: connext\r\nConnection: Upgrade\r\n\r\n";

async fn handle(mut s: TcpStream, st: Shared) -> std::io::Result<()> {
    let head = read_head(&mut s).await?;
    let text = String::from_utf8_lossy(&head);
    let path = text.lines().next().and_then(|l| l.split(' ').nth(1)).unwrap_or("/").to_string();
    let (route, query) = path.split_once('?').unwrap_or((&path, ""));
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();

    match parts.as_slice() {
        ["_host", name] => {
            let name = name.to_ascii_lowercase();
            let key = query.split('&').find_map(|kv| kv.strip_prefix("key=")).unwrap_or("");
            if !valid_name(&name) || key.len() < 16 {
                return reply(&mut s, "400 Bad Request").await;
            }
            let allowed = {
                let mut g = st.lock().unwrap();
                let h = hash(key);
                match g.names.get(&name) {
                    Some(owner) => *owner == h, // someone else's name, or ours
                    None => {
                        g.names.insert(name.clone(), h);
                        if let Some(f) = &g.names_file {
                            let body: String = g.names.iter().map(|(n, h)| format!("{n} {h}\n")).collect();
                            if let Some(dir) = f.parent() {
                                let _ = std::fs::create_dir_all(dir);
                            }
                            let _ = std::fs::write(f, body);
                        }
                        true
                    }
                }
            };
            if !allowed {
                return reply(&mut s, "403 Forbidden").await;
            }
            s.write_all(SWITCH).await?;
            host_link(s, name, st).await
        }
        ["_attach", id] => {
            let id: u64 = id.parse().map_err(|_| std::io::Error::other("bad id"))?;
            let waiter = st.lock().unwrap().waiting.remove(&id);
            match waiter {
                Some(w) => {
                    s.write_all(SWITCH).await?;
                    let _ = w.send(s);
                    Ok(())
                }
                None => reply(&mut s, "404 Not Found").await,
            }
        }
        [name] if !name.starts_with('_') => {
            let name = name.to_ascii_lowercase();
            let found = {
                let mut g = st.lock().unwrap();
                match g.hosts.get(&name).map(|h| h.tx.clone()) {
                    None => None, // that room isn't up
                    Some(htx) => {
                        g.next += 1;
                        let id = g.next;
                        let (tx, rx) = oneshot::channel();
                        g.waiting.insert(id, tx);
                        htx.send(format!("CONN {id}\n")).is_ok().then_some((id, rx))
                    }
                }
            };
            let Some((id, rx)) = found else {
                return reply(&mut s, "404 Not Found").await;
            };
            let attach = tokio::time::timeout(Duration::from_secs(10), rx).await;
            st.lock().unwrap().waiting.remove(&id);
            let Ok(Ok(mut a)) = attach else {
                return reply(&mut s, "504 Gateway Timeout").await;
            };
            a.write_all(&head).await?; // the guest's handshake goes on to the room
            let _ = tokio::io::copy_bidirectional(&mut s, &mut a).await;
            Ok(())
        }
        _ => reply(&mut s, "404 Not Found").await,
    }
}

/// A host's control link: tells it about guests, and notices when it's gone.
async fn host_link(s: TcpStream, name: String, st: Shared) -> std::io::Result<()> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let link = {
        let mut g = st.lock().unwrap();
        g.next += 1;
        let link = g.next;
        // the newest link wins: after sleep the old one may linger half-open
        g.hosts.insert(name.clone(), Host { tx, link });
        link
    };
    eprintln!("[relay] + {name}");
    let (r, mut w) = s.into_split();
    let mut lines = BufReader::new(r).lines();
    let mut ping = tokio::time::interval(Duration::from_secs(10));
    let res = loop {
        tokio::select! {
            m = rx.recv() => match m {
                Some(m) => if let Err(e) = w.write_all(m.as_bytes()).await { break Err(e) },
                None => break Ok(()), // replaced by a newer link
            },
            l = tokio::time::timeout(Duration::from_secs(30), lines.next_line()) => match l {
                Ok(Ok(Some(l))) => if l.trim() == "PING" { let _ = w.write_all(b"PONG\n").await; },
                _ => break Ok(()), // closed, or 30 s of silence
            },
            _ = ping.tick() => if let Err(e) = w.write_all(b"PING\n").await { break Err(e) },
        }
    };
    let mut g = st.lock().unwrap();
    if g.hosts.get(&name).is_some_and(|h| h.link == link) {
        g.hosts.remove(&name);
    }
    eprintln!("[relay] - {name}");
    res
}


#[cfg(test)]
mod tests {
    use super::*;

    async fn start() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(serve(l, Arc::new(Mutex::new(State::default()))));
        port
    }

    async fn upgrade(port: u16, path: &str) -> (TcpStream, String) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nUpgrade: connext\r\nConnection: Upgrade\r\n\r\n").as_bytes()).await.unwrap();
        let head = read_head(&mut s).await.unwrap();
        (s, String::from_utf8_lossy(&head).lines().next().unwrap().to_string())
    }

    #[tokio::test]
    async fn guest_reaches_host_by_name() {
        let port = start().await;
        // nobody hosting yet
        let (_, status) = upgrade(port, "/han").await;
        assert!(status.contains("404"), "{status}");

        let (ctl, status) = upgrade(port, "/_host/han?key=0123456789abcdef").await;
        assert!(status.contains("101"), "{status}");
        let mut ctl = BufReader::new(ctl);

        // a different key can't take the name
        let (_, status) = upgrade(port, "/_host/han?key=ffffffffffffffff").await;
        assert!(status.contains("403"), "{status}");

        // a guest arrives; the host is told and attaches
        let guest = tokio::spawn(async move {
            let mut g = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            g.write_all(b"GET /han HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
            let mut buf = [0u8; 5];
            g.read_exact(&mut buf).await.unwrap();
            buf
        });
        let mut line = String::new();
        loop {
            line.clear();
            ctl.read_line(&mut line).await.unwrap();
            if line.starts_with("CONN") {
                break;
            }
        }
        let id = line.trim().strip_prefix("CONN ").unwrap().to_string();
        let (mut a, status) = upgrade(port, &format!("/_attach/{id}")).await;
        assert!(status.contains("101"), "{status}");
        // the guest's request arrives untouched, and bytes flow back
        let head = read_head(&mut a).await.unwrap();
        assert!(String::from_utf8_lossy(&head).starts_with("GET /han "));
        a.write_all(b"hello").await.unwrap();
        assert_eq!(&guest.await.unwrap(), b"hello");

        // host leaves: the name stops answering
        drop(ctl);
        tokio::time::sleep(Duration::from_millis(200)).await;
        let (_, status) = upgrade(port, "/han").await;
        assert!(status.contains("404"), "{status}");
    }
}
