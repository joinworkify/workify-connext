//! System-sound capture without drivers, excluding this app's own playback
//! (otherwise everyone would hear themselves echoed back).
//! macOS: ScreenCaptureKit. Windows: WASAPI process loopback (exclude own tree).

use crate::audio::Fifo;
use anyhow::Result;
use std::sync::Arc;

#[cfg(target_os = "macos")]
#[allow(unused_imports)]
pub use mac::{Capture, start};
#[cfg(target_os = "windows")]
#[allow(unused_imports)]
pub use win::{Capture, start};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub struct Capture;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn start(_fifo: Arc<Fifo>) -> Result<Capture> {
    Err(anyhow::anyhow!("not supported on this system"))
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use anyhow::anyhow;
    use screencapturekit::prelude::*;

    pub struct Capture(SCStream);
    impl Drop for Capture {
        fn drop(&mut self) {
            let _ = self.0.stop_capture();
        }
    }

    struct Sink(Arc<Fifo>);
    impl SCStreamOutputTrait for Sink {
        fn did_output_sample_buffer(&self, buf: CMSampleBuffer, kind: SCStreamOutputType) {
            if !matches!(kind, SCStreamOutputType::Audio) {
                return;
            }
            let Ok(list) = buf.audio_buffer_list() else { return };
            let f32s = |b: &[u8]| -> Vec<f32> {
                b.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
            };
            let mut out = Vec::new();
            match list.num_buffers() {
                0 => return,
                1 => {
                    let b = list.get(0).unwrap();
                    let s = f32s(b.data());
                    let ch = b.number_channels.max(1) as usize;
                    crate::audio::to_stereo(&s, ch, &mut out);
                }
                _ => {
                    // planar: one buffer per channel
                    let (l, r) = (f32s(list.get(0).unwrap().data()), f32s(list.get(1).unwrap().data()));
                    for (a, b) in l.iter().zip(&r) {
                        out.push(*a);
                        out.push(*b);
                    }
                }
            }
            self.0.push(&out);
        }
    }

    pub fn start(fifo: Arc<Fifo>) -> Result<Capture> {
        let content = SCShareableContent::get()
            .map_err(|e| anyhow!("allow Screen & System Audio Recording in System Settings ({e:?})"))?;
        let display = content.displays().into_iter().next().ok_or_else(|| anyhow!("no display"))?;
        let filter = SCContentFilter::create().with_display(&display).with_excluding_windows(&[]).build()?;
        let config = SCStreamConfiguration::new()
            .with_width(2)
            .with_height(2)
            .with_minimum_frame_interval(&CMTime::new(1, 1)) // video is unused; keep it near-free
            .with_captures_audio(true)
            .with_excludes_current_process_audio(true) // never re-send what we play
            .with_sample_rate(48_000)
            .with_channel_count(2);
        let mut stream = SCStream::new(&filter, &config)?;
        stream.add_output_handler(Sink(fifo), SCStreamOutputType::Audio)?;
        stream.start_capture().map_err(|e| anyhow!("{e:?}"))?;
        Ok(Capture(stream))
    }
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use wasapi::*;

    pub struct Capture(Arc<AtomicBool>);
    impl Drop for Capture {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }

    pub fn start(fifo: Arc<Fifo>) -> Result<Capture> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ok_tx, ok_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let st = stop.clone();
        std::thread::spawn(move || {
            if let Err(e) = run(fifo, st, &ok_tx) {
                let _ = ok_tx.send(Err(e.to_string()));
            }
        });
        match ok_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Capture(stop)),
            Ok(Err(e)) => Err(anyhow::anyhow!(e)),
            Err(_) => Err(anyhow::anyhow!("timed out opening system sound")),
        }
    }

    fn run(
        fifo: Arc<Fifo>,
        stop: Arc<AtomicBool>,
        ok: &std::sync::mpsc::Sender<Result<(), String>>,
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let _ = initialize_mta();
        let fmt = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2, None);
        // everything the PC plays, minus this app's own process tree (no echo)
        let mut client = AudioClient::new_application_loopback_client(std::process::id(), false)?;
        let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
        client.initialize_client(&fmt, Direction::Capture, mode, None)?;
        let ev = client.set_get_eventhandle()?;
        let cap = client.get_audiocaptureclient()?;
        client.start_stream()?;
        let _ = ok.send(Ok(()));
        let mut q: VecDeque<u8> = VecDeque::new();
        let mut out = Vec::new();
        while !stop.load(Relaxed) {
            if cap.get_next_packet_size()?.unwrap_or(0) > 0 {
                cap.read_from_device_to_deque(&mut q)?;
                let n = q.len() / 4 * 4;
                out.clear();
                let bytes: Vec<u8> = q.drain(..n).collect();
                out.extend(bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                fifo.push(&out);
            }
            let _ = ev.wait_for_event(200); // timeouts are normal while the PC is silent
        }
        let _ = client.stop_stream();
        Ok(())
    }
}
