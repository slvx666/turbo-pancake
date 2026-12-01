//! RNNoise CPU and effect on this machine (FEATURES_PLAN 3.9): runs the pure-Rust port
//! (`nnnoiseless`, the RNNoise model) over 60 s of synthetic 48 kHz mono — a voiced
//! signal (harmonics with pitch and level movement) plus stationary noise — one 480-sample
//! frame (10 ms) at a time, as the audio engine would, and prints the share of one core,
//! per-frame time percentiles and the noise reduction measured in voice pauses.
//!
//!   cargo run --release --manifest-path tools/rnnoise-eval/Cargo.toml

use std::time::Instant;

use nnnoiseless::DenoiseState;

const RATE: usize = 48_000;
const FRAME: usize = DenoiseState::FRAME_SIZE; // 480
const SECONDS: usize = 60;

/// Deterministic noise (xorshift), roughly uniform in [-1, 1].
struct Noise(u64);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 * 2.0 - 1.0
    }
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn main() {
    let total = RATE * SECONDS;
    let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
    // Voice: 1.2 s talk / 0.8 s pause; noise: constant fan-like hiss at -30 dBFS.
    let mut input = vec![0f32; total];
    let mut voiced = vec![false; total / FRAME];
    let mut phase = 0f64;
    for (i, s) in input.iter_mut().enumerate() {
        let t = i as f64 / RATE as f64;
        let talking = (t % 2.0) < 1.2;
        let f0 = 140.0 + 30.0 * (t * 1.3).sin();
        phase += f0 / RATE as f64;
        let mut v = 0.0;
        if talking {
            for h in 1..=12 {
                v += (std::f64::consts::TAU * phase * h as f64).sin() / h as f64;
            }
            v *= 0.25 * (0.6 + 0.4 * (t * 3.1).sin().abs());
        }
        voiced[i / FRAME] |= talking;
        *s = (v as f32) + 0.0316 * noise.next();
    }
    // RNNoise works on 16-bit sample values in f32.
    let scaled: Vec<f32> = input.iter().map(|v| v * 32767.0).collect();
    let mut state = DenoiseState::new();
    let mut out = vec![0f32; total];
    let mut frame_us = Vec::with_capacity(total / FRAME);
    let start = Instant::now();
    for (inp, o) in scaled.chunks_exact(FRAME).zip(out.chunks_exact_mut(FRAME)) {
        let t0 = Instant::now();
        state.process_frame(o, inp);
        frame_us.push(t0.elapsed().as_secs_f64() * 1e6);
    }
    let busy = start.elapsed().as_secs_f64();
    for v in &mut out {
        *v /= 32767.0;
    }
    frame_us.sort_by(f64::total_cmp);
    let p = |q: f64| frame_us[((frame_us.len() - 1) as f64 * q) as usize];
    let core_share = busy / SECONDS as f64 * 100.0;
    // Noise in pauses (skip the first second: the model adapts).
    let pauses = |x: &[f32]| {
        let v: Vec<f32> = x
            .chunks_exact(FRAME)
            .enumerate()
            .filter(|(n, _)| *n >= 100 && !voiced[*n])
            .flat_map(|(_, c)| c.iter().copied())
            .collect();
        rms(&v)
    };
    let talk = |x: &[f32]| {
        let v: Vec<f32> = x
            .chunks_exact(FRAME)
            .enumerate()
            .filter(|(n, _)| *n >= 100 && voiced[*n])
            .flat_map(|(_, c)| c.iter().copied())
            .collect();
        rms(&v)
    };
    let db = |a: f64, b: f64| 20.0 * (a / b.max(1e-12)).log10();
    println!(
        "TURBO_PANCAKE_RNNOISE frames {} · core {:.2} % · frame p50 {:.1} µs / p99 {:.1} µs / max {:.1} µs · noise in pauses {:.1} dB · speech level {:.1} dB · verdict {}",
        frame_us.len(),
        core_share,
        p(0.5),
        p(0.99),
        p(1.0),
        db(pauses(&out), pauses(&input)),
        db(talk(&out), talk(&input)),
        if core_share <= 2.0 { "PASS (<= 2 % of one core)" } else { "FAIL (> 2 % of one core)" }
    );
}
