//! Headless commands, for testing and for a relay without a window.

use anyhow::{Result, anyhow};
use crate::{audio, client, protocol::DEFAULT_PORT, server};
use std::time::Duration;

const USAGE: &str = "workify-connext — live two-way audio

  workify-connext                      open the app window
  workify-connext host  [--port N] --password P [--name N] [--profile NAME] [--relay R] [--no-mic] [--system]
  workify-connext join  ADDRESS|NAME --password P [--relay R] [--name N] [--no-mic] [--system]
  workify-connext server [--port N] --password P      relay only, no audio
  workify-connext devices                              list microphones";

pub fn run(args: Vec<String>) -> Result<()> {
    let flag = |k: &str| args.iter().any(|a| a == k);
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let port: u16 = opt("--port").map(|p| p.parse()).transpose()?.unwrap_or(DEFAULT_PORT);

    match args.first().map(String::as_str) {
        None => Ok(()),
        Some("devices") => {
            for d in audio::input_devices() {
                println!("{d}");
            }
            Ok(())
        }
        Some("server") => {
            let pass = opt("--password").ok_or_else(|| anyhow!("--password required"))?;
            let rt = tokio::runtime::Runtime::new()?;
            let l = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", port)))?;
            rt.block_on(server::serve(l, pass, opt("--admin"), opt("--name").unwrap_or_default(), std::future::pending()))
        }
        Some(cmd @ ("host" | "join")) => {
            let pass = opt("--password").ok_or_else(|| anyhow!("--password required"))?;
            // --profile NAME: listen on all interfaces and announce NAME.workify.connext on the network
            let profile = opt("--profile");
            let public = profile.is_some();
            let _advert = profile.as_deref().filter(|_| cmd == "host").and_then(|p| crate::discovery::advertise(p, p, port));
            let _link = match (cmd, profile.as_deref(), opt("--relay").as_deref().and_then(crate::relay_link::parse)) {
                ("host", Some(p), Some(r)) => Some(crate::relay_link::start(r, p.into(), opt("--relay-key").unwrap_or_else(|| format!("cli-{p}-key-0000")), port)),
                _ => None,
            };
            let url = if cmd == "host" {
                let p = pass.clone();
                std::thread::spawn(move || {
                    let rt = tokio::runtime::Runtime::new().unwrap();
                    let ip = if public { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
                    if let Err(e) = rt.block_on(server::run((ip, port).into(), p)) {
                        eprintln!("[server] {e}");
                        std::process::exit(1);
                    }
                });
                std::thread::sleep(Duration::from_millis(200));
                format!("ws://127.0.0.1:{port}")
            } else {
                args.get(1).cloned().ok_or_else(|| anyhow!("join needs an ADDRESS"))?
            };
            let h = client::start(client::Config {
                url,
                name: opt("--name").unwrap_or_else(|| cmd.to_string()),
                pass,
                mic: !flag("--no-mic"),
                mic_device: opt("--mic"),
                output_device: opt("--output"),
                system: flag("--system"),
                tone: opt("--tone").map(|t| t.parse()).transpose()?,
                admin: None,
                relay: opt("--relay"),
                bitrate: opt("--bitrate").map(|b| b.parse()).transpose()?.unwrap_or(128_000),
            });
            if flag("--deaf") {
                h.deafened.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let s = h.status.lock().clone();
                let peers: Vec<String> = s
                    .peers
                    .iter()
                    .filter(|p| p.id != s.my_id)
                    .map(|p| format!("{}={:.2}", p.name, s.levels.get(&p.id).copied().unwrap_or(0.0)))
                    .collect();
                println!("{} | me={:.2} | {}{}", s.state, s.my_level, peers.join(" "),
                    s.error.as_deref().map(|e| format!(" | ! {e}")).unwrap_or_default());
            }
        }
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    }
}
