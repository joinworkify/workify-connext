//! Wire format (WebSocket):
//! - text frames: JSON control messages (`Ctl`)
//! - binary client -> server: one Opus packet (48 kHz stereo, 20 ms)
//! - binary server -> client: 2-byte big-endian sender id, then the Opus packet

use serde::{Deserialize, Serialize};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
pub const FRAME: usize = 960; // 20 ms per channel
pub const FRAME_SAMPLES: usize = FRAME * CHANNELS;
pub const MAX_PACKET: usize = 4000;
pub const DEFAULT_PORT: u16 = 7781;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Ctl {
    /// `admin` is the host key: only the app that started the room knows it.
    Hello { name: String, pass: String, v: u32, #[serde(default)] admin: Option<String> },
    Welcome { id: u16, #[serde(default)] admin: bool },
    Error { msg: String },
    Peers { peers: Vec<PeerInfo> },
    /// Host only: disconnect someone.
    Kick { id: u16 },
    /// Host only: stop (or restart) forwarding someone's audio to everyone.
    Mute { id: u16, muted: bool },
    /// Instead of Hello: "is this room up?" without joining it. Answered with Info, then closed.
    /// Hosts older than this close the link without answering, which still means "up".
    Probe,
    Info { room: String, people: usize },
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PeerInfo {
    pub id: u16,
    pub name: String,
    #[serde(default)]
    pub host: bool,
    #[serde(default)]
    pub muted: bool,
}

pub const KICKED: &str = "Removed by the host";
