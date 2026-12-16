//! Audio plumbing. Everything inside the app is 48 kHz interleaved stereo f32;
//! devices at other rates/channel counts are converted at the edges.

use crate::protocol::*;
use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Bounded sample queue between an audio callback and a worker thread.
pub struct Fifo {
    q: Mutex<VecDeque<f32>>,
    cap: usize,
}

impl Fifo {
    pub fn new(cap: usize) -> Arc<Self> {
        Arc::new(Self { q: Mutex::new(VecDeque::with_capacity(cap)), cap })
    }
    pub fn push(&self, s: &[f32]) {
        let mut q = self.q.lock();
        q.extend(s.iter().copied());
        if q.len() > self.cap {
            let extra = q.len() - self.cap;
            q.drain(..extra + extra % CHANNELS);
        }
    }
    /// Fills `out`; returns how many samples were real (the rest are zeros).
    pub fn pop_into(&self, out: &mut [f32]) -> usize {
        let mut q = self.q.lock();
        let n = q.len().min(out.len());
        for (o, s) in out.iter_mut().zip(q.drain(..n)) {
            *o = s;
        }
        out[n..].fill(0.0);
        n
    }
    pub fn len(&self) -> usize {
        self.q.lock().len()
    }
    /// Drop the oldest samples so at most `keep` remain (bounds delay when two clocks drift).
    pub fn trim_to(&self, keep: usize) {
        let mut q = self.q.lock();
        if q.len() > keep {
            let n = q.len() - keep;
            q.drain(..n - n % CHANNELS);
        }
    }
}

/// Streaming linear-interpolation resampler for interleaved stereo.
pub struct Resampler {
    step: f64,
    pos: f64,
    last: [f32; 2],
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self { step: from as f64 / to as f64, pos: 0.0, last: [0.0; 2] }
    }
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let n = input.len() / 2;
        if n == 0 {
            return;
        }
        if self.step == 1.0 {
            out.extend_from_slice(input);
            return;
        }
        let get = |k: usize, c: usize| if k == 0 { self.last[c] } else { input[(k - 1) * 2 + c] };
        while self.pos < n as f64 {
            let i = self.pos as usize;
            let f = (self.pos - i as f64) as f32;
            for c in 0..2 {
                let (a, b) = (get(i, c), get(i + 1, c));
                out.push(a + (b - a) * f);
            }
            self.pos += self.step;
        }
        self.pos -= n as f64;
        self.last = [input[(n - 1) * 2], input[(n - 1) * 2 + 1]];
    }
}

/// Convert device frames (any channel count) to stereo.
pub fn to_stereo(data: &[f32], ch: usize, out: &mut Vec<f32>) {
    out.clear();
    for f in data.chunks_exact(ch) {
        let (l, r) = if ch == 1 { (f[0], f[0]) } else { (f[0], f[1]) };
        out.push(l);
        out.push(r);
    }
}

pub fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices()
        .map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default()
}

fn find_input(name: Option<&str>) -> Result<cpal::Device> {
    let host = cpal::default_host();
    if let Some(name) = name {
        for d in host.input_devices()? {
            if d.description().map(|x| x.name() == name).unwrap_or(false) {
                return Ok(d);
            }
        }
    }
    host.default_input_device().ok_or_else(|| anyhow!("no microphone found"))
}

/// Open a capture device; its audio lands in `fifo` as 48 kHz stereo.
pub fn start_input(name: Option<&str>, fifo: Arc<Fifo>) -> Result<cpal::Stream> {
    let dev = find_input(name)?;
    let cfg = dev.default_input_config().context("mic config")?;
    let fmt = cfg.sample_format();
    let sc: cpal::StreamConfig = cfg.into();
    match fmt {
        SampleFormat::F32 => build_in::<f32>(&dev, sc, fifo),
        SampleFormat::I16 => build_in::<i16>(&dev, sc, fifo),
        SampleFormat::I32 => build_in::<i32>(&dev, sc, fifo),
        SampleFormat::U16 => build_in::<u16>(&dev, sc, fifo),
        f => Err(anyhow!("unsupported mic format {f:?}")),
    }
}

fn build_in<T>(dev: &cpal::Device, sc: cpal::StreamConfig, fifo: Arc<Fifo>) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let ch = sc.channels as usize;
    let mut rs = Resampler::new(sc.sample_rate, SAMPLE_RATE);
    let (mut fl, mut st, mut out) = (Vec::new(), Vec::new(), Vec::new());
    let stream = dev.build_input_stream(
        sc,
        move |data: &[T], _| {
            fl.clear();
            fl.extend(data.iter().map(|s| <f32 as FromSample<T>>::from_sample_(*s)));
            to_stereo(&fl, ch, &mut st);
            out.clear();
            rs.process(&st, &mut out);
            fifo.push(&out);
        },
        |e| eprintln!("[audio] input error: {e}"),
        None,
    )?;
    Ok(stream)
}

/// Per-peer jitter buffers, mixed into one stereo stream for the speakers.
///
/// Each buffer aims for a target depth that adapts to the connection: an
/// underrun raises it, a long quiet spell lowers it again. The sender's sound
/// clock never runs at exactly our speed, so when a buffer sits above target
/// we drop one sample frame per 10 ms block (0.2 %, inaudible) instead of
/// letting delay build up, and only cut hard after a long stall.
#[derive(Default)]
pub struct Mixer {
    peers: Mutex<HashMap<u16, PeerBuf>>,
}

struct PeerBuf {
    q: VecDeque<f32>,
    primed: bool,
    level: f32,
    target: usize,     // samples to hold before playing / to aim for
    calm_blocks: u32,  // mix calls since the last underrun
    last: [f32; 2],    // last sample played, to fade from on underrun
}

impl Default for PeerBuf {
    fn default() -> Self {
        Self { q: VecDeque::new(), primed: false, level: 0.0, target: START, calm_blocks: 0, last: [0.0; 2] }
    }
}

const MS: usize = SAMPLE_RATE as usize / 1000 * CHANNELS; // samples per millisecond
const MIN_TARGET: usize = 40 * MS;
const START: usize = 60 * MS;
const MAX_TARGET: usize = 240 * MS;
const HARD_MAX: usize = 600 * MS; // after a stall, cut back to target in one go
const CALM: u32 = 1000; // ~10 s of 10 ms blocks without an underrun

impl Mixer {
    pub fn push(&self, id: u16, s: &[f32]) {
        let mut peers = self.peers.lock();
        let p = peers.entry(id).or_default();
        p.q.extend(s.iter().copied());
        if p.q.len() > HARD_MAX {
            let n = p.q.len() - p.target;
            p.q.drain(..n - n % CHANNELS);
        }
        if !p.primed && p.q.len() >= p.target {
            p.primed = true;
        }
        p.level = p.level.max(peak(s));
    }
    pub fn retain(&self, ids: &[u16]) {
        self.peers.lock().retain(|id, _| ids.contains(id));
    }
    /// Peak level per peer since the last call (for meters).
    pub fn take_levels(&self) -> HashMap<u16, f32> {
        self.peers.lock().iter_mut().map(|(id, p)| (*id, std::mem::take(&mut p.level))).collect()
    }
    pub fn mix(&self, out: &mut [f32]) {
        out.fill(0.0);
        for p in self.peers.lock().values_mut() {
            if !p.primed {
                continue;
            }
            // running ahead of us: skip one sample frame this block
            if p.q.len() > p.target + 2 * FRAME_SAMPLES && p.q.len() > out.len() + CHANNELS {
                p.q.pop_front();
                p.q.pop_front();
            }
            let n = p.q.len().min(out.len());
            let mut last = p.last;
            for (i, (o, s)) in out.iter_mut().zip(p.q.drain(..n)).enumerate() {
                *o += s;
                last[i % CHANNELS] = s;
            }
            p.last = last;
            if n < out.len() {
                // underrun: fade out over what's left instead of clicking, then rebuffer deeper
                let rest = (out.len() - n) / CHANNELS;
                for (k, f) in out[n..].chunks_exact_mut(2).enumerate() {
                    let g = 1.0 - (k + 1) as f32 / rest.min(96).max(1) as f32;
                    if g <= 0.0 {
                        break;
                    }
                    f[0] += p.last[0] * g;
                    f[1] += p.last[1] * g;
                }
                p.primed = false;
                p.target = (p.target + FRAME_SAMPLES).min(MAX_TARGET);
                p.calm_blocks = 0;
            } else {
                p.calm_blocks += 1;
                if p.calm_blocks >= CALM {
                    p.calm_blocks = 0;
                    p.target = p.target.saturating_sub(10 * MS).max(MIN_TARGET);
                }
            }
        }
        for o in out.iter_mut() {
            *o = soft_clip(*o);
        }
    }
}

/// Leaves normal levels alone and rounds off peaks above 0.8 instead of hard clipping.
fn soft_clip(x: f32) -> f32 {
    const K: f32 = 0.8;
    let a = x.abs();
    if a <= K {
        x
    } else {
        let over = (a - K) / (1.0 - K);
        (K + (1.0 - K) * over.tanh()).copysign(x)
    }
}

/// Play the mixer on the default output device.
pub fn output_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices()
        .map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default()
}

/// Play the room on `name` (e.g. a loopback device that other apps record from), or the default speakers.
/// Everything played also goes to `far`, so the echo canceller knows what the mic might hear.
pub fn start_output(name: Option<&str>, mixer: Arc<Mixer>, deaf: Arc<AtomicBool>, far: Arc<Fifo>) -> Result<cpal::Stream> {
    let host = cpal::default_host();
    let mut dev = None;
    if let Some(name) = name {
        for d in host.output_devices()? {
            if d.description().map(|x| x.name() == name).unwrap_or(false) {
                dev = Some(d);
                break;
            }
        }
    }
    let dev = match dev {
        Some(d) => d,
        None => host.default_output_device().ok_or_else(|| anyhow!("no speaker found"))?,
    };
    let cfg = dev.default_output_config()?;
    let fmt = cfg.sample_format();
    let sc: cpal::StreamConfig = cfg.into();
    match fmt {
        SampleFormat::F32 => build_out::<f32>(&dev, sc, mixer, deaf, far),
        SampleFormat::I16 => build_out::<i16>(&dev, sc, mixer, deaf, far),
        SampleFormat::I32 => build_out::<i32>(&dev, sc, mixer, deaf, far),
        SampleFormat::U16 => build_out::<u16>(&dev, sc, mixer, deaf, far),
        f => Err(anyhow!("unsupported speaker format {f:?}")),
    }
}

fn build_out<T>(dev: &cpal::Device, sc: cpal::StreamConfig, mixer: Arc<Mixer>, deaf: Arc<AtomicBool>, far: Arc<Fifo>) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let ch = sc.channels as usize;
    let mut rs = Resampler::new(SAMPLE_RATE, sc.sample_rate);
    let mut block = vec![0.0f32; crate::aec::BLOCK_STEREO]; // 10 ms at 48 kHz
    let mut ready: VecDeque<f32> = VecDeque::new();
    let mut tmp = Vec::new();
    let stream = dev.build_output_stream(
        sc,
        move |data: &mut [T], _| {
            let frames = data.len() / ch;
            while ready.len() < frames * 2 {
                mixer.mix(&mut block);
                if deaf.load(Relaxed) {
                    block.fill(0.0);
                }
                far.push(&block);
                tmp.clear();
                rs.process(&block, &mut tmp);
                ready.extend(tmp.iter().copied());
            }
            for f in data.chunks_exact_mut(ch) {
                let (l, r) = (ready.pop_front().unwrap_or(0.0), ready.pop_front().unwrap_or(0.0));
                for (c, s) in f.iter_mut().enumerate() {
                    let v = match (ch, c) {
                        (1, _) => (l + r) * 0.5,
                        (_, 0) => l,
                        (_, 1) => r,
                        _ => 0.0,
                    };
                    *s = T::from_sample(v);
                }
            }
        },
        |e| eprintln!("[audio] output error: {e}"),
        None,
    )?;
    Ok(stream)
}
