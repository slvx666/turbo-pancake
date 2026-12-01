# ADR 0022 — 2.x phase 3: group voice chats, window share with the app's own sound, push-to-talk and hotkeys

Status: accepted (2026-12-01). Owner-approved plan `docs/FEATURES_PLAN.md` (2026-11-29),
phase 3 without webcam and picture-in-picture. Windows scope per ADR 0012.

## Context

Spec §5.1 asks for whole-monitor shares and lists global hotkeys and PiP as out of scope
(§9, NOT IN SCOPE); the owner's 2.x plan (a messenger for a few friends who play
together) adds window/game shares with only that application's sound, push-to-talk on a
global key, global hotkeys, a connection test, call waiting and "now playing". This ADR
records how they are added without weakening the spec's requirements.

## Decision

* **Monitor shares stay as specified**; a window share is an *additional* source
  (`ShareSource::Window`, Windows.Graphics.Capture `CreateForWindow`). The encoder keeps
  the size the window had at the start (cropped / black margins after a resize); a
  closed window ends the share with an error (checked with `IsWindow`, the capture item's
  `Closed` event is not reliable when the owning process dies).
* **The app's own sound** uses the same process loopback as the screen share's system
  audio, in mode `INCLUDE_TARGET_PROCESS_TREE`. Before offering it the client checks that
  the process tree has an audio session (`IAudioSessionManager2`); otherwise it says
  "sound unavailable for this window" and offers the whole computer's sound (which still
  excludes the messenger, spec §5.1). No silent fallback to a mix.
* **Push-to-talk** needs key-down *and* key-up: a low-level keyboard hook (mouse hook
  only for a mouse button), installed only while push-to-talk is on, never swallowing
  input, with the release delay as a thread timer — no polling. **Hotkeys** use
  `RegisterHotKey` only (no hook); a combination another program holds is reported.
  Both are off by default (games with anti-cheat may dislike hooks).
* **Group voice chat**: a group's call never rings; it is announced by a history line and
  shown with its participants and their reported voice state (event-only, nothing about
  mute is stored). **Call waiting**: a busy user is rung; answering switches calls (one
  call per user, spec §4).
* **Connection test**: a private "call" whose SFU room plays the member's own voice back
  after 1.5 s (rooms with the `call_echo_` prefix). Not a diagnostics screen (spec §1
  excludes one): pass/fail numbers and hearing oneself only.
* **"Now playing"**: off by default; a local list of game executables; only the game's
  name leaves the computer; the server keeps it in memory.
* **Call log** (migration 0006): calls stay in memory; a durable log lets a restart write
  the history line of a call it cut.

## Consequences

* Exclusive-fullscreen games may give a black window picture (capture API limit): the
  owner verifies with real games; a monitor share remains the fallback.
* Some games play sound from another process: honest "unavailable" + whole-screen option.
* The low-level hook is a visible behaviour change for anti-cheat software; it exists only
  while the user chose push-to-talk.
