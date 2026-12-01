# RNNoise evaluation (FEATURES_PLAN 3.9)

"Изоляция голоса" may get RNNoise (a small recurrent network for noise suppression) on top
of WebRTC APM's noise suppression **only if it costs ≤ 2 % of one core**. This tool measures
that on the machine it runs on: the pure-Rust port `nnnoiseless` (the RNNoise model) over
60 s of synthetic 48 kHz voice with stationary noise, one 10 ms frame at a time (as the
audio engine would), and prints the core share, per-frame time percentiles and how much the
noise drops in voice pauses.

```powershell
cargo run --release --manifest-path tools/rnnoise-eval/Cargo.toml
```

Not a workspace member: the product depends on it only after a PASS. Result and decision:
`docs/PROJECT_STATE.md` (session 2026-12-01) and `benchmarks/results/rnnoise-windows-*.md`.
