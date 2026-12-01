# Regression suite (PASS)

Commit `28a5906` (plus uncommitted changes, if any), 20261201T162454Z, Windows, 12 logical CPUs, renderer `winit-software`. Total 20.8 min: 13 PASS, 0 FAIL, 0 SKIP.

| Group | Item | Result | Time | Details |
|---|---|---|---|---|
| build | release | **PASS** | 926.9 s |  |
| load | messenger-100u | **PASS** | 42.5 s | presence missed=0 fanout missed=0 stale=0 |
| load | group-load-1x100 | **PASS** | 9.3 s | sends=400 missed=0 while_removed=0 storm_missed=0 gaps=0 |
| load | sfu-10m-accounts | **PASS** | 17.8 s | delivered t1=0.999 t10=0.998 |
| load | screen-publishers-10 | **PASS** | 11.1 s | main=0.992 preview=0.999 voice=0.995 high=2 low=0 cpu=7% |
| load | screen-grid-10 | **PASS** | 11 s | main=1.0 preview=0.993 voice=1.0 high=0 low=0 cpu=8% |
| load | screen-fanout-10-budget | **PASS** | 10.5 s | main=0.995 preview=1.0 voice=1.0 high=4 low=6 cpu=2% |
| load | login-burst-100 | **PASS** | 3.9 s | ok=79 503=21 peak_hashes=4 mem_above_idle=80MiB |
| native | tray | **PASS** | 6.1 s | checks: 8 true, 0 false |
| native | instance | **PASS** | 9.7 s | checks: 6 true, 0 false |
| native | layout | **PASS** | 46.1 s | checks: 10 true, 0 false |
| native | s6-chat-call | **PASS** | 65.6 s | S6 native trial PASS; backend=winit-software; TLS/WSS; simulated audio; isolated invisible desktop; no foreground/input/capture |
| native | reconnect | **PASS** | 85.2 s | S7 reconnect trial PASS; backend=winit-software; outage_ms=8000; restored_after_restart_ms=563; TLS/WSS; simulated audio; invisible desktop; foreground_samples=... |

Logs: one file per item in the local log directory (not committed).
