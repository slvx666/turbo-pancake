//! turbo-pancake desktop client (native window + group voice room).
//!
//! Command line (all optional):
//!   `--server <url>` — signaling endpoint (default: `TURBO_PANCAKE_DEFAULT_SERVER` set at
//!       build time, else `ws://127.0.0.1:7878/v1/signal`).
//!   `--name <display name>` — shown to the other member (default: OS user name).
//!   `--room <id>` — join this room right after start (scripted trials without input).
//!   `--mute` — start with the microphone muted.
//!   `--remote-volume <0..200>` — playback volume of the call in percent.
//!   `--voice-gate <dB>` — start with voice activation at this threshold (dBFS, -60..0).
//!   `--call-log` — print a `TURBO_PANCAKE_CALL key=value …` status line every second.
//!   `--media <auto|udp|tcp>` — how call media reaches the server: UDP with a fallback
//!       to the WebSocket (default), UDP only, or always through the WebSocket (TCP).
//!   `--test-block-udp` — test impairment: drop every UDP media datagram (a VPN that
//!       carries no UDP); with `--media auto` the call must move to the WebSocket.
//!   `--test-send-loss <0..1>` — test impairment: drop this share of outgoing media.
//!   `--test-recv-loss <0..1>` — test impairment: drop this share of incoming media.
//!   `--share <N|synthetic>` — share monitor N (index in the monitor list) or a generated
//!       test picture once in the room (scripted S3 trials).
//!   `--share-quality <qhd120|hd60|hd30>` — at most 1440p120 (20 Mbit/s), 1080p60
//!       (8 Mbit/s, default) or 720p30; fitted to the monitor (no upscaling, no more
//!       frames than its refresh rate).
//!   `--fixed-quality` — keep the chosen quality (no adaptation to the network).
//!   `--watch` — watch the first share that appears.
//!   `--watch-layer <auto|high|low>` — the layer to ask for when watching (default auto).
//!   `--max-previews <N>` — previews received at once, one page of the grid (1–50, 24).
//!   `--no-previews` — start with previews hidden (none received).
//!   `--share-window` — show the watched share in its own window (`--fullscreen`: full
//!       screen on the monitor of that window).
//!   `--share-no-audio` — share without the computer's sound.
//!   `--smoke-exit-after-ms <N>` — benchmark/smoke mode: print machine-readable
//!       markers on stdout and quit after N ms:
//!       `TURBO_PANCAKE_FIRST_FRAME <ms since main> <renderer>` — after the first painted frame;
//!       `TURBO_PANCAKE_EXIT` — right before the process exits.
//!   `--window-pos <X>,<Y>` — initial outer position in physical pixels
//!       (e.g. place the window on a secondary monitor during tests).
//!   `--no-activate` — create the window without activating it, so it does not
//!       take keyboard focus from the user's current window.
//!   `--window-size <W>x<H>` — initial inner size in physical pixels (layout checks).
//!   `--open-settings` — start with the application settings panel open (snapshots).
//!   `--sidebar-open`, `--call-tab <0|1>` — narrow-window state for snapshots: sidebar
//!       shown, call controls (0) or screen shares (1).
//!   `--server-ca <pem>` — trust only this CA for `wss://` / `https://` (a server with a
//!       private certificate, e.g. reached by IP address; `gen-cert` of the server makes
//!       it). Without it the CA file named by `TURBO_PANCAKE_DEFAULT_SERVER_CA` at build
//!       time is used, else the public web PKI. Certificates are always verified.
//!   Messenger (S5), the server's HTTP API is derived from `--server`:
//!   `--profile <name>` — local profile: its own stored session and cache (several
//!       clients on one machine, default `default`).
//!   `--login <username>` — sign in at start (password from `TURBO_PANCAKE_PASSWORD`,
//!       never on the command line); `--register` creates the account instead.
//!   `--chat-with <username>` — open the direct conversation with this user.
//!   `--send <text>` — send this message once the conversation is open (repeatable).
//!   `--send-file <path>` — send one file through the same queue as the attach button.
//!   `--call-cycles <1..20>` — with `--call`, repeat calls for native resource trials.
//!   `--block` — block the `--chat-with` user once the conversation is open.
//!   `--chat-log` — print `TURBO_PANCAKE_CHAT …` lines on every messenger update.
//!   Window lifecycle (S7): closing the window hides it to the tray icon when the
//!   profile's setting allows it; the icon's "Выйти" or "Выйти из приложения" exits.
//!   `--trial-tray` — scripted lifecycle trial: close the window to the tray, restore it
//!   through the tray's own message path, exit through the tray menu command, printing
//!   `TURBO_PANCAKE_TRAY …` / `TURBO_PANCAKE_LIFECYCLE …` / `TURBO_PANCAKE_EXIT`.
//!   Smoke runs without it add no tray icon.
//!   One client per `--profile`: a second launch shows the running client's window and
//!   exits (`TURBO_PANCAKE_SINGLE_INSTANCE forwarded=…`). Smoke runs skip the check
//!   unless `--single-instance`; `--multi-instance` always skips it.
//!   `--trial-close-after-ms <N>` — close the window to the tray after N ms (trials;
//!   hiding is allowed even where the shell shows no icon).
//!   Connection banner (S7): with `--chat-log` every change prints
//!   `TURBO_PANCAKE_BANNER kind=<none|restored|reconnecting|offline> text="…"`.
//!   `--snapshot-banner-dir <dir>` — own-window snapshot of each new banner kind.
//!   `--trial-input <text>` — once the scripted conversation is open, type this text
//!   into the message field and the room field (unsent input); banner lines then add
//!   `input_kept=<bool>`.
//!   Updates (S7, ADR 0016): the client checks `/v1/update/manifest` against the keys
//!   pinned at build time and installs through the launcher from the settings panel.
//!   `--trial-update` — install an available update and restart without input; prints
//!   `TURBO_PANCAKE_UPDATE status=… version=…` lines (also with `--chat-log`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::Model;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::event_loop::ActiveEventLoop;
use slint::winit_030::winit::window::{Window as WinitWindow, WindowId};
use slint::winit_030::{CustomApplicationHandler, EventResult};
use turbo_pancake_desktop::alerts::{self, Alerts, Target};
use turbo_pancake_desktop::app_settings::{self, AppSettings};
use turbo_pancake_desktop::instance;
use turbo_pancake_desktop::screen::PictureSlot;
use turbo_pancake_desktop::screen::PresentTarget;
use turbo_pancake_desktop::screen::PreviewSlots;
use turbo_pancake_desktop::session::{
    Command, CommandSender, Session, SessionConfig, Snapshot, TransportPref, WatchLayer,
};
use turbo_pancake_desktop::tray::{Tray, TrayEvent};
use turbo_pancake_desktop::ui_scale;
use turbo_pancake_desktop::video_surface::VideoSurface;
use turbo_pancake_desktop::view::{self, MemberView, ShareRowView};
use turbo_pancake_media_audio::{CpalIo, DspConfig, device};
use turbo_pancake_media_video::{MonitorInfo, ShareConfig, ShareSource};
use turbo_pancake_protocol::validate_display_name;

slint::include_modules!();

mod connection_ui;
mod messenger_ui;
mod update_ui;

#[derive(Default)]
struct Args {
    background: bool,
    simulate_audio: bool,
    snapshot: Option<String>,
    snapshot_after_ms: Option<u64>,
    smoke_exit_after_ms: Option<u64>,
    window_pos: Option<(i32, i32)>,
    no_activate: bool,
    server: Option<String>,
    name: Option<String>,
    room: Option<String>,
    mute: bool,
    /// Percent, 0–200.
    remote_volume: Option<f32>,
    voice_gate: Option<f32>,
    call_log: bool,
    send_loss: f32,
    recv_loss: f32,
    media: Option<TransportPref>,
    block_udp: bool,
    share: Option<ShareSource>,
    /// 0 = 1440p120, 1 = 1080p60, 2 = 720p30.
    share_quality: i32,
    fixed_quality: bool,
    watch: bool,
    watch_layer: Option<WatchLayer>,
    max_previews: Option<usize>,
    no_previews: bool,
    share_window: bool,
    fullscreen: bool,
    share_no_audio: bool,
    chat: messenger_ui::Script,
    server_ca: Option<String>,
    trial_tray: bool,
    single_instance: bool,
    multi_instance: bool,
    dev_room: bool,
    trial_close_after_ms: Option<u64>,
    window_size: Option<(u32, u32)>,
    open_settings: bool,
    sidebar_open: bool,
    call_tab: i32,
    snapshot_banner_dir: Option<String>,
    trial_update: bool,
}

fn parse_args() -> Args {
    let mut out = Args {
        share_quality: 1,
        ..Args::default()
    };
    out.chat.profile = "default".into();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--simulate-audio" => out.simulate_audio = true,
            "--trial-chat-switch" => out.chat.trial_switch = true,
            "--trial-input" => out.chat.trial_input = args.next(),
            "--snapshot-banner-dir" => out.snapshot_banner_dir = args.next(),
            "--trial-update" => out.trial_update = true,
            "--snapshot" => out.snapshot = args.next(),
            "--snapshot-after-ms" => {
                out.snapshot_after_ms = args.next().and_then(|v| v.parse().ok())
            }
            "--group-title" => out.chat.group_title = args.next(),
            "--group-members" => {
                out.chat.group_members = args
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .map(str::to_owned)
                    .collect()
            }
            "--open-group" => out.chat.open_group = args.next(),
            "--call" => out.chat.call = true,
            "--auto-join-call" => out.chat.auto_join = true,
            "--auto-decline-call" => out.chat.auto_decline = true,
            "--trial-tray" => out.trial_tray = true,
            "--single-instance" => out.single_instance = true,
            "--multi-instance" => out.multi_instance = true,
            "--dev-room" => out.dev_room = true,
            "--trial-close-after-ms" => {
                out.trial_close_after_ms = args.next().and_then(|v| v.parse().ok())
            }
            "--leave-call-after-ms" => {
                out.chat.leave_after_ms = args.next().and_then(|v| v.parse().ok())
            }
            "--call-cycles" => {
                out.chat.call_cycles = args
                    .next()
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1)
                    .clamp(1, 20);
            }
            "--smoke-exit-after-ms" => {
                out.smoke_exit_after_ms = args.next().and_then(|v| v.parse().ok());
            }
            "--window-pos" => {
                out.window_pos = args.next().and_then(|v| {
                    let (x, y) = v.split_once(',')?;
                    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
                });
            }
            "--no-activate" => out.no_activate = true,
            // Autostart with Windows (FEATURES_PLAN 6.2): start hidden in the tray.
            "--background" => out.background = true,
            "--window-size" => {
                out.window_size = args.next().and_then(|v| {
                    let (w, h) = v.split_once('x')?;
                    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
                });
            }
            "--open-settings" => out.open_settings = true,
            "--sidebar-open" => out.sidebar_open = true,
            "--call-tab" => out.call_tab = args.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--server" => out.server = args.next(),
            "--name" => out.name = args.next(),
            "--room" => out.room = args.next(),
            "--mute" => out.mute = true,
            "--remote-volume" => {
                out.remote_volume = args.next().and_then(|v| v.parse().ok());
            }
            "--voice-gate" => {
                out.voice_gate = args
                    .next()
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(|v| v.clamp(view::METER_FLOOR_DB, 0.0));
            }
            "--call-log" => out.call_log = true,
            "--media" => {
                out.media = match args.next().as_deref() {
                    Some("udp") => Some(TransportPref::Udp),
                    Some("tcp" | "websocket") => Some(TransportPref::Tunnel),
                    _ => Some(TransportPref::Auto),
                };
            }
            "--test-block-udp" => out.block_udp = true,
            "--share" => {
                out.share = match args.next().as_deref() {
                    Some("synthetic") => Some(ShareSource::Synthetic),
                    Some(n) => n.parse().ok().map(ShareSource::Monitor),
                    None => None,
                };
            }
            "--share-quality" => {
                out.share_quality = match args.next().as_deref() {
                    Some("qhd120") => 0,
                    Some("hd30") => 2,
                    _ => 1,
                };
            }
            "--fixed-quality" => out.fixed_quality = true,
            "--watch" => out.watch = true,
            "--watch-layer" => {
                out.watch_layer = match args.next().as_deref() {
                    Some("high") => Some(WatchLayer::High),
                    Some("low") => Some(WatchLayer::Low),
                    _ => Some(WatchLayer::Auto),
                };
            }
            "--max-previews" => {
                out.max_previews = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .map(|n: usize| n.clamp(1, turbo_pancake_protocol::MAX_PREVIEWS));
            }
            "--no-previews" => out.no_previews = true,
            "--share-window" => out.share_window = true,
            "--fullscreen" => out.fullscreen = true,
            "--share-no-audio" => out.share_no_audio = true,
            "--server-ca" => out.server_ca = args.next(),
            "--profile" => {
                if let Some(p) = args.next().filter(|p| {
                    !p.is_empty()
                        && p.len() <= 32
                        && p.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                }) {
                    out.chat.profile = p;
                }
            }
            "--login" => out.chat.login = args.next(),
            "--register" => out.chat.register = true,
            "--chat-with" => out.chat.chat_with = args.next(),
            "--send" => out.chat.send.extend(args.next()),
            "--send-file" => out.chat.send_file = args.next().map(std::path::PathBuf::from),
            "--chat-log" => out.chat.chat_log = true,
            "--block" => out.chat.block = true,
            "--test-recv-loss" => {
                out.recv_loss = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0f32)
                    .clamp(0.0, 1.0);
            }
            "--test-send-loss" => {
                out.send_loss = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0f32)
                    .clamp(0.0, 1.0);
            }
            _ => {}
        }
    }
    out.chat.repeat_call = out.chat.call && out.chat.call_cycles > 1;
    out
}

/// Reports the first painted frame: `about_to_wait` runs after every event of
/// a loop iteration has been handled, i.e. after the first `RedrawRequested`
/// has been rendered. Works for every renderer (the Slint rendering notifier
/// is unavailable for the software renderer).
struct FirstFrameProbe {
    started: Instant,
    redraw_seen: bool,
    reported: bool,
    renderer: Rc<Cell<&'static str>>,
}

impl CustomApplicationHandler for FirstFrameProbe {
    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        _winit_window: Option<&WinitWindow>,
        _slint_window: Option<&slint::Window>,
        event: &WindowEvent,
    ) -> EventResult {
        if matches!(event, WindowEvent::RedrawRequested) {
            self.redraw_seen = true;
        }
        EventResult::Propagate
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) -> EventResult {
        if self.redraw_seen && !self.reported {
            self.reported = true;
            println!(
                "TURBO_PANCAKE_FIRST_FRAME {} {}",
                self.started.elapsed().as_millis(),
                self.renderer.get()
            );
        }
        EventResult::Propagate
    }
}

/// Device ids behind the combo box entries (index 0 = system default).
#[derive(Default)]
struct DeviceIds {
    inputs: Vec<String>,
    outputs: Vec<String>,
}

fn pick(ids: &[String], index: i32) -> Option<String> {
    usize::try_from(index)
        .ok()
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| ids.get(i).cloned())
}

/// Updates the member list in place, so a slider being dragged is not rebuilt every
/// status update; the list is replaced only when members come or go.
fn show_members(w: &MainWindow, members: Vec<MemberView>) {
    let model = w.get_members();
    let old: Vec<MemberRow> = model
        .as_any()
        .downcast_ref::<slint::VecModel<MemberRow>>()
        .map(|l| l.iter().collect())
        .unwrap_or_default();
    let rows: Vec<MemberRow> = members
        .into_iter()
        .map(|m| {
            let ssrc = m.camera_ssrc.map_or(0, |s| s as i32);
            // A tile keeps its camera picture while the stream stays the same (pictures
            // arrive through `show_pictures`).
            let kept = old
                .iter()
                .find(|o| o.peer_id.as_str() == m.peer_id && o.video_ssrc == ssrc && ssrc != 0);
            MemberRow {
                initials: turbo_pancake_desktop::chat::initials(&m.name).into(),
                avatar: turbo_pancake_desktop::chat::avatar_index(&m.peer_id),
                peer_id: m.peer_id.into(),
                name: m.name.into(),
                speaking: m.speaking,
                volume: m.volume_pct,
                info: m.info.into(),
                video: kept.map(|k| k.video.clone()).unwrap_or_default(),
                has_video: kept.is_some_and(|k| k.has_video),
                video_ssrc: ssrc,
            }
        })
        .collect();
    let Some(list) = model.as_any().downcast_ref::<slint::VecModel<MemberRow>>() else {
        w.set_members(slint::ModelRc::new(slint::VecModel::from(rows)));
        return;
    };
    let same_people = list.row_count() == rows.len()
        && rows
            .iter()
            .enumerate()
            .all(|(i, r)| list.row_data(i).is_some_and(|o| o.peer_id == r.peer_id));
    if !same_people {
        list.set_vec(rows);
        return;
    }
    for (i, r) in rows.into_iter().enumerate() {
        if list.row_data(i).as_ref() != Some(&r) {
            list.set_row_data(i, r);
        }
    }
}

/// Updates the share list; a row keeps its preview picture while its preview stream
/// stays the same (pictures arrive through [`show_pictures`]).
fn show_shares(w: &MainWindow, shares: Vec<ShareRowView>) {
    let model = w.get_shares();
    let list = model.as_any().downcast_ref::<slint::VecModel<ShareRow>>();
    let old: Vec<ShareRow> = list.map(|l| l.iter().collect()).unwrap_or_default();
    let rows: Vec<ShareRow> = shares
        .into_iter()
        .map(|s| {
            let ssrc = s.preview_ssrc.map_or(0, |v| v as i32);
            let kept = old
                .iter()
                .find(|o| o.peer_id.as_str() == s.peer_id && o.preview_ssrc == ssrc && ssrc != 0);
            ShareRow {
                peer_id: s.peer_id.into(),
                name: s.name.into(),
                info: s.info.into(),
                watching: s.watching,
                preview: kept.map(|k| k.preview.clone()).unwrap_or_default(),
                has_preview: kept.is_some_and(|k| k.has_preview),
                preview_ssrc: ssrc,
            }
        })
        .collect();
    match list {
        Some(list) if list.iter().eq(rows.iter().cloned()) => {}
        Some(list) if list.row_count() == rows.len() => {
            for (i, r) in rows.into_iter().enumerate() {
                if list.row_data(i).as_ref() != Some(&r) {
                    list.set_row_data(i, r);
                }
            }
        }
        Some(list) => list.set_vec(rows),
        None => w.set_shares(slint::ModelRc::new(slint::VecModel::from(rows))),
    }
}

fn monitor_label(m: &MonitorInfo) -> String {
    format!(
        "Монитор {} — {}×{} @ {} Гц{}",
        m.index + 1,
        m.width,
        m.height,
        m.refresh_hz,
        if m.primary { " (основной)" } else { "" }
    )
}

/// The share settings for a quality index (0 = 1440p120, 1 = 1080p60, 2 = 720p30),
/// fitted to the monitor.
fn share_config(
    source: ShareSource,
    quality: i32,
    adaptive: bool,
    monitors: &[MonitorInfo],
) -> ShareConfig {
    let mut c = match quality {
        0 => ShareConfig::qhd120(source),
        2 => ShareConfig::hd30(source),
        _ => ShareConfig::hd60(source),
    };
    c.adaptive = adaptive;
    match source {
        ShareSource::Monitor(i) => match monitors.iter().find(|m| m.index == i) {
            Some(m) => c.fitted((m.width, m.height), m.refresh_hz),
            None => c,
        },
        ShareSource::Synthetic | ShareSource::Window(_) | ShareSource::Camera(_) => c,
    }
}

/// Switches the compositor's blend-with-the-desktop mode off for a live window
/// (`opaque.rs`); `false` while the window does not exist yet.
fn make_opaque(window: &slint::Window) -> bool {
    native_handle(window).is_some_and(turbo_pancake_desktop::opaque::disable_blur_behind)
}

/// The native (Win32) handle of a live window.
pub(crate) fn native_handle(window: &slint::Window) -> Option<isize> {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    window
        .with_winit_window(|w| match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
            _ => None,
        })
        .flatten()
}

/// Height of the share window's own bar (title, buttons) above the picture, logical px.
const SHARE_BAR: f32 = 36.0;

/// Keeps the GPU surface of the share window in step with that window: created when the
/// window exists, laid out under its bar, shown only while pictures really arrive on the
/// GPU path (otherwise the Slint image under it shows them), gone with the window.
fn sync_video_surface(
    main: &MainWindow,
    share: Option<&ShareWindow>,
    surface: &mut Option<VideoSurface>,
    target: &PresentTarget,
) {
    let Some(sw) = share else {
        if surface.take().is_some() {
            target.set_window(0);
        }
        return;
    };
    if surface.is_none()
        && let Some(parent) = native_handle(sw.window())
    {
        *surface = VideoSurface::new(parent);
        if let Some(s) = surface.as_ref() {
            target.set_window(s.hwnd());
        }
    }
    let Some(s) = surface.as_ref() else {
        return;
    };
    let size = sw.window().size();
    let bar = (SHARE_BAR * sw.window().scale_factor()).round() as i32;
    s.place(0, bar, size.width as i32, size.height as i32 - bar);
    let active = target.active();
    s.show(active);
    if active {
        // No CPU pictures arrive now: the status text is refreshed here.
        let info = main.get_viewer_info();
        if sw.get_info() != info {
            sw.set_info(info);
        }
        if !sw.get_has_picture() {
            sw.set_has_picture(true);
        }
    }
}

/// After the main window was shown again or the system may have dropped its surface:
/// opaque mode on the (possibly new) native window and one full repaint. Repeated a
/// moment later, when a window created by this very call exists.
fn refresh_main(w: &MainWindow) {
    sync_picture_clock();
    make_opaque(w.window());
    // Taskbar flash and badge follow the live native window.
    if let Some(h) = native_handle(w.window()) {
        alerts::with(|a| a.set_main_window(h));
    }
    w.invoke_repaint();
    let weak = w.as_weak();
    slint::Timer::single_shot(Duration::from_millis(150), move || {
        if let Some(w) = weak.upgrade() {
            let opaque = make_opaque(w.window());
            if let Some(h) = native_handle(w.window()) {
                alerts::with(|a| a.set_main_window(h));
            }
            w.invoke_repaint();
            // Scripted runs: the mode was switched off on the live native window (after a
            // restore from the tray that is a new window).
            if TRIAL_MARKERS.load(std::sync::atomic::Ordering::Relaxed) {
                println!(
                    "TURBO_PANCAKE_WINDOW opaque={opaque} visible={}",
                    w.window().is_visible()
                );
            }
        }
    });
}

/// Smoke and trial runs print machine-readable markers.
static TRIAL_MARKERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn refresh_share(w: &ShareWindow) {
    make_opaque(w.window());
    w.invoke_repaint();
    let weak = w.as_weak();
    slint::Timer::single_shot(Duration::from_millis(150), move || {
        if let Some(w) = weak.upgrade() {
            make_opaque(w.window());
            w.invoke_repaint();
        }
    });
}

/// The watched share in its own window (spec §5.1), created on demand.
type ShareWindowSlot = Rc<std::cell::RefCell<Option<ShareWindow>>>;

thread_local! {
    static PICTURE_CLOCK: std::cell::RefCell<Option<Rc<PictureClock>>> = const { std::cell::RefCell::new(None) };
}

fn sync_picture_clock() {
    PICTURE_CLOCK.with_borrow(|clock| {
        if let Some(clock) = clock {
            clock.sync();
        }
    });
}

fn open_share_window(main: &MainWindow, slot: &ShareWindowSlot, fullscreen: bool) {
    let mut cell = slot.borrow_mut();
    if cell.is_none() {
        let Ok(win) = ShareWindow::new() else {
            return;
        };
        let (weak_main, weak_slot) = (main.as_weak(), Rc::downgrade(slot));
        let close = move || {
            if let Some(slot) = weak_slot.upgrade()
                && let Some(w) = slot.borrow_mut().take()
            {
                let _ = w.hide();
            }
            if let Some(m) = weak_main.upgrade() {
                m.set_share_window_open(false);
                m.global::<X3>().set_pip_open(false);
                m.global::<X3>().set_pip_peer("".into());
                // A camera shown over the other windows closes alone; the watched share
                // ends with its window as before.
                if PIP_PEER.with_borrow_mut(Option::take).is_none() {
                    m.invoke_watch("".into());
                }
            }
        };
        let close2 = close.clone();
        win.on_close_window(close);
        win.window().on_close_requested(move || {
            close2();
            slint::CloseRequestResponse::HideWindow
        });
        let weak = win.as_weak();
        win.on_fullscreen_changed(move |on| {
            if let Some(w) = weak.upgrade() {
                w.window().set_fullscreen(on);
                refresh_share(&w);
            }
        });
        let (weak, weak_main) = (win.as_weak(), main.as_weak());
        win.on_pip_changed(move |on| {
            if let (Some(w), Some(m)) = (weak.upgrade(), weak_main.upgrade()) {
                apply_pip(&m, &w, on);
            }
        });
        let weak = win.as_weak();
        win.on_start_drag(move || {
            if let Some(w) = weak.upgrade() {
                let _ = w.window().with_winit_window(|ww| ww.drag_window());
            }
        });
        if win.show().is_err() {
            return;
        }
        *cell = Some(win);
    }
    if let Some(w) = cell.as_ref() {
        w.set_fullscreen(fullscreen);
        w.window().set_fullscreen(fullscreen);
        if pip_peer().is_none() {
            w.set_share_name(main.get_watching_name());
        }
        refresh_share(w);
    }
    main.set_share_window_open(true);
}

fn frame_clock_needed(
    watching: bool,
    previews: bool,
    main_visible: bool,
    share_visible: bool,
) -> bool {
    (watching && (main_visible || share_visible)) || (previews && main_visible)
}

thread_local! {
    /// Picture-in-picture of a member's camera (2.x phase 3.6): whose camera the share
    /// window shows instead of the watched share.
    static PIP_PEER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn pip_peer() -> Option<String> {
    PIP_PEER.with_borrow(Clone::clone)
}

/// Picture-in-picture on / off for the share window: small, frameless, above every
/// window, in the corner of the main window's monitor; back to a normal window.
fn apply_pip(main: &MainWindow, win: &ShareWindow, on: bool) {
    win.set_pip(on);
    let (w, h) = if on { (400.0, 225.0) } else { (1280.0, 720.0) };
    win.window().set_size(slint::LogicalSize::new(w, h));
    if let (Some(hwnd), Some(near)) = (native_handle(win.window()), native_handle(main.window())) {
        let scale = win.window().scale_factor();
        let size = ((w * scale).round() as i32, (h * scale).round() as i32);
        turbo_pancake_desktop::float_window::pip(hwnd, near, size, on);
    }
    main.global::<X3>().set_pip_open(on);
    refresh_share(win);
}

/// Opens the share window in picture-in-picture: the watched share (`peer` = None) or a
/// member's camera.
fn open_pip(main: &MainWindow, slot: &ShareWindowSlot, peer: Option<String>) {
    PIP_PEER.with_borrow_mut(|p| *p = peer.clone());
    open_share_window(main, slot, false);
    if let Some(win) = slot.borrow().as_ref() {
        if let Some(p) = &peer {
            let name = (0..main.get_members().row_count())
                .filter_map(|i| main.get_members().row_data(i))
                .find(|m: &MemberRow| m.peer_id.as_str() == p)
                .map(|m| format!("Камера: {}", m.name))
                .unwrap_or_else(|| "Камера".into());
            win.set_share_name(name.into());
            win.set_has_picture(false);
            win.set_info("".into());
        }
        apply_pip(main, win, true);
    }
    main.global::<X3>()
        .set_pip_peer(peer.unwrap_or_default().into());
}

struct PictureClock {
    _timer: Rc<slint::Timer>,
    running: std::cell::Cell<bool>,
    sync: Box<dyn Fn()>,
}

impl PictureClock {
    fn sync(&self) {
        (self.sync)();
    }
}

/// Runs only while a visible picture can arrive. The viewer retains just the newest
/// picture, so a hidden window never builds a frame queue.
fn show_pictures(
    window: &MainWindow,
    slot: PictureSlot,
    previews: PreviewSlots,
    cameras: PreviewSlots,
    share_window: ShareWindowSlot,
    target: std::sync::Arc<PresentTarget>,
) -> Rc<PictureClock> {
    let weak = window.as_weak();
    Rc::new_cyclic(|clock: &std::rc::Weak<PictureClock>| {
        let timer = Rc::new(slint::Timer::default());
        let mut surface: Option<VideoSurface> = None;
        let mut last_serial = 0;
        let mut preview_serials: std::collections::HashMap<i32, u64> = Default::default();
        let mut camera_serials: std::collections::HashMap<i32, u64> = Default::default();
        let mut pip_serial = 0u64;
        let tick_cameras = cameras.clone();
        let (tick_slot, tick_previews) = (slot.clone(), previews.clone());
        let (tick_share, tick_window) = (share_window.clone(), weak.clone());
        let tick_clock = clock.clone();
        let tick = move || {
            let Some(w) = tick_window.upgrade() else {
                return;
            };
            let picture = tick_slot.lock().unwrap().take();
            let sw = tick_share.borrow();
            let camera_pip = pip_peer();
            match picture {
                Some(p) if p.serial != last_serial => {
                    last_serial = p.serial;
                    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        &p.rgba, p.width, p.height,
                    );
                    let image = slint::Image::from_rgba8(buffer);
                    if let Some(sw) = sw.as_ref().filter(|_| camera_pip.is_none()) {
                        sw.set_picture(image.clone());
                        sw.set_has_picture(true);
                        sw.set_info(w.get_viewer_info());
                    }
                    w.set_screen_picture(image);
                    w.set_has_picture(true);
                }
                Some(_) => {}
                None if w.get_watching().is_empty() && w.get_has_picture() => {
                    w.set_has_picture(false);
                    w.set_screen_picture(slint::Image::default());
                }
                None => {}
            }
            // Cameras: each visible tile's newest picture, our own, the one over the
            // other windows.
            {
                let slots = tick_cameras.lock().unwrap();
                let model = w.get_members();
                if let Some(list) = model.as_any().downcast_ref::<slint::VecModel<MemberRow>>() {
                    for i in 0..list.row_count() {
                        let Some(mut row) = list.row_data(i) else {
                            continue;
                        };
                        if row.video_ssrc == 0 {
                            continue;
                        }
                        let Some(p) = slots.get(&(row.video_ssrc as u32)) else {
                            continue;
                        };
                        if camera_serials.get(&row.video_ssrc) == Some(&p.serial) {
                            continue;
                        }
                        camera_serials.insert(row.video_ssrc, p.serial);
                        let image = slint::Image::from_rgba8(slint::SharedPixelBuffer::<
                            slint::Rgba8Pixel,
                        >::clone_from_slice(
                            &p.rgba, p.width, p.height
                        ));
                        if let (Some(sw), Some(peer)) = (sw.as_ref(), camera_pip.as_deref())
                            && row.peer_id.as_str() == peer
                            && p.serial != pip_serial
                        {
                            pip_serial = p.serial;
                            sw.set_picture(image.clone());
                            sw.set_has_picture(true);
                        }
                        row.video = image;
                        row.has_video = true;
                        list.set_row_data(i, row);
                    }
                }
                let x = w.global::<X3>();
                if x.get_camera_on()
                    && !x.get_camera_preview()
                    && let Some(p) = slots.get(&turbo_pancake_desktop::session::SELF_CAMERA)
                    && camera_serials.get(&-1) != Some(&p.serial)
                {
                    camera_serials.insert(-1, p.serial);
                    x.set_camera_self(slint::Image::from_rgba8(slint::SharedPixelBuffer::<
                        slint::Rgba8Pixel,
                    >::clone_from_slice(
                        &p.rgba, p.width, p.height
                    )));
                    x.set_has_camera_self(true);
                }
            }
            // A camera over the other windows has no GPU surface (that one is the
            // watched share's).
            let surface_window = sw.as_ref().filter(|_| camera_pip.is_none());
            sync_video_surface(&w, surface_window, &mut surface, &target);
            drop(sw);
            if w.get_watching().is_empty() && camera_pip.is_none() && w.get_share_window_open() {
                if let Some(sw) = tick_share.borrow_mut().take() {
                    let _ = sw.hide();
                }
                w.set_share_window_open(false);
            }
            let model = w.get_shares();
            if let Some(list) = model.as_any().downcast_ref::<slint::VecModel<ShareRow>>() {
                let slots = tick_previews.lock().unwrap();
                for i in 0..list.row_count() {
                    let Some(mut row) = list.row_data(i) else {
                        continue;
                    };
                    if row.preview_ssrc == 0 {
                        continue;
                    }
                    let Some(p) = slots.get(&(row.preview_ssrc as u32)) else {
                        continue;
                    };
                    if preview_serials.get(&row.preview_ssrc) == Some(&p.serial) {
                        continue;
                    }
                    preview_serials.insert(row.preview_ssrc, p.serial);
                    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        &p.rgba, p.width, p.height,
                    );
                    row.preview = slint::Image::from_rgba8(buffer);
                    row.has_preview = true;
                    list.set_row_data(i, row);
                }
            }
            if let Some(clock) = tick_clock.upgrade() {
                clock.sync();
            }
        };
        let tick: Rc<std::cell::RefCell<Box<dyn FnMut()>>> =
            Rc::new(std::cell::RefCell::new(Box::new(tick)));
        let (sync_slot, sync_share, sync_window) = (slot, share_window, weak);
        let sync_timer = timer.clone();
        let sync_clock = clock.clone();
        let sync = move || {
            let Some(w) = sync_window.upgrade() else {
                return;
            };
            let watching = !w.get_watching().is_empty();
            let share_visible = sync_share.borrow().is_some();
            let previews = w.get_previews_visible()
                && (0..w.get_shares().row_count()).any(|i| {
                    w.get_shares()
                        .row_data(i)
                        .is_some_and(|r: ShareRow| r.preview_ssrc != 0)
                });
            // Cameras: a tile receiving one, our own camera, the one over other windows.
            let cameras = w.global::<X3>().get_camera_on()
                || (0..w.get_members().row_count()).any(|i| {
                    w.get_members()
                        .row_data(i)
                        .is_some_and(|r: MemberRow| r.video_ssrc != 0)
                });
            let active = frame_clock_needed(
                watching || (cameras && share_visible),
                previews || cameras,
                w.window().is_visible(),
                share_visible,
            );
            let Some(clock) = sync_clock.upgrade() else {
                return;
            };
            if active != clock.running.get() {
                if active {
                    let tick = tick.clone();
                    sync_timer.start(
                        slint::TimerMode::Repeated,
                        Duration::from_millis(16),
                        move || (tick.borrow_mut())(),
                    );
                } else {
                    sync_timer.stop();
                }
                clock.running.set(active);
            }
            if !active {
                sync_slot.lock().unwrap().take();
            }
        };
        PictureClock {
            _timer: timer,
            running: std::cell::Cell::new(false),
            sync: Box::new(sync),
        }
    })
}

thread_local! {
    static AUDIO_SETTINGS: std::cell::RefCell<Option<Rc<std::cell::RefCell<AppSettings>>>> = const { std::cell::RefCell::new(None) };
    static AUDIO_SAVE: std::cell::RefCell<Option<Rc<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
    static AUDIO_SAVE_TIMER: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) };
}

/// Recently sent emoji (the emoji panel's first row).
pub(crate) fn recent_emoji() -> Vec<String> {
    AUDIO_SETTINGS.with_borrow(|s| {
        s.as_ref()
            .map(|s| s.borrow().recent_emoji.clone())
            .unwrap_or_default()
    })
}

pub(crate) fn remember_emoji(emoji: &str) {
    audio_setting(|s| s.remember_emoji(emoji));
}

/// A copy of the profile's settings (2.x interface).
pub(crate) fn app_settings_snapshot() -> Option<AppSettings> {
    AUDIO_SETTINGS.with_borrow(|s| s.as_ref().map(|s| s.borrow().clone()))
}

/// Changes and saves a setting (2.x interface).
pub(crate) fn app_setting(change: impl FnOnce(&mut AppSettings)) {
    audio_setting(change);
}

thread_local! {
    static ACTIVATE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Shows the main window for a click on a Windows notification (the user's own click
/// lets the app take the focus; trials pass --no-activate).
pub(crate) fn bring_to_front(w: &MainWindow) {
    restore_main(w, ACTIVATE.with(|a| a.get()));
}

/// The settings' list of interface sounds with their switches.
fn cue_rows(muted: &[String]) -> slint::ModelRc<CueRow> {
    let rows: Vec<CueRow> = alerts::CUE_GROUPS
        .iter()
        .map(|(title, sounds)| CueRow {
            key: sounds[0].name().into(),
            title: (*title).into(),
            enabled: !sounds.iter().any(|s| muted.iter().any(|m| m == s.name())),
        })
        .collect();
    slint::ModelRc::new(slint::VecModel::from(rows))
}

/// (noise suppression, echo cancellation, auto gain) for the stored input profile.
fn processing(s: &AppSettings) -> DspConfig {
    let (ns, aec, agc) = s.input_profile.processing().unwrap_or((
        s.noise_suppression,
        s.echo_cancellation,
        s.auto_gain,
    ));
    DspConfig {
        noise_suppression: ns,
        echo_cancellation: aec,
        auto_gain: agc,
        voice_isolation: s.input_profile.isolation(),
    }
}

/// The main window's place on the screen now (physical px), for the next start.
fn window_place(w: &MainWindow) -> Option<app_settings::WindowPlace> {
    let win = w.window();
    if win.is_minimized() || !win.is_visible() {
        return None;
    }
    let (pos, size) = (win.position(), win.size());
    Some(app_settings::WindowPlace {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
        maximized: win.is_maximized(),
    })
}

/// Screens as (x, y, width, height) physical px.
fn screens(w: &MainWindow) -> Vec<(i32, i32, u32, u32)> {
    w.window()
        .with_winit_window(|ww| {
            ww.available_monitors()
                .map(|m| {
                    let (p, s) = (m.position(), m.size());
                    (p.x, p.y, s.width, s.height)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn audio_setting(change: impl FnOnce(&mut AppSettings)) {
    AUDIO_SETTINGS.with_borrow(|settings| {
        if let Some(settings) = settings {
            change(&mut settings.borrow_mut());
        }
    });
    AUDIO_SAVE_TIMER.with_borrow_mut(|slot| {
        if slot.is_some() {
            return;
        }
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(250),
            || {
                AUDIO_SAVE_TIMER.with_borrow_mut(|slot| slot.take());
                AUDIO_SAVE.with_borrow(|save| {
                    if let Some(save) = save {
                        save();
                    }
                });
            },
        );
        *slot = Some(timer);
    });
}

/// The profile's settings, the tray icon and what closing the window does (spec §9):
/// hidden to the tray while the user can bring it back, otherwise the app exits.
fn window_lifecycle(window: &MainWindow, args: &Args, loaded: AppSettings) -> Option<Rc<Tray>> {
    let path = app_settings::path(&args.chat.profile);
    let settings = Rc::new(std::cell::RefCell::new(loaded));
    let save = {
        let settings = settings.clone();
        move || {
            if let Some(p) = &path
                && let Err(e) = settings.borrow().save(p)
            {
                eprintln!("settings not saved: {e}");
            }
        }
    };
    AUDIO_SETTINGS.with_borrow_mut(|current| *current = Some(settings.clone()));
    AUDIO_SAVE.with_borrow_mut(|current| *current = Some(Rc::new(save.clone())));
    window.invoke_apply_theme(settings.borrow().dark_theme);
    window.set_close_to_tray(settings.borrow().close_to_tray);
    window.set_ui_scale_index(((settings.borrow().ui_scale - 100) / 25) as i32);
    {
        let (settings, save, weak) = (settings.clone(), save.clone(), window.as_weak());
        window.on_ui_scale_changed(move |i| {
            let percent = 100 + 25 * i.clamp(0, 4) as u32;
            settings.borrow_mut().ui_scale = percent;
            save();
            // Live (FEATURES_PLAN 1.5): the window gets the new factor at once.
            if let Some(w) = weak.upgrade() {
                let scale_factor = ui_scale::system_scale() * percent as f32 / 100.0;
                w.window()
                    .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                        scale_factor,
                    });
            }
        });
    }
    // The conversation column, the right panel (FEATURES_PLAN 2.1).
    window.set_sidebar_width(settings.borrow().sidebar_width as f32);
    window.set_sidebar_narrow(settings.borrow().sidebar_narrow);
    window.set_right_panel_open(settings.borrow().right_panel);
    {
        let (settings, save) = (settings.clone(), save.clone());
        window.on_sidebar_changed(move |width, narrow| {
            {
                let mut s = settings.borrow_mut();
                s.sidebar_width = (width.round() as u32)
                    .clamp(app_settings::SIDEBAR_MIN, app_settings::SIDEBAR_MAX);
                s.sidebar_narrow = narrow;
            }
            save();
        });
    }
    {
        let (settings, save) = (settings.clone(), save.clone());
        window.on_right_panel_changed(move |open| {
            settings.borrow_mut().right_panel = open;
            save();
        });
    }
    // Interface sounds: each can be switched off and listened to.
    alerts::with(|a| a.set_muted_cues(&settings.borrow().muted_cues));
    window.set_cues(cue_rows(&settings.borrow().muted_cues));
    {
        let (settings, save, weak) = (settings.clone(), save.clone(), window.as_weak());
        window.on_cue_toggled(move |key, on| {
            let group = alerts::CUE_GROUPS
                .iter()
                .find(|(_, sounds)| sounds[0].name() == key.as_str());
            let Some((_, sounds)) = group else { return };
            let muted = {
                let mut s = settings.borrow_mut();
                s.muted_cues
                    .retain(|m| !sounds.iter().any(|x| x.name() == m));
                if !on {
                    s.muted_cues
                        .extend(sounds.iter().map(|x| x.name().to_owned()));
                }
                s.muted_cues.clone()
            };
            alerts::with(|a| a.set_muted_cues(&muted));
            if let Some(w) = weak.upgrade() {
                w.set_cues(cue_rows(&muted));
            }
            save();
        });
    }
    window.on_cue_preview(|key| {
        if let Some(sound) = turbo_pancake_desktop::sounds::Sound::ALL
            .into_iter()
            .find(|s| s.name() == key.as_str())
        {
            alerts::with(|a| a.preview(sound));
        }
    });
    window.set_feed_bubbles(settings.borrow().feed_bubbles);
    {
        let (settings, save) = (settings.clone(), save.clone());
        window.on_feed_bubbles_changed(move |on| {
            settings.borrow_mut().feed_bubbles = on;
            save();
        });
    }
    {
        let (settings, save) = (settings.clone(), save.clone());
        window.on_theme_changed(move |dark| {
            settings.borrow_mut().dark_theme = dark;
            save();
        });
    }
    let save_hint = save.clone();
    let save_alerts = save.clone();
    {
        let settings = settings.clone();
        window.on_close_to_tray_changed(move |on| {
            settings.borrow_mut().close_to_tray = on;
            save();
        });
    }
    window.on_quit_app(|| {
        let _ = slint::quit_event_loop();
    });
    // Notifications and sounds (ADR 0021): the settings page, the test button and the
    // unread count in the window title.
    window.set_notifications_enabled(settings.borrow().notifications);
    window.set_sounds_enabled(settings.borrow().sounds);
    window.set_sound_volume(f32::from(settings.borrow().sound_volume));
    {
        let (settings, save) = (settings.clone(), save_alerts);
        window.on_alerts_changed(move |notifications, sounds, volume| {
            let volume = volume.clamp(0.0, 100.0).round() as u8;
            alerts::with(|a| a.set_prefs(notifications, sounds, volume));
            {
                let mut s = settings.borrow_mut();
                s.notifications = notifications;
                s.sounds = sounds;
                s.sound_volume = volume;
            }
            save();
        });
    }
    window.on_test_sound(|| alerts::with(|a| a.test_sound()));
    {
        let weak = window.as_weak();
        alerts::on_unread_changed(move |n| {
            if let Some(w) = weak.upgrade() {
                w.set_unread_total(i32::try_from(n).unwrap_or(i32::MAX));
            }
        });
    }

    let show_icon = args.smoke_exit_after_ms.is_none() || args.trial_tray;
    let (weak, activate) = (window.as_weak(), !args.no_activate);
    let tray = Tray::new(
        "turbo-pancake",
        &args.chat.profile,
        show_icon,
        move |event| match event {
            TrayEvent::Open => {
                let _ = weak.upgrade_in_event_loop(move |w| restore_main(&w, activate));
            }
            TrayEvent::NotificationClicked(tag) => {
                // The user clicked our notification: show what it was about.
                let target = alerts::get().and_then(|a| a.target(tag));
                let _ = weak.upgrade_in_event_loop(move |w| {
                    restore_main(&w, activate);
                    if let Some(Target::Conversation(id) | Target::Call(id)) = target {
                        w.invoke_open_conversation(id.into());
                    }
                });
            }
            TrayEvent::Exit => {
                let _ = slint::quit_event_loop();
            }
            TrayEvent::Refresh => {
                let _ = weak.upgrade_in_event_loop(|w| refresh_main(&w));
            }
        },
    )
    .map_err(|e| eprintln!("tray unavailable: {e}"))
    .ok()
    .map(Rc::new);
    if let Some(n) = tray.as_ref().and_then(|t| t.notifier()) {
        alerts::with(|a| a.set_tray(n));
    }
    // The trial exercises the hidden state where no shell shows icons (an isolated
    // desktop), restoring through the tray window's own message path.
    let can_hide = tray.as_ref().is_some_and(|t| t.icon_shown())
        || args.trial_tray
        || args.trial_close_after_ms.is_some();
    window.set_tray_available(can_hide);
    let hint_tray = tray.clone();
    let place_settings = settings.clone();
    let place_weak = window.as_weak();
    window.window().on_close_requested(move || {
        // Remember where the window was (FEATURES_PLAN 1.13).
        if let Some(place) = place_weak.upgrade().and_then(|w| window_place(&w)) {
            place_settings.borrow_mut().window = Some(place);
        }
        if !(can_hide && settings.borrow().close_to_tray) {
            let _ = slint::quit_event_loop();
        } else if !settings.borrow().tray_hint_shown
            && let Some(t) = hint_tray.as_ref().filter(|t| t.icon_shown())
        {
            // Once: the window is gone but the app is not.
            t.notify(
                "turbo-pancake работает в фоне",
                "Окно свёрнуто в область уведомлений. Щёлкните значок, чтобы открыть; \
                 «Выйти» в его меню завершает приложение.",
            );
            settings.borrow_mut().tray_hint_shown = true;
            save_hint();
        }
        slint::CloseRequestResponse::HideWindow
    });
    // Regaining the focus is the cheapest moment to make sure the picture is whole.
    let weak_focus = window.as_weak();
    window.window().on_winit_window_event(move |_, event| {
        if let WindowEvent::DroppedFile(path) = event {
            let path = path.to_string_lossy().into_owned();
            let weak = weak_focus.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(w) = weak.upgrade() {
                    w.invoke_send_file(path.into());
                }
            });
        }
        // Animated stickers play only while the window can be seen.
        if let WindowEvent::Occluded(hidden) = event {
            let (weak, hidden) = (weak_focus.clone(), *hidden);
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(w) = weak.upgrade() {
                    w.set_animate(!hidden);
                }
            });
        }
        if matches!(event, WindowEvent::Focused(true)) {
            let weak = weak_focus.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(w) = weak.upgrade() {
                    make_opaque(w.window());
                    w.invoke_repaint();
                }
            });
        }
        EventResult::Propagate
    });
    tray
}

/// Shows the main window again (tray click, notification click); takes the focus only
/// after the user's own click (trials pass --no-activate).
fn restore_main(w: &MainWindow, activate: bool) {
    let _ = w.show();
    w.window().set_minimized(false);
    if activate {
        w.window().with_winit_window(|ww| ww.focus_window());
    }
    refresh_main(w);
}

/// `--trial-tray`: close → hidden, restore through the tray, exit through its menu command.
fn trial_tray(window: &MainWindow, tray: Option<Rc<Tray>>) {
    println!(
        "TURBO_PANCAKE_TRAY window={} icon={}",
        tray.is_some(),
        tray.as_ref().is_some_and(|t| t.icon_shown())
    );
    let weak = window.as_weak();
    slint::Timer::single_shot(Duration::from_millis(1500), move || {
        let Some(w) = weak.upgrade() else {
            return;
        };
        w.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        println!(
            "TURBO_PANCAKE_LIFECYCLE closed visible={}",
            w.window().is_visible()
        );
        let Some(tray) = tray else {
            let _ = slint::quit_event_loop();
            return;
        };
        let weak = w.as_weak();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            tray.post(TrayEvent::Open);
            slint::Timer::single_shot(Duration::from_millis(1500), move || {
                if let Some(w) = weak.upgrade() {
                    println!(
                        "TURBO_PANCAKE_LIFECYCLE restored visible={}",
                        w.window().is_visible()
                    );
                }
                tray.post(TrayEvent::Exit);
            });
        });
    });
}

fn default_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|n| validate_display_name(n).is_ok())
        .unwrap_or_else(|| "Гость".to_string())
}

/// Starts the session thread and wires it to the window: commands from callbacks,
/// snapshots into properties (via the event loop), device lists from a helper thread.
/// Trust for `wss://` / `https://`: the CA from `--server-ca`, else the web PKI.
fn client_tls(args: &Args) -> Result<turbo_pancake_messenger_client::api::TlsConfig, String> {
    match &args.server_ca {
        Some(path) => {
            let pem = std::fs::read(path).map_err(|e| format!("--server-ca: {e}"))?;
            turbo_pancake_tls::client_config(Some(&pem)).map_err(|e| format!("--server-ca: {e}"))
        }
        None if !DEFAULT_SERVER_CA.is_empty() => {
            turbo_pancake_tls::client_config(Some(DEFAULT_SERVER_CA))
                .map_err(|e| format!("built-in server CA: {e}"))
        }
        None => Ok(turbo_pancake_messenger_client::api::web_pki()),
    }
}

/// Server address and private CA baked in by a release for one server (none if unset).
const DEFAULT_SERVER: Option<&str> = option_env!("TURBO_PANCAKE_DEFAULT_SERVER");
static DEFAULT_SERVER_CA: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/default-server-ca.pem"));

/// `--server`, else the built-in server, else a local server.
fn server_url(args: &Args) -> String {
    args.server
        .clone()
        .or_else(|| DEFAULT_SERVER.filter(|s| !s.is_empty()).map(str::to_string))
        .unwrap_or_else(|| "ws://127.0.0.1:7878/v1/signal".to_string())
}

/// The window's own rendering as a binary PPM (no screen capture).
fn write_snapshot(w: &MainWindow, path: &std::path::Path) -> bool {
    let Ok(pixels) = w.window().take_snapshot() else {
        return false;
    };
    use std::io::Write;
    (|| -> std::io::Result<()> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        write!(file, "P6\n{} {}\n255\n", pixels.width(), pixels.height())?;
        for p in pixels.as_slice() {
            file.write_all(&[p.r, p.g, p.b])?;
        }
        file.flush()
    })()
    .is_ok()
}

fn start_session(
    window: &MainWindow,
    args: &Args,
    started: Instant,
    tls: Option<turbo_pancake_messenger_client::api::TlsConfig>,
    loaded: &AppSettings,
) -> Option<Session> {
    let name = args.name.clone().unwrap_or_else(default_name);
    window.set_user_name(name.as_str().into());
    let server = server_url(args);
    let mut cfg = SessionConfig::new(server, name);
    cfg.tls = tls;
    cfg.defer_signaling = args.room.is_none() && args.share.is_none();
    cfg.engine.muted = args.mute;
    cfg.engine.input = (!loaded.input_device.is_empty()).then(|| loaded.input_device.clone());
    cfg.engine.output = (!loaded.output_device.is_empty()).then(|| loaded.output_device.clone());
    cfg.engine.dsp = processing(loaded);
    cfg.engine.voice_gate = args.voice_gate.or(loaded
        .voice_activation
        .then_some(loaded.vad_threshold as f32));
    cfg.send_loss = args.send_loss;
    cfg.recv_loss = args.recv_loss;
    cfg.transport = args.media.unwrap_or(TransportPref::Auto);
    cfg.block_udp = args.block_udp;
    cfg.share_audio = !args.share_no_audio;
    if let Some(n) = args.max_previews {
        cfg.max_previews = n;
    }
    window.set_share_audio(cfg.share_audio);
    window.set_muted(args.mute);
    window.set_ns(loaded.noise_suppression);
    window.set_aec(loaded.echo_cancellation);
    window.set_auto_gain(loaded.auto_gain);
    window.set_input_profile(loaded.input_profile.index());
    window.set_input_gain(f32::from(loaded.input_gain));
    window.set_share_volume(f32::from(loaded.share_volume));
    window.set_voice_activation(cfg.engine.voice_gate.is_some());
    window.set_vad_threshold(loaded.vad_threshold as f32);
    if let Some(g) = args.voice_gate {
        window.set_vad_threshold(g);
    }
    window.set_members(slint::ModelRc::new(slint::VecModel::<MemberRow>::default()));

    let monitors = turbo_pancake_media_video::monitors();
    let labels: Vec<slint::SharedString> =
        monitors.iter().map(|m| monitor_label(m).into()).collect();
    window.set_monitors(slint::ModelRc::new(slint::VecModel::from(labels)));
    window.set_shares(slint::ModelRc::new(slint::VecModel::<ShareRow>::default()));
    window.set_quality_index(args.share_quality);
    window.set_adaptive(!args.fixed_quality);
    window.set_previews_visible(
        !args.no_previews && (!cfg.defer_signaling || args.max_previews.is_some()),
    );
    window.set_layer_index(match args.watch_layer {
        Some(WatchLayer::High) => 1,
        Some(WatchLayer::Low) => 2,
        _ => 0,
    });

    let weak = window.as_weak();
    let call_log = args.call_log;
    let mut last_log: Option<Instant> = None;
    // `--watch`: the session's own sender, known once it started.
    let auto_watch: Arc<Mutex<Option<CommandSender>>> = Arc::default();
    let watcher = auto_watch.clone();
    let on_update = move |s: &Snapshot| {
        if call_log && last_log.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            last_log = Some(Instant::now());
            println!("{}", view::log_line(s, started.elapsed().as_millis()));
        }
        if s.watching.is_none()
            && let Some(first) = s.shares.first()
            && let Some(tx) = watcher.lock().unwrap().take()
        {
            tx.send(Command::Watch(Some(first.peer_id.clone())));
        }
        let v = view::render(s);
        let link = view::call_link(s);
        let (room, error) = (s.room.clone(), s.last_error.clone());
        let has_room = room.is_some();
        // 2.x phase 3: push-to-talk light, voice state, the connection test's numbers.
        let echo_peer = s.engine.as_ref().and_then(|e| e.peers.first());
        let x3 = messenger_ui::x3::MediaView {
            room: room.clone(),
            rtt_ms: s
                .call
                .as_ref()
                .and_then(|c| c.rtt_ms)
                .or(s.signaling_rtt_ms),
            loss: match (
                echo_peer.map(|p| p.stats.repaired_ratio() as f32),
                s.call.as_ref().and_then(|c| c.egress_loss),
            ) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
            jitter_ms: echo_peer.map(|p| f64::from(p.stats.jitter.target_delay_ms)),
            mic_peak: s.engine.as_ref().map_or(0.0, |e| e.mic_peak),
            echo_heard: echo_peer.is_some_and(|p| p.stats.speaking),
            ptt: s.ptt,
            error: s.last_error.clone(),
        };
        // 2.x phase 3.5: our camera runs; whose cameras are on (their tiles decide what
        // is received).
        let camera_running = s.camera.is_some();
        let with_camera: Vec<String> = s.cameras.iter().map(|c| c.peer_id.clone()).collect();
        let member_count = s.members.len();
        let _ = weak.upgrade_in_event_loop(move |w| {
            messenger_ui::x3::media_update(&w, x3);
            messenger_ui::x35::media_update(&w, camera_running);
            let pip = w.global::<X3>().get_pip_peer();
            messenger_ui::x35::sync_view(messenger_ui::x35::camera_view(
                w.get_voice_selected() && w.window().is_visible(),
                !w.get_watching().is_empty(),
                &with_camera,
                member_count,
                (!pip.is_empty()).then_some(pip.as_str()),
            ));
            messenger_ui::media_state(&w, room, error);
            connection_ui::call(&w, link);
            // Signed in, the sidebar shows the messenger connection instead.
            if !w.get_signed_in() {
                w.set_connection_status(v.connection.into());
            }
            w.set_in_room(v.in_room);
            w.set_call_phase(v.phase as i32);
            w.set_call_title(v.title.into());
            w.set_call_quality(v.quality.into());
            w.set_call_detail(if w.get_signed_in() && !has_room {
                "Начните звонок из личного или группового диалога".into()
            } else {
                v.detail.into()
            });
            w.set_call_stats(v.stats.into());
            w.set_call_devices(v.devices.into());
            w.set_call_error(v.error.into());
            w.set_mic_level(v.mic_level);
            w.set_self_speaking(v.speaking);
            w.set_deafened(v.deafened);
            w.set_dsp_available(v.dsp_available);
            show_members(&w, v.members);
            w.set_sharing(v.sharing);
            w.set_share_info(v.share_info.into());
            let watched_name = v
                .shares
                .iter()
                .find(|s| s.watching)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            w.set_watching_name(watched_name.into());
            w.set_watching(v.watching.into());
            w.set_viewer_info(v.viewer_info.into());
            w.set_layer_info(v.layer_info.into());
            w.set_preview_info(v.preview_info.into());
            w.set_preview_page(v.preview_page as i32);
            w.set_preview_pages(v.preview_pages as i32);
            show_shares(&w, v.shares);
            sync_picture_clock();
        });
    };
    let started_session = if args.simulate_audio {
        Session::start(
            cfg,
            || {
                use turbo_pancake_media_audio::sim::{SimDevice, SimIo};
                SimIo::new(
                    vec![SimDevice::new("simulated mic", 48_000)],
                    vec![SimDevice::new("simulated speaker", 48_000)],
                )
            },
            on_update,
        )
    } else {
        Session::start(cfg, || CpalIo, on_update)
    };
    let session = match started_session {
        Ok(s) => s,
        Err(e) => {
            window.set_call_error(format!("не удалось запустить сессию: {e}").into());
            return None;
        }
    };

    session.send(Command::SetPreviews {
        visible: window.get_previews_visible(),
        first: 0,
    });
    let ids = Arc::new(Mutex::new(DeviceIds::default()));
    let tx = session.sender();
    window.on_join(move |room| {
        tx.send(Command::Join(room.trim().to_string()));
    });
    let tx = session.sender();
    window.on_leave(move || {
        tx.send(Command::Leave);
    });
    let tx = session.sender();
    window.on_mute_changed(move |m| {
        tx.send(Command::SetMuted(m));
    });
    // The custom input profile's switches (the presets set all three at once).
    let (tx, weak) = (session.sender(), window.as_weak());
    window.on_dsp_changed(move |ns, aec| {
        let agc = weak.upgrade().is_some_and(|w| w.get_auto_gain());
        tx.send(Command::SetDsp(DspConfig {
            noise_suppression: ns,
            echo_cancellation: aec,
            auto_gain: agc,
            voice_isolation: false,
        }));
        audio_setting(move |s| {
            s.noise_suppression = ns;
            s.echo_cancellation = aec;
        });
    });
    let (tx, weak) = (session.sender(), window.as_weak());
    window.on_auto_gain_changed(move |agc| {
        let Some(w) = weak.upgrade() else { return };
        tx.send(Command::SetDsp(DspConfig {
            noise_suppression: w.get_ns(),
            echo_cancellation: w.get_aec(),
            auto_gain: agc,
            voice_isolation: false,
        }));
        audio_setting(move |s| s.auto_gain = agc);
    });
    let tx = session.sender();
    window.on_input_profile_changed(move |i| {
        let profile = app_settings::InputProfile::from_index(i);
        audio_setting(|s| s.input_profile = profile);
        AUDIO_SETTINGS.with_borrow(|s| {
            if let Some(s) = s {
                tx.send(Command::SetDsp(processing(&s.borrow())));
            }
        });
    });
    let tx = session.sender();
    window.on_input_gain_changed(move |v| {
        let v = v.clamp(0.0, 200.0);
        tx.send(Command::SetInputGain(v / 100.0));
        audio_setting(move |s| s.input_gain = v.round() as u8);
    });
    let tx = session.sender();
    window.on_mic_test_changed(move |on| {
        tx.send(Command::MicTest(on));
    });
    let tx = session.sender();
    window.on_share_volume_changed(move |v| {
        let v = v.clamp(0.0, 200.0);
        tx.send(Command::SetShareVolume(v / 100.0));
        audio_setting(move |s| s.share_volume = v.round() as u8);
    });
    // "Сбросить настройки голоса": default devices, volumes, profile, always sending.
    let (tx, weak) = (session.sender(), window.as_weak());
    window.on_reset_voice(move || {
        let Some(w) = weak.upgrade() else { return };
        let d = AppSettings::default();
        tx.send(Command::SetInput(None));
        tx.send(Command::SetOutput(None));
        tx.send(Command::SetInputGain(1.0));
        tx.send(Command::SetRemoteVolume(1.0));
        tx.send(Command::SetVoiceGate(None));
        tx.send(Command::SetDsp(processing(&d)));
        w.set_input_index(0);
        w.set_output_index(0);
        w.set_input_gain(100.0);
        w.set_remote_volume(100.0);
        w.set_voice_activation(false);
        w.set_vad_threshold(d.vad_threshold as f32);
        w.set_input_profile(d.input_profile.index());
        w.set_ns(d.noise_suppression);
        w.set_aec(d.echo_cancellation);
        w.set_auto_gain(d.auto_gain);
        audio_setting(move |s| {
            s.input_device.clear();
            s.output_device.clear();
            s.input_gain = d.input_gain;
            s.remote_volume = d.remote_volume;
            s.voice_activation = d.voice_activation;
            s.vad_threshold = d.vad_threshold;
            s.input_profile = d.input_profile;
            s.noise_suppression = d.noise_suppression;
            s.echo_cancellation = d.echo_cancellation;
            s.auto_gain = d.auto_gain;
        });
    });
    let (tx, map) = (session.sender(), ids.clone());
    window.on_input_selected(move |i| {
        let id = pick(&map.lock().unwrap().inputs, i);
        tx.send(Command::SetInput(id.clone()));
        audio_setting(move |s| s.input_device = id.unwrap_or_default());
    });
    let (tx, map) = (session.sender(), ids.clone());
    window.on_output_selected(move |i| {
        let id = pick(&map.lock().unwrap().outputs, i);
        tx.send(Command::SetOutput(id.clone()));
        audio_setting(move |s| s.output_device = id.unwrap_or_default());
    });
    let tx = session.sender();
    window.on_remote_volume_changed(move |v| {
        let volume = v.clamp(0.0, 200.0);
        tx.send(Command::SetRemoteVolume(volume / 100.0));
        audio_setting(move |s| s.remote_volume = volume.round() as u8);
    });
    let tx = session.sender();
    window.on_deafen_changed(move |on| {
        tx.send(Command::SetDeafened(on));
    });
    let tx = session.sender();
    window.on_member_volume_changed(move |peer, v| {
        tx.send(Command::SetMemberVolume(peer.to_string(), v / 100.0));
    });
    let tx = session.sender();
    window.on_vad_changed(move |on, threshold| {
        let threshold = threshold.clamp(-60.0, 0.0);
        tx.send(Command::SetVoiceGate(on.then_some(threshold)));
        audio_setting(move |s| {
            s.voice_activation = on;
            s.vad_threshold = threshold.round() as i32;
        });
    });
    let tx = session.sender();
    let indexes: Vec<usize> = monitors.iter().map(|m| m.index).collect();
    let list = monitors.clone();
    window.on_start_share(move |monitor, quality, adaptive| {
        let Some(index) = usize::try_from(monitor).ok().and_then(|i| indexes.get(i)) else {
            return;
        };
        tx.send(Command::StartShare(share_config(
            ShareSource::Monitor(*index),
            quality,
            adaptive,
            &list,
        )));
    });
    let tx = session.sender();
    window.on_layer_selected(move |i| {
        tx.send(Command::SetWatchLayer(match i {
            1 => WatchLayer::High,
            2 => WatchLayer::Low,
            _ => WatchLayer::Auto,
        }));
    });
    let tx = session.sender();
    let per_page = args
        .max_previews
        .unwrap_or(SessionConfig::new("", "").max_previews);
    window.on_previews_changed(move |visible, page| {
        tx.send(Command::SetPreviews {
            visible,
            first: usize::try_from(page).unwrap_or(0) * per_page,
        });
    });
    let tx = session.sender();
    window.on_stop_share(move || {
        tx.send(Command::StopShare);
    });
    let tx = session.sender();
    window.on_share_audio_changed(move |on| {
        tx.send(Command::SetShareAudio(on));
    });
    let (tx, watch_window) = (session.sender(), window.as_weak());
    window.on_watch(move |peer| {
        let Some(window) = watch_window.upgrade() else {
            return;
        };
        let peer = peer.to_string();
        let name = (0..window.get_shares().row_count())
            .filter_map(|i| window.get_shares().row_data(i))
            .find(|row| row.peer_id == peer)
            .map(|row| row.name)
            .unwrap_or_default();
        window.set_watching_name(name);
        tx.send(Command::Watch((!peer.is_empty()).then_some(peer)));
    });
    if args.watch {
        *auto_watch.lock().unwrap() = Some(session.sender());
    }

    // Device enumeration can take a while (WASAPI, PulseAudio): keep it off the UI thread.
    let saved_input = loaded.input_device.clone();
    let saved_output = loaded.output_device.clone();
    let weak = window.as_weak();
    let _ = std::thread::Builder::new()
        .name("tp-devices".into())
        .spawn(move || {
            let list = device::list_devices();
            let names = |v: &[device::DeviceInfo]| {
                std::iter::once("По умолчанию".to_string())
                    .chain(v.iter().map(|d| d.name.clone()))
                    .collect::<Vec<_>>()
            };
            let selected = |devices: &[device::DeviceInfo], saved: &str| {
                devices
                    .iter()
                    .position(|d| d.id == saved)
                    .map_or(0, |i| i as i32 + 1)
            };
            let input = selected(&list.inputs, &saved_input);
            let output = selected(&list.outputs, &saved_output);
            let (inputs, outputs) = (names(&list.inputs), names(&list.outputs));
            *ids.lock().unwrap() = DeviceIds {
                inputs: list.inputs.into_iter().map(|d| d.id).collect(),
                outputs: list.outputs.into_iter().map(|d| d.id).collect(),
            };
            let _ = weak.upgrade_in_event_loop(move |w| {
                let model = |v: Vec<String>| {
                    let v: Vec<slint::SharedString> = v.into_iter().map(Into::into).collect();
                    slint::ModelRc::new(slint::VecModel::from(v))
                };
                w.set_inputs(model(inputs));
                w.set_outputs(model(outputs));
                w.set_input_index(input);
                w.set_output_index(output);
            });
        });

    let volume = args
        .remote_volume
        .unwrap_or(f32::from(loaded.remote_volume))
        .clamp(0.0, 200.0);
    window.set_remote_volume(volume);
    session.send(Command::SetRemoteVolume(volume / 100.0));
    session.send(Command::SetInputGain(f32::from(loaded.input_gain) / 100.0));
    session.send(Command::SetShareVolume(
        f32::from(loaded.share_volume) / 100.0,
    ));
    if let Some(room) = &args.room {
        window.set_room_text(room.as_str().into());
        session.send(Command::Join(room.clone()));
    }
    if let Some(source) = args.share {
        if let ShareSource::Monitor(i) = source
            && let Some(pos) = monitors.iter().position(|m| m.index == i)
        {
            window.set_monitor_index(pos as i32);
        }
        session.send(Command::StartShare(share_config(
            source,
            args.share_quality,
            !args.fixed_quality,
            &monitors,
        )));
    }
    if let Some(layer) = args.watch_layer {
        session.send(Command::SetWatchLayer(layer));
    }
    if args.no_previews {
        session.send(Command::SetPreviews {
            visible: false,
            first: 0,
        });
    }
    Some(session)
}

fn main() -> Result<(), slint::PlatformError> {
    let started = Instant::now();
    let args = parse_args();
    let smoke = args.smoke_exit_after_ms;
    // Scripted runs (smoke/trials) start several clients of one profile: no guard there
    // unless a trial asks for it.
    let guarded = !args.multi_instance && (smoke.is_none() || args.single_instance);
    let _instance = if guarded {
        match instance::claim(&args.chat.profile, Duration::from_secs(3)) {
            Ok(instance::Launch::First(lock)) => Some(lock),
            Ok(instance::Launch::AlreadyRunning(pid)) => {
                println!("TURBO_PANCAKE_SINGLE_INSTANCE forwarded={}", pid.is_some());
                return Ok(());
            }
            Err(e) => {
                eprintln!("single-instance check failed: {e}");
                None
            }
        }
    } else {
        None
    };
    TRIAL_MARKERS.store(
        smoke.is_some() || args.trial_tray || args.trial_close_after_ms.is_some(),
        std::sync::atomic::Ordering::Relaxed,
    );
    let renderer = Rc::new(Cell::new("software"));

    // Software renderer by default (ADR 0002, S7 profiles: idle RAM within the target,
    // lower CPU/RAM than OpenGL while watching a share). SLINT_BACKEND (e.g.
    // `winit-femtovg`) still selects another renderer.
    let mut selector = slint::BackendSelector::new();
    if std::env::var_os("SLINT_BACKEND").is_none_or(|v| v.is_empty()) {
        selector = selector
            .backend_name("winit".into())
            .renderer_name("software".into());
    }
    let settings = app_settings::path(&args.chat.profile)
        .as_deref()
        .map(AppSettings::load)
        .unwrap_or_default();
    {
        // Always opaque (see `opaque.rs`); position and activation for trials; the main
        // window reopens where it was (FEATURES_PLAN 1.13); the incoming call card never
        // takes the focus and stays off the taskbar.
        let pos = args.window_pos;
        let no_activate = args.no_activate;
        let place = settings
            .window
            .filter(|_| args.window_pos.is_none() && args.window_size.is_none());
        selector = selector.with_winit_window_attributes_hook(move |attrs| {
            use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
            let attrs = attrs.with_transparent(false);
            let card = attrs.title.contains("входящий звонок");
            let main_window = !attrs.title.contains('—');
            let attrs = if no_activate || card {
                attrs.with_active(false)
            } else {
                attrs
            };
            let attrs = if card {
                attrs.with_skip_taskbar(true)
            } else {
                attrs
            };
            match (pos, place) {
                (Some((x, y)), _) if !card => attrs.with_position(PhysicalPosition::new(x, y)),
                (None, Some(p)) if main_window => attrs
                    .with_position(PhysicalPosition::new(p.x, p.y))
                    .with_inner_size(slint::winit_030::winit::dpi::PhysicalSize::new(
                        p.width, p.height,
                    ))
                    .with_maximized(p.maximized),
                _ => attrs,
            }
        });
    }
    if smoke.is_some() {
        selector = selector.with_winit_custom_application_handler(FirstFrameProbe {
            started,
            redraw_seen: false,
            reported: false,
            renderer: renderer.clone(),
        });
    }
    selector.select()?;
    let restore_place = settings
        .window
        .filter(|_| args.window_pos.is_none() && args.window_size.is_none());
    // Before the first window and before any thread (environment write).
    let scale = ui_scale::apply(settings.ui_scale);
    // Sounds and notifications (ADR 0021); silent in trials (`--no-activate`).
    alerts::install(Alerts::for_this_process(
        alerts::silent_requested(args.no_activate),
        alerts::Prefs {
            notifications: settings.notifications,
            sounds: settings.sounds,
            volume: settings.sound_volume,
        },
    ));

    let window = MainWindow::new()?;
    if args.smoke_exit_after_ms.is_some() {
        println!("TURBO_PANCAKE_SCALE factor={}", scale.unwrap_or(0.0));
    }
    // Physical pixels; an explicit size also stops Slint from resizing to the
    // preferred size when the window is shown.
    if let Some((w, h)) = args.window_size {
        window.window().set_size(slint::PhysicalSize::new(w, h));
    }
    window.set_dev_room(args.dev_room || args.room.is_some() || args.share.is_some());
    window.set_app_settings_open(args.open_settings);
    window.set_sidebar_open(args.sidebar_open);
    window.set_call_tab(args.call_tab);
    window.set_build_info(
        format!(
            "turbo-pancake-desktop {} · {}",
            turbo_pancake_desktop::updater::build_version(),
            std::env::consts::OS
        )
        .into(),
    );
    let tls = match client_tls(&args) {
        Ok(t) => Some(t),
        Err(e) => {
            // A broken trust file must not fall back to anything: nothing connects.
            window.set_call_error(e.clone().into());
            window.set_auth_error(e.into());
            None
        }
    };
    let session = tls
        .clone()
        .and_then(|t| start_session(&window, &args, started, Some(t), &settings));
    // A scripted call opens on the voice room; otherwise sign-in / conversations first.
    window.set_voice_selected(args.room.is_some() || args.share.is_some());
    let server = server_url(&args);
    if let Some(t) = tls.clone() {
        update_ui::start(
            &window,
            turbo_pancake_desktop::chat::http_base(&server),
            t,
            args.trial_update,
            args.chat.chat_log,
        );
    }
    connection_ui::configure(
        args.chat.chat_log,
        args.snapshot_banner_dir.clone().map(Into::into),
        args.chat.trial_input.clone(),
    );
    let messenger = tls.map(|t| {
        messenger_ui::start(
            &window,
            &server,
            args.chat.clone(),
            t,
            session.as_ref().map(Session::sender),
        )
    });
    let share_window: ShareWindowSlot = Rc::default();
    let _pictures = session.as_ref().map(|s| {
        let clock = show_pictures(
            &window,
            s.picture(),
            s.previews(),
            s.cameras(),
            share_window.clone(),
            s.present_target(),
        );
        PICTURE_CLOCK.with_borrow_mut(|current| *current = Some(clock.clone()));
        clock.sync();
        clock
    });
    {
        let (weak, slot) = (window.as_weak(), share_window.clone());
        window.on_open_share_window(move |fullscreen| {
            if let Some(w) = weak.upgrade() {
                open_share_window(&w, &slot, fullscreen);
            }
        });
        // Picture-in-picture (FEATURES_PLAN 3.6).
        let x = window.global::<X3>();
        let (weak, slot) = (window.as_weak(), share_window.clone());
        x.on_pip_share(move || {
            if let Some(w) = weak.upgrade() {
                open_pip(&w, &slot, None);
            }
        });
        let (weak, slot) = (window.as_weak(), share_window.clone());
        x.on_pip_camera(move |peer| {
            if let Some(w) = weak.upgrade() {
                open_pip(&w, &slot, Some(peer.to_string()));
            }
        });
        let (weak, slot) = (window.as_weak(), share_window.clone());
        x.on_pip_close(move || {
            if let Some(w) = weak.upgrade()
                && let Some(win) = slot.borrow().as_ref()
            {
                win.invoke_close_window();
                let _ = w;
            }
        });
    }
    // `--share-window`: open it as soon as something is watched.
    let _auto_window = args.share_window.then(|| {
        let timer = slint::Timer::default();
        let (weak, slot, fullscreen) = (window.as_weak(), share_window.clone(), args.fullscreen);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(250),
            move || {
                if let Some(w) = weak.upgrade()
                    && !w.get_watching().is_empty()
                    && !w.get_share_window_open()
                {
                    open_share_window(&w, &slot, fullscreen);
                }
            },
        );
        timer
    });

    let tray = window_lifecycle(&window, &args, settings);
    let trial = args.trial_tray;
    if trial {
        trial_tray(&window, tray.clone());
    }
    if let Some(ms) = args.trial_close_after_ms {
        let weak = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(w) = weak.upgrade() {
                w.window()
                    .dispatch_event(slint::platform::WindowEvent::CloseRequested);
                println!(
                    "TURBO_PANCAKE_LIFECYCLE closed visible={}",
                    w.window().is_visible()
                );
            }
        });
    }
    // Restored by another launch of this profile (or a click): report it for trials.
    let _restore_watch = args.trial_close_after_ms.map(|_| {
        let weak = window.as_weak();
        let timer = slint::Timer::default();
        let mut was_visible = true;
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(100),
            move || {
                if let Some(w) = weak.upgrade() {
                    let visible = w.window().is_visible();
                    if visible && !was_visible {
                        println!("TURBO_PANCAKE_LIFECYCLE restored visible=true");
                    }
                    was_visible = visible;
                }
            },
        );
        timer
    });

    if let Some(exit_after) = smoke {
        // GPU renderers expose the graphics API; absence means software rendering.
        let _ = window.window().set_rendering_notifier(move |state, api| {
            if let slint::RenderingState::RenderingSetup = state {
                renderer.set(match api {
                    slint::GraphicsAPI::NativeOpenGL { .. } => "opengl",
                    slint::GraphicsAPI::WebGL { .. } => "webgl",
                    _ => "other-gpu",
                });
            }
        });
        slint::Timer::single_shot(Duration::from_millis(exit_after), || {
            let _ = slint::quit_event_loop();
        });
    }

    if let Some(path) = args.snapshot {
        let weak = window.as_weak();
        slint::Timer::single_shot(
            Duration::from_millis(args.snapshot_after_ms.unwrap_or(8000)),
            move || {
                if let Some(w) = weak.upgrade() {
                    let ok = write_snapshot(&w, std::path::Path::new(&path));
                    println!("TURBO_PANCAKE_SNAPSHOT success={ok}");
                }
            },
        );
    }
    ACTIVATE.with(|a| a.set(!args.no_activate));
    // Runs on while the window is hidden to the tray; ends by an explicit exit. Started
    // with Windows (`--background`) it stays in the tray until opened.
    let hidden = args.background && tray.as_ref().is_some_and(|t| t.icon_shown());
    if !hidden {
        window.show()?;
    }
    // A stored place on a monitor that is gone, or none: 1280×800 in the middle of the
    // screen the window opened on (FEATURES_PLAN 1.13).
    if args.window_pos.is_none() && args.window_size.is_none() {
        let usable = restore_place.is_some_and(|p| p.usable(&screens(&window)));
        if !usable {
            window.window().with_winit_window(|ww| {
                if let Some(m) = ww.current_monitor() {
                    let (mp, ms, f) = (m.position(), m.size(), m.scale_factor());
                    let (w, h) = ((1280.0 * f) as u32, (800.0 * f) as u32);
                    let (w, h) = (w.min(ms.width), h.min(ms.height));
                    let _ = ww
                        .request_inner_size(slint::winit_030::winit::dpi::PhysicalSize::new(w, h));
                    ww.set_outer_position(PhysicalPosition::new(
                        mp.x + (ms.width as i32 - w as i32) / 2,
                        mp.y + (ms.height as i32 - h as i32) / 2,
                    ));
                }
            });
        }
    }
    {
        // The native window exists once the loop runs.
        let weak = window.as_weak();
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(w) = weak.upgrade() {
                refresh_main(&w);
            }
        });
    }
    slint::run_event_loop_until_quit()?;
    if let Some(place) = window_place(&window) {
        audio_setting(|s| s.window = Some(place));
    }
    AUDIO_SAVE.with_borrow(|save| {
        if let Some(save) = save {
            save();
        }
    });
    drop(tray);
    if let Some(w) = share_window.borrow_mut().take() {
        let _ = w.hide();
    }
    let _ = window.hide();
    // Leave the room and release audio devices before the process exits.
    drop(window);
    if let Some(m) = messenger {
        m.stop();
    }
    if let Some(s) = session {
        s.stop();
    }
    if smoke.is_some() || trial {
        println!("TURBO_PANCAKE_EXIT");
    }
    Ok(())
}

#[cfg(test)]
mod frame_clock_tests {
    use super::frame_clock_needed;

    #[test]
    fn no_video_or_hidden_windows_do_not_run_the_clock() {
        assert!(!frame_clock_needed(false, false, true, false));
        assert!(!frame_clock_needed(true, false, false, false));
        assert!(!frame_clock_needed(false, true, false, false));
        assert!(frame_clock_needed(true, false, true, false));
        assert!(frame_clock_needed(true, false, false, true));
        assert!(frame_clock_needed(false, true, true, false));
    }
}
