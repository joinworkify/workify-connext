//! Room names on the local network (mDNS / Bonjour).
//!
//! A hosting computer announces its profile name, say `han`. Joiners type
//! `han` or `han.workify.connext`; the app looks the name up and connects to
//! whatever address that computer has right now, so a changed IP doesn't
//! matter. Works wherever multicast reaches: the same Wi-Fi or office network.

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const SERVICE: &str = "_wconnext._tcp.local.";
pub const SUFFIX: &str = ".workify.connext";

/// A typed address that is really a room name: `han`, `han.workify.connext`.
pub fn profile_of(addr: &str) -> Option<String> {
    let a = addr.trim().trim_end_matches('/').to_ascii_lowercase();
    let name = a.strip_suffix(SUFFIX).unwrap_or(&a);
    let plain = !name.is_empty() && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    // a bare word is a name; a bare number would be a (broken) IP, so leave that alone
    (plain && !name.chars().all(|c| c.is_ascii_digit())).then(|| name.to_string())
}

/// Turn a display name into a profile name: lowercase letters, digits and dashes.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(32).collect();
    if out.is_empty() || out.chars().all(|c| c.is_ascii_digit()) { format!("room-{out}").trim_end_matches('-').into() } else { out }
}

struct Found {
    addrs: Vec<SocketAddr>, // best first: on one of our own subnets
    seen: Instant,
}

struct Disc {
    daemon: ServiceDaemon,
    found: Mutex<HashMap<String, Found>>,
}

/// One daemon for the app: it keeps browsing, so lookups are usually instant.
fn disc() -> Option<&'static Disc> {
    static D: OnceLock<Option<Disc>> = OnceLock::new();
    D.get_or_init(|| {
        let daemon = ServiceDaemon::new().map_err(|e| eprintln!("[mdns] {e}")).ok()?;
        let rx = daemon.browse(SERVICE).map_err(|e| eprintln!("[mdns] {e}")).ok()?;
        std::thread::spawn(move || {
            while let Ok(ev) = rx.recv() {
                let Some(d) = disc() else { continue };
                match ev {
                    ServiceEvent::ServiceResolved(info) => {
                        let name = mdns_sd::instance_name_unescaped(info.get_fullname()).to_ascii_lowercase();
                        let mut ips: Vec<_> = info.get_addresses_v4().into_iter().collect();
                        // a host also has VM and VPN adapters; one on our own subnet is the one we can reach
                        let mine = own_v4();
                        ips.sort_by_key(|ip| (!mine.iter().any(|(m, mask)| same_net(*m, *ip, *mask)), !ip.is_private(), ip.octets()));
                        let addrs: Vec<_> = ips.into_iter().map(|ip| SocketAddr::new(IpAddr::V4(ip), info.get_port())).collect();
                        if !addrs.is_empty() {
                            d.found.lock().insert(name, Found { addrs, seen: Instant::now() });
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, full) => {
                        let name = mdns_sd::instance_name_unescaped(&full).to_ascii_lowercase();
                        d.found.lock().remove(&name);
                    }
                    _ => {}
                }
            }
        });
        Some(Disc { daemon, found: Mutex::default() })
    })
    .as_ref()
}

fn own_v4() -> Vec<(std::net::Ipv4Addr, std::net::Ipv4Addr)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v) if !v.ip.is_loopback() => Some((v.ip, v.netmask)),
            _ => None,
        })
        .collect()
}

fn same_net(a: std::net::Ipv4Addr, b: std::net::Ipv4Addr, mask: std::net::Ipv4Addr) -> bool {
    let m = u32::from(mask);
    m != 0 && u32::from(a) & m == u32::from(b) & m
}

/// Every address `profile` answers on right now, best first, waiting up to `wait` for it.
pub fn find(profile: &str, wait: Duration) -> Vec<SocketAddr> {
    let Some(d) = disc() else { return Vec::new() };
    let until = Instant::now() + wait;
    loop {
        if let Some(f) = d.found.lock().get(profile) {
            // mDNS records last 75 min; a host that vanished without saying so is re-checked by connecting
            if f.seen.elapsed() < Duration::from_secs(4500) {
                return f.addrs.clone();
            }
        }
        if Instant::now() >= until {
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Forget a stale answer, after connecting to it failed.
pub fn forget(profile: &str) {
    if let Some(d) = disc() {
        d.found.lock().remove(profile);
    }
}

/// This computer's room, announced while it's hosting.
pub struct Advert(String);

impl Drop for Advert {
    fn drop(&mut self) {
        if let Some(d) = disc() {
            let _ = d.daemon.unregister(&self.0);
        }
    }
}

pub fn advertise(profile: &str, display: &str, port: u16) -> Option<Advert> {
    let d = disc()?;
    let ips: Vec<IpAddr> = local_ips();
    let host = format!("{profile}-wconnext.local.");
    let props = [("name", display), ("v", "1")];
    let info = ServiceInfo::new(SERVICE, profile, &host, &ips[..], port, &props[..])
        .map_err(|e| eprintln!("[mdns] {e}"))
        .ok()?
        .enable_addr_auto(); // follow the computer to a new network or IP
    let full = info.get_fullname().to_string();
    d.daemon.register(info).map_err(|e| eprintln!("[mdns] {e}")).ok()?;
    Some(Advert(full))
}

/// This computer's IPv4 addresses that other computers could reach (LAN, Tailscale…).
pub fn local_ips() -> Vec<IpAddr> {
    let mut v: Vec<IpAddr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .map(|i| i.ip())
        .filter(|ip| matches!(ip, IpAddr::V4(v4) if !v4.is_link_local()))
        .collect();
    // the address with the default route (the real Wi-Fi/Ethernet) first; no packet is sent
    let main = std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|u| u.connect("1.1.1.1:80").and_then(|_| u.local_addr()))
        .map(|a| a.ip())
        .ok();
    v.sort_by_key(|ip| match ip {
        _ if Some(*ip) == main => 0,
        IpAddr::V4(v4) if v4.octets()[0] == 100 => 1, // Tailscale
        IpAddr::V4(v4) if v4.is_private() => 2,       // other adapters, often VMs
        _ => 3,
    });
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(profile_of("han"), Some("han".into()));
        assert_eq!(profile_of("Han.workify.connext"), Some("han".into()));
        assert_eq!(profile_of("studio-mac.workify.connext/"), Some("studio-mac".into()));
        assert_eq!(profile_of("192.168.1.5"), None);
        assert_eq!(profile_of("1234"), None);
        assert_eq!(profile_of("192.168.1.5:7781"), None);
        assert_eq!(profile_of("x.trycloudflare.com"), None);
        assert_eq!(slug("Aung Kyaw (Windows)"), "aung-kyaw-windows");
        assert_eq!(slug("  Han's  Mac "), "han-s-mac");
        assert_eq!(slug("???"), "room");
    }
}
