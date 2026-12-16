//! The host side of your own relay (`relay/`): keeps this room reachable as
//! `<relay>/<name>` from anywhere, behind CGNAT included. One outgoing control
//! link; for each guest the relay announces, one more outgoing connection
//! that is spliced to the room on 127.0.0.1. Reconnects by itself after sleep
//! or a network change.

use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

#[derive(Clone, Default, serde::Serialize)]
pub struct Info {
    pub state: String,
    pub online: bool,
}

pub struct Link {
    stop: Arc<AtomicBool>,
    pub info: Arc<Mutex<Info>>,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Where a relay setting points: `wss://relay.example.com`, `ws://1.2.3.4:7780`, `1.2.3.4:7780`.
#[derive(Clone, Debug, PartialEq)]
pub struct Relay {
    pub tls: bool,
    pub host: String,
    pub port: u16,
}

pub fn parse(s: &str) -> Option<Relay> {
    let s = s.trim().trim_end_matches('/');
    if s.is_empty() {
        return None;
    }
    let (tls, rest) = if let Some(r) = s.strip_prefix("wss://").or_else(|| s.strip_prefix("https://")) {
        (true, r)
    } else if let Some(r) = s.strip_prefix("ws://").or_else(|| s.strip_prefix("http://")) {
        (false, r)
    } else {
        (!s.contains(':'), s) // a bare domain means TLS on 443; host:port means plain
    };
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), p.parse().ok()?),
        _ => (rest.to_string(), if tls { 443 } else { 80 }),
    };
    Some(Relay { tls, host, port })
}

impl Relay {
    /// The WebSocket URL guests use for a room on this relay.
    pub fn room_url(&self, name: &str) -> String {
        let scheme = if self.tls { "wss" } else { "ws" };
        let default = if self.tls { 443 } else { 80 };
        if self.port == default { format!("{scheme}://{}/{name}", self.host) } else { format!("{scheme}://{}:{}/{name}", self.host, self.port) }
    }
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

async fn connect(r: &Relay) -> std::io::Result<Box<dyn Io>> {
    let tcp = tokio::time::timeout(Duration::from_secs(8), TcpStream::connect((r.host.as_str(), r.port)))
        .await
        .map_err(|_| std::io::Error::other("timed out"))??;
    let _ = tcp.set_nodelay(true);
    if !r.tls {
        return Ok(Box::new(tcp));
    }
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[allow(deprecated)] // uses the ring provider installed in main()
    let cfg = rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(r.host.clone()).map_err(std::io::Error::other)?;
    let tls = tokio_rustls::TlsConnector::from(Arc::new(cfg)).connect(name, tcp).await?;
    Ok(Box::new(tls))
}

/// Send an upgrade request and read the answer's status line and headers.
async fn upgrade(r: &Relay, path: &str) -> std::io::Result<(Box<dyn Io>, u16)> {
    let mut s = connect(r).await?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: {}\r\nUpgrade: connext\r\nConnection: Upgrade\r\n\r\n", r.host);
    s.write_all(req.as_bytes()).await?;
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 || s.read(&mut b).await? == 0 {
            return Err(std::io::Error::other("the relay closed the connection"));
        }
        head.push(b[0]);
    }
    let status = String::from_utf8_lossy(&head).split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Ok((s, status))
}

pub fn start(relay: Relay, name: String, key: String, port: u16) -> Link {
    let info = Arc::new(Mutex::new(Info { state: "Connecting to your relay…".into(), online: false }));
    let stop = Arc::new(AtomicBool::new(false));
    let (inf, st) = (info.clone(), stop.clone());
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async move {
            while !st.load(Relaxed) {
                let msg = match run(&relay, &name, &key, port, &inf, &st).await {
                    Ok(()) => "The relay dropped the link. Reconnecting…".to_string(),
                    Err(e) => e,
                };
                {
                    let mut i = inf.lock();
                    i.online = false;
                    i.state = msg;
                }
                for _ in 0..50 {
                    if st.load(Relaxed) {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        });
    });
    Link { stop, info }
}

async fn run(relay: &Relay, name: &str, key: &str, port: u16, info: &Arc<Mutex<Info>>, stop: &Arc<AtomicBool>) -> Result<(), String> {
    let (s, status) = upgrade(relay, &format!("/_host/{name}?key={key}"))
        .await
        .map_err(|e| format!("Can't reach your relay ({e}). Trying again…"))?;
    match status {
        101 => {}
        403 => return Err(format!("The name {name} is taken on your relay. Pick another room name.")),
        c => return Err(format!("Your relay answered {c}. Trying again…")),
    }
    {
        let mut i = info.lock();
        i.online = true;
        i.state = "Online".into();
    }
    let (r, mut w) = tokio::io::split(s);
    let mut lines = BufReader::new(r).lines();
    let mut ping = tokio::time::interval(Duration::from_secs(10));
    let mut check = tokio::time::interval(Duration::from_millis(200));
    let mut heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            l = lines.next_line() => {
                let Ok(Some(l)) = l else { return Ok(()) };
                heard = tokio::time::Instant::now();
                if let Some(id) = l.trim().strip_prefix("CONN ") {
                    let (relay, id) = (relay.clone(), id.to_string());
                    tokio::spawn(async move {
                        if let Err(e) = attach(&relay, &id, port).await {
                            eprintln!("[relay] guest {id}: {e}");
                        }
                    });
                }
            }
            _ = ping.tick() => {
                if w.write_all(b"PING\n").await.is_err() {
                    return Ok(());
                }
            }
            _ = check.tick() => {
                if stop.load(Relaxed) {
                    return Ok(());
                }
                if heard.elapsed() > Duration::from_secs(30) {
                    return Err("Your relay stopped answering. Reconnecting…".into());
                }
            }
        }
    }
}

/// One guest: a fresh connection to the relay, spliced to the room on this computer.
async fn attach(relay: &Relay, id: &str, port: u16) -> std::io::Result<()> {
    let (mut s, status) = upgrade(relay, &format!("/_attach/{id}")).await?;
    if status != 101 {
        return Err(std::io::Error::other(format!("relay answered {status}")));
    }
    let mut room = TcpStream::connect(("127.0.0.1", port)).await?;
    let _ = room.set_nodelay(true);
    let _ = tokio::io::copy_bidirectional(&mut s, &mut room).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_addresses() {
        assert_eq!(parse("relay.example.com"), Some(Relay { tls: true, host: "relay.example.com".into(), port: 443 }));
        assert_eq!(parse("wss://relay.example.com/"), Some(Relay { tls: true, host: "relay.example.com".into(), port: 443 }));
        assert_eq!(parse("203.0.113.7:7780"), Some(Relay { tls: false, host: "203.0.113.7".into(), port: 7780 }));
        assert_eq!(parse("ws://203.0.113.7:7780"), Some(Relay { tls: false, host: "203.0.113.7".into(), port: 7780 }));
        assert_eq!(parse(""), None);
        assert_eq!(parse("relay.example.com").unwrap().room_url("han"), "wss://relay.example.com/han");
        assert_eq!(parse("203.0.113.7:7780").unwrap().room_url("han"), "ws://203.0.113.7:7780/han");
    }
}
