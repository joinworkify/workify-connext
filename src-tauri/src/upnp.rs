//! Automatic port forwarding (UPnP): asks the home router to open the room's
//! port, so people on the internet can join by this computer's public IP.
//! No outside service. It can't work behind carrier NAT (CGNAT), where the
//! router's own "public" address isn't public; the relay covers that case.

use igd_next::{PortMappingProtocol, SearchOptions};
use parking_lot::Mutex;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

#[derive(Clone, Default, serde::Serialize)]
pub struct Info {
    pub state: String,           // shown while there's no address
    pub address: Option<String>, // public IP:port, once the router agreed
}

pub struct Mapping {
    stop: Arc<AtomicBool>,
    pub info: Arc<Mutex<Info>>,
}

impl Drop for Mapping {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed); // the thread removes the mapping
    }
}

const LEASE: u32 = 3600;

pub fn start(port: u16) -> Mapping {
    let info = Arc::new(Mutex::new(Info { state: "Asking the router to open the port…".into(), address: None }));
    let stop = Arc::new(AtomicBool::new(false));
    let (inf, st) = (info.clone(), stop.clone());
    std::thread::spawn(move || {
        let mut mapped: Option<igd_next::Gateway> = None;
        while !st.load(Relaxed) {
            let r = map(port);
            {
                let mut i = inf.lock();
                match &r {
                    Ok((gw, ext)) => {
                        if behind_cgnat(*ext) {
                            i.address = None;
                            i.state = "Your connection shares a public IP with others (CGNAT), so only the relay reaches you from the internet".into();
                        } else {
                            i.address = Some(SocketAddr::new(*ext, port).to_string());
                            i.state = "Ready".into();
                        }
                        mapped = Some(gw.clone());
                    }
                    Err(e) => {
                        i.address = None;
                        i.state = e.clone();
                    }
                }
            }
            // renew well before the lease ends; retry sooner after a failure
            let wait = if r.is_ok() { LEASE as u64 / 2 } else { 60 };
            for _ in 0..wait {
                if st.load(Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        if let Some(gw) = mapped {
            let _ = gw.remove_port(PortMappingProtocol::TCP, port);
        }
    });
    Mapping { stop, info }
}

fn map(port: u16) -> Result<(igd_next::Gateway, IpAddr), String> {
    let mut opts = SearchOptions::default();
    opts.timeout = Some(Duration::from_secs(3));
    let gw = igd_next::search_gateway(opts).map_err(|_| "Your router doesn't offer automatic port forwarding (UPnP)".to_string())?;
    let local = main_ipv4().ok_or("No network connection")?;
    gw.add_port(PortMappingProtocol::TCP, port, SocketAddr::V4(SocketAddrV4::new(local, port)), LEASE, "Workify Connext")
        .map_err(|e| format!("The router refused to open port {port} ({e})"))?;
    let ext = gw.get_external_ip().map_err(|e| format!("The router didn't say its public IP ({e})"))?;
    Ok((gw, ext))
}

/// The address with the default route; no packet is sent.
fn main_ipv4() -> Option<Ipv4Addr> {
    let u = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    u.connect("1.1.1.1:80").ok()?;
    match u.local_addr().ok()?.ip() {
        IpAddr::V4(v) => Some(v),
        _ => None,
    }
}

/// A "public" IP that isn't: private, or the carrier-NAT range 100.64.0.0/10.
fn behind_cgnat(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || (v.octets()[0] == 100 && (v.octets()[1] & 0xC0) == 64) || v.is_unspecified(),
        IpAddr::V6(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carrier_nat_is_not_public() {
        assert!(behind_cgnat("100.72.1.9".parse().unwrap()));
        assert!(behind_cgnat("192.168.0.2".parse().unwrap()));
        assert!(!behind_cgnat("100.128.0.1".parse().unwrap()));
        assert!(!behind_cgnat("203.0.113.7".parse().unwrap()));
    }
}
