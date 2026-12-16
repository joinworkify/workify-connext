//! Client: captures mic and/or system sound, encodes Opus, talks to the
//! relay over WebSocket, decodes everyone else and plays the mix.

use crate::audio::{self, Fifo, Mixer};
use crate::protocol::*;
use anyhow::{Result, anyhow};
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

#[derive(Clone, Debug)]
pub struct Config {
    pub url: String,
    pub name: String,
    pub pass: String,
    pub mic: bool,
    pub mic_device: Option<String>,
    pub output_device: Option<String>,
    pub system: bool,
    pub tone: Option<f32>, // test source
    pub bitrate: i32,
    pub admin: Option<String>, // host key, when this app started the room
    pub relay: Option<String>, // your relay, for room names that aren't on this network
}

#[derive(Default, Clone, serde::Serialize)]
pub struct Status {
    pub state: String,
    pub connected: bool,
    pub my_id: u16,
    pub peers: Vec<PeerInfo>,
    pub levels: HashMap<u16, f32>,
    pub my_level: f32,
    pub error: Option<String>,
    pub admin: bool, // this client may remove and mute people
    pub waiting: bool, // lost the host; trying again until it's back
}

pub struct Handle {
    pub status: Arc<Mutex<Status>>,
    pub muted: Arc<AtomicBool>,
    pub deafened: Arc<AtomicBool>,
    cmd: mpsc::UnboundedSender<Ctl>,
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Handle {
    /// Host commands (remove, mute) go out over the open connection.
    pub fn send(&self, c: Ctl) {
        let _ = self.cmd.send(c);
    }
    pub fn stop(mut self) {
        self.stop.store(true, Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

#[cfg(target_os = "macos")]
const MIC_SILENT: &str = "Your microphone is sending silence. Allow Workify Connext in System Settings → Privacy & Security → Microphone, then leave and join again.";
#[cfg(not(target_os = "macos"))]
const MIC_SILENT: &str = "Your microphone is sending silence. Check Settings → Privacy & security → Microphone, then leave and join again.";

pub fn normalize_url(s: &str) -> String {
    let s = s.trim().trim_end_matches('/');
    if let Some(r) = s.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = s.strip_prefix("http://") {
        format!("ws://{r}")
    } else if s.starts_with("ws://") || s.starts_with("wss://") {
        s.to_string()
    } else if let Ok(ip) = s.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        // a bare IP: a direct connection to the default port
        format!("ws://{}", std::net::SocketAddr::new(ip, DEFAULT_PORT))
    } else if s.ends_with(".local") {
        format!("ws://{s}:{DEFAULT_PORT}")
    } else if s.contains(':') {
        format!("ws://{s}") // host:port or [v6]:port -> plain
    } else {
        format!("wss://{s}") // bare domain (a relay or proxy) -> TLS on 443
    }
}

/// A room name (`han` or `han.workify.connext`) is looked up on this network first,
/// then on your relay; anything else is an address. A name can answer on several IPs:
/// the first that takes a connection wins.
async fn resolve(addr: &str, relay: Option<&str>) -> Result<String> {
    let Some(profile) = crate::discovery::profile_of(addr) else {
        return Ok(normalize_url(addr));
    };
    let relay = relay.and_then(crate::relay_link::parse);
    let wait = Duration::from_millis(if relay.is_some() { 1500 } else { 4000 });
    let p = profile.clone();
    let found = tokio::task::spawn_blocking(move || crate::discovery::find(&p, wait)).await?;
    for a in &found {
        if tokio::time::timeout(Duration::from_millis(1500), tokio::net::TcpStream::connect(a)).await.is_ok_and(|r| r.is_ok()) {
            return Ok(format!("ws://{a}"));
        }
    }
    match relay {
        Some(r) => Ok(r.room_url(&profile)),
        None => Err(anyhow!("{profile} isn't on this network right now")),
    }
}

/// Is the room at `addr` up? Its name and head count, without joining it.
/// An older host just closes the link, which still counts as up (name unknown).
pub async fn probe(addr: &str, relay: Option<&str>) -> Result<(String, usize)> {
    let url = resolve(addr, relay).await?;
    let attempt = async {
        let (mut ws, _) = tokio_tungstenite::connect_async_with_config(url.as_str(), None, true).await?;
        ws.send(Message::Text(serde_json::to_string(&Ctl::Probe)?.into())).await?;
        while let Some(m) = ws.next().await {
            match m {
                Ok(Message::Text(t)) => {
                    if let Ok(Ctl::Info { room, people }) = serde_json::from_str(&t) {
                        return Ok((room, people));
                    }
                }
                Ok(Message::Close(_)) | Err(_) => break,
                _ => {}
            }
        }
        Ok((String::new(), 0))
    };
    let r = tokio::time::timeout(Duration::from_secs(5), attempt).await.map_err(|_| anyhow!("timed out"))?;
    if r.is_err() {
        if let Some(p) = crate::discovery::profile_of(addr) {
            crate::discovery::forget(&p);
        }
    }
    r
}

pub fn start(cfg: Config) -> Handle {
    let status = Arc::new(Mutex::new(Status { state: "Starting…".into(), ..Default::default() }));
    let muted = Arc::new(AtomicBool::new(false));
    let deafened = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let mixer = Arc::new(Mixer::default());
    let (pkt_tx, pkt_rx) = mpsc::channel::<Vec<u8>>(64);
    let (cmd, cmd_rx) = mpsc::unbounded_channel::<Ctl>();
    let my_level = Arc::new(AtomicU32::new(0));
    let mut threads = Vec::new();

    // audio devices live on their own thread (cpal streams aren't Send everywhere)
    let mic_fifo = Fifo::new(SAMPLE_RATE as usize);
    let sys_fifo = Fifo::new(SAMPLE_RATE as usize);
    let far_fifo = Fifo::new(crate::aec::BLOCK_STEREO * 30); // what the speakers played, for echo cancelling
    {
        let (cfg, stop, status, mixer, deafened) =
            (cfg.clone(), stop.clone(), status.clone(), mixer.clone(), deafened.clone());
        let (mic_fifo, sys_fifo, far_fifo) = (mic_fifo.clone(), sys_fifo.clone(), far_fifo.clone());
        threads.push(std::thread::spawn(move || {
            let err = |s: &Arc<Mutex<Status>>, m: String| s.lock().error = Some(m);
            let _out = audio::start_output(cfg.output_device.as_deref(), mixer, deafened, far_fifo)
                .map_err(|e| err(&status, format!("Speaker: {e}")))
                .ok();
            let _mic = if cfg.mic {
                audio::start_input(cfg.mic_device.as_deref(), mic_fifo)
                    .map_err(|e| err(&status, format!("Mic: {e}")))
                    .ok()
            } else {
                None
            };
            let _sys = if cfg.system {
                crate::syscap::start(sys_fifo.clone())
                    .map_err(|e| err(&status, format!("System sound: {e}")))
                    .ok()
            } else {
                None
            };
            if let Some(hz) = cfg.tone {
                let (stop, f) = (stop.clone(), sys_fifo.clone());
                std::thread::spawn(move || tone(hz, f, stop));
            }
            use cpal::traits::StreamTrait;
            for s in [&_out, &_mic].into_iter().flatten() {
                let _ = s.play();
            }
            while !stop.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
            }
        }));
    }

    // encoder: pull 20 ms from the active sources, mix, encode, queue for sending
    {
        let (cfg, stop, muted, my_level, status) = (cfg.clone(), stop.clone(), muted.clone(), my_level.clone(), status.clone());
        threads.push(std::thread::spawn(move || {
            let sys_on = cfg.system || cfg.tone.is_some();
            if !cfg.mic && !sys_on {
                return;
            }
            let mut enc = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Stereo, opus::Application::Audio)
                .expect("opus encoder");
            let _ = enc.set_bitrate(opus::Bitrate::Bits(cfg.bitrate));
            let _ = enc.set_complexity(10);
            let (mut a, mut b) = (vec![0f32; FRAME_SAMPLES], vec![0f32; FRAME_SAMPLES]);
            let mut pkt = vec![0u8; MAX_PACKET];
            let (primary, secondary) = if cfg.mic {
                (mic_fifo, sys_on.then_some(sys_fifo))
            } else {
                (sys_fifo, None)
            };
            let mut silent = 0u32; // 20 ms frames of exact silence from the mic
            let mut aec = cfg.mic.then(crate::aec::Aec::new);
            let mut far = vec![0f32; crate::aec::BLOCK_STEREO];
            let mut sys_ready = false;
            while !stop.load(Relaxed) {
                if primary.len() < FRAME_SAMPLES {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                primary.trim_to(FRAME_SAMPLES * 5); // if we fell behind, don't carry the delay
                primary.pop_into(&mut a);
                // macOS hands a denied app pure digital silence; a real mic always has some noise
                if cfg.mic {
                    if audio::peak(&a) < 1e-7 { silent += 1 } else if silent > 0 {
                        if silent >= 150 { status.lock().error = None; }
                        silent = 0;
                    }
                    if silent == 150 {
                        status.lock().error = Some(MIC_SILENT.into());
                    }
                }
                // take out what the speakers put into the mic, before computer sound is added
                if let Some(aec) = &mut aec {
                    while far_fifo.len() >= far.len() {
                        far_fifo.pop_into(&mut far);
                        aec.render(&far);
                    }
                    for half in a.chunks_exact_mut(crate::aec::BLOCK_STEREO) {
                        aec.capture(half);
                    }
                }
                if let Some(s) = &secondary {
                    // its clock differs from the mic's: keep a little in hand, never a growing backlog
                    s.trim_to(FRAME_SAMPLES * 4);
                    sys_ready = if sys_ready { s.len() >= FRAME_SAMPLES } else { s.len() >= FRAME_SAMPLES * 2 };
                    if sys_ready {
                        s.pop_into(&mut b);
                        for (x, y) in a.iter_mut().zip(&b) {
                            *x = (*x + y).clamp(-1.0, 1.0);
                        }
                    }
                }
                if muted.load(Relaxed) {
                    my_level.store(0, Relaxed);
                    continue;
                }
                let lv = audio::peak(&a);
                my_level.fetch_max(lv.to_bits(), Relaxed);
                if let Ok(n) = enc.encode_float(&a, &mut pkt) {
                    let _ = pkt_tx.try_send(pkt[..n].to_vec());
                }
            }
        }));
    }

    // network
    {
        let (status, stop, mixer, my_level) = (status.clone(), stop.clone(), mixer.clone(), my_level.clone());
        threads.push(std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(net_loop(cfg, status, stop, mixer, pkt_rx, cmd_rx, my_level));
        }));
    }

    Handle { status, muted, deafened, cmd, stop, threads }
}

async fn net_loop(
    cfg: Config,
    status: Arc<Mutex<Status>>,
    stop: Arc<AtomicBool>,
    mixer: Arc<Mixer>,
    mut pkt_rx: mpsc::Receiver<Vec<u8>>,
    mut cmd_rx: mpsc::UnboundedReceiver<Ctl>,
    my_level: Arc<AtomicU32>,
) {
    let mut tries = 0u32;
    while !stop.load(Relaxed) {
        {
            let mut s = status.lock();
            if !s.waiting {
                s.state = if tries == 0 { format!("Connecting to {}…", cfg.url.trim()) } else { "Reconnecting…".into() };
            }
        }
        let r = match resolve(&cfg.url, cfg.relay.as_deref()).await {
            Ok(url) => session(&cfg, &url, &status, &stop, &mixer, &mut pkt_rx, &mut cmd_rx, &my_level).await,
            Err(e) => Err(e),
        };
        match r {
            Ok(()) => break,
            Err(e) => {
                if let Some(p) = crate::discovery::profile_of(&cfg.url) {
                    crate::discovery::forget(&p); // look it up afresh next time; its IP may have changed
                }
                let mut s = status.lock();
                s.connected = false;
                s.peers.clear();
                let msg = e.to_string();
                if msg == "wrong password" || msg == KICKED {
                    // final: reconnecting would only repeat it
                    s.state = if msg == KICKED { KICKED.into() } else { "Wrong password".into() };
                    s.error = Some(s.state.clone());
                    return;
                }
                // the host is gone (asleep, closed, offline): drop out of the room and keep looking
                s.waiting = true;
                s.levels.clear();
                eprintln!("[client] lost the room: {e}");
                s.state = "The host is offline. You'll rejoin when it's back.".into();
            }
        }
        tries += 1;
        for _ in 0..30 {
            if stop.load(Relaxed) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

async fn session(
    cfg: &Config,
    url: &str,
    status: &Arc<Mutex<Status>>,
    stop: &Arc<AtomicBool>,
    mixer: &Arc<Mixer>,
    pkt_rx: &mut mpsc::Receiver<Vec<u8>>,
    cmd_rx: &mut mpsc::UnboundedReceiver<Ctl>,
    my_level: &Arc<AtomicU32>,
) -> Result<()> {
    let (ws, _) = tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async_with_config(url, None, true))
        .await
        .map_err(|_| anyhow!("timed out"))??;
    let (mut tx, mut rx) = ws.split();
    let hello = Ctl::Hello { name: cfg.name.clone(), pass: cfg.pass.clone(), v: 1, admin: cfg.admin.clone() };
    tx.send(Message::Text(serde_json::to_string(&hello)?.into())).await?;
    while pkt_rx.try_recv().is_ok() {} // drop audio queued while offline
    while cmd_rx.try_recv().is_ok() {} // and host clicks made while offline

    let mut decoders: HashMap<u16, opus::Decoder> = HashMap::new();
    let mut pcm = vec![0f32; 5760 * 2];
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut ping = tokio::time::interval(Duration::from_secs(3));
    let mut heard = Instant::now(); // a silent link for this long means the host is gone
    loop {
        if stop.load(Relaxed) {
            let _ = tx.send(Message::Close(None)).await;
            return Ok(());
        }
        tokio::select! {
            p = pkt_rx.recv() => {
                if let Some(p) = p { tx.send(Message::Binary(p.into())).await?; }
            }
            c = cmd_rx.recv() => {
                if let Some(c) = c { tx.send(Message::Text(serde_json::to_string(&c)?.into())).await?; }
            }
            m = rx.next() => {
                let m = m.ok_or_else(|| anyhow!("closed"))??;
                heard = Instant::now();
                match m {
                    Message::Binary(b) if b.len() > 2 => {
                        let id = u16::from_be_bytes([b[0], b[1]]);
                        let dec = decoders.entry(id).or_insert_with(|| {
                            opus::Decoder::new(SAMPLE_RATE, opus::Channels::Stereo).expect("opus decoder")
                        });
                        if let Ok(n) = dec.decode_float(&b[2..], &mut pcm, false) {
                            mixer.push(id, &pcm[..n * CHANNELS]);
                        }
                    }
                    Message::Text(t) => match serde_json::from_str::<Ctl>(&t) {
                        Ok(Ctl::Welcome { id, admin }) => {
                            let mut s = status.lock();
                            s.connected = true;
                            s.my_id = id;
                            s.admin = admin;
                            s.error = None;
                            s.waiting = false;
                            s.state = "Connected".into();
                        }
                        Ok(Ctl::Peers { peers }) => {
                            let ids: Vec<u16> = peers.iter().map(|p| p.id).collect();
                            decoders.retain(|id, _| ids.contains(id));
                            mixer.retain(&ids);
                            status.lock().peers = peers;
                        }
                        Ok(Ctl::Error { msg }) => return Err(anyhow!(msg)),
                        _ => {}
                    },
                    Message::Close(_) => return Err(anyhow!("server closed")),
                    _ => {}
                }
            }
            _ = ping.tick() => {
                tx.send(Message::Ping(Vec::new().into())).await?; // every host answers, old or new
            }
            _ = tick.tick() => {
                if heard.elapsed() > Duration::from_secs(8) {
                    return Err(anyhow!("stopped answering"));
                }
                let mut s = status.lock();
                s.levels = mixer.take_levels();
                s.my_level = f32::from_bits(my_level.swap(0, Relaxed));
            }
        }
    }
}

fn tone(hz: f32, fifo: Arc<Fifo>, stop: Arc<AtomicBool>) {
    let mut ph = 0f32;
    let mut buf = vec![0f32; FRAME_SAMPLES];
    let start = std::time::Instant::now();
    let mut sent = 0u64;
    while !stop.load(Relaxed) {
        let due = (start.elapsed().as_secs_f64() * SAMPLE_RATE as f64) as u64;
        while sent + FRAME as u64 <= due {
            for f in buf.chunks_exact_mut(2) {
                let v = (ph * std::f32::consts::TAU).sin() * 0.3;
                f[0] = v;
                f[1] = v;
                ph = (ph + hz / SAMPLE_RATE as f32).fract();
            }
            fifo.push(&buf);
            sent += FRAME as u64;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
