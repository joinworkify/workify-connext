//! Public address for a hosted room via a Cloudflare quick tunnel (no account).
//! Only used when `cloudflared` is installed; otherwise the UI explains the options.

use parking_lot::Mutex;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

#[derive(Clone, Default, serde::Serialize)]
pub struct Info {
    pub state: String,           // shown while there's no address yet
    pub address: Option<String>, // e.g. name.trycloudflare.com
}

pub struct Tunnel {
    child: Arc<Mutex<Option<Child>>>,
    stop: Arc<AtomicBool>,
    pub info: Arc<Mutex<Info>>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(mut c) = self.child.lock().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn find() -> Option<std::path::PathBuf> {
    let exe = if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" };
    // apps opened from Finder don't get the shell's PATH, so check the usual places too
    let extra = ["/opt/homebrew/bin", "/usr/local/bin", r"C:\Program Files (x86)\cloudflared", r"C:\Program Files\cloudflared"];
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain(extra.iter().map(Into::into))
        .map(|d| d.join(exe))
        .find(|p| p.is_file())
}

/// Keeps a quick tunnel up: if cloudflared exits (sleep, network change), it's started
/// again. The address changes each time, and the Room page shows the new one.
pub fn start(port: u16) -> Option<Tunnel> {
    let bin = find()?;
    // a config of our own, so a named tunnel in ~/.cloudflared/config.yml can't interfere
    let cfg = std::env::temp_dir().join("workify-connext-cloudflared.yml");
    std::fs::write(&cfg, "no-autoupdate: true\n").ok()?;
    let info = Arc::new(Mutex::new(Info { state: "Getting a public address…".into(), address: None }));
    let child = Arc::new(Mutex::new(None::<Child>));
    let stop = Arc::new(AtomicBool::new(false));
    let (inf, ch, st) = (info.clone(), child.clone(), stop.clone());
    std::thread::spawn(move || {
        while !st.load(Relaxed) {
            let mut cmd = Command::new(&bin);
            cmd.arg("--config").arg(&cfg).args(["tunnel", "--url", &format!("http://127.0.0.1:{port}")]);
            cmd.stdout(Stdio::null()).stderr(Stdio::piped()).stdin(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            let Ok(mut c) = cmd.spawn() else { break };
            let err = c.stderr.take();
            *ch.lock() = Some(c);
            if st.load(Relaxed) {
                break; // dropped while starting; Drop kills it
            }
            if let Some(err) = err {
                watch(err, &inf, &st);
            }
            if let Some(mut c) = ch.lock().take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            if st.load(Relaxed) {
                break;
            }
            {
                let mut i = inf.lock();
                i.address = None;
                i.state = "The public address dropped. Getting a new one…".into();
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
    Some(Tunnel { child, stop, info })
}

/// Reads cloudflared's log until it exits, publishing the address once it's reachable.
fn watch(err: std::process::ChildStderr, inf: &Arc<Mutex<Info>>, stop: &Arc<AtomicBool>) {
    let (mut url, mut registered) = (None::<String>, false);
    for line in BufReader::new(err).lines().map_while(Result::ok) {
        if url.is_none() {
            if let Some(i) = line.find("https://") {
                let rest = &line[i + 8..];
                let host: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.').collect();
                if host.ends_with(".trycloudflare.com") {
                    url = Some(host);
                }
            }
        }
        registered |= line.contains("Registered tunnel connection");
        if let (Some(u), true) = (&url, registered) {
            let (u, inf, stop) = (u.clone(), inf.clone(), stop.clone());
            std::thread::spawn(move || {
                // brand-new names take a few seconds to resolve worldwide
                std::thread::sleep(Duration::from_secs(12));
                if stop.load(Relaxed) {
                    return;
                }
                let mut i = inf.lock();
                i.address = Some(u);
                i.state = "Ready".into();
            });
            registered = false;
            url = Some(String::new()); // done; keep draining stderr
        }
    }
}
