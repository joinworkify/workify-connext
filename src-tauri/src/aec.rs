//! Echo cancellation for the microphone (WebRTC AEC3 via `sonora`).
//!
//! Without it, the room's sound leaks from the speakers back into the mic,
//! goes round to the other computers and back again, and grows louder each
//! lap until someone mutes. The canceller learns what the speakers play
//! (`render`) and removes it from what the mic hears (`capture`).
//! Works on 10 ms mono frames; the app's 48 kHz stereo is folded in and out.

use sonora::config::{EchoCanceller, HighPassFilter, NoiseSuppression, NoiseSuppressionLevel};
use sonora::{AudioProcessing, Config, StreamConfig};

/// 10 ms at 48 kHz, per channel.
pub const BLOCK: usize = 480;
/// One 10 ms block of interleaved stereo.
pub const BLOCK_STEREO: usize = BLOCK * 2;

pub struct Aec {
    apm: AudioProcessing,
    inp: Vec<f32>,
    out: Vec<f32>,
}

impl Aec {
    pub fn new() -> Self {
        let config = Config {
            echo_canceller: Some(EchoCanceller::default()),
            noise_suppression: Some(NoiseSuppression {
                level: NoiseSuppressionLevel::Moderate,
                ..Default::default()
            }),
            high_pass_filter: Some(HighPassFilter::default()),
            // no automatic gain: it would turn the leftover echo back up
            ..Default::default()
        };
        let mut apm = AudioProcessing::builder()
            .config(config)
            .capture_config(StreamConfig::new(48_000, 1))
            .render_config(StreamConfig::new(48_000, 1))
            .build();
        // a starting guess for speaker-to-mic delay; AEC3 finds the real one itself
        let _ = apm.set_stream_delay_ms(40);
        Self { apm, inp: vec![0.0; BLOCK], out: vec![0.0; BLOCK] }
    }

    /// What the speakers are about to play: 10 ms of interleaved stereo.
    pub fn render(&mut self, stereo: &[f32]) {
        fold(stereo, &mut self.inp);
        let _ = self.apm.process_render_f32(&[&self.inp], &mut [&mut self.out]);
    }

    /// The mic, 10 ms of interleaved stereo, cleaned in place (same signal on both channels).
    pub fn capture(&mut self, stereo: &mut [f32]) {
        fold(stereo, &mut self.inp);
        if self.apm.process_capture_f32(&[&self.inp], &mut [&mut self.out]).is_ok() {
            for (f, v) in stereo.chunks_exact_mut(2).zip(&self.out) {
                f[0] = *v;
                f[1] = *v;
            }
        }
    }
}

fn fold(stereo: &[f32], mono: &mut [f32]) {
    for (m, f) in mono.iter_mut().zip(stereo.chunks_exact(2)) {
        *m = (f[0] + f[1]) * 0.5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energy(s: &[f32]) -> f64 {
        s.iter().map(|x| (*x as f64).powi(2)).sum::<f64>()
    }

    /// Speakers play noise; the mic hears it 40 ms later at half volume. Returns the
    /// reduction in dB after learning. With `reference` off, the canceller is told nothing
    /// about the speakers, so any reduction comes from noise suppression alone.
    fn reduction(reference: bool) -> f64 {
        let mut aec = Aec::new();
        let mut seed = 0x1234_5678u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.4
        };
        let delay = 40 * 48; // samples per channel
        let mut history: Vec<f32> = vec![0.0; delay];
        let silence = vec![0.0f32; BLOCK_STEREO];
        let (mut e_in, mut e_out) = (0.0, 0.0);
        for block in 0..600 {
            // 6 s; speech-like bursts so noise suppression can't treat it as steady background
            let on = (block / 25) % 2 == 0;
            let far: Vec<f32> = (0..BLOCK).flat_map(|_| {
                let v = if on { noise() } else { noise() * 0.02 };
                [v, v]
            }).collect();
            aec.render(if reference { &far } else { &silence });
            history.extend(far.iter().step_by(2));
            let mut mic: Vec<f32> = history.drain(..BLOCK).flat_map(|v| [v * 0.5, v * 0.5]).collect();
            let before = energy(&mic);
            aec.capture(&mut mic);
            if block >= 300 {
                e_in += before;
                e_out += energy(&mic);
            }
        }
        10.0 * (e_out / e_in).log10()
    }

    #[test]
    fn removes_speaker_sound_from_the_mic() {
        let with = reduction(true);
        let without = reduction(false);
        eprintln!("with reference {with:.1} dB, without {without:.1} dB");
        assert!(with < -15.0, "echo only reduced by {with:.1} dB");
        assert!(with < without - 10.0, "the reference adds little: {with:.1} vs {without:.1} dB");
    }

    /// Must keep up in real time even in a debug build (`npm run tauri dev`).
    #[test]
    fn keeps_up_in_real_time() {
        let mut aec = Aec::new();
        let mut buf: Vec<f32> = (0..BLOCK_STEREO).map(|i| ((i as f32) * 0.01).sin() * 0.3).collect();
        let far = buf.clone();
        let t = std::time::Instant::now();
        for _ in 0..200 {
            aec.render(&far);
            aec.capture(&mut buf);
        }
        let per_block = t.elapsed().as_secs_f64() * 1000.0 / 200.0;
        eprintln!("{per_block:.2} ms per 10 ms block");
        assert!(per_block < 3.0, "{per_block:.2} ms per 10 ms block is too slow");
    }
}
