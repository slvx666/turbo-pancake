# RNNoise for «Изоляция голоса» — CPU and effect (FEATURES_PLAN 3.9)

Date 2026-12-01, Windows 11, dev machine (desktop 6-core CPU, 12 logical cores), release build,
`cargo run --release --manifest-path tools/rnnoise-eval/Cargo.toml`.

Input: 60 s synthetic 48 kHz mono — voiced harmonics (pitch 110–170 Hz, level movement),
1.2 s talk / 0.8 s pause, stationary hiss at −30 dBFS; one 480-sample frame (10 ms) at a
time, as the audio engine calls it. Implementation: `nnnoiseless` 0.5 (pure-Rust port of
RNNoise with its model).

| Metric | Value |
|---|---|
| Frames | 6000 |
| Share of one core | **0.43 %** |
| Frame time p50 / p99 / max | 41.1 / 66.5 / 349.2 µs (of a 10 ms budget) |
| Noise in voice pauses | −8.7 dB |
| Speech level | −0.3 dB |

**Verdict: PASS** (plan threshold ≤ 2 % of one core). RNNoise is enabled in the «Изоляция
голоса» input profile after WebRTC APM (`DspConfig::voice_isolation`); «Студия» and
«Пользовательский» do not run it. Unit test
`dsp::tests::voice_isolation_removes_noise_and_keeps_speech` checks the effect in the engine
path (≥ 5 dB less noise in pauses, < 3 dB speech loss). By-ear quality with real
keyboard / fan noise: owner-assisted.
