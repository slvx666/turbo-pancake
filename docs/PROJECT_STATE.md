# Project State
Spec version: 1.0 (`TECHNICAL_SPEC_MESSENGER_RU.md`, owner copy outside the repo)
**Session 2026-11-06 (owner request): build-time default server + CA (`TURBO_PANCAKE_DEFAULT_SERVER[_CA]`, DEPLOY-TLS §5), `deploy/linux/install-server.sh`; release builds for the owner's server built locally (not committed). Server deployed with the script on the owner's Ubuntu 22.04 host behind NAT: service active, `/v1/version` 200 over the public address with the private CA verified. A real client sign-in and call on it: UNVERIFIED (owner).**
**Session 2026-11-06 (owner request, after S7): owner-server release 0.1.1 built locally (not committed): client with the server address + private CA baked in (DEPLOY-TLS §5), software renderer default, launcher, package and per-user installer 13.3 MiB. Probe of the built client without flags against the deployed server: TLS trusted, login with a non-existent user answered "wrong username or password". Server not redeployed: no server-side code changed since the deployment (`git diff e5e9d21 -- apps/app-server apps/media-sfu crates proto migrations Cargo.lock deploy` empty); `/v1/version` answers. Updates in this build: not configured (release key is an owner task, ADR 0016).**
**Scope (owner decision 2026-11-04, ADR 0012): Windows only until S0–S8 are done on Windows; macOS and Linux are stage S9.** Platform parts of earlier criteria moved to S9; items needing the owner's hardware or presence are listed as owner-assisted and do not block.
Current stage: **S9 — macOS + Linux port: NOT_STARTED** (after S8; needs the owner's go-ahead and hardware, see "Exact next task"). **S8 DONE (Windows) 2026-11-09** (all 7 steps; target-server runs of steps 1–5 and a real reboot PASS 2026-11-09 after fix 874c6eb; real uplink owner-assisted). **S7 DONE (Windows) 2026-11-06** (all 7 steps; owner-assisted items listed in the S7 table). S6 DONE (2026-11-05). New developer: `docs/ONBOARDING.md`.
Stage status: S0 = DONE; **S1 = DONE (Windows)** (2026-11-02; owner-assisted pending: measured two-home trial log, by-ear AEC check); **S2 = DONE** (2026-11-03); **S3 = DONE (Windows)** (2026-11-04; owner-assisted pending: camera screen-to-screen latency, two machines, GUI switch between two physical monitors); **S4 = DONE (Windows)** (2026-11-04; owner-assisted pending: RTX 4070 Super numbers, 1440p120 capture on a 1440p ≥ 120 Hz monitor, camera latency, target-server load); **S5 = DONE (Windows)** (2026-11-04; owner-assisted pending: two separate machines, target server); S6 = DONE (Windows); **S7 = DONE (Windows)** (2026-11-06; owner-assisted pending: keyboard focus order, real tray/message-box clicks, Authenticode, release update key, true cold start, 120 Hz display, real network loss); **S8 = DONE (Windows)** (2026-11-09; target server PASS incl. reboot; owner-assisted pending: real uplink with remote clients, Authenticode, release update key); S9 (macOS + Linux port) = NOT_STARTED, after S8
Last verified upstream commit: 58021ec (CI [41854775355](https://github.com/slvx666/turbo-pancake/actions/runs/41854775355): success; checked 2026-11-05). Local Windows baseline on branch `codex/windows-environment`: fmt/clippy PASS; 141 tests PASS, 0 failed (details below). Earlier: 25c6523, CI 41826651545 Windows green; dbfc33a, CI 41831401852 audit green with issue 41 exception; 48b5fc2, CI 41744388558 on 3 OS
Platform matrix: Windows = PASS (S6 local automated/native acceptance; no remote S6 CI run). macOS / Linux = deferred to S9 (ADR 0012); CI runs Windows only since 2026-11-04 (last macOS/Linux green: CI 41744388558)
Last session: 2026-12-01 (phase 3 finished; webcam 1:1 and in groups, picture-in-picture, RNNoise «Изоляция голоса»; final 2.x acceptance: regression 13/13, idle 37.7 MiB, camera load, version 2.0.0, public release v2.0.0 and personal installer); before: 2026-11-30, later (2.x full interface of phases 2, 4, 5 and phase 6: Friends page, search, viewer, voice messages, albums, avatars, statuses, toasts with actions, autostart, quiet hours, export; budget PASS); before: 2026-11-30 (2.x phases 2, 4, 5: migration 0005, server with a test per function, client core with offline search, minimal interface, performance budget PASS); before: 2026-11-29, night (phase 1 UI to the approved mockup, performance gate, server package for friends); before: 2026-11-29, evening (full-window settings, approved mockup, embedded stickers); before: 2026-11-29, later (2.x phase 1 foundation: service lines, leave/clear, features, bubble feed, Discord-like sidebar; branch feat/phase1-foundation); before: 2026-11-29 (final verification of 1.0.0: regression 13/13 PASS, profile 33 MiB idle; release built for the owner server); before: 2026-11-28 (minimalist 1.0.0 implementation, attachments/history; final acceptance, performance and release in progress); before: 2026-11-20, second part (call and chat made obvious at a glance: labelled call controls, call stage line, mute / share strips); before: 2026-11-20 (product polish: redesign, notifications and sounds, ADR 0021); before: 2026-11-16 (owner-server release 0.1.4 built; server redeployed with it); before: 2026-11-15, second part (the open items of the audit: repair window, listeners' loss feedback, stereo share audio, pitch-period delay correction, GPU presentation in the share window, SFU worker process, session module split; ADR 0019, 0020); before: 2026-11-15 (owner-requested audit and fixes: opaque windows, audio-class scheduling, adaptive voice resilience, delay correction without cuts, share restart; ADR 0018); before: 2026-11-09 (S8 on the target server: 3 Linux defects found and fixed, all steps PASS, reboot PASS); before: 2026-11-09 (S8 step 7: release build with checksums, server procedures, ADMIN.md; S8 DONE (Windows)); before: 2026-11-09 (S8 steps 2–6: groups of 100 under load; media load with accounts; hardening; backup/restore; regression suite); before: 2026-11-06 (S8 plan; S8 step 1: messenger sessions/presence load tool); before: 2026-11-06 (S7 step 7: profiles, renderer decision, Windows E2E; S7 DONE (Windows)); before: 2026-11-06 (S7 steps 4–6: reconnect banner; signed updates; per-user installer); before: 2026-11-05 (S7 steps 1–3)

## Session log 2026-12-24 — calls stability, share audio/presets/quality, settings & avatar persistence (owner request)

Branch `fix/calls-share-settings` (uncommitted).

* **Signaling & mute/unmute stability (`apps/app-server/src/signaling.rs`, `crates/media-transport/src/call.rs`, `apps/desktop/src/session/{mod,media}.rs`):**
  split `PeerHandle` outbound channel into separate control (`cfg.outbound_queue`) and tunneled media (`cfg.outbound_queue.max(512)`) queues drained with `tokio::select! { biased; ... }` so video/tunnel bursts cannot fill the control queue and disconnect the peer on `CallParticipantUpdated` / `Pong` / subscription updates. Raised `CallConfig::silence_timeout` from `3s` to `5s`. Added UDP blip retry (`udp_worked`: retry UDP once before falling back to `Tunnel`) and capped retry backoff (`500ms`, `1s`, `2s`). Note: no direct leave/kick call was found in the mute/unmute code paths; owner-side repro logs (`--call-log` / server log) are still needed if mute/unmute still disconnects in a specific setup.
* **Screen-share audio (`crates/media-audio/src/system.rs`, `crates/media-transport/src/call.rs`, `apps/desktop/src/session/{mod,share}.rs`, `apps/desktop/src/main.rs`, `apps/desktop/src/messenger_ui/x3.rs`, `apps/desktop/src/view.rs`):**
  removed duplicate `Packer::new()` in `system.rs` and added `SystemAudioCapture::is_running()`. Added `screen_audio_packets_sent` / `screen_audio_packets_received` to `CallStats` and `--call-log`. Updated `sync_system_audio()` to detect a dead capture thread and restart via `RestartBudget`. Reset `share_audio_source` back to `AllExceptSelf` on legacy monitor `on_start_share`; updated `ToggleShare` hotkey to pass `SetShareAudio`, refresh rate, and adaptive setting; improved `share_info` text to show capture error and distinguish window vs computer audio.
* **Presets & quality adaptation (`apps/desktop/src/view.rs`, `apps/desktop/ui/{x3,main}.slint`, `apps/desktop/src/messenger_ui/x3.rs`, `crates/media-video/src/adapt.rs`, `crates/media-sfu/src/layer.rs`, `apps/desktop/src/session/{mod,share}.rs`):**
  unified presets via `view::share_preset` / `share_preset_note` (`0`: 1080p60 8 Мбит/с, `1`: 1440p30 12 Мбит/с, `2`: 720p30 4 Мбит/с, `3`: 1440p120 20 Мбит/с) across CLI (`--share-quality`), monitor menu, and `SharePicker`, added `Автоподстройка` toggle (`picker-adaptive`). Raised `pacing_bps` from `kbps * 1600` to `kbps * 2000` (min `12_000_000`). Reduced false quality drops: `share.rs` only counts NACK ratio over `>= 200` packets at `>= 0.08` weighted `0.8`; `Adapter` requires `DOWN_REPORTS = 2` (or `SEVERE_LOSS = 0.25`), cuts `× 0.80` (`× 0.70` severe), recovers `+15%` after `2s` (`UP_EVERY = 6s`); SFU `NetworkPolicy` uses `DOWN_LOSS = 0.12`, `DOWN_LOSS_NOW = 0.30`, `DOWN_REPORTS = 3`, `UP_LOSS = 0.03`, `UP_REPORTS = 4`, `FIRST_HOLD = 5s`, `MAX_HOLD = 30s`.
* **Settings & avatars persistence (`apps/desktop/src/app_settings.rs`, `apps/desktop/src/messenger_ui.rs`, `apps/desktop/src/messenger_ui/x2.rs`, `apps/desktop/src/main.rs`, `apps/desktop/src/session/{mod,events}.rs`, `apps/desktop/ui/main.slint`):**
  persisted `share_audio`, `share_adaptive`, `watch_layer`, `previews_visible`, `muted`, `deafened`, `picker_tab`, and `member_volumes` (`user_id:pct`, clamped `0..=200`, `100` omitted). Wired `user_id_for_peer` / `sync_peer_users` and `Command::SetSavedUserVolumes` / `Command::SetPeerUsers` so per-user volumes survive reconnects, leaves, new `peer_id`, and restarts. Fixed `x2.rs` avatar poisoning (check `has("avatars")` before inserting into `avatar_requested`), cached downloaded file paths in `avatar_files` for later group square crops, cleared failed hashes for retry, called `refresh_all` in `x2::server`, and bound `X2.self-picture` / `X2.self-has-picture` in Settings → «Моя учётная запись».
* **Settings → «О программе» (`apps/desktop/ui/main.slint`):**
  removed `AboutSlint` import and cleared the `ВЕРСИЯ`, `СЕРВЕР`, and `СДЕЛАНО НА` blocks per owner request; left a placeholder pending an owner-supplied local image file path (no image file was present in the repo).
* **Tests added (`apps/desktop/tests/session.rs`, `apps/desktop/src/app_settings.rs`, `apps/desktop/examples/ui_snapshot.rs`):**
  `saved_user_volumes_persist_across_leave_and_new_peer_id`, `rapid_mute_unmute_over_tunnel_with_gate_keeps_call_alive`, updated `app_settings` / `x3` / `adapt` / `layer` unit tests, and set `picker_adaptive` / `picker_quality_note` in `ui_snapshot`.
* **Follow-up items (same branch, owner replies 1–8; item 6 skipped per owner request):**
  * **Voice message devices (`apps/desktop/src/messenger_ui/x2.rs`):** `Recorder::start` now uses saved `input_device` and `Player::start` uses saved `output_device`.
  * **Avatars (`apps/desktop/ui/{models,call_strip,chat,incoming,shell,main}.slint`, `apps/desktop/src/{messenger_ui,main}.rs`, `apps/desktop/examples/ui_snapshot.rs`):** added `picture` / `has-picture` to `MemberRow`, `BlockedRow`, `FriendPick`, `IncomingWindow`, `CallStrip`, and `MemberTile`; bound missing self/peer/chat avatars across `call_strip`, `chat` (narrow sidebar, compact feed item, empty chat hero), `main` (`MemberTile`, `BlockedRow`), `shell` (`FriendPick`), and `incoming`; added `messenger_ui::picture_for_peer`.
  * **Independent stream volume & Discord-style share controls (`apps/desktop/src/{app_settings,view,main}.rs`, `apps/desktop/src/session/{mod,events}.rs`, `apps/desktop/src/messenger_ui/x3.rs`, `apps/desktop/ui/{main,x3}.slint`):** decoupled `Core::share_gain()` from `member_volume(peer)` (still respects `deafened` and `remote_volume`), added independent `share_muted` and per-user `stream_volumes` (`user_id:pct`, `0..=200`), exposed `stream_volume` on `ShareView` / `ShareRow` / `MemberRow`, added stream mute + volume controls in `CallView` watch bar, `ShareWindow` top bar (plus layer switcher), `member-menu` (when sharing), and a new right-click `share-ctx` menu on `ShareCard`. Added Discord-style `SharePicker` improvements: refresh button, window audio mode switch (`Окно` / `Весь ПК`), clearer preset labels (`Игры · 1080p60`, `Текст · 1440p30`, `Экономия · 720p`, `Макс · 1440p120`), and persisted custom overrides (`share_res`, `share_fps`, `share_bitrate_kbps`) via `view::share_preset_custom`.
  * **Live window audio re-check (`apps/desktop/src/messenger_ui/x3.rs`):** `tp-share-picker` now re-checks `process_has_audio(selected_pid)` every `THUMB_REFRESH` (2 s) while the picker is open; guarded against duplicate initial check threads and late callbacks after close.
  * **Reliable `SetVoiceState` (`crates/messenger-client/src/service.rs`, `apps/desktop/src/messenger_ui.rs`, `apps/desktop/src/messenger_ui/x3.rs`):** added `Update::VoiceStateFailed` emitted when `self.engine` is absent or `set_voice_state` returns a transient `ApiError`; `x3` clears the matching cached state with a 2 s retry backoff while sending any *new* state immediately.
  * **Periodic UDP return probe (`apps/desktop/src/session/{mod,media,events}.rs`):** in `Auto` mode on `Tunnel`, schedules rare bounded probes back to UDP (`30/60/120/300 s` after UDP previously worked; `120/300 s` cold), skipped on echo rooms or if the server explicitly rejected a UDP offer (`server_no_udp`); failed probes return directly to `Tunnel` without double-retrying UDP.
  * **Settings → «О программе» (`apps/desktop/ui/main.slint`):** replaced the empty placeholder with the memorial text «В память о Джордже Флойде» (no image file supplied by owner; no external download performed).
  * **Item 6 skipped** per owner request («6 не»).
  * **Public GitHub build: stickers & server setup (`apps/desktop/src/{stickers,app_settings,chat,main,messenger_ui}.rs`, `apps/desktop/examples/ui_snapshot.rs`, `apps/desktop/ui/{chat,main}.slint`, `deploy/release.ps1`):**
    * **Root causes confirmed:** (a) `assets/stickers/` is git-ignored third-party art, so the public `v2.0.0` release embedded 0 stickers (`stickers_available = false`); (b) the public `v2.0.0` release had `default_server_built_in: false` and `private_ca_built_in: false`, so launching without `--server` / `--server-ca` dialed `ws://127.0.0.1:7878/v1/signal` and failed with «Сервер недоступен» (or «Сертификат сервера не доверенный» without `ca.pem`).
    * **Runtime sticker pack loader (`stickers.rs`):** kept `assets/stickers/` git-ignored and embedded for local/personal builds, and added zero-dependency runtime loading (`StickerRef` + `parse_manifest`) from `TURBO_PANCAKE_STICKERS_DIR`, `<exe_dir>/stickers/`, and `%LOCALAPPDATA%/turbo-pancake/stickers/` (reloaded automatically on `Update::Server` and `on_open_stickers` when empty). Updated `deploy/release.ps1` to log embedded sticker count / warn when 0.
    * **Server & CA setup UI (`AuthPanel`):** persisted `server_url` and `server_ca` in `AppSettings` (CLI `--server` / `--server-ca` still override); added `chat::normalize_server_url` and `chat::error_text_for_server`; added expandable «Настроить сервер» block in `AuthPanel` (auto-open when unconfigured loopback or on connection/TLS error) with URL field, `ca.pem` file picker (`rfd::FileDialog`), validation via `turbo_pancake_tls::client_config`, and safe save wired directly in `main.rs` (works even when startup TLS loading fails).
  * **Audio device refresh & hot-plug auto-detect (`apps/desktop/src/main.rs`, `apps/desktop/ui/{shell,chat,main}.slint`):** extracted deduplicated off-thread `spawn_device_refresh` (RAII busy guard, diffs IDs/names before updating Slint models), added refresh buttons in Settings → «Голос и видео» (`МИКРОФОН` / `ДИНАМИК`) and `DeviceMenu`, refreshed automatically on opening Settings → «Голос и видео» or `DeviceMenu`, and added a 3 s `slint::Timer` active only while Settings → «Голос и видео» is open (0 % idle cost when closed).
  * **Clipboard / Ctrl+C / Ctrl+V / Ctrl+X / Ctrl+A (`apps/desktop/ui/{theme,chat,x2,shell,main}.slint`, `apps/desktop/src/{messenger_ui,messenger_ui/x2}.rs`):** added `key-pressed` handling with Russian `ЙЦУКЕН` layout keys (`с`/`С`, `ч`/`Ч`, `м`/`М`, `ф`/`Ф`), uppercase Latin, and `Ctrl+Insert` / `Shift+Insert` / `Shift+Delete` (guarded by `!event.modifiers.alt && !event.modifiers.meta`) across `Field` (keeping Cut/Copy blocked for `InputType.password`), the chat composer (trying `paste-image()` before text paste), and the compact read-only message input; added `ContextMenuArea` menus to the composer, compact message input, `FriendsPage` rows, `ProfileCard` (`@username`, name, status, «О себе»), `RightPanel` (`@username`, name, «О себе», общие группы), `PinsList`, `GlobalSearchPage` hits, and Settings → «Моя учётная запись»; added `Ctrl+C`/`С`/`Ctrl+Insert` in `PhotoViewer` and `MainWindow` (`capture-key-pressed`) for the open photo viewer or selected messages (when search panels are closed); added `X2.copy-text(string)` backed by shared `messenger_ui::copy_text`.
  * **New tests added:** `app_settings` round-trip/clamping for `share_muted`, `stream_volumes`, `share_res`, `share_fps`, `share_bitrate_kbps`, `server_url`, `server_ca`; `stickers::tests::manifest_parser_reads_entries_and_skips_invalid_ids`; `chat::tests::normalize_server_url_and_hints`; `view::tests::custom_share_presets_override_resolution_fps_and_bitrate`; `session::volume_and_probe_tests::{share_gain_is_independent_of_member_volume_and_mute,udp_probe_respects_server_cap_echo_rooms_and_attempt_limits}`; integration test `stream_volume_is_independent_of_member_volume_and_persists_per_user` in `apps/desktop/tests/session.rs`.
* **Checks (2026-12-24):**
  * `cargo fmt --all -- --check`: **PASS** (`exit 0`).
  * `.slint` brace/paren balance & struct-literal/icon static audit: **PASS** (uncompiled; does not replace `slint-build` / `rustc`).
  * `cargo clippy --workspace --all-targets --locked -j 2 -- -D warnings` (via `benchmarks/scripts/apm-env.ps1` and directly): **BLOCKED / NOT RUN** — Visual Studio C++ Build Tools are missing/incomplete on this machine (`vswhere` reports `state: 6`, `isComplete: 0`, `isLaunchable: 0`; `cl.exe` and `link.exe` not found; `aws-lc-sys` build script and `turbo-pancake-protocol` build script fail).
  * `cargo test --workspace --locked` (with PostgreSQL): **BLOCKED / NOT RUN** for the same missing VS C++ Build Tools reason (also note speaker-playing tests `own_sound_is_excluded_other_processes_are_captured` and `only_the_chosen_process_is_captured` in `crates/media-audio/tests/system_audio.rs` are intended to be skipped without owner approval).
  * Offscreen `ui_snapshot` rendering of `SharePicker` and Settings → «О программе»: **BLOCKED / NOT RUN** (cannot compile binary without MSVC/C++ tools).
* **Pending owner-assisted items:**
  * Repair/reinstall Visual Studio Build Tools (C++ workload + `clang-cl` / LLVM) so clippy, workspace tests (with PostgreSQL), and `ui_snapshot` can run.
  * Provide a local image file path to embed in Settings → «О программе» (note: `AboutSlint` attribution is required under Slint's Royalty-free Desktop License; not required under GPLv3).
  * Confirm whether missing screen-share audio happened on window share vs full monitor share, and capture `--call-log` / server logs if mute/unmute still disconnects in a specific scenario.

## Session log 2026-12-01 — phase 3 finished; webcam (3.5), picture-in-picture (3.6), RNNoise (3.9); final 2.x acceptance (owner request)

Branch `feat/phase1-foundation` (PR #3).

### Phase 3 (commit 974eabd of the previous session): what was missing

That session ended before its own last steps: CI failed on `cargo fmt` only (one test
file; fixed in f8d1ed1, CI then green incl. the desktop binary), `PROJECT_STATE.md` had no
phase 3 entry and the performance budget was not measured (done below). Phase 3 as
implemented there (server migration 0006, ADR 0022): group voice as a voice channel (no
ringing, «Голосовой чат» history line, participants with mute / deafen / sharing state in
the snapshot and event 37); push-to-talk on a low-level keyboard / mouse hook installed
only while PTT is on (release delay by thread timer, no polling); global hotkeys through
`RegisterHotKey`; window / game share (WGC) with live picker thumbnails and only that
application's sound (process loopback include mode; honest «звук недоступен» + the whole
computer's sound as the user's choice); connection test (SFU echo room, 1.5 s); an
incoming call during a call; «Сейчас играет» (off by default).

### Webcam (FEATURES_PLAN 3.5, ADR 0023)

* **Capture** (`media-video/src/win/camera.rs`): Media Foundation source reader on the
  share pipeline's D3D11 device (`MF_SOURCE_READER_D3D_MANAGER`, advanced video
  processing, hardware transforms), asked for NV12 in the native mode closest to
  720p30 (fluent rate first, then size, then the cheapest format); a reader thread copies
  each D3D11 sample on the GPU into the pipeline's NV12 texture (system-memory samples:
  one upload). `ShareSource::Camera(i)`: the share pipeline scales on the GPU (video
  processor now takes NV12 input as studio-range YCbCr) and encodes with the OS H.264
  encoder — high layer ≤ 1280×720 at the camera's rate (≤ 30) ≈ 1.5 Mbit/s, low layer
  320 px / 15 fps / 150 kbit/s. `CameraPreview`: live small picture for the settings.
* **Transport**: two more H.264 m-lines (camera high / low), offered only to a server
  with the `camera` feature (an older SFU would take extra video m-lines for its preview
  line). Per-layer keyframe requests (`CallEvent::CameraKeyframeRequested`).
* **SFU**: track kinds `Camera` / `CameraLow` (announced only between sessions that both
  carry cameras), `Sfu::camera` (on / off, told to the room), `Sfu::cameras(high, low)`
  per viewer: only listed cameras are forwarded (invisible tiles cost nothing), at most
  `MAX_HIGH_CAMERAS` = 4 high per viewer, keyframe requests coalesced per layer; worker
  process protocol and statistics (`camera_in/out`, `camera_*_subscriptions`).
* **Protocol** (additions only, `phase_3_5_camera_fields_are_additive_and_pinned`):
  `CameraState` (client 21), `SubscribeCameras` (client 22), `PeerCamera` (server 38),
  `TRACK_KIND_CAMERA(4)/_LOW(5)`, `CallParticipant.camera` (7), `CallVoiceState.camera`
  (5); feature `camera`. No migration.
* **Client**: session `camera.rs` (own camera, others' cameras decoded only for visible
  tiles on the preview decoder thread, own tile = own low layer decoded locally so the
  device opens once); UI: «Камера» in the call bar and the voice panel, video in member
  tiles (cover), camera choice + «Проверить камеру» live preview in «Голос и видео»
  (remembered by device id), visible-tiles policy (`x35::camera_view`: nothing while the
  call screen is hidden, large up to 4 people, small for more or under a watched share,
  large for the camera over other windows), camera flag in the voice state.

### Picture-in-picture (3.6)

The share window (ADR 0019) in a small frameless topmost mode (400×225 in the corner of
the main window's monitor, draggable by its picture, double click = normal window):
«Поверх окон» on the watched share (GPU path as before) and «Камера — картинка в
картинке» in a member's menu (CPU pictures of that camera, its stream kept high).

### RNNoise for «Изоляция голоса» (3.9)

`tools/rnnoise-eval`: 0.43 % of one core (frame p99 66.5 µs), noise in pauses −8.7 dB,
speech −0.3 dB → PASS (≤ 2 %), `benchmarks/results/rnnoise-windows-2026-12-01.md`. Enabled
in the «Изоляция голоса» profile after APM (`DspConfig::voice_isolation`, `nnnoiseless`).

### Checks

**Local (Windows):** `cargo fmt --check` PASS; workspace Clippy `-D warnings` PASS (`-j 1`:
this machine has little commit memory, the page file sits on an almost full system drive;
builds use TEMP on the build drive). Full workspace tests on real PostgreSQL
(`cargo test --workspace --no-fail-fast -j 1`, minus the two tests that play sound on the
speakers): **376 PASS, 0 FAIL** in 68 test binaries. New tests: media-video camera
(mode choice ×3, NV12 → GPU converter colours on a real adapter, camera share / preview —
skip without a camera), SFU `camera` (layers per viewer, invisible tile gets nothing, older
session hears nothing, keyframe per layer, cap of 4 high), protocol contract
`phase_3_5_camera_fields_are_additive_and_pinned`, server phase 3 voice state with the
camera flag, client sync with the camera flag, `x35::camera_view` policy ×3, RNNoise
effect in the DSP path. **CI:** the phase 3 commit after the rustfmt fix was green
(run 46669342542, incl. the desktop binary); the camera commit failed once on the NV12 test
on CI's WARP adapter (no D3D11 video device → now skipped there) and once on a Clippy
lint in that test (fixed); see "Exact next task" for the last run.
Offscreen snapshots (new): `call-cameras` (dark/light), `settings-voice-camera`
(dark/light), `pip-window` — reviewed.

### Final 2.x acceptance (FEATURES_PLAN part 6)

| Item (FEATURES_PLAN part 6) | Result | Evidence |
|---|---|---|
| CI green, tests per server function on PostgreSQL, snapshots | PASS (local 376/0; CI: see next task) | above |
| `regression.ps1` build + load + native | **PASS 13/13** | `benchmarks/results/regression-windows-2026-12-01-2x-final.md` |
| Idle ≤ 50 MiB, idle CPU 0 %, window < 1 s | **PASS**: WS p50 37.7 MiB, private 10.7 MiB, CPU 0 %, first frame 68–81 ms | `s7-profile-windows-2026-12-01-2x-final.md` |
| Feed of 1000 messages without stutter | **PASS**: frame p50 4.67 / p95 5.46 / max 9.38 ms, 0 over 16.7 ms | `ui_snapshot --scroll-bench` |
| Server load not worse than 1.0.0 | **PASS**: messenger 100 users, group of 100, SFU 10 members with accounts (0.999 / 0.998), screen publishers / grid / fanout with budget, login burst — the same verdicts as 1.0.0 (screen grid 10: server 8 % of a core) | regression load items |
| Load with cameras before merge | **PASS**: 4 members large: 12 streams, delivered 0.994 / voice 1.0, server 5.6 % of a core, ≈ 20 Mbit/s; 10 members small: 90 streams, 0.993 / voice 1.0, 8.7 %, ≈ 21 Mbit/s; unasked layer 0 | `sfu-camera-cameras-{4,10}-*.json` |
| Share / call without FPS loss | share pipeline unchanged except the camera source; regression native call PASS; real 1440p120 on hardware: owner-assisted (as in S4) | — |
| Native check on an invisible desktop (chat, call, reconnect) | **PASS** (tray, instance, layout, S6 chat+call, reconnect) | regression native items |
| RNNoise ≤ 2 % of a core | **PASS** 0.43 % | `rnnoise-windows-2026-12-01.md` |
| Personal installer (server address inside, local stickers) | **built** 2.0.0 (32e1523): 19.7 MiB, default server + private CA built in, embedded stickers; local only (not committed, not published) | local release folder on the build drive |
| Public GitHub release without address, CA, stickers | **published** [v2.0.0](https://github.com/slvx666/turbo-pancake/releases/tag/v2.0.0): installer 18.5 MiB, server package, SHA256SUMS; checked: no address, no CA, no stickers in the client, no `assets/stickers` in `src.tar.gz` | `benchmarks/results/release-2.0.0-public.md` |
| Server update package with all migrations + friend guide | in both releases (`server/`, migrations 0001–0006, guide §10) | release.json |

### Owner-assisted (two machines, real devices, real games)

* Webcam with a real camera (the dev machine has none): capture, the settings preview,
  the picture at a friend's, 1:1 and in a group of 3–5; camera latency.
* Two real machines: voice + camera + window share together; picture-in-picture over a
  game (borderless topmost; exclusive fullscreen may hide it).
* Games with anti-cheat: push-to-talk hook, hotkeys, window share and its own sound
  (some games play sound from another process: honest «звук недоступен» expected).
* «Изоляция голоса» by ear with real keyboard / fan noise (RNNoise).
* Friend's server update to 2.0.0 by `SERVER_FRIEND_GUIDE.md` §10 (`features` lists
  `camera`), then a camera call through it; real uplink budget for cameras.
* Older items stay: Authenticode, update release key, toasts with actions on a real
  desktop, voice messages on real devices.

## Session log 2026-11-30, later — 2.x full interface of phases 2, 4, 5 and phase 6 (owner request)

Branch `feat/phase1-foundation` (PR #3). Interface to the owner's mockup on top of the
existing client core; **no protocol, server or migration change** (one client-side
service command added: `ExportHistory` → `Update::Export`, reads the cache, works
offline). Old servers: every new control is hidden or explained by the server's
`features` (new `X2.can-*` flags).

* **Slint:** new `ui/x2.slint` — one global `X2` (state and callbacks of the new
  functions, no pass-through of properties) and the new screens: Friends page (tabs
  «В сети / Все / Добавить друга», «Сейчас в голосе» with «Войти», missed calls with
  «Перезвонить»), forward dialog (one or several chats incl. «Избранное»), photo viewer
  (one decoded picture, ← →, zoom by wheel / ± and drag, save / copy / forward / show in
  chat), avatar crop (drag the circle, size slider), profile card, pins list, search in
  the chat (Enter, ↑ ↓, «1 из N», `@имя` = from whom) and in every chat (kind and period
  filters, offline marker, more pages), @ suggestions, multi-select bar, voice recording
  bar, status menu, mute choices. Feed (`feed.slint`): quick reactions beside the bubble
  on hover (colour pictures) + «+» for any emoji, «who reacted» on chip hover, context
  menu «Реакции ›», «Переслать», «Закрепить», «Выбрать», «Удалить у меня», «✓✓
  Прочитали: …»; Shift+click selects (range), a click toggles while selecting;
  formatted text through Slint's `StyledText` (markup built in Rust), mentions
  highlighted (own in bold accent), links clickable, `||spoiler||` hidden until clicked;
  voice player (play/pause, waveform with progress and seek, 1× / 1.5× / 2×, autoplay of
  the next voice message); albums (two columns, blurred tiny preview until the server
  thumbnail arrives); link preview cards; avatars everywhere (Avatar takes a picture,
  cut round in Rust; DND dot). Header: 📌 pins, 🔍 search, click on avatar/name = profile
  card (direct) or members (group); «печатает…» in the header too. Sidebar: «Друзья»
  (missed-call badge) and «Избранное» rows, «Искать «…» в сообщениях», right-click on a
  chat (read, «Без звука» submenu, pin, profile, clear / delete / leave with
  confirmation), user panel: picture, status line, status menu (В сети / Не беспокоить
  / Невидимка + text with expiry 1 ч / 4 ч / сегодня). Right panel: media / files /
  links from the server lists (`LoadMedia`), «Без звука ›» menu, «О себе», group
  avatar change. Settings: new «Профиль» (avatar, «О себе», status), «был(а) в сети»
  privacy, quiet hours (Уведомления), «Запускать вместе с Windows» (Расширенные).
* **Rust (desktop):** `messenger_ui/x2.rs` (all callbacks and models; heavy work off the
  UI thread), `rich.rs` (formatting → StyledText markup, everything else escaped;
  mention at cursor; Ctrl+B / Ctrl+I wrapping), `pictures.rs` (round avatars, crop,
  photo compression to ≤ 2560 px JPEG when it helps, bounded decoding), `export.rs`
  (TXT / self-contained HTML, escaped, CSP `default-src 'none'`), `quiet.rs` (quiet
  hours across midnight), `autostart.rs` (HKCU Run value with `--background`: starts in
  the tray), `toast.rs` (WinRT toasts with reply / «Прочитано» and «Принять» /
  «Отклонить», own AUMID under HKCU, tray balloon fallback). Alerts: `set_quiet`
  («Не беспокоить» status or schedule silences messages and the ringtone; the card still
  shows a call); muted chats stay quiet except mentions of the user or everyone;
  notification text without formatting marks. Settings keys `quiet_hours`, `quiet_from`,
  `quiet_to`, `compress_photos`, `voice_speed`.
* **media-audio:** `voice_note.rs` — recording into Ogg Opus 24 kbit/s (own RFC 7845
  writer with page CRC), reader that stops at a damaged page, waveform ≤ 100 bars,
  playback with WSOLA time stretching (pitch kept at 1.5× / 2×).

**Checks (local, Windows):** `cargo fmt --check` PASS; workspace Clippy `-D warnings` PASS.
Full workspace test run on real PostgreSQL (`cargo test --workspace --no-fail-fast -j 4`
through `apm-env.ps1`; `-j 4` because the default parallelism ran out of memory
compiling the larger generated UI): 340 PASS, 3 FAIL under the load of the whole run —
`hardening::pool_exhaustion…` (known, see the previous log), `signaling::media_runs_in_a_
worker_process` (server, untouched) and `sync::phase2…`; re-runs alone: hardening 7/7,
signaling 16/16, `sync` 13/13 twice in a row (one other `sync` test timed out once on
the first re-run, then passed — waits on time). New tests: `rich` (markup parses in
StyledText, escaping, spoilers, code blocks, mentions, links, mention at cursor,
Ctrl+B wrapping), `voice_note` (Ogg round trip with CRC and damage, Opus through the
container, waveform, WSOLA keeps 440 Hz at 1.5× / 2×), `pictures` (round corners, crop,
compression only when it helps), `export` (escaping, no remote resources, file names),
`quiet` (hours across midnight), `toast` (XML escaping, actions, activation parsing),
`autostart` (command line), alerts `do_not_disturb_silences_messages_and_the_ringtone`,
settings round trip with the new keys, client `sync` phase 2 with `ExportHistory`.
Offscreen snapshots (`ui_snapshot`, dark and light, plus the 760 px window for friends
and the feed): new scenes friends, feed-2x (hover: quick reactions), multi-select,
mention-popup, forward-dialog, photo-viewer, avatar-crop, profile-card, search-all,
search-chat, voice-recording, pins, status-menu, settings-profile, settings-advanced —
reviewed against the mockup; found and fixed: overlays placed in the share window
instead of the main window, check circles of own messages in the middle, "▸" not in the
font, monochrome emoji in reactions (now colour pictures).
**Performance budget (FEATURES_PLAN part 6): PASS** — 1000-message feed
(`ui_snapshot --scroll-bench`, release): frame p50 4.15 ms, p95 4.73 ms, max 7.74 ms, 0
over 16.7 ms; idle profile (`s7-profile-trial.ps1`, software, 3 runs): working set p50
36.2 MiB (≤ 50; before this work 35.3), private 10.3 MiB, idle CPU 0 %, first frame
65–68 ms (`benchmarks/results/s7-profile-windows-2026-11-30-2x-ui.md`). The first
profile showed 47.9 MiB / private 23 MiB: the quick reactions' colour emoji were drawn
at start-up, loading Direct2D / DirectWrite and the emoji font — now drawn when the bar
first shows. `regression.ps1 -Only build,load,native`: load 7/7 PASS with the same
verdict values as before (`benchmarks/results/regression-windows-2026-11-30-2x-ui.md`);
native/instance failed in the trial script itself (a log file still locked ~100 ms
after its process exited, no child process — checked with the process list), fixed by a
3 s retry in `s7-instance-trial.ps1`; native re-run 5/5 PASS
(`regression-windows-2026-11-30-2x-ui-native.md`).

**Not verified:** real voice recording / playback on the owner's devices (unit tests use
synthetic signals; the recorder uses the system default microphone, not the call's
chosen device); Windows toasts with actions on a real desktop (clicks are not sent in
trials; the XML and activation parsing are unit-tested); autostart after a real
reboot; the photo viewer and crop with real photos; two real machines (owner).

## Session log 2026-11-30 — 2.x phases 2, 4, 5: server, client core, minimal interface (owner request)

Branch `feat/phase1-foundation` (PR #3, continues phase 1). One PostgreSQL migration
`0005_messaging_search_media_profile.sql` for phases 2, 4 and 5 (the plan named 0005 /
0007 / 0008; the owner asked for one). Protocol only by additions; new field numbers
pinned by `phases_2_4_5_fields_are_additive_and_pinned` (crates/protocol/tests/contract.rs).

* **Server (apps/app-server):** reactions (`message_reactions`, ≤ 3 per member / 20 per
  message, a change moves the message's `change_seq` → change feed + `message_edited`);
  typing (`POST …/typing`, event `TypingChanged` = envelope field 36, nothing stored,
  ≤ 1 per 4 s and member); @mentions and @все/@all (shared parser
  `turbo_pancake_protocol::mentions`, members only, unread count per member in
  `Conversation.unread_mentions`); pins (any member, `MESSAGE_PINNED` line, `GET …/pins`);
  forward without re-upload (`forward_from_id`, original author kept, same files linked,
  readable through the forward); per-member mute (-1 = for ever) and pin of chats,
  synced by `ConversationUpdated`; who read (members' `read_sequence`); delete for me
  (`message_hidden`, tombstone to the caller's devices only); "Saved messages"
  (`kind = 'saved'`, one member). Phase 4: full-text search (generated tsvector Russian +
  simple over `search_text`, GIN; prefix matching; cursor paging; filters conversation /
  author / kind / dates), media / files / voice / links lists by page, albums up to 10
  files (`message_attachments`), thumbnails ≤ 320 px + 24 px blurred preview at upload,
  voice messages (Ogg, duration, waveform ≤ 100 bars), link previews (http/https only,
  public addresses only for every resolved address and redirect, ≤ 1 MiB, 3 s, cached
  with failures, `--no-link-previews` / `TURBO_PANCAKE_NO_LINK_PREVIEWS`). Phase 5:
  avatars 64/256 px JPEG by SHA-256 (users and groups, `GROUP_AVATAR` line with the new
  hash in `text`), statuses DND / invisible + text with expiry, "last seen" with
  privacy, "about me", friends (partners + added − removed − blocks). New `features`
  in `/v1/version`. Hourly cleanup of old previews and unused avatars.
* **Defects found by the new tests and fixed:** albums hit the 0003 index
  `attachments_message_unique` (dropped in 0005); "delete for me" was sent to every
  member (now only the caller's devices); search did not find Cyrillic prefixes on a
  database created with the C locale (the server now stores `search_text` lower-cased
  by Rust and lower-cases the query).
* **Client core (crates/messenger-client):** api for every endpoint; cache schema 6
  (2.x message fields as an encoded `ChatMessage` in `messages.extra`, hidden
  tombstones, chat settings, member presence/status/last seen, friends, pending albums
  / forwards, FTS5 index `messages_fts` with `secure-delete`, unicode61 folding; old
  history indexed by the migration, feeds re-fetched once); engine: reactions, pins,
  pins list, hide, typing with the 4 s client limit and 6 s expiry timer in the worker,
  chat settings, saved messages, forward queue, albums and voice uploads (resumable per
  file), online search with offline FTS5 fallback, media pages, link previews (session
  cache), friends, group avatar; views: reaction chips, pinned, forwarded, mentions_me,
  read_by, typing names, muted, pinned chats first, peer presence / status / last seen,
  "Альбом · N" / "Голосовое сообщение" previews; service: new `Command` / `Update`
  variants, avatars cached on disk by hash, thumbnails cached by id.
* **Minimal interface (desktop, to the owner's mockup):** reaction chips "👍 2" under
  bubbles (click puts / takes back), "Переслано от: …", 📌 in the bubble meta, accent
  edge on a bubble that mentions the user, bubble menu "Реакция 👍 / Закрепить /
  Переслать в «Избранное» / Удалить у меня" and a disabled "Прочитали: …" line; list:
  "печатает…" in green instead of the last message, 🔕 and 📌 next to the time, "@"
  badge; header: "@bob · в сети / не беспокоить / был(а) в сети … · status"; "Борис
  печатает…" above the composer; right panel "Без звука / Включить звук". Everything
  appears only when the server lists `reactions` (old servers: nothing changes). Full
  interface (Friends page, search, media tabs, viewer, voice recording, avatars on
  screen, status editor) is the next chat.
* Docs: `docs/API.md` (endpoints and the 2.x section), `api.proto` comment of
  `SERVICE_CODE_GROUP_AVATAR`, `docs/SERVER_FRIEND_GUIDE.md` §8 (update to migration 0005,
  switching link previews off).

**Checks (local, Windows):** `cargo fmt --check` PASS; workspace Clippy `-D warnings` PASS.
Full workspace test run on real PostgreSQL (`cargo test --workspace --no-fail-fast`
through `apm-env.ps1`): 320 PASS in 64 test binaries; under the load of the whole run
`hardening::pool_exhaustion_and_slow_requests_answer_503_then_recover` once and three
`sync` tests timed out — re-runs alone PASS (hardening 7/7 twice). One of the `sync`
timeouts was a real defect, fixed (c2399ec): the client reused a pooled connection the
server had just closed (keep-alive header timeout 10 s) and the request was lost
silently; now idle connections are dropped after 5 s and idempotent requests are sent
once more on a send error; client test waits 30 s; `sync` 13/13 three times in a row.
New tests: server `tests/features_2x.rs` — 16 tests, one per function (reactions,
typing, mentions, pins, forward, chat settings, who read, delete for me, saved,
search, albums / thumbnails / voice / media lists, link previews incl. private
addresses and the switch, avatars, statuses / invisible / last seen / privacy / about,
friends, features); contract test of every new field number; client
`tests/sync.rs` — `phase2_messaging_through_the_service`,
`phase4_search_media_albums_and_voice_through_the_service` (offline FTS search with
the server stopped), `phase5_profile_and_friends_through_the_service`; cache unit test
`schema_6_keeps_extras_hides_tombstones_and_searches_offline`; desktop
`typing_status_and_extras_of_2x`; service line texts.
Offscreen snapshots (`ui_snapshot`): new scene `messaging-2x` (dark and light) reviewed
against the mockup; earlier scenes unchanged (the 16 px typing line above the composer
is in the mockup).
**Performance budget (FEATURES_PLAN part 6): PASS** — 1000-message feed
(`ui_snapshot --scroll-bench`, release): frame p50 4.27 ms, p95 4.68 ms, max 8.94 ms,
0 over 16.7 ms (phase 1: 3.9 / 4.5 / 7.8); idle profile (`s7-profile-trial.ps1`,
software, 3 runs): working set p50 35.3 MiB (≤ 50; phase 1 34.8), idle CPU 0 %, first
frame 54–188 ms (`benchmarks/results/s7-profile-windows-2026-11-30-2x.md`);
`regression.ps1 -Only load,native`: 12/12 PASS — server load scenarios with the same
verdict values as 1.0.0 / phase 1 (messenger-100u took 99 s against 42 s, the
machine was in use; presence / fan-out missed 0), native tray, instance, layout,
S6 chat + call, reconnect on the invisible desktop
(`benchmarks/results/regression-windows-2026-11-30-2x.md`).

**Not verified:** real link previews of public sites (only the refusal of private
addresses and a loopback page with the test switch are tested); recording of voice
messages (the client sends a given Ogg file; recording comes with the full interface);
avatars and statuses on screen; the server package for friends (`SERVER_FRIEND_GUIDE`
§8) not built yet; two real machines (owner).

**GitHub CI:** the first two runs of this work failed once each in tests that wait on
time: `history_tokens_and_offline_state_survive_a_server_restart` (the test expected
the closing frame first; since 2.x the user's own presence may come before it — test
fixed) and the known `two_sessions_call_through_the_server` (the runner chose the TCP
tunnel instead of UDP; no media code changed, the next run passed it).

## Session log 2026-11-29, night — phase 1 UI to the approved mockup (owner request)

Branch `feat/phase1-foundation` (PR #3). Layout built strictly to the owner's approved
mockup (private design canvas, not in the repo).

* **Shell (FEATURES_PLAN 1.1):** right panel toggled by 👤/👥 in the header — direct chat:
  banner, avatar, @username · status, common groups (client-side from members), tabs
  Медиа / Файлы / Ссылки from the loaded part of the chat, "Заблокировать"; group: members
  in blocks "В голосе / В сети / Не в сети" (sorted and titled in `chat::panel_members`),
  speaking ring in our own call, rename, "Добавить участника", "Покинуть группу". User
  panel: ▾ menus on the microphone and headphones (device, volume 0–200 %, input profile,
  "Настройки голоса"). The column edge drags between 240 and 360 px; further left (or a
  narrow window) gives the avatar column; width / narrow / panel saved in the profile.
  Header: 📞, 👤+ (direct chat: new group with that person, name defaults to "Борис, Вера"
  like Discord; group: add members), 👤, ⋮. New group dialog: tick friends (people with a
  direct chat), optional name, extra @username.
* **Call screen (1.9):** opens in place of the feed from the voice panel or 📞; header
  with the link badge "32 мс · потерь 0 %" (`view::quality_text`), tiles with a green
  speaking ring, right click on a member: volume for me 0–200 %, mute for me, "Написать";
  round controls with captions Микрофон▾ / Звук▾ / Экран / Чат / Выйти. Incoming call:
  its own borderless always-on-top window (incoming.slint), never activated (winit
  `with_active(false)` + skip taskbar, Win32 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`), in the
  bottom-right corner of the work area of the monitor with the main window
  (`float_window`); "Принять", "Без микрофона", "Отклонить", "Ответить сообщением" (two
  quick replies: declines and sends the text); in a call "Завершить и принять".
* **Composer / feed (1.2–1.4):** emoji panel with tabs "Эмодзи / Стикеры", search
  (Russian + English words, `emoji.rs`), recent emoji (profile), category bar,
  `:shortcode:` replacement. Colour emoji: the software renderer draws Segoe UI Emoji in
  one colour, so pictures are drawn by Direct2D/DirectWrite from the system font
  (`emoji_render.rs`, no third-party art in the repo), only when the panel opens, cached;
  emoji-only messages show such a picture too. Attachment preview with a caption before
  sending (paste, drop, 📎; the scripted trial file still goes at once). ↑ in the empty
  composer edits the last own message. A click on the quote jumps to the original and
  marks it; a chat opens at its "НОВОЕ" line. Animated stickers: frames decoded off the
  UI thread on first sight, played by a 40 ms timer only while the row exists and the
  window is not occluded, at most 6 kept, dropped 3 s after the last frame.
* **Settings 1.5 rest:** voice page to the mockup (devices with volumes side by side,
  microphone check with a live segment meter, input profiles Изоляция голоса / Студия /
  Пользовательский with NS/AEC/AGC switches for the custom one, threshold dragged on the
  live meter, "Сбросить настройки голоса"); notifications: list of interface sounds with
  "Послушать" and a switch each (`alerts::CUE_GROUPS`, muted cues in the profile);
  interface scale applied live (`WindowEvent::ScaleFactorChanged`).
* **Audio engine (additive):** `AudioEngine::set_input_gain` (0–2) and `set_monitor`
  (microphone check: processed mic mixed into the output, latency bound 200 ms);
  session `SetInputGain`, `MicTest` (outside a call opens the devices only for the check),
  `SetShareVolume` (1.11: the watched share's own sound volume, slider in the share bar).
* **Keys (1.12):** Ctrl+K (search), Esc (dialogs, narrow overlay, back from the call
  screen), Alt+↑/↓ and Ctrl+Tab / Ctrl+Shift+Tab (neighbouring conversation), via the
  window's `capture-key-pressed`. **Window (1.13):** place and size remembered and restored
  through the winit attributes hook; a place on a monitor that is gone falls back to
  1280×800 centred.
* **Bug found by the regression run and fixed:** the client crashed at exit
  (0xC0000409): a thread-local `Rc<Service>` dropped the service after the process began
  to exit; now a `Weak`, and `Messenger::stop` closes the card and drops animations.
* **Trial expectations updated** for the service lines of migration 4 (previous session):
  `group_load` history counts the server's own lines apart from sends; `s6-trial.ps1`
  accepts at least two messages in the feed.
* **Server package for friends:** `docs/SERVER_FRIEND_GUIDE.md` §7 "Обновление до 2.x,
  фаза 1 (миграция 0004)" (backup first, same address, checks of migration 4 and
  `features`, rollback through the dump). The package itself (install-server.sh +
  src.tar.gz of this commit + SHA256SUMS) is built locally, not committed.

**Checks (local, Windows):** `cargo fmt --check` PASS; workspace Clippy `-D warnings` PASS.
Tests on real PostgreSQL for desktop, app-server, messenger-client, protocol, media-audio:
all PASS; in one parallel run `media_runs_in_a_worker_process`,
`two_sessions_call_through_the_server` and two engine timing tests failed under load and
passed on a serial re-run (timing, not product). New tests: engine
`microphone_check_plays_the_microphone_back_and_input_gain_scales_it`; unit tests for
settings (layout keys, window place on unplugged monitors), emoji search/shortcodes,
colour emoji drawing, panel members, group titles, conversation steps, sound list,
card corner, link badge, sticker frame timing. Offscreen snapshots (`ui_snapshot`, new
scenes: group-voice, emoji-panel, mic-menu, call-member-menu, attachment-preview,
new-group, narrow-column, incoming-card; dark and light) reviewed against the mockup.
**Performance gate (FEATURES_PLAN part 6): PASS** — 1000-message feed scroll
(`ui_snapshot --scroll-bench`): frame p50 3.9 ms, max 7.8 ms, none over 16.7 ms; idle
profile (`s7-profile-trial.ps1`, software, 3 runs): WS p50 34.8 MiB, idle CPU 0 %, first
frame 125–156 ms; `regression.ps1 -Only build,load,native`: 12 PASS + s6 re-run PASS after
the expectation fix = 13/13 (`benchmarks/results/regression-windows-2026-11-29-phase1.md`).
**Not verified (owner-assisted):** live sound of the microphone check and of profiles on
real devices, the incoming card above a full-screen game, two real machines.
**Not in phase 1 by design** (later phases of the plan; no dead buttons): 🎥, 📌, 🔍 in the
header, "Без звука ▸", "О себе", the Friends page, camera, push-to-talk.

## Session log 2026-11-29, evening — settings page, mockup, stickers (owner request)

* **Mockup approved by the owner** ("в целом норм, делай"): six target screens (direct chat
  with profile panel, group with voice, call screen, Friends, full-window settings,
  incoming card + emoji panel) on a design canvas (owner's private artifact, not in the
  repo). Build the remaining layout to it.
* **Settings on the whole window (1.5):** User (account: name, password; privacy:
  blocked list + unblock; devices: sessions, end, end all others) and App (voice, notifications,
  appearance with the bubble-feed switch saved in `feed_bubbles`, advanced, about with the
  server version and features). Client core: `LoadAccount`, `SetDisplayName`,
  `ChangePassword` (new token stored via `SignedIn`), `RevokeSession`, `RevokeOtherSessions`;
  updates `Account`, `Saved`.
* **Stickers (owner request, Telegram-like):** sent by id, pictures embedded in the exe.
  The owner's pack (59 WebP, 10 animated) is copied to the **git-ignored**
  `assets/stickers/` — third-party art must not reach the public repo or the public release;
  `build.rs` embeds it when present (`TURBO_PANCAKE_STICKERS_DIR` overrides), otherwise the
  build has no stickers and received ones show a "Стикер" placeholder. Protocol:
  `SendMessageRequest.sticker` = 5, `ChatMessage.sticker` = 15 (migration 0004 extended
  — still unreleased), server fallback body `[стикер]`, no edits, feature `stickers`.
  Client: `Command::SendSticker`, cache/pending column (cache migration 5 extended).
  UI: sticker without a bubble (≤ 160 px, decoded lazily, cache of 48), sticker panel
  (☺ in the composer, search by name, 4 per row, thumbnails only while open). Animated
  stickers show their first frame (animation: next step).
* **Checks:** fmt PASS, workspace Clippy `-D warnings` PASS; app-server + messenger-client +
  protocol + desktop tests on real PostgreSQL **168 PASS, 0 FAIL** (new: server
  `stickers_are_ids_with_a_text_fallback_and_cannot_be_edited`, contract sticker fields,
  `stickers::tests` decoding every embedded sticker). Offscreen snapshot with a sticker
  reviewed. Not run: full workspace, native window trials, performance profile.

## Session log 2026-11-29, later — 2.x phase 1 foundation (owner request: start the approved plan, most important and hardest first)

Plan: `docs/FEATURES_PLAN.md` (approved by the owner 2026-11-29). Branch
`feat/phase1-foundation`. No stage number changes (S9 stays next for macOS/Linux).

* **Server + protocol (PostgreSQL migration 4, additive only):** service lines in the feed
  (`ChatMessage.service` = 14, `ServiceEvent`, `ServiceCode` 1–8) for group created /
  member added / removed / left / renamed and call history (ended with duration, missed,
  declined; written in the background when a call ends); `POST /v1/conversations/{id}/leave`
  (creator hands the group over); `POST /v1/conversations/{id}/clear` with `hide` ("delete
  chat" until a new message) and `Conversation.cleared_sequence` = 10; any member renames
  and adds (removal stays with the creator); `/v1/version` → `features`. Service lines
  cannot be edited/deleted. Docs: `docs/API.md` "Server features, service lines…".
* **Client core:** `Update::Server(ServerInfo)` (old servers: 1.x = files, 0.1.x = nothing),
  `Command::LeaveGroup` / `ClearHistory`, SQLite migration 5 (service column, cleared
  boundary; feeds refetched once), Russian line texts in `lines.rs` (neutral "(а)" forms),
  `missed_calls` per conversation, missed-call notification cue.
* **Desktop UI (FEATURES_PLAN 1.1, 1.2, 1.4, 1.6, 1.10, part of 1.13):** Telegram-style bubble
  feed (`ui/feed.slint`): own right / others left, time + ✓/✓✓/clock/❗ inside, "изменено"
  inline, reply inside the bubble, series with tails, coloured names and avatars in groups,
  date pills, centred service lines (call lines call back), "НОВОЕ" line, big 1–3 emoji,
  "Открыть ссылку" for the first http(s) link, right-click menu (reply, copy text/link,
  save file, edit, delete, retry), double click = reply; the old list stays behind
  `feed-bubbles`. Header: quiet icons; "⋮" menu with clear history / delete chat /
  block / leave group (+ confirmation), hidden when the server lacks the feature.
  Discord-like sidebar: "Найти или начать беседу" (filters chats, Enter starts one),
  "ЛИЧНЫЕ СООБЩЕНИЯ +", "Черновик: …" in accent, 🔊 N for conversations in voice, missed
  call mark; "Голос подключён" panel (open call, share screen, disconnect); user panel with
  microphone and headphones toggles (work before a call; the engine keeps the state).
  The call strip above the chat is gone. Files on a server without them: explained.
  Default window height 800.
* **Checks (local, Windows):** `cargo fmt --check` PASS; workspace Clippy `-D warnings` PASS;
  full workspace run (real PostgreSQL, `own_sound_is_excluded` filtered) 275 PASS, 4 FAIL →
  all four fixed and their packages re-run: app-server + messenger-client + protocol +
  desktop **166 PASS, 0 FAIL**. New tests: server `phase1_group_lines_leave_clear_and_call_history`,
  client `phase1_server_features_clear_leave_and_missed_call`, contract
  `phase1_service_lines_and_clear_are_additive_and_pinned`, unit tests for lines, feed rows,
  emoji/links, call outcomes, server features. Found and fixed a real server race: an
  event (presence) could reach a new WebSocket before `Welcome`; `Welcome` is now queued
  before the connection is registered for events. Offscreen snapshots of the new feed and
  sidebar reviewed (dark/light). Not run: `regression.ps1`, native window trials, profile.
* **Not done yet (next):** ▾ device menus on mic/headphones, right profile/members panel,
  full-page settings (1.5), emoji panel and composer (1.3), call screen tiles + incoming
  card (1.9), Ctrl+K etc. (1.12), remembering window size (1.13), group from a direct chat
  (1.14 UI), jump to the replied message, opening the chat at the "НОВОЕ" line. Colour emoji:
  the software renderer draws Segoe UI Emoji glyphs monochrome (risk from the plan,
  confirmed in snapshots) — PNG sprite fallback still to do. Performance budget
  (1000-message scroll, idle profile) not yet measured for the new feed: **UNVERIFIED**.

## Session log 2026-11-29 — final verification of 1.0.0 (owner request: finish the previous session's work)

* The last full workspace run of the previous session failed on
  `media-sfu --test remote`: the worker's statistics pass two 500 ms stages, so the fixed
  700 ms pause could read a snapshot without the last frames (test race, not a product
  defect). The test now waits for a fresh snapshot with a deadline: 10/10 runs PASS.
  Group header: Russian plural of "участник" fixed.
* Local, commit 8844b58: `cargo fmt --check` PASS, Clippy `-D warnings` PASS, workspace tests
  272 PASS + the fixed test (real PostgreSQL). CI on e57f1b0 (PR #1): Windows + audit green.
* `regression.ps1 -Only build,load,native`: **13 PASS, 0 FAIL** (release build; messenger 100
  users, group 1×100, SFU 10 members with accounts, three screen scenarios, login burst 100;
  native tray, one instance, layout, S6 chat + call, reconnect) —
  `benchmarks/results/regression-windows-2026-11-29.md`.
* `s7-profile-trial.ps1` (release, software renderer, 5 runs, TLS + PostgreSQL): idle working
  set p50 **33 MiB**, private 9.3 MiB, idle CPU 0 %, first frame 73–111 ms, chat shown
  134–236 ms (targets ≤ 50 MiB, < 2 s: PASS).
* `s6-trial.ps1 -Attachments -CallCycles 20`: the caller completed 20 join/media/leave cycles
  (20 media sessions), receivers played 11 859 frames with 0 concealed / 0 late / 0 decode
  errors; the trial reported FAIL only because in a three-member group the two receivers
  correctly stay in the call while the caller cycles, and the script expects every client to
  leave at the end. Trial expectation to be fixed; memory growth over cycles is not reported
  (the resource report is written after that check) — **leak soak UNVERIFIED**.
* Release 1.0.0 built locally from 8844b58 for the owner's existing server (address and private
  CA baked in, not committed): installer 15.2 MiB, 10 checksums match. The deployed server still
  reports 0.1.4; updating it to 1.0.0 (attachments migration) is the server owner's step with
  `docs/SERVER_FRIEND_GUIDE.md`.
* Owner approved: PR #1 merged into `main` (50ed402, CI 46201212636 on b3acdde: Windows + audit
  green). GitHub release **v1.0.0** published from `main`: generic installer (no default server,
  no private CA, checked), `turbo-pancake-server-1.0.0.tar.gz` (install-server.sh + src.tar.gz of
  b3acdde, same tree as the merge) and `SHA256SUMS`. Not signed (Authenticode, update key: owner).
* Next: fix the `s6-trial.ps1 -CallCycles` end-of-trial expectation for receivers that stay in a
  group call and record the resource soak; server owner updates the deployed server to 1.0.0.

## Session log 2026-11-28 — dependency security and release verification (owner request)

* CI RustSec found `RUSTSEC-2026-0459` (bundled SQLite) and `RUSTSEC-2026-0592` (`url`).
  They are fixed, not ignored: rusqlite 0.41.1 / libsqlite3-sys 0.39.1 and url 2.5.9.
  `crates/pg-sqlx` exposes only the used PostgreSQL SQLx surface; its unused SQLite and macro
  dependency graph is gone. Four `FromRow` implementations are explicit, and the three embedded
  migration files retain their SQL and SQLx SHA-384 checksums; the test compares version,
  description, SQL, checksum and transaction flag with the source directory.
* Local `cargo-audit` after the fix: no vulnerabilities found (8 allowed unmaintained/yanked
  warnings). The old RSA CI exception is removed with that dependency. Workspace `--all-targets`
  compile and Clippy `-D warnings` PASS. `embedded_migrations_match_the_sql_files` PASS;
  all 9 sync tests PASS on real PostgreSQL, including client/server restarts, old history and files.
* Native stress initially caught two bugs in the new repeat-call trial flag, not the ordinary
  call path: media transitions were mistaken for a completed call, and the caller auto-accepted
  its own ended call. The flag now requires an explicit leave followed by `room=none`; only
  recipients auto-join. Unit test `repeat_cycles_wait_for_an_explicit_leave` PASS. The final
  native soak, performance measurements, actual-installer check and publication are still pending.

## Session log 2026-11-27 — implementation of the minimalist 1.0.0 client (owner request)

* Owner authorized implementation, frequent commits, GitHub publication and release 1.0.0.
  Telegram is only a visual reference; direct/group calls and screen sharing remain central.
  The main window brand is text only; the owner-supplied icon stays in executable/window/tray.
  No production server access is available or requested. Work is on `codex/minimalism-plan`.
* Updated the approved roadmap and mockup accordingly. Implemented and committed separately:
  on-demand frame updates; signaling only for active calls (anonymous test room preserved);
  persisted devices, call volume, DSP and voice activation; neutral two-theme UI with a compact
  call above the chat; actual deafen including share audio; three settings sections.
* Attachment protocol/storage/client queue, safe streamed transfer and 50-message history pages
  are implemented in `9a5dad3`. Tests: 13 desktop session tests PASS; two server attachment
  tests PASS on real PostgreSQL; offline file → client restart → upload → recipient download +
  SHA-256 PASS; older history 50 → 100 → 120 without duplicates PASS. 33 dark/light/compact/
  150% offscreen states with file/image examples rendered and reviewed. Full workspace and native
  attachment trials are in progress; no release has been published yet.
* Version is being raised to 1.0.0. The public release cannot invent the unavailable default
  server address or private CA. Server deployment and a locally built server-specific client
  remain explicit owner/friend steps. Real audio, two separate networks, Authenticode and update
  signing are not claimed.

## Session log 2026-11-27 — minimalism assessment and owner-supplied icon (owner request)

* No stage changed. The owner authorized an assessment, a short plan/mockup and replacement of
  the application icon only; the redesign and new functionality were not implemented. Work is
  on `codex/minimalism-plan`, without a commit/push or server access.
* `docs/REDESIGN_AND_ROADMAP.md` is now the final scoped proposal: direct/group chats, voice,
  screen sharing, text/photos/files; no server/channel UI or feature creep. It records verified
  code findings (idle frame timer, eager media WebSocket, 300-message UI cap, unpersisted audio
  settings) and keeps the software renderer, GPU share window and opaque-window safeguards.
  `docs/design/minimalism-mockup.png` is a concept, not the current UI.
* `docs/SERVER_FRIEND_GUIDE.md` was checked against deployment code and shortened. It removes
  the unnecessary TURN suggestion and unmeasured egress presets; no server change is needed for
  a client-only redesign. Attachment storage/actions apply only to a future implemented release.
* Replaced the previous drawn icon with the owner-supplied artwork. `assets/icon/source.jpg` and
  `make_icon.py` regenerate the existing ICO/PNG resources used by the desktop, launcher,
  installer, windows, tray and sign-in panel. The root `ICON.jpg` is preserved. No client Rust,
  Slint, protocol or migration source changed.
* Checks: `cargo fmt --all -- --check` PASS; workspace Clippy `-D warnings` PASS;
  `turbo-pancake-win-icon` 3/3 PASS; ICO contains all 9 sizes 16–256 px. Debug desktop +
  launcher build PASS; the new icon was extracted from both built executables and visually
  checked. PNG/window/mockup images reviewed; 33 current offscreen UI states rendered without
  a visible window and the main chat/call/sign-in/settings states reviewed.
* Workspace tests (`--no-fail-fast`, real system-audio playback filtered): **NOT PASS —
  environment blocker**. PostgreSQL binaries are absent from PATH and all documented local
  tool locations, so every PostgreSQL-dependent test failed at its setup check; `SKIP_PG` was
  not used and no messenger acceptance is claimed. `hardware_1440p120_real_time` first failed
  under the parallel run (110.4 fps, 29 skipped), then PASS alone (119.8 fps, 359/360 decoded).
  No unrelated source was changed for these environment results. Real server/audio/two-PC
  checks were not run.

## Session log 2026-11-20, second part — "obvious at a glance" pass (owner request)

The owner asked that every step be clear without searching for small text, above all in a
call. No stage changed; S9 is still next. Work on `main`, builds at idle priority, GUI only
through the offscreen snapshot tool (no window, no sound).

* **Call screen:** header shows the call's stage as one coloured sentence ("Подключаемся…",
  "Звоним… ждём ответа", "Идёт звонок · 3:12" with a running timer, "Связь пропала —
  восстанавливаем", "Звонок завершён") instead of the technical detail line. The stage
  comes from Rust: `view::CallPhase` (`call-phase` on `MainWindow`, unit test
  `phase_shows_a_lost_and_a_failed_call` + the lifecycle test). Big notice in the stage
  while connecting / waiting / reconnecting saying what happens and what to do.
* **Controls with words:** the call bar is `CallControl` — 56 px round buttons with the
  action printed under each ("Выключить микрофон", "Показать экран", "Настройки звука",
  "Выйти из звонка"). The tiny chevron is gone: "Показать экран" opens a "Показать свой
  экран" card with the monitor choice and one big "Начать показ" button.
* **State you cannot miss:** a red strip "Ваш микрофон выключен — вас не слышат" with an
  "Включить микрофон" button, a red mic-off mark on the own tile; an accent strip "Вы
  показываете свой экран — его видят все в звонке" with "Остановить показ" / "Настроить";
  the speaking member's name plate turns green with "· говорит". Diagnostics (jitter
  buffer per member, build line) left the stage; they stay under "Подробности соединения".
* **Watching a share:** "Экран: <имя>", "В ЭФИРЕ" instead of "LIVE", text buttons "На весь
  экран", "В окне", "Закрыть"; the share list says "Показывают экран: N · нажмите, чтобы
  смотреть" and a card shows "Смотреть" / "Перестать смотреть" on hover.
* **Incoming call:** "Вам звонит" + the name in 28 px, two wide 52 px buttons with words
  ("Отклонить" red, "Принять" green).
* **Sidebar:** the confusing always-present "Звонок / Голосовая комната" entry shows only
  before sign-in (the test room). A call in progress is a green panel "Вы в звонке" with
  "Открыть звонок", "Выключить / Включить микрофон" and "Выйти". The user panel keeps
  theme and settings only (mute moved to the call panel; sign-out stays in Settings →
  Приложение, where it cannot be hit by accident).
* **Chat header:** "Позвонить" is always a green button with words (was a bare handset
  icon); groups get an "Участники" button.
* **Build fix:** `crates/protocol/build.rs` read `CARGO_MANIFEST_DIR` with `env!`, so a
  build-script binary compiled in a removed worktree kept the dead path and the build
  failed ("not in any include path"); it now reads the variable at run time.
* **Snapshots:** `ui_snapshot` renders 33 states (new: `call-waiting`, `call-muted`);
  reviewed before and after by the lead (`.local/logs/ui-before`, `ui-after`, not
  committed).
* **Checks:** fmt PASS; workspace Clippy `-D warnings` PASS; workspace tests **260 passed,
  0 failed, 4 ignored, 1 filtered** (`own_sound_is_excluded`), 59 binaries; startup smoke
  of the debug client on the invisible desktop PASS (first frame 247 ms, software,
  `opaque=true`, clean exit). Not run: `regression.ps1 -Full`, a release build.
* **UNVERIFIED (owner, on the real desktop):** the new layout in a live window (hover
  hints, the share card, the running timer), keyboard focus order of the new buttons.

## Session log 2026-11-20 — product polish: redesign, notifications, sounds (owner request)

The owner asked to bring the client to a "finished product" feel (look, notifications,
sounds). No stage changed; S9 is still next. Done by two subagents on their own branches,
merged into `main` by the lead. This session the owner allowed full machine resources (builds
at normal priority); sounds and notifications were still never played or shown here.

* **Redesign (Slint):** design tokens for dark / light (accent taken from the app icon),
  own controls (buttons, round icon buttons, toggle, badge, field, card), vector icons drawn
  as `Path`, window-wide tooltips. Sidebar with initials avatars (deterministic colour),
  unread pills, last-message time, a "voice connected" panel (mute, hang up). Chat: date
  separators (Сегодня / Вчера / date, computed in Rust), grouped feed, reply connector,
  floating action bar, multi-line composer (Enter sends, Shift+Enter new line, Esc cancels),
  "jump to newest". Call: participant tiles (self included, speaking ring), bottom control
  bar, share cards with LIVE, voice settings side panel, stats under "details". Incoming
  call as a modal card (pulse animates only while shown). Settings as a modal with
  sections Appearance / Notifications / Voice / App. Window title "(N) turbo-pancake".
  All `MainWindow` / `ShareWindow` properties and callbacks kept.
* **Offscreen snapshots:** `cargo run -p turbo-pancake-desktop --example ui_snapshot`
  renders 29 states (both themes, 760 px compact, 150 % scale) to PNG with the software
  renderer — no window. Reviewed by the lead.
* **Notifications and sounds (ADR 0021, `docs/NOTIFICATIONS.md`):** procedurally
  synthesized original sounds (message, incoming ring, ringback, join / leave, peer join /
  leave, mute, share, connection lost / restored) played by `PlaySoundW` from a worker
  thread; tray-balloon notifications (Windows 10/11 show them as toasts, quiet hours
  respected, no system sound) with click → open the conversation / call; taskbar flash and
  an unread overlay badge; settings `notifications`, `sounds`, `sound_volume` (old files
  load with defaults). Policy: no alert for own messages, edits, deletes, resync; open
  conversation in a focused window → nothing; rate limit for message sounds; coalescing.
  Silent mode (`--no-activate` or `TURBO_PANCAKE_SILENT=1`) logs `TURBO_PANCAKE_ALERT`
  lines instead; `s6-trial.ps1` now requires them in real client processes.
* **Limitations:** UI sounds use the default output device, one sound at a time; no
  accept / decline buttons inside the notification; other members' mute state is not in
  the call data (only the own tile shows it); Slint 1.18 software renderer has no real
  shadows (layered), std Slider / ComboBox keep their own accent colour.
* **Checks (merged tree, lead):** fmt PASS; workspace Clippy `-D warnings` PASS; workspace
  tests **259 passed, 0 failed, 4 ignored, 1 filtered** (`own_sound_is_excluded`, plays
  tones), 59 binaries, real PostgreSQL; release build of desktop + server; startup smoke on
  the invisible desktop PASS (first frame 24 ms, software, opaque, clean exit);
  `s6-trial.ps1` PASS incl. "Alerts (silent): message / ringtone / ring_stop / call_join,
  own message no alert, no text in log". Not run: the full `regression.ps1 -Full`.
* **UNVERIFIED (owner, on the real desktop):** how the sounds sound (level, clicks, ring
  cadence), toasts with icon and quiet hours, a real click on a toast, the taskbar badge
  and flash, hover / tooltips / scrolling in a live window, idle RAM with the new UI.

## Session log 2026-11-16 — owner-server release 0.1.4

* Workspace version 0.1.0 → 0.1.4 (d7bfb93): the server and the client report the release
  version (next-task item 3).
* `deploy/release.ps1 -Version 0.1.4` from the clean tree, built locally (not committed):
  client with the owner's server address and private CA built in (the same inputs as
  0.1.3), launcher, per-user installer **13.7 MiB**, signing tool, server bundle; 7 files,
  `-Verify` PASS. Updates in this build: not configured (the release key is an owner
  task, ADR 0016).
* Checked: the release client on the invisible desktop (first frame, `opaque=true`, clean
  exit); the deployed server answers `/v1/version` over TLS verified with the built-in CA
  (it still runs the previous build, `server_version` 0.1.0).
* **Server redeployed (owner's go-ahead, 2026-11-16, over SSH):** nobody was in a call;
  backup taken first (`turbo-pancake-backup.service`, new dump present); bundle copied,
  SHA-256 of both files equal to the release's; `install-server.sh` exit 0. After it:
  service active, `server_version` 0.1.4 from inside and from outside over TLS verified
  with the built-in CA, `/readyz` 200, **the SFU runs as a worker process on Linux**
  (`sfu-worker` child in the unit's cgroup, `own_process: true`, `worker_starts` 1), no
  error lines in the journal since the start.
* **Not done:** killing the worker on the live server to watch the supervised restart
  there (not asked for; covered by `tests/remote.rs` on Windows only). Installing the
  client on the owner's own profile and a real call: owner.

## Session log 2026-11-15 — the open items of the audit (owner: "fix everything you wrote about")

Work on `main` (owner decision), in the background at idle priority while the machine was
in use. One commit per item; each was checked before it was pushed.

* **Video repair window (issues 31, 49):** str0m vendored (`third_party/str0m`, MIT) with
  `MAX_MISORDER` 100 → 1024 packets (≈ 450 ms at 1440p120 instead of 43 ms). Media tests
  green; no test injects a delay, so the gain itself is argued, not measured.
* **Listeners' loss → sender (issue 51):** the SFU keeps each member's downlink loss
  (receiver reports) and tells every member the worst one among the others
  (`VoiceFeedback`, ServerEnvelope 35, API.md, contract test); the client's `LossAdapter`
  takes the worse of that and its own uplink. `tests/screen.rs`: a listener with 15 %
  downlink loss → the sender is told, the listener is not told its own.
* **Stereo share audio (issue 34):** mid/side. The receiver decodes both channels; the
  mid takes the unchanged mono path, the side a second ring that stereo devices add back.
  Limiter gain shared; voice stays centred. Unit test (channels kept apart, mono listener
  hears the downmix) and an engine test on a simulated stereo speaker at 44.1 kHz.
* **Delay correction (issue 51):** the surplus frame is no longer blended into its
  neighbour; it waits in a queue and whole pitch periods are removed (autocorrelation
  2–15 ms, plain 5 ms cuts in noise / silence), mid and side alike. Test: a tone keeps
  > 90 % of its level through a correction and the queue drains.
* **GPU presentation (issues 29, 32, 48; ADR 0019):** in the share window every decoded
  surface is drawn by the D3D11 video processor into a swap chain on a child window
  (`media_video::win::Presenter`, `desktop::video_surface`); no CPU copy, no UI thread.
  `tests/present.rs` reads the drawn back buffer back (colours, scaling, bars) on the
  real GPU in a window that is never shown. Trial (`s7-renderer-video-trial.ps1
  -ShareWindow`, release clients, invisible desktop): 2560×1440 viewer CPU 158 % → 14 %
  of a core, decode + show 6.7 → 0.57 ms; 1080p 19 %. The view embedded in the main
  window keeps the CPU path (Slint popups would be covered by a native child).
* **SFU worker process (issue 50; ADR 0020):** `media_sfu::remote`; `--media-process` /
  `TURBO_PANCAKE_MEDIA_PROCESS` (set by `install-server.sh`), `worker_starts` in
  `/v1/media-stats`. `tests/remote.rs`: voice through the worker, the worker killed, both
  members told, a new worker serves new members. Server test with the server binary as
  its own worker.
* **Client structure (issue 52):** `session.rs` → `session/{mod,share,watch,media,events}.rs`
  by a mechanical move of whole methods (no code change); `mod.rs` 1210 lines.
* **Correction of the audit report:** TURN is not needed for this topology (issue 51).
* **Mistakes in this part:** a test of mine assumed `-Qualities a,b` reaches the trial
  script as two values (it arrives as one string: run per quality); a sed that did not
  match made a re-run report the previous run's log — caught because the error text was
  unchanged; new lints (`never_loop`, `type_complexity`, `chunks_exact`) fixed before
  each commit.
* **Checks:** final `regression.ps1 -Full` at idle priority on the complete tree: **19 / 19 PASS in 24.7 min** (`benchmarks/results/audit-followup-regression-windows-2026-11-15.md`): fmt, Clippy `-D warnings`, tests **235 passed, 0 failed, 4 ignored, 1 filtered**, 59 binaries; release build; 7 load scenarios; native trials tray / instance / layout / S6 chat-call / reconnect / update / installer / E2E. Under this load one timing test (`session.rs::two_sessions_call_through_the_server`) once took the WebSocket fallback instead of UDP during a per-item run; alone it passed 3 of 3 and it passed in the final run.
* **UNVERIFIED / owner-assisted:** as before, everything on a real screen and by ear;
  120 pictures a second end to end (the dev GPU was busy with the owner's game: the
  sharer's encoder delivered 60, the viewer showed all of them); the SFU worker on the
  Linux target server; a release build for the owner's server.

## Session log 2026-11-15 — audit and fixes (owner request, ADR 0018)

The owner asked for a full review ("the interface can disappear / turn transparent";
voice and screen shares must be flawless), then for the findings to be fixed in the
background while the machine was in use (builds at idle priority, no GUI on the user's
desktop, no sound). No stage changed; S9 is still next.

* **Audit (read-only):** spec, state, ADRs, client, audio, transport, SFU, video; server
  and messenger in part. Findings are the fixes below plus known issues 47–53.
* **See-through window (found in the dependencies' code, not reproduced on screen):**
  Slint creates Windows windows transparent, winit enables DWM blur-behind, the software
  renderer repaints only changed regions. Fixed: windows created opaque and blur-behind
  switched off after every show (`opaque.rs`; Slint re-creates a hidden window without
  our hook); full repaint after show / focus / display change / resume / compositor or
  shell restart (the tray window receives those broadcasts → `TrayEvent::Refresh`); the
  same for the share window, also on entering full screen. One-time tray notification
  when the window is first closed to the tray (`tray_hint_shown` in the settings file).
* **Voice:** MMCSS "Pro Audio" for `tp-audio`, `tp-audio-pump`, `tp-call`,
  `tp-system-audio` (`media_audio::rt`, `CallConfig::thread_init`); the engine reports
  `realtime`. Opus 32 → 48 kbit/s, expected loss 5 → 10 %; `LossAdapter` (10–30 % in
  steps of 5, bitrate +25 / +50 %) driven once a second by the worse of uplink and
  downlink loss — `set_encoder` was never called before (spec §4 MUST). Jitter buffer:
  excess delay removed by skipping a hole or by `Playout::Merge` (two frames blended in
  one tick) instead of discarding a frame; a real frame is no longer dropped next to a
  hole. Mix limiter instead of hard clipping. Status line and `TURBO_PANCAKE_CALL` log
  show `realtime`, encoder bitrate / expected loss, `limited_ticks`.
* **Screen share:** a pipeline that stops on its own (resolution change, device lost) is
  restarted, 3 attempts per minute (`RestartBudget`); an explicit stop cancels it.
* **UI:** the message list is updated in place (`sync_messages`: append / prepend /
  changed rows) instead of being rebuilt on every message and receipt.
* **SFU:** the two `expect`s on the SFU thread are gone (release builds abort on panic,
  and the SFU shares the server process).
* **Docs:** `ARCHITECTURE.md` rewritten to the current state (it described S0–S1);
  ADR 0018.
* **Mistake in this session's own tests:** three new jitter tests first assumed a burst
  shortens the delay at once; the buffer (correctly) first raises its target after a
  burst. Tests rewritten to the real behaviour before the final run.
* **Checks:** fmt PASS; workspace Clippy `-D warnings` PASS; workspace tests at idle priority with `--no-fail-fast -- --skip own_sound_is_excluded`: **221 passed, 1 failed, 4 ignored**, 56 binaries, real PostgreSQL (log `.local/logs/fix-tests.log`). The failure, `stun.rs::silent_stun_server_only_delays_the_offer`, also failed on the unchanged tree before the fixes: resolving a name that does not exist takes 11 s on this machine and the call thread resolved STUN hosts with no deadline (a real defect: the offer waited). Fixed (`resolve_within`, bounded by `stun_timeout`); then Clippy PASS again and media-transport + desktop re-run: **52 passed, 0 failed, 1 ignored**, 10 binaries (`.local/logs/fix-tests2.log`). The other crates were not re-run after that last change (a private function of the call thread).
* **Background trials (invisible desktop, debug client):** startup smoke PASS (first frame 249 ms, software, clean exit); `s7-tray-trial.ps1` PASS (hidden → restored → exit, 0 foreground samples) — both exercise the opaque-window and full-repaint code paths without showing that the picture is right.
* **Full regression after the fixes (owner request: check everything in the background):**
  `regression.ps1 -Full` at idle priority, **19 / 19 PASS in 26.9 min**
  (`benchmarks/results/audit-fixes-regression-windows-2026-11-15.md`): fmt, Clippy, tests
  **222 passed, 0 failed, 4 ignored, 1 filtered**, 56 binaries; release build; 7 load
  scenarios (voice 100 %); native trials on the invisible desktop — tray, instance,
  layout, S6 chat/call, reconnect, update, installer, E2E. New checks inside them: the
  tray trial requires `TURBO_PANCAKE_WINDOW opaque=true` at start **and on the window
  re-created after the tray** (8 / 8 checks); the S6 trial requires `realtime=true` and
  the encoder settings in every real client's call log. These show that the calls take
  effect in a real client process, not how the window looks or the voice sounds.
* Owner decision 2026-11-15: commit everything directly to `main` (CLAUDE.local.md
  updated).
* **UNVERIFIED / owner-assisted:** everything on screen and by ear — that the window no
  longer shows through after sleep / display change / full screen; the tray notification;
  voice under a real game load with MMCSS; the sound of blended frames and of the
  limiter; a share restart on a real resolution change. No release build was made.
* **Not done, with reasons (known issues 48–53):** GPU picture path for the viewer;
  str0m's repair window; stereo system audio at the viewer; SFU as its own process;
  per-listener loss feedback; TURN.

## Session log 2026-11-09 — application icon, release 0.1.3, publishing

* Original application icon (`assets/icon/make_icon.py` → `.ico` 16–256 px BMP frames,
  64 px window PNG). `crates/win-icon` writes the `.res` in the build script (no
  `rc.exe`) for client, launcher and installer; both Slint windows use the PNG; the tray
  loads the executable's icon at `SM_CXSMICON` (drawn fallback for test binaries).
  Unit tests for the `.ico` parser and the `.res` layout.
* Owner-server release 0.1.3 built locally (not committed; server address + private CA
  built in): installer 13.7 MiB; icons extracted from all three executables (checked).
  The window/tray icon on screen: not looked at (no interactive GUI here).
* Checks: workspace tests 212 passed, 0 failed (cb997ff); two Clippy findings in the new
  code fixed (`is_multiple_of`, `without_provenance` for the resource id), then fmt +
  workspace Clippy `-D warnings` PASS and the tray / win-icon tests re-run green.
* GitHub: push works again from this machine (Credential Manager); the branch was merged
  into `main` (fast-forward) and both were pushed at the owner's request.

## Session log 2026-11-09 — S8 on the target server

* With the owner's permission, over SSH (key login; temporary passwordless sudo set by
  the owner): server 0.1.2 (768be4b) installed with `install-server.sh`, then
  `target-bench.sh`. Report: `benchmarks/results/s8-target-server-2026-11-09.md`.
* **Found and fixed (874c6eb):** (1) Linux caps the SFU's 4 MiB UDP buffers at
  `rmem_max` 208 KiB — 65 000 kernel drops per 50 × 49 grid run, voice 72 % (`pass: false`);
  `install-server.sh` raises `rmem_max`/`wmem_max` to 8 MiB, the server warns when capped.
  (2) glibc kept freed Argon2 blocks: +440 MiB after a login burst, ≈ 800 MiB after
  registrations; the unit sets `MALLOC_MMAP_THRESHOLD_=1048576` (+80 MiB; 500 sessions
  22.9 MiB). (3) `target-bench.sh`: 1000 sessions hung at the 1024-descriptor shell limit;
  it printed PASS for a report with `pass: false`. All three fixed and re-measured.
* **PASS (run 2, 874c6eb):** steps 1, 2, 3 (all 10 scenarios), 4 (login burst, unit
  limits, graceful SIGTERM restart, ready after 155 ms), 5 (backup, restore drill,
  `check-db` live 0 violations), real reboot (service back, `/readyz` 200 from outside,
  every enabled host service back; on-demand D-Bus services not running is expected).
* Host note (not changed): `systemd-networkd-wait-online` times out (2 min) on every boot,
  delaying network-online services; recorded in ADMIN.md for the host owner.
* Known issue (not fixed): the bench hangs instead of failing when it runs out of file
  descriptors (now bounded by the script's deadline and raised limit).
* Mistakes: `pkill -f target-bench.sh` matched the developer's own SSH command and ended
  it (no harm to the service); kill bench processes by PID.
* Checks before 874c6eb: fmt, workspace Clippy `-D warnings`, tests of app-server,
  media-sfu, media-transport PASS. Owner tasks left: remove `/etc/sudoers.d/90-tp-bench`,
  change the password that was pasted into the chat, the real uplink trial.

## Session log 2026-11-09 — S8 step 7: release and administration (S8 DONE (Windows))

* `deploy/release.ps1`: one command for a release — client + launcher with the version
  baked in, package, per-user installer (≤ 30 MB checked), signing tool, server bundle
  (`install-server.sh` + `git archive` of the commit), optional signed client update
  (client only; manifest verified with the pinned keys), `release.json` (no addresses) and
  `SHA256SUMS` (sha256sum format), self-checked; `-Verify` for a copied release; dirty
  tracked tree refused unless `-AllowDirty`; build inputs only from parameters; own target
  dir `t/r`; `-Report` without paths.
* Server: `publish-update.sh` (files first, manifest by atomic rename, keeps new +
  previous), `target-bench.sh` (S8 steps 1–5 + post-reboot check on the host: own loopback
  server, scratch database `turbo_pancake_bench`, restart only with `ALLOW_RESTART=1`,
  backup + restore drill + live `check-db`, verified-TLS readiness probe via the public
  `ca.pem`). `install-server.sh`: `server.local.env` (administrator settings, never
  rewritten — before, every re-run would have dropped manual settings), default
  `TURBO_PANCAKE_UPDATE_DIR`, installs the new scripts and `ca.pem`, records the archive commit.
* Found and fixed: the client reported the crate version (0.1.0) to the server even in a
  0.1.1 release build; it now reports `TURBO_PANCAKE_BUILD_VERSION`.
* `docs/ADMIN.md`: release, install/upgrade/rollback, configuration table and fixed limits,
  TLS rotation, publishing signed updates and key rotation, backups, monitoring and alerts,
  measured capacity (steps 1–4), target-server procedure. DEPLOY-TLS §5, TESTING.md updated.
* **PASS:** release 0.1.2 from the clean tree `476a9f8` (trial key): installer 13.3 MiB,
  9 files, `-Verify` and `sha256sum -c` PASS, tampering detected (exit 1), replayed
  manifest refused, archive commit matches, client binary identical to the trial build
  (`benchmarks/results/s8-step7-windows-2026-11-09.md`,
  `s8-step7-release-windows-2026-11-09.md`). `publish-update.sh` exercised in Git's bash.
* **PASS:** regression suite 16 / 16 in 11.1 min (`s8-step7-regression-windows-2026-11-09.md`);
  separately fmt, Clippy `-D warnings`, tests **209 passed, 0 failed, 4 ignored, 1
  filtered**, 54 binaries (log `.local/logs/s8-step7-tests.log`).
* Mistake during the session: `turbo-pancake-desktop.exe --version` (no such flag) opened
  the client window on the user's desktop for ≈ 2 min before it was stopped. Do not start
  the GUI client to read its version; read the string from the binary.
* **UNVERIFIED / owner-assisted:** execution of the Linux scripts (only `bash -n`), the
  target-server runs, Authenticode, a real update key. Local branch only; no push or CI claimed.

## Session log 2026-11-09 — S8 step 6: regression suite

* `benchmarks/scripts/regression.ps1`: one command for fmt / Clippy / the headless test
  baseline (real PostgreSQL, real system-audio test filtered), the release build, seven
  short load scenarios with their report verdicts (messenger 100 users, group-load 1 ×
  100, sfu 10 with accounts, sfu-screen publishers / grid / fanout-with-budget with
  accounts and voice, login-burst 100), and the background native trials (tray, one
  instance, layout, S6 chat ↔ call, reconnect; `-Full` adds update / installer / E2E).
  Each item has a timeout and its own log; a failure does not stop the rest; summary
  JSON + Markdown (`-Report` copy has no paths or host names); exit 1 on any failure.
  Documented in `docs/TESTING.md`.
* **PASS:** full run 16 / 16 items in 8.4 min (`benchmarks/results/s8-step6-regression-windows-2026-11-09.md`;
  209 tests passed, every load verdict and native trial PASS).
* Found while running it: `-Only a,b` through `powershell -File` arrives as one string,
  so a run selected **no item** and still exited 0. Fixed: groups are split and
  validated (unknown group → error, exit 1), and the suite exits 1 whenever its verdict
  is not PASS (also with zero items). Cosmetic: summaries without BOM; trial details
  from the trial's verdict line or its boolean checks (`icon=false` in the tray trial is
  a marker, not a check).
* Not in the suite (owner-assisted): real microphone/speakers, screen capture, second
  monitor, keyboard/mouse input, the Linux server; the `-Full` chains were not run in
  this step (last PASS in S7 step 7).
* Checks: covered by the suite's own `checks` items (see report).

## Session log 2026-11-09 — S8 step 5: backup, restore and recovery

* `deploy/linux/backup.sh` (pg_dump custom format via peer auth, `.partial` → checked
  with `pg_restore --list` → renamed, space check, retention 14 days keeping the 3
  newest), `deploy/linux/restore.sh` (new database only, single transaction, optional
  owner, then `check-db`), `turbo-pancake-backup.{service,timer}` (daily 03:30,
  `Persistent`, user postgres) installed by `install-server.sh`.
* `turbo-pancake-app-server check-db` (`integrity.rs`): read-only JSON report, exit 1 on
  a broken invariant (10 checks: gap-free sequences, counters, unique change positions,
  receipts, direct/group membership rules, ≤ 100 members, replies, authors) plus row
  counts and per-table fingerprints.
* Reboot order: the server retries an unreachable database for 120 s at start
  (`database_startup_wait`), the unit never stops restarting (`StartLimitIntervalSec=0`;
  before, 5 quick failures in 10 s would have made systemd give up).
* `docs/BACKUP.md`: what is backed up, schedule, **retention cycle of deleted messages:
  gone from the server's own backups at most 15 days after deletion** (live table files
  until vacuum, WAL minutes, off-site copies must follow the same 14 days), restore
  drill, recovery procedure, reboot behaviour.
* **PASS:** `tests/backup_restore.rs` (real scripts through Git's bash — `bash` on PATH
  is WSL's here, so the test finds bash next to `git.exe`): data through the API →
  backup → retention removed exactly the 2 expired dumps → no `.partial` → a message
  deleted before the backup is not in the dump, one deleted after it is, no plaintext
  password → restore into a new DB, `check-db` ok, refusal to overwrite → all table
  fingerprints equal → a second server on the copy serves the same history to the same
  sessions, login works, the next message is seq 5 → `check-db` exits 1 on a gap.
  `tests/db_outage.rs` extended: start with the database down gives up after the wait
  (error, no hang); with a longer wait the server comes up after PostgreSQL returns.
* Restart/resync after a reboot: covered by the existing `sync.rs` / `messenger.rs`
  restart tests and the native S7 reconnect trial (not re-run).
* **UNVERIFIED / owner-assisted:** timer/service on the Linux host, peer auth, the
  socket URL of `check-db`, a real reboot, dump size/time on real data.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper
  with `-- --skip own_sound_is_excluded`: **209 passed, 0 failed, 4 ignored, 1 filtered**,
  54 binaries, real PostgreSQL (log `.local/logs/s8-step5-tests.log`). Local branch only;
  no push or CI claimed.

## Session log 2026-11-09 — S8 step 4: hardening

* Bounded Argon2id (issue 45, `hashing.rs`): `--hash-concurrency` (default half the CPUs,
  1..=4), `--hash-queue` (64, ≤ 10 s wait), beyond → `503 server busy` + `Retry-After`;
  a saturated server never answers a correct password with `401` (before: a failed
  blocking task read as a wrong password). `login-burst` bench: 200 parallel logins
  +87 MiB private with the bound vs **+874 MiB** with 256 slots (184 hashes at once).
* Database failures → `503` + `Retry-After` instead of `500`: pool timeout
  (`database_acquire_timeout` 3 s), connection failures, SQLSTATE 53 (disk full etc.),
  57P, 08. `/readyz` checks the database (`SELECT 1` ≤ 2 s). Request handlers time out
  after 30 s (`503 request timed out`, transaction rolled back).
* Found and fixed: **slow request headers were never cut off** (`axum::serve` sets no
  hyper timer; a half-sent request stayed open > 45 s). Own HTTP/1.1 loop (`http.rs`) =
  axum's plus `header_read_timeout` (10 s); release probe now closes after 10 s;
  WebSocket/TLS/messenger tests green. TCP/TLS connections capped (`limits::Limited`,
  `--max-tcp-connections` 4096).
* Found and fixed: **the server ignored SIGTERM** (Ctrl+C only), so `systemctl stop` /
  restart killed it without a graceful stop. SIGTERM handled on Unix; shutdown stops
  accepting, lets in-flight requests finish within 10 s, closes the pool. Unit file:
  `KillSignal=SIGTERM`, `TimeoutStopSec=20`, `TasksMax=1024`, `MemoryHigh=1536M`,
  `MemoryMax=2G`. `--database-pool` flag (step 2 finding).
* `crates/pg-test`: `stop()` / `restart()` for an outage test in its own binary.
* **PASS:** `hardening.rs` 7 tests (3 consecutive runs green), `db_outage.rs` (PostgreSQL
  stopped/restarted under the running server: 503, readiness 503, liveness 200, recovery),
  `hashing::tests` 2. Report `benchmarks/results/s8-step4-windows-2026-11-09.md`.
* Dependencies: `hyper`, `hyper-util`, `tower-service` direct deps of the server (already
  in the graph; `Cargo.lock` +3 lines, no new crate).
* **UNVERIFIED / owner-assisted:** SIGTERM and unit limits on the Linux host (`cfg(unix)`
  code is not compiled here; issue 46); a real full disk; desktop client behaviour on
  `503` + `Retry-After` beyond its existing retry logic.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper
  with `-- --skip own_sound_is_excluded`: **208 passed, 0 failed, 4 ignored, 1 filtered**,
  53 binaries, real PostgreSQL (log `.local/logs/s8-step4-tests.log`). The first runs
  failed this step's own new tests twice (a stuck connection outlives `serve` inside a
  test process — the binary exits; a timing-dependent graceful test) — both rewritten
  deterministically before the final run. Local branch only; no push or CI claimed.

## Session log 2026-11-09 — S8 step 3: media load with accounts

* `sfu-screen` / `sfu` gain `--accounts` (`benchmarks/harness/src/call_accounts.rs`):
  registered accounts in one group, `POST /v1/calls` + `join`, `JoinCallMedia` with the
  participation lease, media room from the server. `sfu-screen` also gains `--talkers`
  (voice during the share), `--max-high-egress-mbps` (server budget), the announced share
  bitrate, per-viewer told layer/reason and received main-picture rate, and a `pass`
  verdict (≥ 98 % of the told layer per subscription, voice ≥ 98 %, layers exactly as the
  budget allows). Its private sysinfo CPU probe is replaced by the `GetProcessTimes` one.
* **PASS (loopback, accounts, 3 talkers):** 50 publishers + 2 viewers 27 % of a core;
  grid 50 × 49 previews 66 %, 403 Mbit/s; 1 → 50 high viewers 31 %, 116 Mbit/s; 1 → 50
  at 8 Mbit/s 60 fps 49 %, 436 Mbit/s; 50 × 12 Mbit/s 60–64 %, **647 Mbit/s**, 77 000
  packets/s (server not saturated); voice-only 50 members, 50 talkers 92 %, 122 600
  packets/s. Voice 99.8–100 % in every run.
* **PASS (safe degradation):** budget 40 Mbit/s with 50 viewers: exactly 20 high, 30
  low with reason `ADMISSION` (150 kbit/s main picture), voice 100 %, egress 57 instead of
  116 Mbit/s; publishers with budget 2 Mbit/s: 1 high, 1 low (ADMISSION), 98 previews
  99.5 %, voice 100 %.
* Found: one share is capped at 12 Mbit/s by the client's pacer default
  (`video_pacing_bps`), so the high-bitrate runs measure 12 Mbit/s per viewer; the
  S4 CPU figures were read with the unreliable probe (grid 92 % → 60 % anonymous / 66 %
  with accounts; conclusion unchanged). Report:
  `benchmarks/results/s8-step3-windows-2026-11-09.md`.
* **UNVERIFIED / owner-assisted:** target server CPU and its real 1 Gbit/s uplink; real
  network loss on the path.
* **PASS:** fmt; workspace Clippy `-D warnings` (after one `needless_range_loop` fix in
  `sfu.rs`); workspace tests via the dev/APM wrapper with `-- --skip own_sound_is_excluded`:
  **198 passed, 0 failed, 4 ignored, 1 filtered**, 51 binaries, real PostgreSQL (log
  `.local/logs/s8-step3-tests.log`; the Clippy fix came after it, bench tests re-run green
  and the `sfu --accounts` smoke re-run). Local branch only; no push or CI claimed.

## Session log 2026-11-09 — S8 step 2: groups of 100 under load

* `turbo-pancake-bench group-load` (`benchmarks/harness/src/group_load.rs`): concurrent
  senders in 100-member groups (every tenth send doubled with the same nonce) while the
  creator removes/re-adds members; removed members' send/history probed; live events
  checked against membership windows bracketed by observed sequences; reconnect storm
  (all sockets down, messages posted offline, all reconnect and resync via `/changes`);
  full-history check (gaps, duplicates, accepted-send mismatch, per-sender order).
  Shared code of `messenger.rs` (server start, readiness, HTTP, connection task) reused;
  events now carry conversation / `server_sequence` / `change_seq`.
* Server: `GET /v1/server-stats` (aggregate operator metrics: WebSocket connections, DB
  pool max/size/idle/in use; API.md); tests in `tests/messenger.rs` and
  `tests/signaling.rs` (`db_pool: null` without the messenger).
* **PASS (loopback, dev machine):** 2 × 100: 2000 sends in 2.25 s, 100 removals/re-adds,
  0 missed, 0 delivered while removed, 200/200 refused probes (404), 200/200 same-nonce
  pairs stored once, storm 100 offline messages → 0 missing after resync (reconnect all
  0.085 s, resync all 0.028 s), history 2102 = accepted, 0 gaps/dups. 5 × 100 (500
  accounts): 5000 sends in 4.39 s, 250 removals/re-adds, same checks all 0, storm 0.22 s
  reconnect / 0.06 s resync. Report `benchmarks/results/s8-step2-windows-2026-11-09.md`.
* Found and fixed: the bench's Windows CPU probe (sysinfo) was unreliable (0.5 %–83 % for
  the same run); now `GetProcessTimes`. Step 1 re-run: PASS, hold 0.72 % of a core (was
  reported 0.8 %; unchanged conclusion).
* Found, not changed: the DB pool (16) is saturated by write bursts (~900–1100 sends/s
  into groups of 100; send p50 11 → 39 ms, no loss); ≈ 75 µs server CPU per delivered
  event on Windows loopback, mostly one WebSocket write + flush per frame (batching is a
  candidate if the target-server run needs it). Both are inputs for step 4. Removed
  members get 404 (documented), not 403 as the previous next-task note said.
* **UNVERIFIED / owner-assisted:** the target-server run with its durable database.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper
  with `-- --skip own_sound_is_excluded`: **198 passed, 0 failed, 4 ignored, 1 filtered**,
  51 binaries, real PostgreSQL (log `.local/logs/s8-step2-tests.log`). The first run
  failed this step's own new assertion (test servers use a pool of 8, not 16); the
  assertion now checks the reported values for consistency. Local branch only; no push
  or CI claimed.

## Session log 2026-11-06 — S8 plan and step 1: messenger sessions and presence load

* S8 plan (7 steps) committed in `docs/STAGES.md` as `86fbb7a`.
* Step 1: `turbo-pancake-bench messenger` (`benchmarks/harness/src/messenger.rs`): release
  server + real PostgreSQL (pg-test cluster or `--database-url`), accounts through the
  register API, groups of 100, one signed-in WebSocket per account with heartbeats;
  presence churn, group fan-out, hold, silent clients (heartbeat timeout) and an HTTP
  snapshot check for stale presence. Server flag `--load-test-limits`
  (`TURBO_PANCAKE_LOAD_TEST_LIMITS`): rate limits off, refused on a non-loopback bind
  (checked: exit 1 with `0.0.0.0:0`). Bench gains workspace deps only (`reqwest`,
  `prost`, `turbo-pancake-tls`, `turbo-pancake-pg-test`); `Cargo.lock` +4 lines, no new
  third-party crate.
* **PASS (loopback, dev machine):** 500 users / 5 groups of 100: connect p50 5.5 ms;
  presence to the last of 99 contacts p95 1.5 ms offline / 2.1 ms online, 0 of 3960
  missed; group message to 99 members p99 6.2 ms, 0 of 1980 missed; 30 s hold 0.8 % of a
  core, WS 30.3 MiB (≈ 33 KiB per session), 0 drops; 10 silent clients offline at all 978
  contacts after ≈ 27 s; 0 wrong of 49 000 snapshot presences. 1000 users: PASS, 2.8 %
  CPU, WS 45.3 MiB, 0 wrong of 99 000. Report `benchmarks/results/s8-step1-windows-2026-11-06.md`.
* Found: Argon2id hashing is unbounded in parallel (issue 45, step 4).
* **UNVERIFIED / owner-assisted:** the run on the target server with its real database;
  a mode against an already running remote server is not built.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper
  with `-- --skip own_sound_is_excluded`: **196 passed, 0 failed, 4 ignored, 1 filtered**,
  51 binaries, real PostgreSQL (log `.local/logs/s8-step1-tests.log`). (The S7 step 7 log
  counted 198 because it ran `system_audio` twice; same binaries otherwise.) Local
  branch only; no push or CI claimed.

## Session log 2026-11-06 — S7 step 7: profiles, renderer decision, Windows E2E (S7 DONE (Windows))

* New trials: `s7-profile-trial.ps1` (signed-in client with the chat open, TLS server +
  PostgreSQL, 6 runs per renderer: working set, private bytes, WDDM GPU dedicated/shared
  memory, idle CPU, spawn → first frame, spawn → chat shown), `s7-renderer-video-trial.ps1`
  (viewer cost per renderer while watching a generated 1440p120 / 1080p60 share) and
  `s7-e2e-trial.ps1` (install → register/sign in → chat → call → signed update → rollback →
  uninstall --purge in one chain, isolated user folders, trial-prefixed profiles).
* **PASS (profiles):** software renderer WS p50 **33.8 MiB** (max 44.1), private 11.5 MiB,
  GPU 0; OpenGL WS 72.3 MiB, private 98.3 MiB, GPU 30.1 + 10.7 MiB (fails ≤ 50 MiB, driver
  context). First frame warm p50 115 / 266 ms, first run after build 128 / 275 ms; chat
  shown ≈ 1 ms after the first frame (< 2 s PASS). Installer 13.3 MiB, installed 25.1 MB
  (≤ 30 MB PASS). Idle CPU 0 %. Report `benchmarks/results/s7-step7-windows-2026-11-06.md`,
  raw `s7-profile-windows-2026-11-06.json`.
* **Renderer decision (ADR 0002):** watching a share, software shows the same ≈ 60 fps
  with less CPU (1440p120: 130 % vs 183 % of a core; 1080p60: 70 % vs 120 %) and RAM
  (132 vs 220 MiB WS) — decoded frames are CPU images in both. The client now defaults to
  `winit` + `software` unless `SLINT_BACKEND` is set; background smoke confirms
  `software` by default and `opengl` with `winit-femtovg`.
* **PASS (E2E):** both renderers, every phase (table in the report); 0 foreground
  samples; no trial credentials, uninstall entries or shortcuts left on the real profile.
* Found while writing the E2E: PowerShell's comma binds tighter than `+` (login argument)
  and the sent state is localized ("отправлено"); both fixed in the script, check made strict.
* **UNVERIFIED / owner-assisted:** true cold start; shown fps above 60 (invisible desktop
  ≈ 60 Hz) and UI frame-time p95/p99; items listed in the S7 table.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper:
  **198 passed, 0 failed, 4 ignored**, 52 binaries, real PostgreSQL (log
  `.local/logs/s7-step7-tests.log`). Note: this run did **not** skip the real system-audio
  test (`own_sound_is_excluded_other_processes_are_captured`); it ran and passed, playing
  short test tones on the default output device. Earlier sessions filtered it; future
  baseline runs should add `-- --skip own_sound_is_excluded` to keep the headless
  baseline separate. Local branch only; no push or CI claimed.

## Session log 2026-11-06 — S7 step 6: per-user installer (ADR 0017)

* ADR 0017: own Rust installer `turbo-pancake-setup.exe` (`apps/installer`) with the
  `TPPK` package embedded at compile time (`TURBO_PANCAKE_SETUP_PAYLOAD`, covered by a
  later Authenticode signature); `crates/setup` (layout rules, HKCU uninstall entry,
  Start-menu shortcut via `IShellLinkW`, message boxes, Credential Manager purge);
  `turbo-pancake-update pack`; launcher `--uninstall` from a temporary copy. Deflate via
  `miniz_oxide` 0.8 (already in the graph); lockfile only gains workspace crates.
* Upgrade rules: fresh / upgrade (previous kept, bad flag cleared) / repair / older
  package keeps the newer version; refuses while the version's files are in use; deletes
  only own entries, never a directory without `state.json` + launcher; profile data and
  stored sessions only on "yes"/`--purge`.
* **PASS:** `s7-install-trial.ps1` software + OpenGL with isolated user folders and a
  trial-suffixed HKCU key: fresh install (client started), shortcut start, upgrade,
  repair, older installer, in-use refusal, uninstall keeping data, reinstall + purge; no
  leftovers on the real profile; 0 foreground samples. **Installer 13.3 MiB** (≤ 30 MB
  PASS), installed 25.1 MB. Report: `benchmarks/results/s7-step6-windows-2026-11-06.md`.
* Found: building the installer alone needed NASM for `aws-lc-sys`; the workspace
  `aws-lc-rs` dependency now enables `prebuilt-nasm` (as rustls does).
* **Owner-assisted:** clicking the real message boxes / "Apps & features" uninstall;
  Authenticode and SmartScreen.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper:
  **196 passed, 0 failed, 4 ignored, 1 filtered** (real system-audio test), 51 binaries,
  real PostgreSQL (log `.local/logs/s7-step6-tests.log`). Local branch only; no push or
  CI claimed.

## Session log 2026-11-06 — S7 step 5: signed updates (ADR 0016)

* ADR 0016: Ed25519-signed manifest (envelope over exact bytes), keys pinned at build
  time (`TURBO_PANCAKE_UPDATE_PUBKEYS`), newer-only/expiry/bad-list policy, per-user
  layout `turbo-pancake.exe` + `state.json` + `versions/<v>/` + `staging/`, atomic
  state replace, one-shot trial with self-confirmation and rollback. Crypto from the
  existing `aws-lc-rs`; no new third-party crate (lockfile: three workspace crates).
* New crates: `crates/update`, `apps/launcher` (`turbo-pancake.exe`), `tools/update-tool`
  (`turbo-pancake-update keygen|sign|verify`). Server `GET /v1/update/manifest`,
  `/v1/update/files/{version}/{*path}` with `--update-dir` (API.md). Client: check at
  start and every 6 h, settings-panel status/button, ⚙ badge, restart via the launcher,
  confirmation 4 s after start; build version via `TURBO_PANCAKE_BUILD_VERSION`.
* **PASS:** `s7-update-trial.ps1` software + OpenGL (fresh key, client built as 0.1.0 and
  0.1.1, TLS server): update + restart + confirm (staged 0.8–0.9 s, confirmed 5.7–5.8 s
  after launch); broken 0.1.2 rolled back, marked bad, not re-offered; unaccepted,
  truncated, tampered file, tampered manifest and signed downgrade change nothing; all
  clients exit 0; 0 foreground samples. Report:
  `benchmarks/results/s7-step5-windows-2026-11-06.md`.
* Found: APM C++ objects exceed MAX_PATH in a long target directory; keyed trial builds
  use `t/u`.
* **Owner decisions / owner-assisted:** create and keep the release key (official builds
  set the pinned key; until then updates show "не настроены"); Authenticode; launcher
  self-update (installer, step 6).
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper:
  **189 passed, 0 failed, 4 ignored, 1 filtered** (real system-audio test), 48 binaries,
  real PostgreSQL (log `.local/logs/s7-step5-tests.log`). Local branch only; no push or
  CI claimed.

## Session log 2026-11-06 — S7 step 4: reconnect UX

* One connection banner over the content for both links (`banner.rs` state machine,
  `connection_ui.rs` UI glue, `ConnectionBanner` in `main.slint`): offline with a live
  countdown to the next attempt, reconnecting, call link lost/reconnecting, and a 4 s
  "восстановлена" notice; both links in one line, the worse state colours it. The timer
  runs only while the banner changes with time. The small sidebar status line stays.
* Peers' presence (dots, chat header) is offline while our server link is down: the
  cached "в сети" was a stale claim (found in the snapshot review).
* Unsent input: message and room fields are not touched by status changes; verified
  natively (`--trial-input`, `input_kept=true` on every banner state).
* **PASS:** `s7-reconnect-trial.ps1` software + OpenGL: TLS/WSS server + PostgreSQL killed
  for 8 s and restarted on the same port/data; three release clients on an invisible
  desktop (chat with unsent text; a direct call) show offline → restored (123 / 240 ms
  after the restart), call link reconnecting, no banner before the outage, history
  unchanged (no duplicates), clean exits, 0 foreground samples. Report:
  `benchmarks/results/s7-step4-windows-2026-11-06.md`.
* Defect found by the first native run and fixed: every call start showed "Звонок: связь
  потеряна" (joining reuses the media session whose earlier link was down). A drop is a
  loss only after that call's media connected once; regression in `banner::tests`.
* **UNVERIFIED / owner-assisted:** "Звонок восстановлен" after a media-only drop with the
  server up in a native run (unit + existing same-lease session test only; a server
  restart ends live calls by ADR 0015); real network loss, sleep/wake.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper:
  **168 passed, 0 failed, 4 ignored, 1 filtered** (real system-audio test, as before),
  42 binaries, real PostgreSQL (log `.local/logs/s7-step4-tests.log`). No dependency or
  `Cargo.lock` change. Local branch only; no push or CI claimed.

## Session log 2026-11-05 — S7 step 3: responsive layout and scaling

* Narrow window (< 860 px logical): the sidebar collapses behind a rail button (≡/×) and
  closes when a conversation or the call is chosen; the call view shows one panel at a
  time ("Звонок" / "Экран" tabs). The mute/NS/AEC row wraps (`FlexboxLayout`).
* Interface scale 100–200 % (settings panel, `ui_scale` in the profile's settings file):
  `ui_scale.rs` multiplies it by the system DPI and sets `SLINT_SCALE_FACTOR` before the
  first window and before any thread; applies at the next start. An existing
  `SLINT_SCALE_FACTOR` wins (trials). Limitation: with a user scale the factor does not
  follow per-monitor DPI changes. `windows` feature `Win32_UI_HiDpi`; `Cargo.lock`
  unchanged. Snapshot flags `--window-size`, `--open-settings`, `--sidebar-open`,
  `--call-tab`.
* Visual review of the snapshots found and fixed: clipped call view in narrow windows,
  the DSP row cut at the panel's max width (also at 100 % on wide windows), a missing
  ☰ glyph, a width↔layout binding loop warning, the stale "S5" build label. The first
  full test run then failed the settings round trip: `ui_scale` was not written to the
  file (the chosen scale would be lost on restart); fixed before the final run.
* **PASS:** `s7-layout-trial.ps1` software + OpenGL, 10 cases each; tray and instance
  trials re-run green. Report: `benchmarks/results/s7-step3-windows-2026-11-05.md`.
* **UNVERIFIED / owner-assisted:** keyboard tab/focus order; moving between monitors
  with different scales. The S6 native chat trial was not re-run for this UI change
  (chat panel untouched apart from the sidebar width binding).
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper:
  **162 passed, 0 failed, 4 ignored, 1 filtered**, 42 binaries, real PostgreSQL (log
  `.local/logs/s7-step3-tests.log`). Local branch only; no push or CI claimed.

## Session log 2026-11-05 — S7 step 2: one client per profile

* `apps/desktop/src/instance.rs`: named mutex `Local\turbo-pancake-<profile>`; a later
  launch finds the running client's tray window (title names the profile), allows it
  the foreground and posts the tray "open" message, then exits
  (`TURBO_PANCAKE_SINGLE_INSTANCE forwarded=…`); waits up to 3 s for a client that is
  still starting. Check runs before any window/session is created.
* Scripted runs (`--smoke-exit-after-ms`) are unguarded unless `--single-instance`;
  `--multi-instance` disables it. Older multi-client trial scripts are unchanged.
  `--trial-close-after-ms` hides the window for trials. `windows` feature
  `Win32_System_Threading` added; `Cargo.lock` unchanged.
* **PASS:** `s7-instance-trial.ps1` software + OpenGL (4 clients on one invisible
  desktop: hand-over in 0.1 s without a window, A restored, same-profile scripted and
  other-profile clients unaffected, 0 foreground samples, all exit 0); tray trial and
  startup smoke regressions. Report: `benchmarks/results/s7-step2-windows-2026-11-05.md`.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper:
  **161 passed, 0 failed, 4 ignored, 1 filtered**, 42 binaries, real PostgreSQL (log
  `.local/logs/s7-step2-tests.log`). Local branch only; no push or CI claimed.

## Session log 2026-11-05 — S7 plan and step 1: tray and window lifecycle

* Owner asked to continue with the next step: S7 authorized. Plan (7 steps) committed
  in `docs/STAGES.md` as `793d84c`.
* Step 1: Win32 tray icon (`apps/desktop/src/tray.rs`, `cfg(windows)`, stub elsewhere),
  per-profile settings file (`app_settings.rs`), ⚙ panel with "Сворачивать в трей" and
  "Выйти из приложения", theme persisted and restored. Closing hides to the tray only
  while the icon is shown (else exits). The event loop now runs until an explicit quit
  (`run_event_loop_until_quit`); the existing cleanup then releases media/messenger.
  Smoke runs without `--trial-tray` add no icon, so older trial scripts are unchanged.
  No dependency added (only `windows` 0.62 features); `Cargo.lock` unchanged.
* **PASS:** fmt; workspace Clippy `-D warnings`; workspace tests via the dev/APM wrapper:
  **158 passed, 0 failed, 4 ignored, 1 filtered**, 42 binaries, real PostgreSQL (log
  `.local/logs/s7-step1-tests.log`). Filtered = real system-audio test, as before.
* **PASS:** `s7-tray-trial.ps1` software + OpenGL on the invisible desktop (hidden →
  restored → exit, 0 foreground samples); ignored real-icon test run once (`shown=true`);
  release startup smoke both renderers. Report:
  `benchmarks/results/s7-step1-windows-2026-11-05.md`. The trial first exposed that
  winit's message window is always `WS_VISIBLE` (issue 43); the check now counts only
  app windows.
* **UNVERIFIED / owner-assisted:** clicking the real icon and its real menu. Local
  branch only; no push or CI claimed.

## Acceptance checks — S8 (DONE (Windows) 2026-11-09; target-server rows owner-assisted)

| Criterion / slice | Status | Evidence / remaining work |
|---|---|---|
| 500 WebSocket sessions with presence (loopback, dev machine) | PASS (step 1) | `messenger-500u-…1793986102.json`, 1000-user run as headroom; `s8-step1-windows-2026-11-06.md` |
| 500 sessions on the target server, real PostgreSQL | PASS (2026-11-09, run 2; 1000 too) | `s8-target-server-2026-11-09.md`; loopback on the host |
| Group of 100 under concurrent writes, membership changes, reconnect storm | PASS (step 2, loopback) | `group-load-2x100-…1794228692.json`, `group-load-5x100-…1794228706.json`; `s8-step2-windows-2026-11-09.md` |
| Groups of 100 on the target server, real PostgreSQL | PASS (2 × 100, 5 × 100) | `s8-target-server-2026-11-09.md` |
| 50 publishers / 50 previews, 1 → 50 high viewers with accounts; safe degradation | PASS (step 3, loopback) | `sfu-screen-*-accounts*` and `sfu-50m-accounts-…` reports; `s8-step3-windows-2026-11-09.md` |
| Media load on the target server (CPU) | PASS after fix 874c6eb (run 1 FAIL: grid voice 72 %, kernel UDP drops) | `s8-target-server-2026-11-09.md` |
| Real uplink with remote clients | UNVERIFIED (owner-assisted) | ADMIN.md §9; set `MAX_HIGH_EGRESS_MBPS` from it |
| Hardening (hash concurrency, limits, DB outage, disk full, shutdown) | PASS (step 4; Linux SIGTERM/unit limits and a real full disk owner-assisted) | `tests/{hardening,db_outage}.rs`, `login-burst-*` reports; `s8-step4-windows-2026-11-09.md` |
| Backup / verified restore / recovery after reboot | PASS (step 5, dev machine; timer, real reboot and drill on the server owner-assisted) | `tests/backup_restore.rs`, `tests/db_outage.rs`; `docs/BACKUP.md` |
| Regression suite | PASS (step 6: 16 / 16 items; `-Full` chains not re-run) | `benchmarks/scripts/regression.ps1`, `s8-step6-regression-windows-2026-11-09.md` |
| Regression suite before the release commit | PASS (16 / 16, 11.1 min) | `s8-step7-regression-windows-2026-11-09.md` |
| Release package with checksums | PASS (step 7: installer 13.3 MiB, SHA256SUMS verified, tampering detected) | `deploy/release.ps1`, `s8-step7-windows-2026-11-09.md`, `s8-step7-release-windows-2026-11-09.md` |
| Administration guide (install, config, TLS, updates, backups, monitoring, limits, upgrade) | PASS (step 7) | `docs/ADMIN.md` |
| Target-server procedure for steps 1–5 | PASS (executed on the target server: steps 1–5, SIGTERM/unit limits, backup drill, real reboot) | `deploy/linux/target-bench.sh`, `s8-target-server-2026-11-09.md` |
| No blocking auth / data-loss / AV-loop defects | PASS on Windows (security negatives, backup/restore, own-sound exclusion tests from S3–S8; no open blocking issue) | test suite, known issues list |

## Acceptance checks — S7 (DONE (Windows) 2026-11-06; owner-assisted rows below)

| Criterion / slice | Status | Evidence / remaining work |
|---|---|---|
| Tray: close does not exit when tray mode is on; explicit exit quits and frees resources | PASS (step 1; real-icon click owner-assisted) | `s7-tray-trial.ps1` both renderers, `tray::tests`, real icon ignored test |
| One client per profile; a second launch restores the running window | PASS (step 2; foreground hand-over on the user's desktop owner-assisted) | `s7-instance-trial.ps1` both renderers, `instance::tests`, `tray::tests` |
| Light/dark theme persisted | PASS (unit + 35 offscreen states reviewed for 1.0.0) | `app_settings::tests`; dark/light, compact, 150% and Slint attribution snapshots |
| Responsive layout, HiDPI, interface scale | PASS (step 3; own-window snapshots, both renderers) | `s7-layout-trial.ps1` (10 cases: sizes 700×480–1920×1080, factors 1–2, setting path), visual review, `ui_scale`/`app_settings` tests |
| Keyboard tab/focus order of basic controls | UNVERIFIED (owner-assisted) | no input injection allowed here; Slint has no public focus query |
| Reconnect UX, unsaved input kept | PASS (step 4; real network loss and native media-only call recovery owner-assisted) | `s7-reconnect-trial.ps1` both renderers (server killed/restarted), `banner::tests`, `view::tests` |
| Signed atomic updates with rollback | PASS (step 5; release key and Authenticode are owner tasks) | `s7-update-trial.ps1` both renderers, `crates/update` tests, server `tests/update.rs` |
| Installer, size ≤ 30 MB, signing | PASS (step 6: installer 13.3 MiB; Slint attribution added for 1.0.0; Authenticode owner-assisted) | `s7-install-trial.ps1` both renderers, `crates/setup` and `package` tests |
| Windows E2E: install → sign in → chat → call → update → rollback → uninstall | PASS (step 7, both renderers) | `s7-e2e-trial.ps1`, `benchmarks/results/s7-step7-windows-2026-11-06.md` |
| Idle RAM ≤ 50 MiB (signed in, chat open) | PASS with the default software renderer (WS p50 33.8 MiB, private 11.5 MiB); OpenGL 72.3 MiB FAIL, therefore not the default (ADR 0002) | `s7-profile-trial.ps1`, `s7-profile-windows-2026-11-06.json` |
| Startup < 2 s | PASS (warm 115 ms software / 266 ms OpenGL; first run after build 128 / 275 ms); true cold start UNVERIFIED (manual) | same |
| Installer ≤ 30 MB | PASS (13.3 MiB) | steps 6–7 |
| Renderer decision, video viewing cost | PASS (software default; 1440p120/1080p60 shown ≈ 60 fps; > 60 fps display and frame-time percentiles UNVERIFIED, owner-assisted ≥ 120 Hz monitor) | `s7-renderer-video-trial.ps1`, ADR 0002 |

## Session log 2026-11-05 — S6 step 6: acceptance complete

* **PASS:** fmt; workspace Clippy `-D warnings`; final workspace tests via the local
  dev/APM wrapper: **154 passed, 0 failed, 3 ignored, 1 filtered**, 42 test/doc-test
  binaries. PostgreSQL required and used; no skip-PG. The real system-audio playback
  test is explicitly filtered, as in the baseline, not counted as passed.
* **PASS:** release client/server build. **PASS:** separate software and OpenGL native
  runs through `s6-trial.ps1`, each using its own PostgreSQL/private CA and seven real
  Windows client processes across group, direct accept/leave, and direct decline
  scenarios. TLS/WSS, real SFU, simulated audio. Native windows and clean exits for
  every process; no test process observed in foreground, no desktop switching/input.
  All draft switches and message histories passed; sampled decode errors = 0.
* Visually inspected only own-renderer snapshots: creator controls, member-only view,
  group/direct history and retained draft; OpenGL member view checked too. No user
  desktop/screen capture, microphone, real output device or interactive QA.
* First native run exposed a real race: a queued old Open snapshot replaced the local
  draft while SaveDraft did not publish its new value. Fixed Service publication,
  added regression evidence and repeated native passes. A direct-trial harness
  failure came from profile names exceeding the pre-existing 32-character CLI limit;
  shortened them and repeated both backends. Only final passes certify acceptance.
* Preserved historical author labels after membership removal: additive protobuf
  `ChatMessage.author_display_name` field 12 and SQLite migration 3, with fresh-cache
  history/reply fallback. Old group cursors refresh; cached bodies/pending operations
  survive. Server migration history remains unchanged. A native queue lint exception
  documents why frames stay inline (bounded queue, no per-media-packet allocation).
* Added real supervisor timeout/authentication/revoked-reservation coverage. Earlier
  steps cover 100 members, creator rights, offline membership gaps, session ownership,
  stale devices, blocks, removal, media reconnect/revoke/release and restart/history.
* Sanitized evidence: `benchmarks/results/s6-windows-2026-11-05.md`. Raw logs, renderer
  snapshots, test databases/CA and credentials stay ignored under the workspace;
  synthetic test credentials cleaned up. Local logs: `s6-final-tests.log`,
  `s6-release.log`, `s6-native-{software,opengl}.log` under `.local/logs`.
* **Owner-assisted, separate:** real audio/by-ear, interactive navigation/visual QA
  and two machines. Not claimed as verified; ADR 0012 permits proceeding with these
  recorded. S7 was not started. All changes remain local; no push or CI claimed.

## Session log 2026-11-05 — S6 step 5: native group/call controls (780ae1e)

* Added native group creation, member/settings panel with creator-only add/remove/
  rename; call controls in conversations, incoming accept/decline, active call view,
  explicit leave/cancel and independent chat selection. Media receives credentials
  directly from the worker; tokens never enter Slint models or diagnostic logs.
* Fixed UI-local draft freshness when moving chat → call → chat; returning restores
  text/reply, and editing the current message survives switching to the call view.
* Added simulated-audio and scripted normal-callback trial options and an own-window
  renderer snapshot (no desktop/screen capture), for step 6's invisible-desktop trial.
* **PASS:** fmt, workspace Clippy, workspace baseline **153 passed, 0 failed**,
  3 ignored, real system-audio test explicitly filtered. Log:
  `.local/logs/s6-step5-tests.log`. Final scripted auto-join ordering fix also passed
  fmt/Clippy; native execution is the next check, not yet a PASS claim.
* S6 remains IN_PROGRESS until release build and native acceptance evidence below.

## Session log 2026-11-05 — S6 step 4: authenticated media and recovery (a6389b1)

* Added typed call HTTP methods and Service commands/snapshots/events. A successful
  call operation supplies the account token and participation lease to the media
  Session; it reauthenticates, attaches with JoinCallMedia and reconnects with the same
  lease. Explicit leave, failed authorization and shutdown clean up participation.
* **PASS:** fmt, workspace Clippy `-D warnings`, workspace baseline **153 passed,
  0 failed**, 3 ignored, real system-audio test separately filtered; real PostgreSQL.
  Log: `.local/logs/s6-step4-tests.log` (ignored).
* New desktop Session/SFU integration: real authenticated WebSockets, tunneled media,
  simulated bidirectional audio, account display names, second-device takeover and
  old-device resource release, stale leave, same-lease reconnect with fresh media,
  session revocation, final leave, unchanged chat history and server restart. New
  Service test covers direct invitation/accept, switching to a group, leave and chat
  continuity. No native-window or real-audio acceptance claimed yet.
* Added only the existing pg-test workspace crate as a desktop test dependency;
  lockfile changes by one dependency entry, with no version updates.
* Next is step 5: wire the native group and call controls, then background acceptance.

## Session log 2026-11-05 — S6 step 3: account-bound call control (4493d0a)

* ADR 0015: ephemeral live call state, conversation/account ownership, session-bound
  participation UUID, revisions, reconnect grace and bounded reservations. Added
  authenticated HTTP create/join/leave/decline/list and typed lifecycle events.
* Joining on another device evicts the old hub/SFU peer. Stale leave cannot end the
  new participation; stale attachment/media cannot restore it. Direct calls enforce
  blocks/busy; removal/block terminates participation. Anonymous rooms cannot use the
  reserved call namespace; authenticated accounts cannot join arbitrary rooms.
* Membership removal and lifecycle operations share a control lock. A supervisor
  expires abandoned leases/invitations and revoked sessions. Restart ends live calls.
* **PASS:** fmt, workspace Clippy, workspace baseline **151 passed, 0 failed**
  (3 ignored, real system-audio test filtered separately), real PostgreSQL. Log:
  `.local/logs/s6-step3-tests.log`. Two new server tests cover device races/stale leave,
  blocks/removal, busy/decline/restart, invalid media attachment and preserved history;
  protobuf contract numbers pinned. Native/media-client integration remains step 4.
* Files: server calls/control hooks and tests, protobuf contracts, ADR/API/STAGES/state.
  All commits remain local. S6 is IN_PROGRESS; do not treat this as native acceptance.

## Session log 2026-11-05 — S6 step 2: group client core

* Added typed group HTTP methods, Service create/rename/add/remove commands, group kind,
  creator controls and member snapshots in conversation views. A group is no longer
  treated as a direct conversation with an arbitrary first peer.
* Authoritative removal clears cached history/members, drafts and queued operations;
  closes the open chat/composer through a typed `Closed` update. Stale events cannot
  recreate access. Concurrent removal during history/receipt refresh resyncs metadata
  instead of treating the account as signed out. The desktop handles the close event;
  creation/settings UI is still step 5, not implemented in this step.
* Found and covered an additional offline case: removal followed by re-add before
  reconnect leaves the same conversation id in the list. Added
  `Member.membership_revision` (protobuf field 5), PostgreSQL migration
  `0002_membership_revision.sql`, and SQLite migration 2. Re-add increments this number;
  the client discards old pending sends/drafts, closes the stale composer, resets its
  message cursor and reloads the same server history. Existing migrations are intact.
* **PASS:** fmt; workspace Clippy `-D warnings`; final workspace tests through the local
  dev/APM wrapper: **148 passed, 0 failed, 3 ignored, 1 filtered**, 42 test/doc-test
  binaries, real PostgreSQL. Log: `.local/logs/s6-step2-final-tests.log` (ignored).
  Real system-audio playback test explicitly excluded as in the baseline; no GUI,
  microphone, audio playback or capture trial was performed.
* Evidence: `group_services_sync_members_rights_removal_and_offline_rename` (three real
  Services/SQLite/WebSockets),
  `group_offline_removal_purges_pending_and_stale_events_cannot_restore_access`
  (including entirely missed remove/re-add), populated S5-cache migration unit test,
  and pinned membership-revision wire field. Server's 100-member tests remain green.
* Files: messenger-client API/cache/engine/service and sync tests; desktop close-event
  handler; additive server membership revision and migration; protocol contract/docs.
* **UNVERIFIED / not implemented:** account/conversation-bound calls and authorization,
  account-wide device ownership, group creation/settings UI, native chat/call acceptance.
  Existing anonymous-room behavior is unchanged and is not evidence for those items.
  The branch remains local. No remote publishing or CI run claimed.

## Acceptance checks — S6 (DONE, Windows; real audio/two machines owner-assisted)

| Criterion / slice | Status | Evidence / remaining work |
|---|---|---|
| 100-member group server integration | PASS (headless) | 100 authenticated accounts/WebSockets; ordered history/receipts, creator rights, capacity race, removal/re-add and restart in server messenger tests |
| Client group synchronization and permission changes | PASS (headless) | Service/engine sync tests and S5 → S6 cache migration; offline membership-gap protection |
| Account-bound calls, block enforcement, one call across devices | PASS (headless) | Server device races/stale operations and desktop authenticated Session/SFU integration; revoke, reconnect, block/removal and history |
| Native group controls and chat ↔ call flow | PASS (software + OpenGL; simulated audio) | Real release clients on invisible desktop: 3-member group, direct accept/leave, direct decline, preserved history/drafts, clean exits; sanitized report in benchmarks/results/s6-windows-2026-11-05.md |

## Session log 2026-11-05 — S6 step 1: groups on the server

* Plan committed as `32a15e4`. Implemented protobuf requests and HTTP group creation,
  rename, add by username, remove, creator-only rights, atomic capacity checks and
  conversation invalidations including removed accounts. Reuses the existing schema;
  no previous migration, dependency or lockfile changed.
* Membership changes serialize with message writes/receipts on the conversation row.
  Writes recheck access after locking, so an already-started send cannot commit after
  removal. Re-add retains history and receipt cursors; direct blocks keep their
  existing privacy rules and do not disable shared-group messages.
* **PASS:** fmt check; workspace Clippy with `-D warnings`; workspace tests through
  the local dev/APM wrapper: **145 passed, 0 failed, 3 ignored, 1 filtered**, 42 test/
  doc-test binaries, real PostgreSQL. Log: `.local/logs/s6-step1-tests.log` (ignored).
  The explicitly filtered test plays real system audio; it was not re-run. The final
  unknown-member notification guard additionally passed server Clippy and all 13
  messenger integration tests. The first sandbox build failed to canonicalize the
  existing migration path (OS access denied); the same wrapper outside that sandbox
  compiled and ran successfully. No source workaround for the environment failure.
* New evidence: `group_100_members_fanout_capacity_permissions_and_restart` (100 real
  accounts/WebSockets, delivery/history/receipts, capacity race, rights, remove/re-add,
  restart), `group_validation_authentication_and_atomic_creation`, and deterministic
  `group_removal_wins_against_a_message_waiting_for_the_row_lock`; protobuf contract
  and Unicode title limit test. Documented in API and TESTING.
* Files: `apps/app-server/src/{groups,chat,lib}.rs`, server messenger tests,
  `proto/turbo_pancake/v1/api.proto`, protocol validation/contract tests, and docs.
* **UNVERIFIED:** group client commands/UI, authenticated conversation-bound calls,
  one participation across devices and native chat/call acceptance. Existing anonymous
  media tests passed but do not certify S6 call authorization. No GUI or real-device
  trial in this step. Local branch only; no push/remote CI claimed.

## Session log 2026-11-05 — S6 plan

* Read project guidance, private owner specification, onboarding, stage/state journals
  and relevant signaling, media, Windows, account and TLS ADRs before changes.
* Confirmed clean working tree on `codex/windows-environment`, starting at `5516e50`.
* Added six concrete S6 steps in STAGES, from group server contracts through Windows
  acceptance. No code changed in this planning commit; baseline evidence below is
  unchanged. S6 acceptance (100-member integration and native chat/call flow) remains
  **UNVERIFIED**. The branch remains local; no push or CI claimed.

## Session log 2026-11-05 — Windows environment baseline

* Cloned the complete repository history at `58021ec` and created the dedicated
  `codex/windows-environment` branch. The existing application, Cargo manifests,
  lockfile, protocol, and migrations are unchanged. The owner's current task is
  environment preparation; S6 feature implementation has not started.
* Installed the pinned Rust 1.99.1 with rustfmt, clippy, and llvm-tools. Configured
  MSVC 2022, portable LLVM 23.1.4, meson 1.12.1, ninja 1.13.2, and PostgreSQL 17.11.
  LLVM archive SHA-256 matched its official release digest. Machine paths and logs
  live in ignored local configuration; the tools/build output stay in the workspace.
* Added Codex guidance (`AGENTS.md`), ignore rules for the private specification and
  local tools/build output, and the explicit `TURBO_PANCAKE_LLVM` option in
  `apm-env.ps1`. A missing explicit LLVM path fails clearly instead of silently
  selecting a different compiler. Documented the environment-variable ordering in
  `docs/ONBOARDING.md` and linked onboarding from `README.md`.
* **PASS:** `cargo fmt --all -- --check`;
  `cargo clippy --workspace --all-targets --locked -- -D warnings` via the APM wrapper.
* **PASS (background baseline):** `cargo test --workspace --locked --no-fail-fast --
  --skip own_sound_is_excluded_other_processes_are_captured` via the APM wrapper:
  **141 passed, 0 failed, 3 ignored, 1 filtered**, 42 test/doc-test binaries.
  Real temporary PostgreSQL clusters were used; no `TURBO_PANCAKE_SKIP_PG`.
  This includes messenger auth/security, sync/restart, TLS, headless desktop
  sessions, DSP, SFU/transport, and video tests.
* **Not run:** the system-audio exclusion test (explicitly filtered to avoid playing
  sound during background verification), its two normally ignored tone helpers,
  and the normally ignored real secondary-monitor capture test. Existing
  owner-assisted checks stay pending; this baseline does not re-certify hardware
  performance or real-device acceptance.
* **PASS (debug startup smoke):** the native client ran on a separate, non-visible
  Windows desktop without switching the user's desktop or injecting input. Native
  window observed; software first-frame marker at 294 ms; clean exit, code 0.
  This is a startup check, not interactive visual acceptance.
* **PASS:** `cargo build --release --locked -p turbo-pancake-desktop
  -p turbo-pancake-app-server` via the APM wrapper. Both Windows executables built.
* **PASS (release startup smoke, isolated non-visible desktop):** both software and
  OpenGL renderers created a native window, emitted first-frame and clean-exit
  markers, and exited with code 0. First-frame markers: 20 ms (software), 140 ms
  (OpenGL); single startup checks, not a cold-start benchmark. No real microphone,
  screen capture, input injection, or desktop switching was involved.
  Logs: `.local/logs/{fmt,clippy,test,release}.log`, `test-summary.json`, and
  `desktop-smoke-release-{software,femtovg}.log` (all ignored, machine-local).
* Exact next feature task is unchanged: write the S6 plan in `docs/STAGES.md`,
  then implement groups and account/conversation-bound calls on Windows as listed
  in "Exact next task" below.

## Environment (dev machine, Windows)

* Windows 11 Pro 10.0.28000, AMD Ryzen 5 5500 (12 threads), 32 GB RAM,
  **NVIDIA RTX 2060 SUPER** (driver 617.14) — *not* the spec's RTX 4070 Super test machine.
* Toolchain: **rustc/cargo 1.99.1** (pinned in `rust-toolchain.toml`, installed by rustup into
  `%USERPROFILE%\.cargo`; PATH `$HOME/.cargo/bin`), MSVC 14.44 (VS 2022 Community),
  Windows SDK 10.0.28000. No system protoc (protox), no cmake/NASM needed (aws-lc-rs builds).
* Machine-local setup (build directory, test display, container engine, GitHub access) is
  kept in the untracked `CLAUDE.local.md`; Linux/macOS are verified through GitHub Actions.

## Implemented and verified

| Component | Path | Verified by |
|---|---|---|
| Cargo workspace, profiles, lints | `Cargo.toml`, `rust-toolchain.toml` | fmt/clippy/test clean on 3 OS |
| CI: Windows / Ubuntu / macOS arm64 — fmt, clippy -D warnings, tests, release build, desktop window smoke (macOS GUI session, Linux Xvfb), signaling bench smoke, `cargo audit` | `.github/workflows/ci.yml` | run 41364362270: all jobs success |
| Protocol v1 schema + Rust types + validation + limits | `proto/turbo_pancake/v1/signaling.proto`, `crates/protocol` | 2 unit + 7 contract tests |
| Signaling server: `/healthz`, `/readyz`, `/v1/version`, `/v1/signal` (hello, rooms, SDP/ICE relay, heartbeat eviction, bounded queues, connection limit, 64 KiB frames, 8 KiB WS buffers) | `apps/app-server` | 13 integration tests over real TCP/WS |
| Desktop native window (Slint 1.18.1, winit, FemtoVG/OpenGL + software), Discord-like empty shell, dark/light toggle, smoke mode, `--window-pos`, `--no-activate` | `apps/desktop` | Windows: bench + `window-check.ps1` + visual screenshot; Linux/macOS: CI smoke |
| str0m WebRTC spike, **aws-lc-rs** crypto: ICE+DTLS+SRTP+data channel over real loopback UDP, SDP via protobuf | `crates/media-transport` | `loopback_spike` on 3 OS (Windows: handshake 27 ms, 100/100 RTP) |
| Benchmark harness (startup + memory, signaling latency + idle connections), child stderr/exit diagnostics | `benchmarks/harness` | JSON reports in `benchmarks/results/`, CI artifacts `bench-<os>` |
| Audio device probe (cpal) | `tools/media-probe` | Windows report in `benchmarks/results/` |
| **Screen capture + encode probe** (S3 step 1): `list` (monitors with refresh rate, hardware H.264/HEVC/AV1 encoder/decoder MFTs, adapter); `run` — Windows.Graphics.Capture monitor item → own D3D11 copy (newest frame wins) → D3D11 video processor BGRA→NV12 + scale → hardware H.264 MFT (async, low latency, CBR, GOP), fixed-rate pacing; JSON with capture/encoded FPS, latency percentiles, bitrate, CPU; `--pattern` draws a moving test pattern in a window that never activates | `tools/screen-probe` | Windows reports in `benchmarks/results/screen-probe-windows-*.json`; foreground sampling 0 of 112; macOS/Linux print UNVERIFIED |
| **Voice pipeline** (S1): cpal capture/playback on lock-free `rtrb` rings with xrun/failure counters, device listing/selection by id, rubato FFT resampler (any rate ↔ 48 kHz), Opus 48 kHz mono 20 ms (libopus 1.6.1 static, FEC/DTX/complexity/bitrate at runtime), adaptive jitter buffer with FEC→PLC, `VoiceSender` (mute = encoded silence, peak level) / `VoiceReceiver` (per-peer volume, stats) | `crates/media-audio` | 11 unit + 2 impairment tests (3 OS in CI); `examples/device_check` on real Windows devices; `examples/codec_cost` |
| **Call driver** (S1): one thread per call, `UdpPeer` (non-blocking socket, ≤ 1 ms idle sleep), RTP-mode Opus track, extended seq/SRTP ROC, SDP offer/answer + candidate commands, states incl. Reconnecting (ICE + 3 s silence), stats (RTT, loss, loop gap), test wire loss | `crates/media-transport/src/{lib,call}.rs` | 1 unit + 3 UDP tests (`tests/call.rs`) + 2-client test (`tests/voice_call.rs`) |
| **Voice DSP** (S1): WebRTC APM 2.1.0 (vendored patched sys crate), NS + AEC3 (+HPF, optional AGC2) on the capture path, mix as render reference, live config; feature `apm` | `crates/media-audio/src/dsp.rs`, `third_party/webrtc-audio-processing-sys/` | 3 unit + 2 engine tests; CI job `apm` |
| **Audio engine** (S1): worker thread owning both streams, mic → `VoiceSender` → bounded outgoing channel; non-blocking `PacketSink` → per-peer `VoiceReceiver` (≤ 100 peers) → 48 kHz mix → output resample, speaker-paced playout with 40 ms prefill (wall clock without speaker), bounded command channel (mute, device switch, per-peer volume, remove peer, encoder config), status snapshot every 50 ms, failed stream → reopen selected → default → retry 1 s; `SimIo` simulated devices | `crates/media-audio/src/{engine,sim}.rs` | 5 integration tests `tests/engine.rs`; `examples/engine_check` on real Windows devices |
| **Desktop session + voice room** (S1): `Session` thread (Tokio current-thread) — `/v1/signal` hello/join/leave/relay/ping, reconnect with backoff 0.5→5 s and rejoin; engine (APM on by default) started on join, `CallDriver` per remote (later joiner offers), restart after `Failed`, `PeerLeft` ends the call, leave releases everything; Slint panel (room id, join/leave, mute, NS/AEC, input/output pickers, remote volume, mic level, state + RTT/loss/jitter stats); CLI `--server --name --room --mute --remote-volume --call-log --test-send-loss` | `apps/desktop/src/{lib,session,view,main}.rs`, `ui/main.slint` | 1 unit + 2 integration tests (`tests/session.rs`, real app-server + WS + UDP, simulated devices); `benchmarks/scripts/voice-trial.ps1` with real devices |
| **Per-member audio** (S2): SFU assigns an SSRC per member session and forwards every member to every other member (no transcoding, no renegotiation); `TrackPublished`/`TrackUnpublished`; client `CallDriver::expect_source`, engine peer per SSRC | `crates/media-sfu`, `proto/…/signaling.proto`, `crates/media-transport/src/call.rs`, `apps/desktop/src/session.rs` | `tests/session.rs::three_members_each_hear_both_others`, contract test, ADR 0008 |
| **Group call client** (S2 step 3): member list (peer id → SSRC → engine stream) with a speaking indicator and a volume slider per member (`Command::SetMemberVolume`, on top of the call volume); voice activation with an adjustable threshold (`Command::SetVoiceGate`, dBFS, 300 ms hangover; the sequence number pauses, the RTP timestamp runs on); own speaking indicator and a dB microphone meter with the threshold mark; jitter buffer measures transit by RTP timestamp and starts a talkspurt after a pause instead of discarding it as late | `crates/media-audio/src/{pipeline,jitter,engine}.rs`, `apps/desktop/src/{session,view,main}.rs`, `apps/desktop/ui/main.slint` | unit tests `pipeline::tests::*`, `jitter::tests::{talkspurt_*,short_pause_*}`, `tests/engine.rs::voice_activation_pauses_sending_and_drives_the_indicators`, `tests/session.rs::speaking_indicators_member_volume_and_voice_activation` |
| **H.264 encode/decode library** (S3 step 3): `H264Encoder` — first working hardware encoder MFT (async, event-driven), else the OS software encoder MFT (sync); low latency, CBR, GOP, no B-frames where accepted; input D3D11 NV12 texture (zero-copy when the MFT takes the device) or NV12 bytes; `ready()` instead of queues (caller drops the frame), `request_keyframe`, `set_bitrate`, `drain`; Annex B output. `H264Decoder` — Microsoft H.264 decoder MFT with the D3D11 manager (DXVA), low latency, output read back through a staging copy into tight NV12 | `crates/media-video` | `tests/loopback.rs`: 90-frame round trip on hardware and on the software encoder (all frames, order, forced keyframe, luma PSNR ≥ 52 dB), hardware 1080p60 real-time run; macOS/Linux `Unsupported` |
| **Screen share end to end** (S3): protocol `ScreenShare` / `SubscribeScreen` / `ScreenShareState`, `TrackPublished.kind` (AUDIO/SCREEN/SCREEN_AUDIO) + `rtx_ssrc`; SFU with three m-lines per session (voice, H.264 video, share audio), share audio/video forwarded only to subscribers of an announced share, NACK/RTX on each leg, viewer PLI → sharer; `CallDriver` video m-line with H.264 packetization, paced sending (12 Mbit/s token bucket), `FrameAssembler` (waits ≤ 250 ms for RTX, then skips to a keyframe and asks for one), `KeyframeRequester`; 4 MiB UDP socket buffers | `proto/…/signaling.proto`, `crates/media-sfu`, `crates/media-transport/src/{call,video}.rs`, `apps/app-server/src/signaling.rs` | contract tests (13), `crates/media-sfu/tests/screen.rs` (only subscribers get video + share audio, 120/120 frames, PLI reaches the sharer, stop ends forwarding; 3 % loss both ways → 91–100 % of frames), `video::tests` (5) |
| **Share pipeline + viewer** (S3): `MonitorCapture` (Windows.Graphics.Capture, whole monitor), GPU `Converter` (BGRA → NV12 + scale), `ScreenShare` thread (fixed rate, newest frame wins, keyframe on request, stats); `Viewer` thread (assembler → OS decoder with DXVA → newest picture of each round → parallel NV12 → RGBA → `PictureSlot`); desktop UI: monitor + quality (1080p60 / 720p30) pickers, show/stop, monitor switch while sharing, list of shares with watch/stop watching, picture view, share-audio checkbox; `--share/--share-quality/--watch/--share-no-audio` for scripted trials | `crates/media-video/src/win/{capture,share}.rs`, `apps/desktop/src/{screen,session,view,main}.rs`, `ui/main.slint` | `crates/media-video/tests/share.rs` (synthetic share 60 fps, all frames decode; real capture of the secondary monitor with `--ignored`), `apps/desktop/tests/session.rs::screen_share_is_watched_restarted_and_stopped`, `benchmarks/scripts/screen-trial.ps1` |
| **System audio without our sound** (S3): WASAPI process loopback excluding our process tree, 48 kHz stereo → Opus stereo 96 kbit/s (Audio mode, no NS/AEC), nothing sent in silence; viewer plays it as an engine stream while watching | `crates/media-audio/src/system.rs` | `crates/media-audio/tests/system_audio.rs` (tones from own / child / outside processes), share audio in `screen-trial` logs |
| **Layers + layer subscriptions** (S4): preview layer on a second video m-line (`TRACK_KIND_SCREEN_PREVIEW`), `SubscribePreviews` (≤ 50), `SubscribeScreen.layer` (AUTO/HIGH/LOW), `ScreenSubscription` (layer + reason); SFU forwards previews per subscription, switches the watched stream between layers at a keyframe with continuous sequence numbers, AUTO from receiver reports (`layer::NetworkPolicy`), high-stream budget (`--max-high-egress-mbps`) | `proto/…/signaling.proto`, `crates/protocol`, `crates/media-sfu/src/{lib,layer}.rs`, `apps/app-server` | contract test `layer_messages_are_pinned`, `layer::tests` (2), `crates/media-sfu/tests/screen.rs::layers_switch_previews_flow_and_the_budget_admits` |
| **Sender layers + adaptation** (S4): `ScreenShare::start_layers` (second converter + encoder at 320 px / 10 fps, same capture timestamps), `reconfigure` (new size/fps at runtime, old encoder drained), `adapt::Adapter` (bitrate → size → fps ladder), presets 1440p120 / 1080p60 / 720p30 fitted to the monitor; client: NACK share + receiver reports + pacer drops drive the adapter, pacing follows the bitrate, size/bitrate re-announced | `crates/media-video/src/{adapt,lib}.rs`, `win/share.rs`, `crates/media-transport/src/call.rs`, `apps/desktop/src/session.rs` | `adapt::tests` (3), `lib::tests::configs_fit_the_source`, `tests/share.rs::preview_layer_and_reconfiguration`, `tests/loopback.rs::hardware_1440p120_real_time` |
| **Previews + viewer UI** (S4): `PreviewDecoder` (one thread, software OS decoder per stream, keyframe requests), visible page subscribed (`--max-previews`, default 24), hidden = none received, watched share not previewed; UI: thumbnail grid (size slider, pages), quality picker incl. 1440p120 + "adapt to network", watched layer picker with the server's reason, separate share window, full screen; CLI `--share-quality qhd120`, `--watch-layer`, `--no-previews`, `--share-window`, `--fullscreen`, `--fixed-quality`, `--test-recv-loss` | `apps/desktop/src/{screen,session,view,main}.rs`, `ui/main.slint` | `apps/desktop/tests/session.rs::previews_and_watched_layer`, `benchmarks/scripts/s4-trial.ps1` |
| **Screen load bench** (S4): `turbo-pancake-bench sfu-screen --scenario publishers|fanout|grid` (real call drivers, release server process) | `benchmarks/harness/src/sfu_screen.rs` | `benchmarks/results/sfu-screen-*.json` |
| **Messenger protocol** (S5): `api.proto` (users, auth, sessions, blocks, conversations, messages, receipts, `ApiError`), `Hello.auth_token`, `Welcome.user`, events `MessageCreated/Edited/Deleted`, `ReadUpdated`, `PresenceChanged`, `ConversationUpdated`, `SessionRevoked`, `ERROR_CODE_UNAUTHENTICATED`; validation of usernames (ASCII, reserved names), passwords, bodies, nonces, ids | `proto/turbo_pancake/v1/api.proto`, `crates/protocol` | 4 unit + 4 contract tests (`*_are_pinned`) |
| **Test PostgreSQL**: throw-away cluster per test process from portable binaries, killed with the process (job object), one database per test | `crates/pg-test` | 1 unit test; used by all messenger tests |
| **Messenger server** (S5): PostgreSQL + SQLx migrations, Argon2id (19 MiB, t=2), opaque tokens stored as SHA-256 with sliding 30-day expiry, refresh rotation, logout/revoke/password change closing WebSockets, same answer and cost for unknown user/wrong password, lookup, blocks (both sides 403, presence hidden), direct conversations (one per pair), messages with `server_sequence` + `change_seq` under the conversation row lock, nonce idempotency, replies, edit/delete-for-everyone tombstones, change feed, cursor history, receipts (monotonic, clamped), presence from live connections, event fan-out, rate limits, `security` log target without secrets, WebSockets closed on server stop, `--database-url`, anonymous calls only on loopback by default, plain HTTP refused off loopback with accounts | `migrations/`, `apps/app-server/src/{api,auth,chat,events,ratelimit,signaling,lib,main}.rs` | `apps/app-server/tests/messenger.rs` (10), `ratelimit` unit |
| **Messenger client core** (S5): typed API client, SQLite cache (migrations by `user_version`, idempotent apply by `change_seq`, `secure_delete`, corrupted file moved aside and rebuilt), sync engine (feed from the resume cursor, duplicate/gap handling of events, pending send/edit/delete with nonces, failed with the server's reason, retry/discard, delivered/read acks, drafts), views (conversation list with unread/last text/presence, messages with reply quotes and pending/failed/sent/delivered/read), worker thread with its own signed-in WebSocket, heartbeat, reconnect 0.5→5 s, offline resume from the cache, cache wiped on logout/revocation | `crates/messenger-client` | 3 unit + 4 integration tests (`tests/sync.rs`: two real `Service`s, real server + PostgreSQL) |
| **Desktop messenger UI** (S5): sign-in / register screen, conversation list (presence dot, unread badge, last text or "черновик"), find by @username, voice room entry, Discord-like feed (avatar + name + local time, grouping, reply quote, "(изменено)", deleted placeholder, own state отправляется/отправлено/доставлено/прочитано, failed with the reason + retry/discard), hover actions reply/edit/delete, selectable text (copy), compose bar for reply/edit, drafts saved per conversation, block/unblock in the header, banner when sending is not allowed, messenger connection status in the user panel, logout; session (token + user) in the Windows Credential Manager per profile and server, resume at start (offline from the cache); scripted flags `--profile --login --register --chat-with --send --block --chat-log` | `apps/desktop/ui/{chat,theme,main}.slint`, `apps/desktop/src/{messenger_ui,chat,credentials,main}.rs` | `chat::tests` (3), `credentials::tests` (real Credential Manager), `benchmarks/scripts/s5-trial.ps1` |
| **TLS** (S5 step 7, ADR 0014): `crates/tls` (rustls configs, private CA + server certificate with rcgen, rotation), app-server HTTPS + WSS (`--tls-cert/--tls-key`, handshakes off the accept loop, `gen-cert` / `renew-cert`), clients always verify (web PKI or only `--server-ca`), clear "certificate not trusted" errors | `crates/tls`, `apps/app-server/src/{tls,main}.rs`, `crates/messenger-client/src/{api,service}.rs`, `apps/desktop/src/{session,main}.rs`, `docs/DEPLOY-TLS.md` | `crates/tls` unit, `crates/messenger-client/tests/tls.rs` (2), `s5-trial.ps1 -Tls` |
| **Tray and window lifecycle** (S7 step 1): Win32 notification-area icon on a hidden window of the UI thread (left click / "Открыть" restores, "Выйти" quits, re-added after an Explorer restart via `TaskbarCreated`), close hides to the tray only while the icon exists and the setting is on, else exits; event loop runs until an explicit quit, then the existing cleanup releases media/messenger; per-profile settings file (close-to-tray, theme) with atomic replace and per-key fallback; ⚙ settings panel with "Выйти из приложения"; `--trial-tray` | `apps/desktop/src/{tray,app_settings,main}.rs`, `ui/{main,chat}.slint`, `benchmarks/scripts/s7-tray-trial.ps1` | `app_settings::tests` (3), `tray::tests` (routing; real icon ignored test run once), `s7-tray-trial.ps1` software + OpenGL |
| ADRs 0001–0014, API, ARCHITECTURE, TESTING, STAGES, ONBOARDING, DEPLOY-TLS | `docs/` | — |

## Acceptance checks — S0 (DONE)

| Criterion | Command / procedure | Result | Evidence |
|---|---|---|---|
| Compiles on supported CI targets | CI matrix `cargo clippy/test/build --release --locked` | **PASS** Windows, Ubuntu, macOS arm64 | https://github.com/slvx666/turbo-pancake/actions/runs/41364362270 |
| fmt / clippy clean | `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings` | **PASS** (3 OS) | same run |
| Tests | `cargo test --workspace --locked` | **PASS** 23/23 on each OS | same run + local Windows |
| No known vulnerable dependencies | `rustsec/audit-check` | **PASS** (5 *unmaintained* warnings: bincode, ttf-parser, zbus_names, zvariant, zvariant_derive — transitive via Slint/accesskit, informational) | same run, job `audit` |
| App opens an empty but real native window | Windows: `window-check.ps1`; CI: `turbo-pancake-bench desktop-startup` | **PASS** Windows (OpenGL + software), Linux X11/Xvfb (software), macOS runner (OpenGL) | local log; CI logs `desktop smoke` steps |
| Toolchain/versions recorded | this file, `rust-toolchain.toml`, `Cargo.lock` | **PASS** | |
| Reproducible benchmark harness | `benchmarks/README.md` | **PASS** | `benchmarks/results/*.json`, CI artifacts |
| Research + ADRs (UI, HW codecs, GPU textures, str0m, capture, audio) | `docs/ADR/0002`, `0003`, `0005` | **PASS** as research records; platform-specific items stay **UNVERIFIED** and are scheduled in S1/S3 | |
| `PROJECT_STATE.md` filled | this file | **PASS** | |

### Measured numbers

| Metric | Windows dev machine | Linux CI (Xvfb, software) | macOS CI runner (VM, OpenGL) | Spec target |
|---|---|---|---|---|
| Idle RAM WS / private | OpenGL 71.5 / 76.7 MiB; software 21.8 / 6.2 MiB | 19.8 / 13.5 MiB | 105.5 MiB RSS (run 1) | ≤ 50 MiB |
| Spawn → first frame (warm) | OpenGL 398 ms; software 73 ms | 44 ms | 1005 ms (run 1), 3518 ms (run 0) | < 2 s |
| Desktop exe (unsigned) | 9.1 MiB | — | — | installer ≤ 30 MB |
| Server bytes per idle WS | 17.9 KB | 15.4 KB | 17.2 KB | 500 sessions |
| Signaling relay latency (loopback) | p50 72 µs, p99 153 µs | in CI artifact | in CI artifact | — |

CI runners are shared VMs without real GPUs; their numbers are smoke evidence, not
performance results for the target hardware (RTX 4070 Super / M4).

## Acceptance checks — S1 (DONE (Windows), ADR 0012; macOS/Linux rows → S9)

| Criterion | Command / procedure | Result | Evidence |
|---|---|---|---|
| Two real desktop clients talk through the server (signaling + WebRTC) | `powershell -File benchmarks/scripts/voice-trial.ps1 -Seconds 30 -Loss 0.05` (server + two release clients, real default devices, 2nd monitor, `--no-activate`) | **PASS (Windows, two homes, by ear, 2026-11-02)**: owner and a remote tester through the SFU build — both heard each other clearly (no metrics captured). **PASS (Windows, one machine, signaling over loopback, media over the LAN host candidate)**: joined, call connected 7–8 ms after the driver started, 30 s, A→B 1395 sent / 1282 received (5 % test loss), B played 1331 frames, FEC 57, concealed 0, late 0, decode errors 0, RTT 5–16 ms, 0 xruns, both exit cleanly and A sees B leave at once. Speakers ran at volume 0 (owner at work), so **audibility is UNVERIFIED**; two physical machines, macOS and Linux devices **UNVERIFIED**. Headless: `apps/desktop/tests/session.rs` PASS | `benchmarks/results/voice-trial-windows-20261102.log` |
| Speech continuity under moderate packet loss | `cargo test -p turbo-pancake-media-audio --test impairment` (in-process network model) | **PASS (pipeline level)**: loss ≤ 10 % × jitter ≤ 50 ms → 0 decode errors, 0 late, PLC-only ≤ 1.4 % of frames, FEC repairs ≈ 90 % of losses, level ratio ≥ 0.91; **PASS (headless, real UDP)**: two engines + call drivers, 5 % wire loss → 301 played, 17 FEC, 1 concealed, 0 late, 0 decode errors (`cargo test -p turbo-pancake-media-transport --test voice_call`); **PASS (two real desktop clients, Windows)**: 5 % loss → 57 FEC repairs, 0 concealed, 0 late (voice-trial log) | `benchmarks/results/audio-impairment-windows-20261102.json` |
| No audio loop | `tests/engine.rs::echo_canceller_breaks_the_audio_loop` (`--features apm`, simulated speaker→mic coupling) | **PASS (engine level, 3 OS)**: remote voice comes back with AEC3 + NS at −67.6 dB (Windows CI), −67.8 dB (Ubuntu), −44.1 dB (macOS VM) vs ≈ −7 dB without (CI run 41386258757); two real clients **UNVERIFIED** | ADR 0006 |
| Resources released after leave | `AudioEngine::stop`/drop: `tests/engine.rs` (simulated: 0 open streams, 0 device threads, engine thread joined); `examples/engine_check` (real Windows devices reopen right after stop, stop 15 ms) | **PASS (engine + call level, headless)**: `tests/voice_call.rs` hang-up → 0 streams, 0 device threads, call thread joined, socket closed; **PASS (desktop session, headless)**: `apps/desktop/tests/session.rs` leave/quit → 0 streams, 0 device threads, peer told in < 2 s; real clients exit cleanly after leaving (voice-trial) | `benchmarks/results/audio-engine-check-windows-20261102.json` |
| Opus in/out, mute, device selection | unit tests + `examples/device_check` + `tests/engine.rs` + `examples/engine_check` | **PASS (Windows, engine level)**: 192 kHz mic → Opus → 192 kHz stereo out, 0 overflows, ≈ 50 frames/s, 0 concealed; live input/output switch by id without sequence gaps (simulated + real), unplug fallback (simulated); UI device pickers implemented (switch through the session; not exercised by hand yet) | `benchmarks/results/audio-device-check-windows-20261102.json` |
| Basic DSP (NS/AEC) | `src/dsp.rs` unit tests + engine loop test (`--features apm`); `tools/apm-eval` | **PASS (Windows, engine level)**: NS default on + live toggle, AEC3 with the mix as reference, echo and NS tests pass; ≈ 60 µs/10 ms; builds and tests pass on Windows/Ubuntu/macOS (CI job `apm`, run 41386258757); on by default in the desktop build (feature `apm`, CI main job); real-device AEC with audible playback **UNVERIFIED** | ADR 0006, `benchmarks/results/audio-apm-eval-windows-20261102.json` |
| Trials recorded | this file + `benchmarks/results/audio-*.json` | **PASS** for the pipeline part | |
| Planned platforms | CI on Windows/Ubuntu/macOS (unit + impairment tests) | build/tests in CI; device I/O on macOS/Linux **UNVERIFIED** | CI run (see session log) |

## Acceptance checks — S2 (DONE 2026-11-03)

| Criterion | Command / procedure | Result | Evidence |
|---|---|---|---|
| ≥ 3 real clients | `powershell -File benchmarks/scripts/group-trial.ps1 -Seconds 60` — app-server + three release desktop clients (real default microphone and speakers, windows on the 2nd monitor, inactive), C with voice activation at −45 dBFS | **PASS (Windows, one machine, real devices, 2026-11-03)**: all three joined and stayed connected over UDP, each saw the two others; A↔B ≈ 2 200 frames each way in 45 s, 0 concealed, 0 late, 0 decode errors; C received both streams (2 215 / 2 216 frames, 0 concealed) and, its microphone being below the threshold, sent 0 frames (2 222 gated); all exited cleanly (exit 0). The room was quiet (mic ≈ −80 dBFS) and the call volume 0, so **by-ear quality with three people is UNVERIFIED** (by ear: two homes in S1); three separate machines **UNVERIFIED**. Headless 3 sessions: **PASS** | `benchmarks/results/group-trial-windows-20261103.log`, `cargo test -p turbo-pancake-desktop --test session three_members` |
| Automated 20-participant scenario | 20 desktop `Session`s (simulated devices, real UDP) through one in-process app-server + SFU: 3 talk, 17 listen with voice activation and a silent mic. Everyone hears every talker (listeners 3 streams, talkers 2), speaking indicators match, listeners send 0 frames; a talker leaves + a listener switches rooms → the 17 left hear 2 talkers; both return → all hear 3; server outage → all 20 reconnect and hear 3 again | **PASS (headless, Windows debug build, 3 runs)**: all heard after ≈ 1.97 s, recovered after outage ≈ 2.4 s, worst concealed 0.0 %, test process CPU 9.8–15.2 s over 6.0–7.3 s wall (≈ 1.6 of 12 logical CPUs for 20 clients + server) | `cargo test -p turbo-pancake-desktop --test session twenty -- --nocapture` (prints `TURBO_PANCAKE_TWENTY …`) |
| Join / leave | 3-member test: leave → others keep hearing each other, rejoin → all hear all | **PASS (headless)** | same test |
| Reconnection | signaling outage: 2 members, and 3 members (server restart → all rejoin, each hears both others as exactly 2 fresh streams) | **PASS (headless)**; real network roaming **UNVERIFIED** | `signaling_outage_ends_media_and_reconnects`, `group_call_reconnects_after_a_server_outage` |
| New call closes the previous one | server: join of another room → `RoomLeft{old}`, old members `PeerLeft{SWITCHED}`, SFU session ends; repeated join/leave idempotent; full room refuses without ending the current call. Client: 3 sessions, Алиса switches from Боб's room to Вера's — Боб loses her stream at once, Алиса and Вера hear each other, repeated join changes nothing | **PASS (headless, per connection)**; extended to **PASS per account across devices in S6**, see S6 acceptance above | `apps/app-server/tests/signaling.rs::{joining_another_room_closes_the_previous_call,switch_to_a_full_room_keeps_the_current_call}`, `apps/desktop/tests/session.rs::joining_another_room_closes_the_previous_call` |
| No per-viewer transcoding | SFU forwards RTP payloads untouched (code + ADR 0008); load measured with `turbo-pancake-bench sfu` (release server process, 20 real call drivers) | **PASS**: no transcoding by design; 20 members, 1 / 3 / 10 / 20 talking → server 6.9 / 6.2 / 14.4 / 25.4 % of one core, 951 – 18 991 packets/s out, 99–100 % delivered, egress ≈ 1.3 – 25.2 Mbit/s (re-measured after the burst fix) | `crates/media-sfu/src/lib.rs`, `benchmarks/results/sfu-20m-windows-1793711275.json`, `sfu-50m-windows-1793711325.json` |
| Per-member volume, speaking indicator, voice activation, AEC/NS toggle | 3 headless members through the real server: speaking indicators (own + per member), voice activation stops sending in silence (0 frames sent, ≥ 25 gated) and the next talkspurt plays (late ≤ 5), member volume 0 silences only that member, call volume scales all | **PASS (headless)**; UI rendered on Windows (window-check screenshot, not driven by input); by-ear check with real devices **UNVERIFIED**; AEC/NS toggle from S1 | `cargo test -p turbo-pancake-desktop --test session speaking_indicators`, `cargo test -p turbo-pancake-media-audio --test engine voice_activation` |

## Acceptance checks — S3 (DONE (Windows) 2026-11-04, ADR 0012; macOS/Linux → S9)

| Criterion | Command / procedure | Result | Evidence |
|---|---|---|---|
| Real share with measured frames, latency, bitrate | `powershell -File benchmarks/scripts/screen-trial.ps1 -Seconds 30` — app-server + two release clients on this machine, windows on the 2nd monitor (inactive), A shares that whole monitor at 1080p60 (8 Mbit/s target, NVENC), B watches; also `-Media tcp` (WebSocket tunnel) and `-Quality hd30` | **PASS (Windows, one machine, real capture, real clients)**: A encodes 54–60 fps (capture → encoded p50 15–23 / p95 23–33 ms), 1.6–3.8 Mbit/s on desktop content; B shows 50–60 fps 1920×1080, decodes every frame (DXVA, 3.2–4.4 ms), 0 frames lost, **capture → decoded picture p50 22–30 / p95 30–51 ms over UDP, p50 28–33 / p95 43–50 ms through the WebSocket tunnel**; 720p30: 29.9 fps, p50 18–22 ms. Display presentation (UI timer ≤ 16 ms + vsync) not included: an instrumental (camera) screen-to-screen measurement is **UNVERIFIED**; two separate machines **UNVERIFIED**. macOS/Linux **not implemented** | `benchmarks/results/screen-trial-windows-1080p60-2026-11-03.log`, `…-1080p60-tcp-2026-11-04.log`, `…-720p30-stop-2026-11-04.log`; headless: `cargo test -p turbo-pancake-desktop --test session screen_share`, `cargo test -p turbo-pancake-media-sfu --test screen` |
| (step 3) encode → decode 1080p60 | `cargo test -p turbo-pancake-media-video --release --test loopback -- --nocapture` | **PASS (Windows)**: 179/180 frames at 59.8 fps, encode p50 3.9 ms, encode + decode p50 6.9 / p95 8.0 ms; PSNR 55.5 dB (hardware), 52.3 dB (OS software encoder) | `benchmarks/results/media-video-loopback-windows-1080p60-2026-11-03.json` |
| System audio works, own sound excluded, no echo | `cargo test -p turbo-pancake-media-audio --no-default-features --test system_audio -- --nocapture`: quiet tones at once from this process (1000 Hz), a child process (400 Hz) and a process outside the tree (600 Hz, started through WMI); trial: B plays A's share audio | **PASS (Windows)**: outside process captured at full level (9.9e-5 vs 1.0e-4 for a pure tone), own tone 51.6 dB below it, child 23.1 dB below — exact exclusion of the messenger's process tree, so a viewer's voice or the share audio played by the messenger cannot loop back. In the trial B played A's share audio continuously (≈ 1 300 frames, 0.0 % concealed) as an engine stream, i.e. inside the echo canceller's reference. **By-ear check of echo with two people UNVERIFIED** (needs the owner). macOS (ScreenCaptureKit `excludesCurrentProcessAudio`) and Linux (PipeWire) **not implemented**: the share runs without sound and says so | test output `TURBO_PANCAKE_SYSTEM_AUDIO …`; `share_audio_*` / `watched_audio_*` fields in the trial logs |
| Stop / switch monitor | headless session test: start → watch → restart with a source of another size (what a monitor switch does: a new pipeline) → stop; GUI: `screen-trial.ps1 -StopAfter 12` (A leaves) | **PASS**: the viewer follows the new source (640×360 → 1280×720) and keeps showing; stop removes the share, the subscription and the picture on the viewer; when A leaves, B's share list and viewer clear within a second. The UI restarts the share on monitor/quality change. **GUI switch between two physical monitors UNVERIFIED** (would show the owner's primary monitor; not run during the owner's work) | `apps/desktop/tests/session.rs::screen_share_is_watched_restarted_and_stopped`, `benchmarks/results/screen-trial-windows-720p30-stop-2026-11-04.log` |
| Platform limits stated | ADR 0005/0009/0010, issue 30, UI messages | **PASS**: Windows only; macOS/Linux report "not implemented" for share, viewer and system audio; Linux system-audio exclusion stays disabled until validated (spec §14.1) | ADR 0010 |

## Acceptance checks — S4 (DONE (Windows) 2026-11-04, ADR 0012; macOS/M4 and Linux → S9)

| Criterion | Command / procedure | Result | Evidence |
|---|---|---|---|
| Automatic and manual quality selection | Viewer: `SubscribeScreen.layer` AUTO/HIGH/LOW; sender: preset + "adapt to network". Headless: SFU test (budget, manual LOW, AUTO under 30 % downlink loss), desktop session test (LOW → 320×180, back to AUTO → 640×360). GUI: `powershell -File benchmarks/scripts/s4-trial.ps1` with `-WatchLayer low`, `-BRecvLoss 0.15`, `-ALoss 0.15/0.30`, `-Budget 1` (server + 3 release clients, windows on the 2nd monitor, inactive) | **PASS (Windows)**: auto with a clean network → high, 1920×1080 at 53–60 fps; manual low → 320×180 at 10 fps (reason REQUESTED); 15 % downlink loss → low (reason NETWORK); budget 1 Mbit/s → low (reason ADMISSION); SFU test: auto moved to low 3.0 s after 30 % downlink loss. Sender adaptation: no loss → stays at the preset (5.6 Mbit/s target for 1080p60 fitted from 1440p120); 15 % / 30 % uplink loss → 1080p60 → 720p60 → 540p60 → 540p30 → 540p15 (resolution before frame rate), 5.6 → 0.13–0.2 Mbit/s; recovery (+8 %/3 s, one rung per 10 s) covered by `adapt::tests` only (no GUI run with loss removed) | `benchmarks/results/s4-trial-windows-{auto,low,recvloss15,sendloss15,sendloss30,budget1}-2026-11-04.log`, `cargo test -p turbo-pancake-media-sfu --test screen layers -- --nocapture`, `cargo test -p turbo-pancake-desktop --test session previews` |
| Switching leaves no extra subscriptions | SFU test: the preview-only member gets no main stream, members without a preview subscription get no previews, the main stream's old layer stops at the switch, budget frees on downgrade; desktop test: watched share leaves the preview list, hiding previews → ≤ 2 preview packets in 1.5 s and no stale pictures, unwatching → the viewer, its stream and subscription end | **PASS (headless, Windows)** | same tests |
| Real FPS / latency on Windows/RTX and macOS/M4, Linux separately | Windows: `s4-trial.ps1` (real capture of the 1080p 60 Hz secondary monitor, NVENC, DXVA); `cargo test -p turbo-pancake-media-video --release --test loopback -- --nocapture --test-threads=1 hardware fifty` | **Windows PASS on the dev RTX 2060 SUPER** (not the spec's RTX 4070 Super): 1080p60 share watched at 53–60 fps, capture → decoded picture p50 18 ms / p95 ≈ 70 ms, 0 frames lost; separate window and full screen 59.5–60 fps; previews 9.9–10 fps; **1440p120 encode → decode 118–120 fps, p50 11.1 ms** (generated pictures: no 1440p ≥ 120 Hz monitor here, so **1440p120 capture UNVERIFIED**); 50 previews (320×180, 10 fps) decode on one thread in 14 % of a core. **macOS/M4 and Linux: not implemented (S3 blocker) → BLOCKED**; instrumental screen-to-screen latency (camera) **UNVERIFIED** | `benchmarks/results/s4-trial-windows-*.log`, `benchmarks/results/media-video-s4-windows-2026-11-04.json` |
| 50 publishers and 50 previews in controlled load (separate scenarios) | `turbo-pancake-bench sfu-screen --server-exe <release server> --scenario publishers|fanout|grid --n 50` (loopback, real call drivers in the bench process, server in its own process; high 2 Mbit/s 30 fps, preview 150 kbit/s 10 fps unless noted) | **PASS (dev machine, loopback)**: *50 publishers + 2 viewers* (each 1 high + 49 previews): 100 % delivered, server 23 % of a core, 13 100 packets/s in; *1 → 50 viewers*: 99.7 % delivered, 24 % of a core, 106 Mbit/s out; at 8 Mbit/s 60 fps: 100 % delivered, 60 % of a core, 48 000 packets/s, **426 Mbit/s out**; *50 members × 49 previews* (2 450 streams): 99.2 % delivered, **92 % of a core**, 49 000 packets/s, 392 Mbit/s out — the single-threaded SFU is near its limit (issue 25). Target server (Ryzen 5 6600H, real 1 Gbit/s uplink) **UNVERIFIED** (S8) | `benchmarks/results/sfu-screen-{publishers,fanout,grid}-50-windows-*.json` |

## Acceptance checks — S5 (DONE (Windows) 2026-11-04, ADR 0013 / 0014)

| Criterion | Command / procedure | Result | Evidence |
|---|---|---|---|
| Two users exchange real messages | Headless: `cargo test -p turbo-pancake-messenger-client --test sync` (two client services → real app-server → PostgreSQL: send, reply, edit, delete, receipts, presence). GUI with two desktop clients: steps 5–6 | **PASS (Windows)**: headless, and two real release desktop clients through a real server + PostgreSQL on this machine (`s5-trial.ps1`, windows on the 2nd monitor, no input): registration of both, A writes two messages (emoji), B sees 2 unread, A sees "доставлено", after B opens the chat "прочитано". Two separate machines: owner-assisted, pending | `sync.rs::exchange_receipts_edit_delete_and_presence`, `benchmarks/results/s5-trial-windows-2026-11-04.log` (phase 1–2) |
| Blocking works on the server | `cargo test -p turbo-pancake-app-server --test messenger blocks`; client: failed send with the reason | **PASS**: headless (both sides 403 with the same text, edit refused, delete allowed, presence hidden both ways and restored, unblock restores sending); GUI trial phase 2: B blocks A, A's message shows "не отправлено: Вы не можете писать этому пользователю", the input is replaced by the banner | `messenger.rs::blocks_are_enforced_by_the_server`, `sync.rs::blocked_send_fails_visibly_and_revoked_session_signs_out` |
| History and status correct after restart / reconnect | Server restart on the same database; client restart from its SQLite cache; client offline start; 300 missed messages + edit + delete | **PASS**: headless (history, tokens, nonces survive the server restart, nobody online after it; sends queued offline go out once after reconnect; a restarted client shows the cache at once and catches up exactly; offline start shows the cache); GUI trial phase 3: A restarted from the Credential Manager shows the same 3 messages (no duplicates); phase 4: server killed and restarted while A runs → reconnecting → online, still 3 | `messenger.rs::{history_tokens_and_offline_state_survive_a_server_restart,missed_events_are_recovered_from_the_change_feed}`, `sync.rs::{offline_sends_server_restart_and_client_restart_without_duplicates,resume_shows_the_cache_offline_and_catches_up}` |
| No duplicates | Nonce retries (sequential and two at once), 80 concurrent sends, duplicate events, resync pages | **PASS (headless)**: one message per nonce, sequences 1..80 gap-free, client views stay at exactly 5 / 31 messages after resyncs | `messenger.rs::concurrent_senders_get_gap_free_order`, `cache::tests::messages_apply_idempotently_in_any_order`, `sync.rs` |
| Security / permission tests | `cargo test -p turbo-pancake-app-server --test messenger` | **PASS**: Argon2id hashes, same 401 for unknown user/wrong password, refresh rotation, revoke + password change close other sessions, every endpoint 401 without / with a garbage / overlong token, non-members 404, author-only edit/delete 403, wrong content type / malformed / 70 KiB bodies, bad ids/queries, 429 limits, anonymous WebSocket refused off loopback, corrupted cache recovery; TLS (ADR 0014): HTTPS + WSS with a private CA; web-PKI-only, wrong CA, certificate for another address and plain HTTP to the TLS port all refused with "server certificate is not trusted" / no answer; desktop clients over `wss://` + `--server-ca` (`s5-trial.ps1 -Tls`) | `apps/app-server/tests/messenger.rs`, `crates/messenger-client/src/cache.rs` tests |

## Known issues and blockers

1. **Owner decision: Slint license** (GPL-3.0 vs Royalty-free 2.0 with attribution) — ADR 0002.
   Not blocking S1, blocks any public distribution.
2. GPU-renderer idle RAM exceeds 50 MiB (Windows OpenGL +~50 MiB driver context; macOS VM
   105 MiB). Tracked for S7 (ADR 0002 options). Software renderer fits (≈ 20–22 MiB).
3. macOS memory sampling: run 0 reported RSS 0.0 MiB (sampling glitch, `ps` while the first
   run was still starting on a slow VM); private bytes not sampled on macOS; GPU memory
   not sampled on any OS.
4. Software-renderer CPU cost under animation/HiDPI and frame-time percentiles unmeasured.
5. Default microphone on the dev machine runs at 192 kHz mono → S1 must resample to 48 kHz.
6. Linux runtime dependency found: winit dlopens `libxkbcommon-x11.so` (package
   `libxkbcommon-x11-0`); must be declared in the Linux package (S7). Wayland not tested.
7. S0 signaling is unauthenticated (loopback default, warning on non-loopback bind).
8. Dev GPU (RTX 2060 SUPER) lacks AV1 encode; target-hardware results must come from the
   owner's RTX 4070 Super and M4 machines.
9. CI warns that macOS arm64 runners may queue longer; a full CI run takes ~15 min.
10. **Windows libopus build pitfall:** the `cmake` crate with the autodetected Visual Studio
    generator overrides `CMAKE_C_FLAGS_RELEASE` without `/O2` → unoptimised libopus
    (845 vs 243 µs/frame). Fixed by `CMAKE_GENERATOR` in the local `.cargo/config.toml`
    `[env]` (also `CMAKE` = VS-bundled cmake.exe, not on PATH here) and a CI step using
    `vswhere`. A fresh checkout on this machine must recreate both entries.
11. Dev microphone delivered peak level 0.000 during `device_check` (muted in Windows or a
    silent room); audible voice quality on real hardware is UNVERIFIED.
12. Output startup underrun ≈ 22 ms before the first decoded frame in `device_check`; the
    engine now prefills 40 ms of silence, remaining output xruns ≈ 7 ms per stream open.
13. **cpal reports non-fatal events through the error callback** (WASAPI capture discontinuity → `ErrorKind::Xrun`). Treating them as fatal caused a reopen storm (213 reopens / 10 s). Fixed in `device.rs`; only device/stream-level kinds mark a stream failed.
14. Physical unplug and sleep/wake are not tested on real hardware (only simulated devices). The engine thread ran at default OS priority until 2026-11-15; it now registers with MMCSS (ADR 0018), effect under a real game load UNVERIFIED.
15. Desktop release exe grew 9.1 → 17.9 MiB (APM, str0m/aws-lc, Tokio, Slint std-widgets); installer ≤ 30 MB target to be measured in S7.
16. Media: host + server-reflexive (STUN) candidates since 2026-11-02; no TURN, so symmetric NAT / CGNAT on both sides cannot connect. In the trial `rx_peak` stayed 0.000 with remote volume 0 although B's mic peak was 0.05 — the peak is measured after the volume; audible quality needs an owner-assisted trial.
17. **Historical S1 limitation, closed by S2/S6:** group media supports multiple members;
    messenger calls now require authenticated account/conversation participation.
    Anonymous rooms remain an isolated explicit development path (ADR 0015).
19. **Media goes through the server since 2026-11-02 (ADR 0007):** UDP to the server or a
    WebSocket tunnel. Since S2 step 1 every member hears every other member as its own
    SSRC (ADR 0008). No E2EE (the SFU decrypts SRTP). No speaker cap yet: N·(N−1)
    forwarded streams; speaker cap deferred with measurements (ADR 0008, issue 25).
20. `apps/desktop/tests/session.rs` runs its tests one at a time (shared mutex): several
    real-time simulated clients in parallel debug builds starved each other (≈ 4 %
    concealed frames, failing the < 3 % bound); serial runs: 0 concealed. One serial run in
    ~10 still failed while the dev machine was busy with other work.
    **Fixed 2026-11-03:** the macOS failures (CI 41559716784 attempt 1, 41575409729,
    41584876386, 41588139375: ≈ 35 % of RTP missing, also over the WebSocket tunnel) were
    not CPU starvation but an SFU bug: str0m in RTP mode keeps one received packet until
    `poll_output`, and the SFU handed a whole batch of datagrams in before polling, so a
    member's burst lost all packets but the last (SFU counters: 403 RTP out of str0m for
    ≈ 645 sent). macOS clients send in bursts (loop gaps up to 56 ms); Windows/Linux
    rarely. The SFU now polls after every datagram (`crates/media-sfu/tests/burst.rs`:
    20 → 100 of 100 forwarded).
21. **Fixed 2026-11-03 — `window-check.ps1` saw the window in the foreground** (109 of 110
    samples) although it was created with `--no-activate`: `Start-Process` goes through
    ShellExecute, whose STARTUPINFO show mode (SW_SHOWNORMAL) Windows applies to a
    process's first `ShowWindow` instead of winit's SW_SHOWNOACTIVATE, and a process
    started by the foreground app may take the foreground. The script now launches through
    CreateProcess (`UseShellExecute = false`): 0 of 110. Launchers with redirected output
    (voice-trial, group-trial, the bench harness) already used CreateProcess. Any new GUI
    launcher must do the same.
22. Per-member volumes are keyed by the connection's peer id and reset on reconnect or
    rejoin; persisting those settings by the stable account identity is a polish item.
23. With voice activation the receiver conceals ~200 ms after each talkspurt (counted as
    concealed/underrun ticks) before it rebuffers; Opus PLC fades out, so it is quiet, but
    `concealed_ratio` overstates loss for gated senders. A comfort-noise / end-of-talkspurt
    marker would remove it.
24. **Fixed in S6 (ADR 0015):** one participation per account across devices. A new
    join evicts the old hub/SFU session; stale leave/attachment cannot end or restore
    ownership. Verified by concurrent-device server tests and authenticated media test.
25. **The SFU is one thread:** ≈ 11–14 µs per forwarded packet, saturates one core at
    ≈ 72–78 000 packets/s out (≈ 1 500 concurrent streams); 50 members all talking
    delivered 59–64 % (dev machine shared with other work). No speaker cap yet (ADR 0008:
    needs the audio-level extension from clients) and no sharding across cores. Fine for
    S2 (20 members ≤ 26 % of a core); revisit for 100-member rooms with many simultaneous
    talkers or many busy rooms (S7 load tests).
26. **macOS CI after the SFU burst fix is UNVERIFIED:** from 2026-11-03 13:00 UTC GitHub did
    not assign a macOS arm64 runner (runs 41641056166, 41647867149 ×3, 41654959430: cancelled after
    15 min queued, 0 steps). The failures there are explained by SFU counters (RTP
    overwritten in str0m before forwarding) and the fix is covered by a deterministic test
    that fails on the old code (`crates/media-sfu/tests/burst.rs`), green on Windows and
    Ubuntu. First thing next session: check the newest CI run's macOS job (session suite
    green ⇒ close this issue).
27. **H.264 licensing — decided 2026-11-03 (ADR 0009):** OS / vendor codecs only, nothing
    bundled; no encoder ⇒ screen share unavailable with a clear message.
28. S3 probe findings: `MFTEnumEx(HARDWARE)` lists no H.264 *decoder* on Windows — the
    Microsoft H.264 decoder MFT is a software MFT that uses DXVA when given a D3D manager, so
    decode acceleration must be checked by enabling D3D on it (step 3). The probe pattern
    window paces with `DwmFlush`, which follows the primary monitor's refresh (320 Hz here),
    so it changes content faster than the 60 Hz captured monitor — fine for FPS, but the
    end-to-end latency marker (step 7) must be timestamp-based. CBR on NVENC does not pad:
    simple content gives ≈ 1 Mbit/s of 8 requested.
29. **DXVA output readback:** `IMF2DBuffer::Lock2D` on the decoder's D3D11 surface took
    ≈ 55 ms per 1080p frame (16 fps); copying the subresource into our own staging texture
    and mapping it takes ≈ 3 ms. The viewer should eventually draw the decoded texture on the
    GPU (S4: Slint GPU texture import), the CPU copy is the step 5 path. The OS software
    encoder rejects `MFT_MESSAGE_COMMAND_FLUSH` before streaming (now ignored). NVENC did not
    accept `CODECAPI_AVEncMPVDefaultBPictureCount` (low-latency mode
    already avoids B-frames: decode order == capture order in the test).
30. **S3 platform blocker** (moved to S9 by ADR 0012): screen capture, H.264 encode/decode and system audio exist for
    Windows only. macOS (ScreenCaptureKit + VideoToolbox + `excludesCurrentProcessAudio`)
    and Linux (xdg-desktop-portal + PipeWire + VA-API; system audio exclusion to validate)
    are not implemented; there is no hardware to verify them (same as issue S1). S3 stays
    BLOCKED on that; work continues with S4 (spec §16).
31. **str0m repair window:** NACKs and repairs only within 100 sequence numbers of the
    newest packet, NACK rounds every 33 ms. Sending is paced at 12 Mbit/s so a 1080p
    keyframe gets two repair rounds on a LAN; long RTTs or 1440p120 bitrates (S4) need a
    larger window (str0m change) or our own NACK/RTX. Pacing adds up to ≈ 100 ms to a
    keyframe.
32. Viewer converts NV12 → RGBA on the CPU (≈ 4 ms per 1080p picture on 4 threads) and
    Slint uploads 8 MB per shown picture; GPU texture import is S4 work. Decoder output is
    read back from the GPU (≈ 3 ms per frame) even for frames that are not shown.
33. Static screens: Windows.Graphics.Capture delivers frames only on change; the encoder
    repeats the last picture at the share's rate (small P-frames). Encoder input busy
    (`enc_busy`) skips ≈ 2–5 % of ticks on the dev GPU.
34. System audio decodes as mono on the viewer (the voice decoder downmixes the stereo
    stream); stereo playback is a later improvement. Share audio volume follows the call
    volume (no separate slider yet).
35. **S4 platform blocker** (moved to S9 by ADR 0012): as issue 30 — layers, previews and adaptation are
    platform-independent code, but they run only where capture and codecs exist (Windows).
    macOS/M4 and Linux trials, the spec's RTX 4070 Super numbers and 1440p120 *capture*
    (needs a 1440p ≥ 120 Hz monitor; the dev machine has 1080p monitors, the 2nd at 60 Hz)
    need the owner.
36. **Upstream loss looks like downstream loss to AUTO viewers:** with 15 % loss on the
    sharer's uplink, viewers' receiver reports show the gaps the SFU could not repair and
    AUTO moves them to the low layer while the sharer is already adapting (ADR 0011).
37. Receiver-report loss occasionally reads ≈ 0.98 for one report window in the trials
    (str0m `MediaEgressStats.loss` right after a reconfiguration); the adapter treats it as
    congestion for that second.
38. Sender adaptation with heavy random loss goes to the floor (540p15) and stays while the
    loss lasts; the NACK share counts NACK messages, not packets, so it is a conservative
    signal; recovery is verified in unit tests only.
41. **`cargo audit`: RUSTSEC-2023-0071 (`rsa`, Marvin attack, no fixed version) ignored in
    CI.** `rsa` is only listed in `Cargo.lock` because sqlx 0.8 records `sqlx-mysql` for
    every driver; MySQL is not enabled and `cargo tree -i rsa` is empty — no rsa code is
    compiled. Re-check when upgrading sqlx (0.9 may drop it); remove the ignore then.
42. **pg-test on CI:** `postgres.exe` refuses to run as administrator (GitHub runners);
    the cluster starts through `pg_ctl` (restricted token). Fixed in 25c6523, CI
    41826651545 Windows job green with all messenger tests.
40. **Flaky on the macOS CI VM:** `media-audio` `tests/engine.rs::voice_activation_pauses_sending_and_drives_the_indicators`
    failed once (CI 41744388558 attempt 1: 18 underruns, 8 late frames after the pause —
    the VM stalled the real-time simulation); passed on re-run, unchanged by S4. Make the
    test tolerant of scheduler stalls (or count late only after the rebuffer) if it recurs.
39. The bench's delivered ratio can read slightly above 1.0 (≤ 0.5 %): sent counters are
    sampled every 0.5 s, received ones continuously.
43. **Smoke "native window seen" is a loose check:** winit's message window
    (`Winit Thread Event Target`) is created `WS_VISIBLE`, so "a visible window of the
    process" is true even before/without the app window. `s7-tray-trial.ps1` counts only
    app windows (`Window Class`); the older smoke/trial scripts still rely on their
    first-frame markers for the real window. Tighten them when they are next touched.
44. **Tray (S7 step 1):** click on the real icon and its real context menu are not
    exercised automatically (they need the user's pointer); routing is tested through
    the same window messages. Owner-assisted interactive check. The icon is drawn in
    code; the executable has no icon resource yet (installer step). One client per
    profile since step 2; the foreground hand-over to the restored window on the
    user's own desktop (a double-click on the shortcut) is owner-assisted.
45. **Argon2id hashing is not bounded (found in S8 step 1): RESOLVED in S8 step 4**
    (`hashing.rs`: concurrency 1..=4 by default, queue 64, then 503; 200-login burst
    +87 MiB instead of +874 MiB).
46. **SIGTERM / systemd limits not exercised (S8 step 4):** the Unix signal handler and
    the unit's `KillSignal`/`TimeoutStopSec`/`MemoryMax`/`TasksMax` are written but not
    compiled or run on this Windows machine (CI is Windows-only until S9). Check on the
    Linux host: `systemctl restart turbo-pancake` logs "shutdown requested" … "stopped";
    `systemd-analyze verify /etc/systemd/system/turbo-pancake.service`. Owner-assisted.
47. **See-through / vanishing window (owner report 2026-11-15): fixed by ADR 0018, on
    screen UNVERIFIED.** Cause read from Slint / winit / softbuffer sources (transparent
    window attribute + DWM blur-behind + partial software repaint). If it still happens,
    note what preceded it (sleep, monitor change, full screen, game) and whether moving
    the mouse brings pieces back; `SLINT_BACKEND=winit-femtovg` is the comparison run.
48. **Viewer picture path: fixed for the share window (ADR 0019),** which draws from the
    GPU. The view embedded in the main window still converts on the CPU (≈ 60 pictures a
    second at most, software-scaled on the UI thread): watch at full rate in the share
    window. 120 pictures a second end to end UNVERIFIED (see the session log).
49. **str0m repair window: widened in a vendored copy** (`third_party/str0m`, 1024
    packets). Drop the copy when upstream makes it a setting. The effect at real round
    trip times is not measured (no delay injection in the tests).
50. **SFU isolation: done as an option (ADR 0020),** on for deployments made with
    `install-server.sh`. Still one thread per worker (issue 25); on the target server the
    worker runs since 2026-11-16 (its restart after a failure was not exercised there); clients learn of a restarted worker by timeout only.
51. **Voice:** the listeners' downlink loss now reaches the sender; delay correction
    removes pitch periods. Left: audio is not retransmitted; playout keeps the jitter
    target plus 40 ms of device prefill (latency not measured mouth-to-ear); the echo
    canceller's reference is the mono mid of a stereo share (a listener on speakers may
    leak a little of the share's side signal back). TURN is not needed for this topology
    (the client dials a public ICE-lite server; where UDP is blocked the WebSocket tunnel
    carries the media, which is what TURN over TCP would do).
52. **Client structure:** the session is split into modules; `main.rs` still carries
    ≈ 60 trial flags in the production binary (they are what the background trials use).
53. `CLAUDE.local.md` was updated on 2026-11-15 (commits go to `main`, background work
    rules); nothing open.
18. **Windows MAX_PATH:** the bundled APM (meson/abseil) release build fails with LNK1181 when the
    cargo target dir is long (`D:	urbo-pancake	urbo-pancake	arget`, CI run 41454787623;
    debug passed). CI uses `CARGO_TARGET_DIR=D:/t` on Windows; locally `D:/turbo-pancake-target`
    works. A packaging/build-from-source note is needed for S7.

## Design decisions / ADR links

* [0001 Workspace & toolchain](ADR/0001-workspace-and-toolchain.md) — accepted
* [0002 UI: Slint](ADR/0002-ui-slint.md) — provisional (license, GPU texture, frame times open)
* [0003 WebRTC: str0m](ADR/0003-webrtc-str0m.md) — provisional; crypto backend switched to
  aws-lc-rs after `cargo audit` flagged RUSTSEC-2026-0387 in the rust-crypto path
* [0004 Signaling protocol](ADR/0004-signaling-protocol.md) — accepted
* [0005 Media/OS research](ADR/0005-media-platform-research.md) — research
* [0007 Media through the SFU, UDP + WebSocket fallback](ADR/0007-media-through-sfu.md) — accepted
* [0008 Per-member audio: one m-line, one SSRC per member](ADR/0008-per-member-audio-streams.md) — accepted
* [0009 H.264: OS/vendor codecs only](ADR/0009-h264-os-encoders-only.md) — accepted (owner, 2026-11-03)
* [0010 Screen share transport, subscriptions, loss repair, system audio](ADR/0010-screen-share-transport.md) — accepted
* [0011 Two layers per share, layer subscriptions, previews, adaptation](ADR/0011-layers-previews-adaptation.md) — accepted
* [0012 Windows first: other systems after the full Windows product](ADR/0012-windows-first.md) — accepted (owner)
* [0013 Accounts, sessions, direct messages and sync](ADR/0013-accounts-and-messages.md) — accepted
* [0014 TLS for an IP-only server: a private CA trusted by the clients](ADR/0014-tls-private-ca.md) — accepted
* [0006 Voice pipeline](ADR/0006-voice-pipeline.md) — accepted for S1 (cpal, rtrb, rubato,
  libopus 1.6.1 via `opus` 0.4, own jitter buffer; APM open)

## Session log 2026-11-02

**Rename (owner request):** project, crates, binaries and protocol were renamed from the
working title "DsMini" to **turbo-pancake**: crates/binaries `turbo-pancake-*`, Rust crates
`turbo_pancake_*`, protobuf package `turbo_pancake.v1` (`proto/turbo_pancake/v1/`; wire
encoding unchanged, contract tests pass), stdout markers/env vars `TURBO_PANCAKE_*`
(e.g. `TURBO_PANCAKE_BIND`), build dir `D:/turbo-pancake-target`, project folder
`%USERPROFILE%\Desktop\...\turbo-pancake`. JSON reports in `benchmarks/results/`
created before the rename still mention `dsmini-*` executables (historical evidence, left
as is).

Commits: `4217f64` (S0 skeleton), `5cbd68b` (state), `9dd3118` (aws-lc-rs, audit
permissions, harness diagnostics), `12bbbef` (libxkbcommon-x11 in CI), `d45e850` (macOS
window smoke), `910a23d` (macOS RSS via `ps`). CI runs: 41360886590 (audit + Linux smoke
failed), 41362565545 (Linux smoke failed: missing libxkbcommon-x11), 41363307819 (green),
41363967899 (macOS memory sampling failed), **41364362270 (all green)**.

Local commands (Windows): `cargo fmt --all -- --check`, `cargo clippy --workspace
--all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (23 passed),
release build, `turbo-pancake-bench desktop-startup` (femtovg/software, second monitor,
`--no-activate`), `turbo-pancake-bench signaling --messages 2000 --idle-connections 500`,
`turbo-pancake-media-probe`, `benchmarks/scripts/window-check.ps1`.

## Session log 2026-11-02 (S1, step 1)

Files: `crates/media-audio/**` (new: `lib.rs`, `device.rs`, `resample.rs`, `codec.rs`,
`jitter.rs`, `pipeline.rs`, `testsignal.rs`, `tests/impairment.rs`,
`examples/{codec_cost,device_check}.rs`), `Cargo.toml` (member + dev opt-level for DSP
crates), `Cargo.lock`, `.github/workflows/ci.yml` (Windows `CMAKE_GENERATOR`, codec cost
step), `docs/ADR/0006-voice-pipeline.md`, `docs/{ARCHITECTURE,TESTING,STAGES}.md`,
`benchmarks/results/audio-*-windows-20261102.json`.

Local (Windows): `cargo fmt --all -- --check` OK; `cargo clippy --workspace --all-targets
--locked -- -D warnings` OK; `cargo test --workspace --locked` 36 passed; codec cost:
encode 243 µs/frame (complexity 9), decode 29 µs, resample 192→48 kHz 22 µs per 20 ms frame.

CI run 41369109162 (commit e00ff86): **all jobs success** (Windows, Ubuntu, macOS, audit);
media-audio unit + impairment tests pass on all three. Codec cost on runners (complexity 9,
µs/frame encode / decode): Linux 176 / 20, macOS 278 / 31, Windows 308 / 38. Windows
runner has VS 18 (2026); the generator step printed a wrong year ("Visual Studio 18 18"),
fixed in the next commit with an explicit version→year map.

## Session log 2026-11-02 (S1, step 2.1 — AudioEngine)

Files: `crates/media-audio/src/{engine.rs,sim.rs}` (new), `src/{lib,device,pipeline}.rs`
(`VoiceSender::set_input_rate`, cpal `Xrun`/`RealtimeDenied` non-fatal,
`StreamHealth::{backend_xruns,realtime_denied}`, `AudioError::Engine`),
`tests/engine.rs`, `examples/engine_check.rs`, `docs/{ADR/0006,TESTING,ARCHITECTURE,STAGES,PROJECT_STATE}.md`,
`benchmarks/results/audio-engine-check-windows-20261102.json`.

Local (Windows): fmt OK; clippy `-D warnings` OK; `cargo test --workspace --locked`
41 passed (engine suite 5/5, repeated 5× without flakes, 1.4 s). `engine_check -- 20` on
fifine 192 kHz mic + Realtek 192 kHz output: 999 frames sent/looped/played, 0 concealed,
0 underruns, 0 dropped, 2 reopens (deliberate switches), output xruns 4224 samples
(≈ 22 ms over 3 output opens: startup/switch), start 55 ms, stop 15 ms, reopen after stop OK.

## Session log 2026-11-02 (S1, step 2.2 — APM evaluation)

CI run 41378979777 (commit 23ce9dd, AudioEngine): **all jobs success** (Windows, Ubuntu,
macOS, audit); engine tests pass on all three with simulated devices.

APM (`webrtc-audio-processing` 2.1.0 `bundled`) built on Windows only after: meson+ninja
(venv `D:/turbo-pancake-tools/venv`), clang-cl, `nm` (= `llvm-nm`, `D:/turbo-pancake-tools/bin`),
Git `cp`, `rustup component add llvm-tools` (**+383 MB on C:**, remove with
`rustup component remove llvm-tools` if C: runs out), `vcvars64.bat`, and the patch in
`third_party/webrtc-audio-processing-sys/`. Numbers in ADR 0006. Files: `tools/apm-eval/**`,
`third_party/webrtc-audio-processing-sys/2.1.0-windows.patch`,
`benchmarks/results/audio-apm-eval-windows-20261102.json`, ADR 0006, this file.

## Session log 2026-11-02 (S1, step 2.3 — APM in the engine)

Owner left the choice to us → vendored the patched sys crate (ADR 0006 decision).
Files: `third_party/webrtc-audio-processing-sys/**`, `Cargo.toml` (`exclude`,
`[patch.crates-io]`), `Cargo.lock`, `crates/media-audio/{Cargo.toml,src/dsp.rs,
src/engine.rs,src/pipeline.rs,src/sim.rs,src/lib.rs,tests/engine.rs,examples/engine_check.rs}`,
`benchmarks/scripts/apm-env.ps1` (Windows build environment), `.github/workflows/ci.yml`
(job `apm`), docs. Local: default fmt/clippy/test OK (43 tests); `--features apm`
clippy OK and tests OK (media-audio 14 unit + 7 engine + 2 impairment).

CI fixes on the way (commits 5541d70, 5e9d61a, bf85c04): `apm-env.ps1` must be run with
`-File` (direct invocation drops `--`); on the windows-latest image (VS 18) a separate LLVM
is on PATH whose clang-cl/libclang do not match the VS clang headers that vcvars puts on
INCLUDE → CC/CXX by full path and `LIBCLANG_PATH` to the VS LLVM; macOS VM reached only
−24.6 dB once in the simulated room (device-thread jitter) → loop test 10 s, bound −20 dB.

## Session log 2026-11-02 (S1, step 3 — call driver)

Files: `crates/media-transport/{Cargo.toml,src/lib.rs,src/call.rs,tests/call.rs,
tests/voice_call.rs}`, `Cargo.lock`, docs (ADR 0003, ARCHITECTURE, TESTING, STAGES, this
file). Found and fixed on the way (ADR 0003): extended sequence numbers / SRTP ROC,
Windows 16 ms socket-timeout granularity (loss under load, +16 ms send latency), answerer
not noticing a vanished offerer. Local: fmt/clippy OK, `cargo test --workspace --locked`
48 passed; transport suite repeated 3× without failures.

## Session log 2026-11-02 (S1, step 4 — desktop session + voice room UI)

Files: `apps/desktop/{Cargo.toml,src/lib.rs,src/session.rs,src/view.rs,src/main.rs,ui/main.slint,tests/session.rs}`,
`crates/media-audio/src/sim.rs` (`SimIo::with_state`), `.github/workflows/ci.yml` (APM tools in
the main job, job `apm` removed — the workspace build enables `media-audio/apm` through the
desktop), `benchmarks/scripts/voice-trial.ps1`, `benchmarks/results/voice-trial-windows-20261102.log`,
`docs/{ARCHITECTURE,TESTING,PROJECT_STATE}.md`. Local (Windows, through `apm-env.ps1`): fmt OK,
clippy `-D warnings` OK, `cargo test --workspace --locked` 56 passed (session suite 3× without
failures); release build OK; voice trial as in the S1 table. Commits f258e45, ea298db, c28fd19.
CI run 41454787623: macOS/Ubuntu green, Windows clippy + all tests green but the APM release
build failed (MAX_PATH, issue 18); fixed by a short target dir → **CI run 41457062573 all green**.

## Session log 2026-11-02 (S1 — first call between two homes, STUN)

The owner and a remote tester (Windows) tried a call over the internet: the tester ran
`turbo-pancake-app-server --bind 0.0.0.0:7878` on a public IP (TCP 7878 reachable,
`/v1/version` answered), the owner's client joined room `test` and saw the tester
(`others=1`), but every call attempt ended in `connect timeout` (33 attempts in 5 min):
only private host candidates were offered. Added STUN (server-reflexive candidates, ADR
0003): `crates/media-transport/src/{stun.rs,lib.rs,call.rs}`, `tests/stun.rs`,
`apps/desktop` (`SessionConfig::stun_servers`, `--stun`, `--no-stun`, public address and
remote address in the stats line and `--call-log`). The two-homes call itself is
**UNVERIFIED** until the tester runs the new client.

## Session log 2026-11-02 (S1 — media through the server, works behind VPNs)

The STUN build still failed between the two homes (owner behind a VPN client in TUN mode; with VPNs
off too). Owner requirement: calls must work reliably with and without a VPN. Decision
(ADR 0007): media through the server — new `crates/media-sfu` (ICE-lite str0m per member,
RTP forwarding, one UDP socket on the WebSocket port number, WebSocket tunnel via
`MediaDatagram`), protocol v1 `MediaOffer`/`MediaAnswer`/`MediaDatagram` (+ contract and
validation tests), `app-server` (`--media-port`, `--no-media-udp`, `--public-ip`),
`media-transport` tunnel link (`UdpPeer::tunnel`, `MediaLink`, `TUNNEL_CLIENT/SERVER`),
desktop session rewritten (media session with the SFU after join, `TransportPref::Auto`
UDP 3 s → tunnel, alternating; members list; `--media auto|udp|tcp`, `--test-block-udp`).
Found and fixed in the SFU: a member's new session after rejoin restarts its sequence
numbers; listeners kept extending the old ones and SRTP dropped the "replayed" packets.
`apps/desktop/tests/session.rs`: 4 scenarios incl. **all UDP dropped → WebSocket, audio
flows** and server without UDP — 3 runs without failures. Release clients on this machine
(`voice-trial.ps1 -Seconds 20 -Loss 0.05`, real devices, volume 0): **UDP via SFU** — B
played 824, FEC 43, concealed 0, late 0, decode errors 0, RTT 8–22 ms; **`--test-block-udp`
on both** — switched to the WebSocket (2nd media session), B played 711, FEC 37, concealed
0, decode errors 0, RTT ≈ 15 ms (`benchmarks/results/voice-trial-sfu-*-windows-20261102.log`).
Local: clippy OK, `cargo test --workspace --locked` 62 passed. The real two-homes call is
**UNVERIFIED** until the owner and the tester run the new server and client.

## Session log 2026-11-02 (S1 — first call between two homes works)

Owner and a remote tester (both Windows, different home networks, server on the tester's
machine) ran the SFU build: **the call worked, both heard each other clearly** (owner's
report: "всё слышно и вроде всё хорошо"). Transport used (UDP or WebSocket), VPN on/off,
RTT/loss and echo behaviour were **not recorded** — no `--call-log` was captured.
CI run 41472046421 (commit 6edbda7): Windows green; Ubuntu failed in `tests/stun.rs` —
Linux returns EINVAL for a datagram from a loopback-bound socket to a public srflx
address and `UdpPeer` treated it as fatal; now EINVAL/EADDRNOTAVAIL/EPERM on one send are
ignored like unreachable errors (ICE consent decides). macOS jobs in runs 41459625029 and
41472046421: runner not acquired / cancelled (GitHub capacity), not a test failure.

## S1 blocker (2026-11-02)

macOS and Linux real-device voice trials (spec §17 S1: planned platforms must pass before
DONE) cannot run: the owner has no Mac or Linux machine. Builds and all tests pass in CI on
Ubuntu and macOS arm64 (simulated devices). Unblock: any Apple Silicon Mac / Linux box →
run `voice-trial` (or two clients against one server) and record. Still open on Windows
and doable any time: a measured two-homes run with `--call-log` (with/without VPN), the
DTLS backend benchmark (ADR 0003).

## Session log 2026-11-03 (S2 completion — macOS loss, focus, three real clients)

* macOS CI failures traced with new counters (`CallStats.send_errors`,
  `SfuStats.udp_send_errors`, `GET /v1/media-stats`, session tests print both sides'
  engine/call counters and the SFU's on failure) to an SFU bug: RTP overwritten in
  str0m's single pending-packet slot when a member's datagrams were handed in as a batch.
  Fixed (poll after every datagram), regression test `crates/media-sfu/tests/burst.rs`
  (old code 20/100, new 100/100). SFU bench re-run: numbers unchanged within noise
  (20 members all talking 25.4 % of a core, 100 % delivered; 50 talking saturates).
* Known issue 21 fixed: `window-check.ps1` launches through CreateProcess → 0/110
  foreground samples (was 109/110).
* Three real clients: `benchmarks/scripts/group-trial.ps1` (new), 60 s, see the S2 table;
  `--call-log` now prints per-member `members=name:played:concealed%:speaking`, device
  names are scrubbed from the committed log.

## Session log 2026-11-03 (S2, step 6 — SFU load)

New bench scenario `turbo-pancake-bench sfu` (`benchmarks/harness/src/sfu.rs`): release
server in its own process, N members with real signaling + `CallDriver` (no audio engine),
synthetic 100-byte frames every 20 ms from the first k members, server CPU from process CPU
time. Results (Windows dev machine, loopback): 20 members, talkers 1/3/10/20 → 6.7 / 6.9 /
13.9 / 18.7 % of one core, 19 014 packets/s out at 20 talkers, 100 % delivered; 50 members,
talkers 3/10/25/50 → 11 / 26 / 67 / 100 %, delivered 100 / 100 / 100 / 64 %. Decision
(ADR 0008): no speaker cap in S2; a cap needs RFC 6464 audio level from clients, recorded
with the alternative of one SFU worker per core. Client decode of 19 streams ≈ 19 × 29 µs
per 20 ms ≈ 2.8 % of a core (decode cost from the S1 step 1 benchmark).

## Session log 2026-11-03 (S2, step 5 — 20-member scenario)

New test `twenty_members_hear_every_talker_through_leave_switch_and_reconnect` in
`apps/desktop/tests/session.rs` (full client sessions, no lighter harness needed: with only
three senders each client decodes at most three streams). Local runs (Windows, debug):
`TURBO_PANCAKE_TWENTY members=20 talkers=3 all_heard_after_ms=1964..1976
recovered_after_ms=2379..2423 worst_concealed=0.0000 total_ms≈5.7 s`; test process CPU
measured from outside (`TotalProcessorTime`): 15.16 / 9.91 / 9.75 s for 7.3 / 6.0 / 6.0 s
wall. Full workspace: fmt OK, clippy OK, 77 tests passed twice in a row.
Not covered: all 20 talking at once (decode load N·(N−1)) — measured in step 6 together
with SFU CPU/egress.
CI run 41559716784 (commit 7de3154): attempt 1 — Windows, Ubuntu green; macOS passed the
20-member test but the two tests that ran right after it failed the < 3 % concealment
bound (`two_sessions_call_through_the_server` 10 %: 200 played, 113 by FEC, 20 concealed;
`vpn_without_udp_falls_back_to_the_websocket` ≈ 18 %), i.e. packets arrived in bursts.
Not reproduced locally with the whole session suite pinned to 3 logical CPUs (2 runs,
9/9). Attempt 2 (failed jobs re-run): all green incl. macOS. Recorded under issue 20.

## Session log 2026-11-03 (S2, step 4 — call lifecycle)

Server (`apps/app-server/src/signaling.rs`): `JoinRoom` while in another room leaves it
first (`PeerLeft{reason=SWITCHED}` to its members, SFU session ended, `RoomLeft{old}` to
the joiner before `RoomJoined`); a full target room is refused before leaving; repeated
`JoinRoom` of the current room re-sends `RoomJoined`; `LeaveRoom` of a room we are not in
just confirms. Proto: `LEAVE_REASON_SWITCHED = 4` (contract test), `ALREADY_IN_ROOM`
reserved. Client: a server-initiated `RoomLeft` for the current room ends the call.
Tests: 2 server tests, 2 session tests (room switch with 3 members, group reconnect).
Local (Windows, `apm-env.ps1`): fmt OK, clippy `-D warnings` OK, `cargo test --workspace
--locked` 76 passed.
CI run 41551356643 (commit ecb505e): Windows, Ubuntu, macOS arm64 (first green macOS since
run 41457062573, so the S2 code incl. steps 1–3 now passes on macOS too) and audit green.

## Session log 2026-11-03 (S2, step 3 — group call client)

Engine: `VoiceSender::set_voice_gate` (dBFS threshold, 15-frame hangover; below it frames
are not encoded or sent, the sequence number pauses and the RTP timestamp keeps running);
own `speaking`, `mic_db`, `frames_gated` in `EngineStatus`; `ReceiverStats::speaking`
(decoded speech above −45 dBFS before the local volume, 300 ms hangover). Jitter buffer:
transit by extended RTP timestamp (a pause is not jitter) and talkspurt detection
(timestamp − seq·frame grew) — found while designing: with contiguous sequence numbers the
old buffer would have dropped the next talkspurt as late and raised the target delay by the
pause length. `IncomingPacket` carries the RTP timestamp. Session: `Snapshot.members` is
`Vec<Member>` (peer id, name, SSRC, own volume, engine stream), `Command::SetMemberVolume`,
`Command::SetVoiceGate`; engine gain = call volume × member volume. UI: member list with a
speaking ring and a volume slider per member (updated in place so a dragged slider is not
rebuilt), voice activation checkbox + threshold slider, dB meter with the threshold mark;
`--voice-gate <dB>`; `--call-log` gains `streams`, `speaking`, `vad_db`, `frames_gated`,
`speaking_members`.
Local (Windows, through `apm-env.ps1`): fmt OK, clippy `-D warnings` OK,
`cargo test --workspace --locked` 71 passed (new: 3 pipeline, 2 jitter, 1 engine, 1 session).
GUI: `window-check.ps1` — window at the requested position, exit 0, UI renders the new
controls; but the window was foreground (known issue 21), so no further GUI runs.
CI run 41540292365 (commit 7c36c8d): Windows, Ubuntu (incl. the new engine and session
tests), audit green; macOS runner not acquired (cancelled, 0 steps).

## Session log 2026-11-02 (S2, step 1 — per-member audio)

Decision ADR 0008: one m-line, one SSRC per member, mapping by `TrackPublished`. Found in
str0m 0.24.1 on the way: (1) with several SSRCs on one m-line the receiver re-maps an
unknown SSRC carrying the `mid` extension onto the existing stream → the SFU no longer
negotiates `mid`; (2) the pacer queues by (mid, rid), a second stream without a rid was
never sent (first test run: clients received 0 packets) → one rid per forwarded stream.
Files: `proto/turbo_pancake/v1/signaling.proto`, `crates/protocol/tests/contract.rs`,
`crates/media-sfu/src/lib.rs`, `apps/app-server/src/signaling.rs`,
`crates/media-transport/src/call.rs`, `apps/desktop/src/session.rs`,
`apps/desktop/tests/session.rs`, `docs/ADR/0008-per-member-audio-streams.md`, ADR 0007,
`docs/{API,ARCHITECTURE,STAGES,PROJECT_STATE}.md`.
Local (Windows, through `apm-env.ps1`): fmt OK, clippy `-D warnings` OK,
`cargo test --workspace --locked` 64 passed; session suite 5× in a row green (serial).
CI run 41500008299 (commit 87294fc): Windows + audit green, macOS cancelled (runner),
Ubuntu failed `signaling_outage_ends_media_and_reconnects` ("audio after reconnect"): the
old stream's packets still queued in the engine re-created its peer after `remove_peer`
(a silent ghost stream next to the new one). Fixed: `RemovePeer` drains the incoming
queue first, and the session drops packets of SSRCs it no longer accepts (checked on the
call thread); the test now asserts exactly one stream after reconnect. Local: 64 passed,
session suite 4× green.
CI run 41503469373 (commit 9af5491): Windows, Ubuntu (incl. the 3-member and outage tests),
audit green; macOS runner not acquired (cancelled, 0 steps).

## Session log 2026-11-03 (S3, step 1 — capture + encode probe)

* CI 41661382739: Windows, Ubuntu, audit green; macOS arm64 again got no runner (issue 26 open).
* Reviewed and committed `tools/screen-probe` (clippy fixes, back in the workspace), added
  `--pattern` (non-activating moving test window on the captured monitor). Results in the S3
  table above; foreground sampled every 50 ms during a 6 s run: 0 of 112 samples.

## Session log 2026-11-03 (S3, step 3 — encoder/decoder library)

* Commit 349cebe (step 1 probe, ADR 0009) pushed. Owner decided H.264 licensing: OS/vendor
  codecs only (ADR 0009).
* New `crates/media-video` (Windows): hardware or OS software H.264 encoder MFT, Microsoft
  decoder MFT with DXVA; loopback tests and 1080p60 numbers in the S3 table; issue 29.
* CI 41696686532 (commit 8a1cd67): Windows, Ubuntu, audit green; macOS cancelled without a
  runner (issue 26). The three `media-video` loopback tests pass on the GPU-less Windows
  runner, but CI runs them without `--nocapture`, so whether they encoded (OS software
  encoder) or took the SKIP branch (no Media Foundation on the image) is **UNVERIFIED**.
* Local checks need the APM build environment (vcvars64, meson/ninja venv, clang-cl as
  CC/CXX, `nm`); with Git's `usr/bin` first on PATH its `link` shadows MSVC's linker.

## Session log 2026-11-04 (scope change — Windows first, ADR 0012)

* Owner decision: build and accept everything on Windows first; macOS and Linux after the
  whole Windows product (new stage S9). S1, S3, S4 → DONE (Windows) with owner-assisted
  items listed; CI matrix reduced to Windows (+ audit); CLAUDE.md and STAGES.md updated.
  Next: S5 on Windows.

## Session log 2026-11-04 (S4 — layers, previews, adaptation, load)

* Owner asked for S4 autonomously overnight. Implemented per ADR 0011 (see "Implemented"
  and the S4 table): commit 51296a9 (core) + this session's follow-up commit (load bench,
  NACK-based adaptation signal, GCC-style thresholds, `--test-recv-loss`, s4-trial,
  docs).
* Found on the way: (1) the first 1440p120 loopback run reached only 84 fps because the
  test decoded on the encoding thread — decoding moved to its own thread (as on a viewer):
  118–120 fps; (2) a reconfiguration dropped the old encoder's last frames (preview
  timestamps without a main frame) — they are now delivered; (3) receiver reports hide
  a lossy uplink when RTX repairs it, so the adapter barely moved at 15 % loss — the NACK
  share was added; at first it pushed 15 % random loss to the floor within 10 s, thresholds
  were set like GCC (≥ 10 % back off, 2–10 % hold) and the NACK share needs ≥ 100 packets.
* CI 41740440858 (51296a9): Windows, Ubuntu, macOS arm64, audit all green — the macOS
  job ran again, so known issue 26 is closed (session suite green on macOS after the SFU
  burst fix).
* Checks: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
  `cargo test --workspace --locked` (through `benchmarks/scripts/apm-env.ps1`) — all green
  locally; CI: see the commit after this log entry.
* Files: `proto/…/signaling.proto`, `crates/protocol/**`, `crates/media-sfu/**`,
  `crates/media-transport/src/{lib,call,video}.rs`, `crates/media-video/src/{adapt,lib}.rs`,
  `crates/media-video/src/win/share.rs`, `crates/media-video/tests/{loopback,share}.rs`,
  `apps/app-server/src/**`, `apps/desktop/src/**`, `apps/desktop/ui/main.slint`,
  `apps/desktop/tests/session.rs`, `benchmarks/harness/src/{main,sfu_screen}.rs`,
  `benchmarks/scripts/s4-trial.ps1`, `benchmarks/results/{s4-trial-*,sfu-screen-*,media-video-s4-*}`,
  `docs/{ADR/0011-*,API,STAGES,PROJECT_STATE,TESTING}.md`.

## Session log 2026-11-04 (S3 — share end to end, system audio, trials)

* Protocol + SFU + transport + desktop (see "Implemented"), commit 10e3c8e; ADR 0010, API.md.
* Found and fixed on the way: (1) a 1080p keyframe sent as one burst lost its early
  packets for good because str0m only repairs within 100 sequence numbers → paced sending
  (37 % → 91–100 % of frames at 3 % loss); (2) the frame assembler dropped the whole buffer
  when the first packet of a frame was lost (unit test added); (3) the viewer fell behind
  (32 fps, latency growing to 6 s) converting every frame → decode all, convert only the
  newest, conversion on 4 threads (10 → 3.9 ms); (4) process loopback also excludes child
  processes — the test plays from a process outside the tree (WMI).
* Trials on this machine (secondary monitor, no input): UDP 1080p60, WebSocket 1080p60,
  720p30 with the sharer leaving; numbers in the S3 table.
* Local checks need the APM environment (see the 2026-11-03 log): fmt, clippy -D warnings,
  `cargo test --workspace --locked --no-fail-fast` all green.

## Exact next task — after 2.x (2.0.0 released)

All plan phases 1–6 of `docs/FEATURES_PLAN.md` are implemented, incl. webcam (3.5),
picture-in-picture (3.6) and RNNoise (3.9); 2.0.0 is released (public v2.0.0 on GitHub;
personal installer built locally). Next chat:
1. Check the last CI run of PR #3 (`gh run list -R slvx666/turbo-pancake`); when green and
   the owner agrees, merge PR #3 into `main` (the v2.0.0 tag points at branch commit
   32e1523).
2. Owner-assisted list of the 2026-12-01 session (real camera, two machines, games with
   anti-cheat, friend's server update by guide §10).
3. Then by ADR 0012: S9 (macOS + Linux) — only with the owner's go-ahead and hardware.

## Previous next task — after the 2.x full interface (phases 2, 4, 5, 6)

Phases 1, 2, 4, 5 and 6 are done on the server, in the client core and in the interface
(branch `feat/phase1-foundation`, PR #3; no server change in the last session).
Next chat:
1. **Phase 3 — voice and screen like Discord** (FEATURES_PLAN part 3): group voice as a
   voice channel (silent join, `0006`), push-to-talk on a global key, global hotkeys,
   window/game share with app-only sound, webcam, picture-in-picture, connection test,
   call waiting. Start with 3.1–3.4 (P1).
2. Server package for friends with `docs/SERVER_FRIEND_GUIDE.md` §8 (migration 0005) —
   still not built.
3. Owner-assisted: voice messages recorded and played on real devices (the recorder uses
   the default microphone), Windows toasts with reply / accept on a real desktop,
   autostart after a reboot, previews of real sites, two real machines; after merge the
   personal installer + public release.

S9 (macOS + Linux) stays after S8 per ADR 0012 and needs the owner's go-ahead.

## Earlier next task — after S8 (Windows done)

S0–S8 are DONE on Windows. Next by ADR 0012 is **S9 (macOS + Linux port)**; it needs the
owner's decision to start and their Mac / Linux machines — ask before planning it. Until
then, the owner-assisted items are the useful work (none blocks S9):

1. Target server: done 2026-11-09 (874c6eb, all PASS incl. reboot). Left: the real uplink
   with remote clients (ADMIN.md §9), then set `TURBO_PANCAKE_MAX_HIGH_EGRESS_MBPS`; the
   owner removes `/etc/sudoers.d/90-tp-bench` and changes the account password.
2. Release key (`turbo-pancake-update keygen`) and a release with updates; Authenticode;
   Slint attribution is present in Settings → Account (ADR 0002).
3. Bump `[workspace.package] version` with the next server release so the server and
   client versions match (release.ps1 prints a note otherwise).
4. Older owner-assisted items: see the S1–S7 rows.

Push to GitHub works from this machine (2026-11-09); check CI after a push.

## Session log 2026-11-04 (S5 step 7 — TLS; S5 DONE (Windows))

* ADR 0014: private CA via `gen-cert`, server HTTPS + WSS, clients verify always
  (`--server-ca` or web PKI), no switch to disable it; `docs/DEPLOY-TLS.md`.
* `docs/ONBOARDING.md` written for a second developer who continues with S6.
* `s5-trial.ps1 -Tls` (HTTPS + WSS, private CA, `--server-ca`) green in all four phases:
  `benchmarks/results/s5-trial-tls-windows-2026-11-04.log`.
* Local `cargo test --workspace --no-fail-fast`: all green except
  `media-video::hardware_1440p120_real_time` (frame count; the GPU was busy with a game,
  same as the S5 step 5–6 run) — CI on an idle runner is the check. reqwest is built with
  `rustls-no-provider`: every client must be built with a rustls config from `crates/tls`
  (`Client::new()` panics without a provider).

## Session log 2026-11-04 (S5 steps 5–6 — desktop UI, two-client trial)

* Desktop UI (table above). Trial `s5-trial.ps1` green in all four phases
  (`benchmarks/results/s5-trial-windows-2026-11-04.log`); screenshots checked locally
  (Discord-like layout, states, banner), not committed (another window at the edge).
* Pitfalls: PowerShell 5.1 reads `.ps1` without BOM as ANSI (Cyrillic, dashes) — scripts
  are UTF-8 with BOM + CRLF; `pg_ctl start` with redirected output hangs PowerShell (the
  server inherits the handles) — started through CreateProcess without redirection;
  Slint: `row` is a reserved property name, `InputType.password`, `content-y`.
* Build throttling (`jobs = 2`) lifted at the owner's request.
* Local `cargo test --workspace --no-fail-fast`: 38 test groups green; 4 real-time GPU tests
  in `media-video` (`hardware_1080p60/1440p120_real_time`, `share.rs` frame-rate checks)
  failed on frame counts while a game used the GPU (37 % utilisation) — environmental, no
  media code changed; CI on an idle runner is the check.

## Session log 2026-11-04 (S5 steps 1–4 — protocol, server, client core)

* Plan + ADR 0013. PostgreSQL 17.11 portable binaries (EDB zip, owner approved) on the
  build drive; `TURBO_PANCAKE_PG_BIN` in the untracked `.cargo/config.toml`; CI uses the
  runner's preinstalled PostgreSQL (`PGBIN`, service not started).
* Server and client core implemented with tests (tables above). Lessons: Argon2 in an
  unoptimised build costs seconds per hash and starved parallel tests (the dev profile now
  optimises `argon2` / `blake2`); axum's graceful shutdown waits for WebSockets forever
  unless connections are told to end (shutdown watch channel); sqlx 0.8 keeps
  `libsqlite3-sys` in the resolver even without its sqlite feature, so the client uses
  rusqlite 0.32 (same `libsqlite3-sys` 0.30).
* Behaviour change: a server bound off loopback refuses anonymous calls unless
  `--anonymous-calls true` (needed for call trials on a public IP until S6 binds calls to
  accounts) and refuses accounts over plain HTTP unless `--insecure-allow-plaintext`.
* Local builds run with `jobs = 2` (the owner uses the machine meanwhile).
* Bug found by the client restart test and fixed: `/changes` read the conversation's
  `change_seq` *after* the page, so a message committed in between was skipped by the
  client's cursor and its event then dropped as a duplicate. The counter is now read
  first and the page limited to it (writers commit in `change_seq` order under the row
  lock). Three repeated runs of both suites green after the fix.

## Previous next-task list — S5 (before ADR 0012)

1. Was: check CI (done: 41744388558 green), write the S5 plan, owner-assisted items for
   S1/S3/S4 — now owner-assisted pending, not blockers.

## Previous next-task list — S4

1. ~~Check CI~~; ~~S4 plan~~; ~~implementation, load scenarios, trials~~ — done 2026-11-04.
   Owner-assisted items moved to the S5 list (item 3).

## Previous next-task list — S3 step 3 (rest) and step 4

1. ~~Move capture into `crates/media-video`~~ — done 2026-11-04 (`win::capture`, `ScreenShare`).
2. ~~Step 4: H.264 video track through the SFU~~ — done 2026-11-04.

## Previous next-task list — S3 step 2/3

1. ~~Owner decision on H.264 licensing~~ — done: ADR 0009, OS/vendor codecs only.
2. S3 step 3 (`docs/STAGES.md`): `crates/media-video` — move the probe's capture → convert →
   encode pipeline into a library with a capture thread, a depth-1 latest-frame slot,
   keyframe request and runtime bitrate; add the decoder (MS H.264 MFT with D3D11 manager,
   verify DXVA is used) and a loopback test encode → decode on Windows (frame count, size,
   latency). Then step 4 (H.264 video track through the SFU).

## Previous next-task list — start S3

0. ~~Check known issue 26; commit `tools/screen-probe`~~ — done 2026-11-03 (issue 26 still open).
1. ~~Write the S3 plan~~ (in `docs/STAGES.md`). Was: write the S3 plan in `docs/STAGES.md` from spec §5.1/§5.2, §14, §17 S3 and ADR 0005
   (capture, system audio without our own sound, hardware codecs — all UNVERIFIED there):
   capture spike per OS (Windows: Windows.Graphics.Capture monitor item → D3D11 texture;
   macOS: ScreenCaptureKit; Linux: xdg-desktop-portal + PipeWire), hardware encoder probe
   and a 1080p60 encode spike (NVENC / Media Foundation on Windows, VideoToolbox on macOS,
   VA-API on Linux), system-audio capture excluding the messenger (Windows process
   loopback exclude, macOS `excludesCurrentProcessAudio`, Linux PipeWire routing).
2. Owner decision recorded in ADR 0005 before S3: H.264 licensing / dynamic linking of
   codecs. Raise it with the owner with options; do not pick silently.
3. First runnable piece: a `tools/` probe that lists monitors and hardware encoders and
   captures + encodes 10 s of the primary monitor at 1080p60 on Windows, reporting real
   FPS, encode latency and bitrate as JSON in `benchmarks/results/` (GUI/capture runs:
   secondary monitor only, launched through CreateProcess, never take focus).

## Previous next-task list — S1 (plan in `docs/STAGES.md` → "S1 plan")

1. ~~AudioEngine~~ — done (see session log above).
2. ~~APM~~ — done, green on 3 OS. When the desktop starts using `media-audio` (item 4),
   depend on it with `features = ["apm"]` and move the meson/ninja/llvm-tools/clang-cl
   setup from job `apm` into the main CI job.
3. ~~Call driver~~ — done (`CallDriver`, see session log).
4. ~~Desktop signaling client + call UI + two clients on this machine~~ — done (see log).
5. ~~Call between two homes~~ — works by ear (owner + tester, 2026-11-02); a measured run
   with `--call-log` on both sides (with and without VPN) is still to be recorded.
   Was: the call between two homes with the SFU build (the tester runs the new
   `turbo-pancake-app-server --bind 0.0.0.0:7878`, TCP 7878 forwarded, UDP 7878 optional;
   both run the new client, with and without VPN; record transport, RTT, loss, played/FEC/
   concealed from `--call-log`), then the owner-assisted audible trial — two machines on one LAN (or headphones on one
   machine): `turbo-pancake-app-server --bind 0.0.0.0:7878` on one, clients with
   `--server ws://<ip>:7878/v1/signal --room test --call-log`, talk, toggle NS/AEC/mute,
   switch devices in the UI; record speech quality, echo, device switching. Needs the owner.
6. macOS and Linux real-device runs of `voice-trial` (owner's M4; a Linux box with X11 and
   Wayland) — required before S1 DONE (spec §17 S1).
7. DTLS backend benchmark (aws-lc-rs vs wincrypto) in the spike → ADR 0003.
8. ~~Server-reflexive (STUN) candidates~~ — done 2026-11-02 (see log); verify with the remote
   tester (two homes, server on the tester's public IP): superseded by ADR 0007.
