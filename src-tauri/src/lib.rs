mod aec;
mod audio;
mod cli;
mod client;
mod discovery;
mod protocol;
mod server;
mod relay_link;
mod syscap;
mod upnp;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use tauri::State;

/// What the window remembers between launches.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub address: String,
    pub port: u16,
    pub name: String,
    pub password: String,
    pub host_password: String,
    pub mic: bool,
    pub mic_device: Option<String>,
    pub output_device: Option<String>,
    pub system: bool,
    pub bitrate: i32,
    pub theme: String,
    /// This computer's room name on the network: `<profile>.workify.connext`.
    pub profile: String,
    /// Let other computers connect straight to this one (LAN, Tailscale, port forwarding).
    pub direct: bool,
    /// Start hosting as soon as the app opens.
    pub host_on_open: bool,
    pub saved: Vec<SavedRoom>,
    /// Your own relay (see relay/), so room names work from anywhere. Empty: none.
    pub relay: String,
    /// Proves to the relay that this computer owns its room name. Made on first run.
    pub relay_key: String,
    /// Ask the router to open the port (UPnP) while hosting.
    pub upnp: bool,
}

/// A room you've joined before, kept on the Join page.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct SavedRoom {
    pub address: String,
    pub password: String,
    pub label: String,
    /// Join by itself whenever the room is up and you're not in another one.
    pub auto: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            address: String::new(),
            port: protocol::DEFAULT_PORT,
            name: std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "Guest".into()),
            password: String::new(),
            host_password: String::new(),
            mic: true,
            mic_device: None,
            output_device: None,
            system: false,
            bitrate: 128_000,
            theme: "system".into(),
            profile: String::new(), // filled from the name on first read
            direct: true,
            host_on_open: false,
            saved: Vec::new(),
            relay: option_env!("CONNEXT_RELAY").unwrap_or("").into(), // a relay baked in at build time
            relay_key: String::new(),
            upnp: true,
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let base = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"));
    base.map(|b| b.join("workify-connext").join("settings.json"))
}

struct Session {
    client: client::Handle,
    server_stop: Option<tokio::sync::oneshot::Sender<()>>,
    hosting: bool,
    upnp: Option<upnp::Mapping>,
    relay: Option<(relay_link::Link, String)>, // the link and the room's URL on the relay
    _advert: Option<discovery::Advert>,
    direct: Vec<String>,
}

#[derive(Default)]
struct AppState {
    session: Mutex<Option<Session>>,
}

#[derive(Serialize)]
struct Live {
    #[serde(flatten)]
    status: client::Status,
    hosting: bool,
    /// Public IP:port opened on the router (hosting only).
    internet: Option<upnp::Info>,
    /// This room on your relay (hosting only).
    relay: Option<RelayLive>,
    /// Addresses others can type to reach this room directly (hosting only).
    direct: Vec<String>,
    muted: bool,
    deafened: bool,
}

#[derive(Serialize)]
struct RelayLive {
    #[serde(flatten)]
    info: relay_link::Info,
    url: String,
}

#[tauri::command]
fn settings() -> Settings {
    let mut s: Settings = settings_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut changed = false;
    if s.profile.trim().is_empty() {
        s.profile = discovery::slug(&s.name);
        changed = true;
    }
    if s.relay_key.len() < 32 {
        s.relay_key = host_key();
        changed = true;
    }
    if changed {
        let _ = save_settings(s.clone()); // the relay key must stay the same from now on
    }
    s
}

#[tauri::command]
fn save_settings(s: Settings) -> Result<(), String> {
    let p = settings_path().ok_or("no settings folder")?;
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(p, serde_json::to_vec_pretty(&s).unwrap()).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct Devices {
    inputs: Vec<String>,
    outputs: Vec<String>,
}

#[tauri::command]
fn devices() -> Devices {
    Devices { inputs: audio::input_devices(), outputs: audio::output_devices() }
}

/// Host: start the relay on this computer, then join it. Join: connect to `address`.
#[tauri::command]
fn start(host: bool, s: Settings, state: State<AppState>) -> Result<(), String> {
    let mut slot = state.session.lock();
    if let Some(old) = slot.take() {
        stop_session(old);
    }
    let pass = if host { s.host_password.clone() } else { s.password.clone() };
    if pass.trim().is_empty() {
        return Err("Set a room password first".into());
    }
    let mut server_stop = None;
    let admin = host.then(host_key);
    let url = if host {
        // 0.0.0.0 lets other computers connect by IP or room name; loopback only allows the relay link
        let ip = if s.direct { "0.0.0.0" } else { "127.0.0.1" };
        let std_listener = std::net::TcpListener::bind((ip, s.port))
            .map_err(|e| format!("Port {} can't be used: {e}", s.port))?;
        std_listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let (p, key) = (pass.clone(), admin.clone());
        let room = s.name.trim().to_string();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            rt.block_on(async move {
                let l = tokio::net::TcpListener::from_std(std_listener).unwrap();
                let _ = server::serve(l, p, key, room, async {
                    let _ = rx.await;
                })
                .await;
            });
        });
        server_stop = Some(tx);
        format!("ws://127.0.0.1:{}", s.port)
    } else {
        if s.address.trim().is_empty() {
            return Err("Enter the host's address".into());
        }
        s.address.clone()
    };
    let name = if s.name.trim().is_empty() { Settings::default().name } else { s.name.trim().to_string() };
    let client = client::start(client::Config {
        url,
        name,
        pass,
        mic: s.mic,
        mic_device: s.mic_device.clone(),
        output_device: s.output_device.clone(),
        system: s.system,
        tone: None,
        bitrate: s.bitrate,
        admin,
        relay: Some(s.relay.clone()).filter(|r| !r.trim().is_empty()),
    });
    let profile = if s.profile.trim().is_empty() { discovery::slug(&s.name) } else { discovery::slug(&s.profile) };
    let (advert, direct) = if host && s.direct {
        let ips = discovery::local_ips().iter().map(|ip| format!("{ip}:{}", s.port)).collect();
        (discovery::advertise(&profile, s.name.trim(), s.port), ips)
    } else {
        (None, Vec::new())
    };
    let upnp = (host && s.direct && s.upnp).then(|| upnp::start(s.port));
    let relay = if host {
        relay_link::parse(&s.relay).map(|r| {
            let url = r.room_url(&profile);
            (relay_link::start(r, profile.clone(), s.relay_key.clone(), s.port), url)
        })
    } else {
        None
    };
    *slot = Some(Session { client, server_stop, hosting: host, upnp, relay, _advert: advert, direct });
    Ok(())
}

fn stop_session(sess: Session) {
    drop(sess.relay);
    drop(sess.upnp);
    sess.client.stop();
    if let Some(tx) = sess.server_stop {
        let _ = tx.send(());
    }
}

#[tauri::command]
fn stop(state: State<AppState>) {
    if let Some(s) = state.session.lock().take() {
        stop_session(s);
    }
}

#[tauri::command]
fn live(state: State<AppState>) -> Option<Live> {
    state.session.lock().as_ref().map(|s| Live {
        status: s.client.status.lock().clone(),
        hosting: s.hosting,
        internet: s.upnp.as_ref().map(|u| u.info.lock().clone()),
        relay: s.relay.as_ref().map(|(l, url)| RelayLive { info: l.info.lock().clone(), url: url.clone() }),
        direct: s.direct.clone(),
        muted: s.client.muted.load(Relaxed),
        deafened: s.client.deafened.load(Relaxed),
    })
}

/// A random key that proves to our own relay that this app is the host.
/// It only travels over 127.0.0.1, so OS-seeded hashing is random enough.
fn host_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..4)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() ^ i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// Host only: remove someone from the room.
#[tauri::command]
fn kick(id: u16, state: State<AppState>) {
    if let Some(s) = state.session.lock().as_ref() {
        s.client.send(protocol::Ctl::Kick { id });
    }
}

/// Host only: mute or unmute someone for everyone.
#[tauri::command]
fn host_mute(id: u16, muted: bool, state: State<AppState>) {
    if let Some(s) = state.session.lock().as_ref() {
        s.client.send(protocol::Ctl::Mute { id, muted });
    }
}

#[derive(Serialize)]
struct RoomUp {
    room: String,
    people: usize,
}

/// Is a saved room up right now? Asks without joining it.
#[tauri::command]
async fn probe(address: String) -> Result<RoomUp, String> {
    let relay = settings().relay;
    client::probe(&address, Some(relay.as_str()).filter(|r| !r.trim().is_empty())).await.map(|(room, people)| RoomUp { room, people }).map_err(|e| e.to_string())
}

/// Open the app when you log in, so your room is up whenever the computer is.
#[tauri::command]
fn login_item(app: tauri::AppHandle, on: Option<bool>) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let l = app.autolaunch();
    match on {
        Some(true) => l.enable().map_err(|e| e.to_string())?,
        Some(false) => l.disable().map_err(|e| e.to_string())?,
        None => {}
    }
    l.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_flags(muted: bool, deafened: bool, state: State<AppState>) {
    if let Some(s) = state.session.lock().as_ref() {
        s.client.muted.store(muted, Relaxed);
        s.client.deafened.store(deafened, Relaxed);
    }
}

pub fn main() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let args: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("-psn")).collect();
    if !args.is_empty() {
        if let Err(e) = cli::run(args) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![settings, save_settings, devices, start, stop, live, set_flags, kick, host_mute, probe, login_item])
        .run(tauri::generate_context!())
        .expect("failed to start Workify Connext");
}
