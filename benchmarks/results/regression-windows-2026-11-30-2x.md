# Regression suite (PASS)

Commit `c2399ec` (plus uncommitted changes, if any), 20261129T234043Z, Windows, 12 logical CPUs, renderer `winit-software`. Total 6.9 min: 12 PASS, 0 FAIL, 0 SKIP.

| Group | Item | Result | Time | Details |
|---|---|---|---|---|
| load | messenger-100u | **PASS** | 99 s | presence missed=0 fanout missed=0 stale=0 |
| load | group-load-1x100 | **PASS** | 10.1 s | sends=400 missed=0 while_removed=0 storm_missed=0 gaps=0 |
| load | sfu-10m-accounts | **PASS** | 21.8 s | delivered t1=1.001 t10=0.996 |
| load | screen-publishers-10 | **PASS** | 13.1 s | main=0.992 preview=0.997 voice=1.0 high=2 low=0 cpu=9% |
| load | screen-grid-10 | **PASS** | 10.8 s | main=1.0 preview=0.980 voice=1.0 high=0 low=0 cpu=7% |
| load | screen-fanout-10-budget | **PASS** | 14.7 s | main=0.993 preview=1.0 voice=1.0 high=4 low=6 cpu=6% |
| load | login-burst-100 | **PASS** | 4.2 s | ok=80 503=20 peak_hashes=4 mem_above_idle=81MiB |
| native | tray | **PASS** | 5 s | checks: 8 true, 0 false |
| native | instance | **PASS** | 9.6 s | checks: 6 true, 0 false |
| native | layout | **PASS** | 47.2 s | checks: 10 true, 0 false |
| native | s6-chat-call | **PASS** | 83.9 s | S6 native trial PASS; backend=winit-software; TLS/WSS; simulated audio; isolated invisible desktop; no foreground/input/capture |
| native | reconnect | **PASS** | 96.6 s | S7 reconnect trial PASS; backend=winit-software; outage_ms=8000; restored_after_restart_ms=240; TLS/WSS; simulated audio; invisible desktop; foreground_samples=... |

Logs: one file per item in the local log directory (not committed).

Same commit, release build: 1000-message bubble feed (`ui_snapshot --scroll-bench`,
software renderer, 1280×760, 600 wheel steps): frame p50 4.27 ms, p95 4.68 ms, p99
5.03 ms, max 8.94 ms, 0 frames over 16.7 ms. Idle profile: see
`s7-profile-windows-2026-11-30-2x.md` (working set p50 35.3 MiB, idle CPU 0 %).
The full regression `checks` and `build` groups ran separately in the same session
(fmt, Clippy, workspace tests; release build).
