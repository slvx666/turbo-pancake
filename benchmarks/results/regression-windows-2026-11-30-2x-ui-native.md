# Regression suite (PASS)

Commit `e5044fc` (plus uncommitted changes, if any), 20261130T102239Z, Windows, 12 logical CPUs, renderer `winit-software`. Total 3.5 min: 5 PASS, 0 FAIL, 0 SKIP.

| Group | Item | Result | Time | Details |
|---|---|---|---|---|
| native | tray | **PASS** | 5.1 s | checks: 8 true, 0 false |
| native | instance | **PASS** | 9.6 s | checks: 6 true, 0 false |
| native | layout | **PASS** | 45.8 s | checks: 10 true, 0 false |
| native | s6-chat-call | **PASS** | 63.4 s | S6 native trial PASS; backend=winit-software; TLS/WSS; simulated audio; isolated invisible desktop; no foreground/input/capture |
| native | reconnect | **PASS** | 85.9 s | S7 reconnect trial PASS; backend=winit-software; outage_ms=8000; restored_after_restart_ms=214; TLS/WSS; simulated audio; invisible desktop; foreground_samples=... |

Logs: one file per item in the local log directory (not committed).
