# Regression suite (PASS)

Commit `e57f1b0` (plus uncommitted changes, if any), 20261128T225100Z, Windows, 12 logical CPUs, renderer `winit-software`. Total 11.1 min: 13 PASS, 0 FAIL, 0 SKIP.

| Group | Item | Result | Time | Details |
|---|---|---|---|---|
| build | release | **PASS** | 348.4 s |  |
| load | messenger-100u | **PASS** | 38.8 s | presence missed=0 fanout missed=0 stale=0 |
| load | group-load-1x100 | **PASS** | 8.9 s | sends=400 missed=0 while_removed=0 storm_missed=0 gaps=0 |
| load | sfu-10m-accounts | **PASS** | 17.8 s | delivered t1=1.001 t10=0.996 |
| load | screen-publishers-10 | **PASS** | 10.9 s | main=0.992 preview=0.994 voice=1.0 high=2 low=0 cpu=9% |
| load | screen-grid-10 | **PASS** | 10.5 s | main=1.0 preview=0.983 voice=1.0 high=0 low=0 cpu=7% |
| load | screen-fanout-10-budget | **PASS** | 10.6 s | main=0.993 preview=1.0 voice=1.0 high=4 low=6 cpu=7% |
| load | login-burst-100 | **PASS** | 4.6 s | ok=82 503=18 peak_hashes=4 mem_above_idle=81MiB |
| native | tray | **PASS** | 5.3 s | checks: 8 true, 0 false |
| native | instance | **PASS** | 9.7 s | checks: 6 true, 0 false |
| native | layout | **PASS** | 47.7 s | checks: 10 true, 0 false |
| native | s6-chat-call | **PASS** | 64.2 s | S6 native trial PASS; backend=winit-software; TLS/WSS; simulated audio; isolated invisible desktop; no foreground/input/capture |
| native | reconnect | **PASS** | 89.4 s | S7 reconnect trial PASS; backend=winit-software; outage_ms=8000; restored_after_restart_ms=687; TLS/WSS; simulated audio; invisible desktop; foreground_samples=... |

Logs: one file per item in the local log directory (not committed).
