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
use std::time::Duration;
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
    } else if s.contains(':') {
        format!("ws://{s}") // host:port (playit) -> plain
    } else {
        format!("wss://{s}") // bare domain (kiri share / cloudflare) -> TLS on 443
    }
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
    {
        let (cfg, stop, status, mixer, deafened) =
            (cfg.clone(), stop.clone(), status.clone(), mixer.clone(), deafened.clone());
        let (mic_fifo, sys_fifo) = (mic_fifo.clone(), sys_fifo.clone());
        threads.push(std::thread::spawn(move || {
            let err = |s: &Arc<Mutex<Status>>, m: String| s.lock().error = Some(m);
            let _out = audio::start_output(cfg.output_device.as_deref(), mixer, deafened)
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
            while !stop.load(Relaxed) {
                if primary.len() < FRAME_SAMPLES {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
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
                if let Some(s) = &secondary {
                    s.pop_into(&mut b);
                    for (x, y) in a.iter_mut().zip(&b) {
                        *x = (*x + y).clamp(-1.0, 1.0);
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
    let url = normalize_url(&cfg.url);
    let mut tries = 0u32;
    while !stop.load(Relaxed) {
        status.lock().state = if tries == 0 { format!("Connecting to {url}…") } else { "Reconnecting…".into() };
        match session(&cfg, &url, &status, &stop, &mixer, &mut pkt_rx, &mut cmd_rx, &my_level).await {
            Ok(()) => break,
            Err(e) => {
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
                s.state = format!("Disconnected: {e}");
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
    let (ws, _) = tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(url))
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
            _ = tick.tick() => {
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
