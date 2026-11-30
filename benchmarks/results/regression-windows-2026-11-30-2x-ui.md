# Regression suite (FAIL)

Commit `e5044fc` (plus uncommitted changes, if any), 20261130T100104Z, Windows, 12 logical CPUs, renderer `winit-software`. Total 16.1 min: 12 PASS, 1 FAIL, 0 SKIP.

| Group | Item | Result | Time | Details |
|---|---|---|---|---|
| build | release | **PASS** | 653 s |  |
| load | messenger-100u | **PASS** | 41.5 s | presence missed=0 fanout missed=0 stale=0 |
| load | group-load-1x100 | **PASS** | 8.7 s | sends=400 missed=0 while_removed=0 storm_missed=0 gaps=0 |
| load | sfu-10m-accounts | **PASS** | 17.6 s | delivered t1=1.002 t10=1.002 |
| load | screen-publishers-10 | **PASS** | 10.2 s | main=0.992 preview=0.981 voice=1.0 high=2 low=0 cpu=6% |
| load | screen-grid-10 | **PASS** | 10.2 s | main=1.0 preview=0.980 voice=1.0 high=0 low=0 cpu=4% |
| load | screen-fanout-10-budget | **PASS** | 10.4 s | main=0.993 preview=1.0 voice=1.0 high=4 low=6 cpu=7% |
| load | login-burst-100 | **PASS** | 3.5 s | ok=75 503=25 peak_hashes=4 mem_above_idle=81MiB |
| native | tray | **PASS** | 5.2 s | checks: 8 true, 0 false |
| native | instance | **FAIL** | 9.5 s |   |
| native | layout | **PASS** | 45.9 s | checks: 10 true, 0 false |
| native | s6-chat-call | **PASS** | 63.8 s | S6 native trial PASS; backend=winit-software; TLS/WSS; simulated audio; isolated invisible desktop; no foreground/input/capture |
| native | reconnect | **PASS** | 86.2 s | S7 reconnect trial PASS; backend=winit-software; outage_ms=8000; restored_after_restart_ms=215; TLS/WSS; simulated audio; invisible desktop; foreground_samples=... |

Logs: one file per item in the local log directory (not committed).
