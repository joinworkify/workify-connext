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
    Hello { name: String, pass: String, v: u32 },
    Welcome { id: u16 },
    Error { msg: String },
    Peers { peers: Vec<PeerInfo> },
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PeerInfo {
    pub id: u16,
    pub name: String,
}
