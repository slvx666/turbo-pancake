//! 2.x phase 3 (FEATURES_PLAN 3.1–3.4, 3.7, 3.8, 3.10) on top of the messenger service
//! and the call session: the `X3` global's callbacks and models — the share picker with
//! live thumbnails and the window's own sound, the people in a group's voice, the voice
//! state told to the server, push-to-talk, global hotkeys, the connection test and "now
//! playing". Thumbnails, audio-session checks and OS hooks run off the UI thread; the
//! UI thread only takes their results.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedPixelBuffer, VecModel};
use turbo_pancake_desktop::activity;
use turbo_pancake_desktop::chat;
use turbo_pancake_desktop::hotkeys::{Action, Binding, Hotkeys, PttEvent, PttKey, PushToTalk};
use turbo_pancake_desktop::session::{Command as MediaCommand, CommandSender};
use turbo_pancake_media_audio::system::{SystemAudioSource, process_has_audio};
use turbo_pancake_media_video::{
    MonitorInfo, ShareConfig, ShareSource, Thumbnail, ThumbnailGrabber, WindowInfo,
};
use turbo_pancake_messenger_client::{Command, Service, api::ServerInfo};
use turbo_pancake_protocol::v1;

use super::{STATE, update_model};
use crate::{HotkeyRow, MainWindow, ShareSourceRow, VoiceMemberRow, X3};

/// Longest side of a picker thumbnail, px.
const THUMB_SIDE: u32 = 320;
/// Thumbnails are refreshed this often while the picker is open.
const THUMB_REFRESH: Duration = Duration::from_millis(2000);

/// One source the picker offers.
#[derive(Clone, Debug)]
enum Source {
    Monitor(MonitorInfo),
    Window(WindowInfo),
}

impl Source {
    fn id(&self) -> String {
        match self {
            Self::Monitor(m) => format!("m:{}", m.index),
            Self::Window(w) => format!("w:{}", w.handle),
        }
    }

    fn share(&self) -> ShareSource {
        match self {
            Self::Monitor(m) => ShareSource::Monitor(m.index),
            Self::Window(w) => ShareSource::Window(w.handle),
        }
    }
}

/// What the call session reports that this module shows (made on the session thread).
#[derive(Clone, Debug, Default)]
pub struct MediaView {
    /// Room of the media session (`call_echo_…` for the connection test).
    pub room: Option<String>,
    pub rtt_ms: Option<f64>,
    pub loss: Option<f32>,
    pub jitter_ms: Option<f64>,
    pub mic_peak: f32,
    /// The connection test's own voice is coming back.
    pub echo_heard: bool,
    pub ptt: Option<bool>,
    pub error: Option<String>,
}

#[derive(Default)]
struct X3State {
    media: Option<CommandSender>,
    service: Option<std::rc::Weak<Service>>,
    server: Option<ServerInfo>,
    // Share picker.
    sources: Vec<Source>,
    picker_alive: Option<Arc<AtomicBool>>,
    audio_ok: HashMap<u32, Option<bool>>,
    last_share: Option<(ShareSource, SystemAudioSource)>,
    // Voice state as last told to the server: (call id, muted, deafened, sharing, camera).
    told: Option<(String, bool, bool, bool, bool)>,
    // Push-to-talk and hotkeys.
    ptt: Option<PushToTalk>,
    ptt_key: Option<PttKey>,
    ptt_delay: u32,
    hotkeys: Option<Hotkeys>,
    bindings: Vec<(Action, Binding)>,
    hotkey_errors: HashMap<Action, String>,
    // Connection test.
    echo: Option<v1::CallParticipation>,
    // "Now playing".
    watcher: Option<activity::Watcher>,
    activity_told: String,
}

thread_local! {
    static X3S: RefCell<X3State> = RefCell::new(X3State::default());
}

fn svc(cmd: Command) {
    let service = X3S.with_borrow(|x| x.service.as_ref().and_then(|s| s.upgrade()));
    if let Some(s) = service {
        s.send(cmd);
    }
}

fn media(cmd: MediaCommand) {
    X3S.with_borrow(|x| {
        if let Some(m) = &x.media {
            m.send(cmd);
        }
    });
}

fn has(feature: &str) -> bool {
    X3S.with_borrow(|x| x.server.as_ref().is_some_and(|i| i.has(feature)))
}

/// The share configuration for a picker quality (0 auto, 1 clarity, 2 60 fps, 3 120
/// fps) and a source of `size` refreshing at `refresh_hz` (0 = unknown).
pub fn picker_config(
    source: ShareSource,
    quality: i32,
    size: (u32, u32),
    refresh_hz: u32,
) -> ShareConfig {
    let mut c = match quality {
        1 => {
            // Sharp text first: the largest picture at a modest frame rate.
            let mut c = ShareConfig::qhd120(source);
            c.fps = 30;
            c.bitrate_kbps = 12_000;
            c
        }
        2 => ShareConfig::hd60(source),
        3 => ShareConfig::qhd120(source),
        _ => ShareConfig::hd60(source),
    };
    c.adaptive = true;
    if size.0 > 0 && size.1 > 0 {
        c = c.fitted(size, refresh_hz);
    }
    c
}

/// "2560 × 1440 · 144 Гц" / "game.exe".
fn source_row(s: &Source, thumbs: &HashMap<String, slint::Image>) -> ShareSourceRow {
    let id = s.id();
    let picture = thumbs.get(&id).cloned();
    match s {
        Source::Monitor(m) => ShareSourceRow {
            id: id.into(),
            name: if m.primary {
                format!("Экран {} (основной)", m.index + 1)
            } else {
                format!("Экран {}", m.index + 1)
            }
            .into(),
            detail: format!("{} × {} · {} Гц", m.width, m.height, m.refresh_hz).into(),
            window: false,
            has_picture: picture.is_some(),
            picture: picture.unwrap_or_default(),
        },
        Source::Window(w) => ShareSourceRow {
            id: id.into(),
            name: w.title.clone().into(),
            detail: if w.minimized {
                format!("{} · свёрнуто", w.exe)
            } else {
                w.exe.clone()
            }
            .into(),
            window: true,
            has_picture: picture.is_some(),
            picture: picture.unwrap_or_default(),
        },
    }
}

fn image(t: &Thumbnail) -> slint::Image {
    let buffer =
        SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&t.rgba, t.width, t.height);
    slint::Image::from_rgba8(buffer)
}

thread_local! {
    static THUMBS: RefCell<HashMap<String, slint::Image>> = RefCell::new(HashMap::new());
}

fn show_sources(w: &MainWindow) {
    let sources = X3S.with_borrow(|x| x.sources.clone());
    let (screens, windows): (Vec<_>, Vec<_>) = THUMBS.with_borrow(|t| {
        let rows: Vec<(bool, ShareSourceRow)> = sources
            .iter()
            .map(|s| (matches!(s, Source::Window(_)), source_row(s, t)))
            .collect();
        rows.into_iter().partition(|(win, _)| !win)
    });
    let x = w.global::<X3>();
    update_model(
        x.get_screens(),
        screens.into_iter().map(|r| r.1).collect(),
        |m| x.set_screens(m),
    );
    let x = w.global::<X3>();
    update_model(
        x.get_windows(),
        windows.into_iter().map(|r| r.1).collect(),
        |m| x.set_windows(m),
    );
}

/// Opens the picker: lists the sources and starts the thumbnail thread (it ends when
/// the picker closes).
fn open_picker(w: &MainWindow) {
    let mut sources: Vec<Source> = turbo_pancake_media_video::monitors()
        .into_iter()
        .map(Source::Monitor)
        .collect();
    sources.extend(
        turbo_pancake_media_video::windows()
            .into_iter()
            .map(Source::Window),
    );
    let alive = Arc::new(AtomicBool::new(true));
    X3S.with_borrow_mut(|x| {
        if let Some(old) = x.picker_alive.replace(alive.clone()) {
            old.store(false, Ordering::Relaxed);
        }
        x.sources = sources.clone();
        x.audio_ok.clear();
    });
    THUMBS.with_borrow_mut(|t| t.clear());
    let x = w.global::<X3>();
    x.set_picker_selected("".into());
    x.set_picker_audio_note("".into());
    x.set_picker_audio_unavailable(false);
    if let Some(s) = crate::app_settings_snapshot() {
        x.set_picker_quality(s.share_quality as i32);
    }
    show_sources(w);
    let weak = w.as_weak();
    let _ = std::thread::Builder::new()
        .name("tp-share-picker".into())
        .spawn(move || {
            let Ok(mut grabber) = ThumbnailGrabber::new() else {
                return;
            };
            while alive.load(Ordering::Relaxed) {
                for s in &sources {
                    if !alive.load(Ordering::Relaxed) {
                        return;
                    }
                    let skip = matches!(s, Source::Window(w) if w.minimized);
                    if skip {
                        continue;
                    }
                    if let Ok(t) = grabber.grab(s.share(), THUMB_SIDE) {
                        let id = s.id();
                        let _ = weak.upgrade_in_event_loop(move |w| {
                            THUMBS.with_borrow_mut(|m| m.insert(id, image(&t)));
                            show_sources(&w);
                        });
                    }
                }
                // Live while open: wait, then take every picture again.
                let mut waited = Duration::ZERO;
                while waited < THUMB_REFRESH && alive.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                    waited += Duration::from_millis(100);
                }
            }
        });
}

fn close_picker() {
    X3S.with_borrow_mut(|x| {
        if let Some(a) = x.picker_alive.take() {
            a.store(false, Ordering::Relaxed);
        }
    });
    THUMBS.with_borrow_mut(|t| t.clear());
}

fn selected_source(w: &MainWindow) -> Option<Source> {
    let id = w.global::<X3>().get_picker_selected().to_string();
    X3S.with_borrow(|x| x.sources.iter().find(|s| s.id() == id).cloned())
}

/// What "with sound" means for the selection.
fn audio_note(w: &MainWindow) {
    let x = w.global::<X3>();
    let Some(src) = selected_source(w) else {
        x.set_picker_audio_note("".into());
        x.set_picker_audio_unavailable(false);
        return;
    };
    match src {
        Source::Monitor(_) => {
            x.set_picker_audio_unavailable(false);
            x.set_picker_audio_note("Весь звук компьютера, кроме самого мессенджера.".into());
        }
        Source::Window(win) => {
            let known = X3S.with_borrow(|s| s.audio_ok.get(&win.pid).copied());
            match known {
                None => {
                    x.set_picker_audio_unavailable(false);
                    x.set_picker_audio_note("Проверяю звук приложения…".into());
                    let weak = w.as_weak();
                    let pid = win.pid;
                    let _ = std::thread::Builder::new()
                        .name("tp-audio-check".into())
                        .spawn(move || {
                            let ok = process_has_audio(pid);
                            let _ = weak.upgrade_in_event_loop(move |w| {
                                X3S.with_borrow_mut(|s| s.audio_ok.insert(pid, ok));
                                audio_note(&w);
                            });
                        });
                }
                Some(Some(false)) => {
                    x.set_picker_audio_unavailable(true);
                    x.set_picker_audio_note(
                        "Звук этого окна недоступен: приложение не выводит звук само (например, звук идёт через другую программу). Можно показать окно со звуком всего экрана."
                            .into(),
                    );
                }
                Some(_) => {
                    x.set_picker_audio_unavailable(false);
                    let app = if win.exe.is_empty() {
                        "этого приложения".to_owned()
                    } else {
                        format!("только этого приложения ({})", win.exe)
                    };
                    x.set_picker_audio_note(
                        format!("Звук {app} — без остального компьютера.").into(),
                    );
                }
            }
        }
    }
}

/// Starts the share of the picker's selection (`whole_audio`: the whole computer's sound
/// for a window too).
fn start_selected(w: &MainWindow, whole_audio: bool) {
    let Some(src) = selected_source(w) else {
        return;
    };
    let x = w.global::<X3>();
    let quality = x.get_picker_quality();
    let with_audio = x.get_picker_audio() || whole_audio;
    crate::app_setting(|s| s.share_quality = quality.clamp(0, 3) as u32);
    let (share, size, refresh, audio) = match &src {
        Source::Monitor(m) => (
            src.share(),
            (m.width, m.height),
            m.refresh_hz,
            SystemAudioSource::AllExceptSelf,
        ),
        Source::Window(win) => {
            let refresh = turbo_pancake_media_video::monitors()
                .iter()
                .map(|m| m.refresh_hz)
                .max()
                .unwrap_or(60);
            let audio = if whole_audio {
                SystemAudioSource::AllExceptSelf
            } else {
                SystemAudioSource::Process(win.pid)
            };
            (src.share(), (win.width, win.height), refresh, audio)
        }
    };
    let config = picker_config(share, quality, size, refresh);
    media(MediaCommand::SetShareAudioSource(audio));
    media(MediaCommand::SetShareAudio(with_audio));
    w.set_share_audio(with_audio);
    media(MediaCommand::StartShare(config));
    X3S.with_borrow_mut(|s| s.last_share = Some((share, audio)));
    x.set_picker_open(false);
    close_picker();
}

pub fn server(w: &MainWindow, info: &ServerInfo) {
    X3S.with_borrow_mut(|x| x.server = Some(info.clone()));
    let x = w.global::<X3>();
    x.set_can_voice_state(info.has("voice_state"));
    x.set_can_echo(info.has("echo_test"));
    x.set_can_activity(info.has("activity"));
    // "Now playing" goes out only with the switch on and a server that knows it.
    sync_activity(w);
}

/// The people in each conversation's call (sidebar) and the open group's voice (header).
pub fn voice(w: &MainWindow) {
    let speaking: HashMap<String, bool> = {
        let m = w.get_members();
        (0..m.row_count())
            .filter_map(|i| m.row_data(i))
            .map(|r| (r.name.to_string(), r.speaking))
            .collect()
    };
    let self_speaking = w.get_self_speaking();
    let (rows, count, mine) = STATE.with_borrow(|s| {
        let own = s.participation.as_ref().and_then(|p| p.call.as_ref());
        let mut rows = Vec::new();
        for call in s.calls.iter().filter(|c| !c.echo) {
            let Some(conv) = s
                .conversations
                .iter()
                .find(|c| c.id == call.conversation_id)
            else {
                continue;
            };
            if conv.kind != v1::ConversationKind::Group {
                continue;
            }
            let ours = own.is_some_and(|o| o.call_id == call.call_id);
            for p in &call.participants {
                let member = conv.members.iter().find(|m| m.user_id == p.user_id);
                let name = member
                    .map(|m| m.display_name.clone())
                    .unwrap_or_else(|| "Участник".into());
                let pic = member.and_then(|m| s.x.picture(&m.avatar, false));
                let speaking = ours
                    && if p.user_id == s.user_id {
                        self_speaking
                    } else {
                        speaking.get(&name).copied().unwrap_or(false)
                    };
                rows.push(VoiceMemberRow {
                    conv: call.conversation_id.clone().into(),
                    user_id: p.user_id.clone().into(),
                    initials: chat::initials(&name).into(),
                    avatar: chat::avatar_index(&p.user_id),
                    name: name.into(),
                    has_picture: pic.is_some(),
                    picture: pic.unwrap_or_default(),
                    muted: p.muted,
                    deafened: p.deafened,
                    sharing: p.sharing,
                    speaking,
                });
            }
        }
        let current = s.current.clone().unwrap_or_default();
        let count = s
            .calls
            .iter()
            .find(|c| c.conversation_id == current && !c.echo)
            .map_or(0, |c| c.participants.len() as i32);
        let mine = own.is_some_and(|o| o.conversation_id == current);
        (rows, count, mine)
    });
    let x = w.global::<X3>();
    update_model(x.get_voice_members(), rows, |m| x.set_voice_members(m));
    let x = w.global::<X3>();
    x.set_chat_voice_count(count);
    x.set_chat_in_voice(mine);
    let in_call = STATE.with_borrow(|s| s.participation.is_some());
    x.set_incoming_in_call(in_call);
    tell_voice_state(w);
}

/// Tells the server our voice state when it changed (feature "voice_state").
fn tell_voice_state(w: &MainWindow) {
    if !has("voice_state") {
        return;
    }
    let Some((call_id, participation_id)) = STATE.with_borrow(|s| {
        let p = s.participation.as_ref()?;
        Some((p.call.as_ref()?.call_id.clone(), p.participation_id.clone()))
    }) else {
        X3S.with_borrow_mut(|x| x.told = None);
        return;
    };
    let now = (
        call_id.clone(),
        w.get_muted(),
        w.get_deafened(),
        w.get_sharing(),
        w.global::<X3>().get_camera_on(),
    );
    let changed = X3S.with_borrow_mut(|x| {
        if x.told.as_ref() == Some(&now) {
            false
        } else {
            x.told = Some(now.clone());
            true
        }
    });
    if changed {
        svc(Command::SetVoiceState {
            call_id,
            participation_id,
            muted: now.1,
            deafened: now.2,
            sharing: now.3,
            camera: now.4,
        });
    }
}

/// The call session's state (every status tick): voice state, push-to-talk light, the
/// connection test's numbers.
pub fn media_update(w: &MainWindow, v: MediaView) {
    let x = w.global::<X3>();
    x.set_ptt_open(v.ptt == Some(true));
    if STATE.with_borrow(|s| s.participation.is_some()) {
        // Speaking rings of the people in our group's voice (and our voice state).
        voice(w);
    }
    let echo = X3S.with_borrow(|s| s.echo.clone());
    if echo.is_none() {
        return;
    }
    let in_echo = v
        .room
        .as_deref()
        .is_some_and(|r| r.starts_with(turbo_pancake_protocol::ECHO_ROOM_PREFIX));
    x.set_echo_level(v.mic_peak.clamp(0.0, 1.0) * 1.6);
    if !in_echo {
        x.set_echo_status("Подключаюсь к серверу…".into());
        return;
    }
    x.set_echo_ping(
        v.rtt_ms
            .map(|r| format!("{} мс", r.round() as i64))
            .unwrap_or_default()
            .into(),
    );
    x.set_echo_loss(
        v.loss
            .map(|l| format!("{} %", (l * 100.0).round() as i64))
            .unwrap_or_default()
            .into(),
    );
    x.set_echo_jitter(
        v.jitter_ms
            .map(|j| format!("{} мс", j.round() as i64))
            .unwrap_or_default()
            .into(),
    );
    let verdict = match (v.rtt_ms, v.loss) {
        (_, Some(l)) if l >= 0.05 => {
            "Есть заметные потери: голос может прерываться. Проверьте Wi-Fi или VPN."
        }
        (Some(r), _) if r >= 250.0 => "Большая задержка: собеседники услышат вас с опозданием.",
        (Some(_), _) => "Связь в порядке.",
        _ => "Измеряю…",
    };
    let heard = if v.echo_heard {
        " Вы слышите себя — так вас слышат другие."
    } else {
        " Скажите что-нибудь."
    };
    x.set_echo_status(format!("{verdict}{heard}").into());
    if let Some(e) = v.error {
        x.set_echo_status(e.into());
    }
}

/// The connection test's media may start.
pub fn echo_ready(w: &MainWindow, participation: v1::CallParticipation) {
    X3S.with_borrow_mut(|x| x.echo = Some(participation));
    let x = w.global::<X3>();
    x.set_echo_running(true);
    x.set_echo_status("Подключаюсь к серверу…".into());
}

/// A call event: the connection test ended on the server (timeout, another call).
pub fn call_event(w: &MainWindow, call: &v1::ConversationCall) {
    if !call.echo || call.state != v1::ConversationCallState::Ended as i32 {
        return;
    }
    let ours = X3S.with_borrow(|x| {
        x.echo
            .as_ref()
            .and_then(|p| p.call.as_ref())
            .is_some_and(|c| c.call_id == call.call_id)
    });
    if ours {
        stop_echo(w, false);
        w.global::<X3>().set_echo_status(
            if call.end_reason == "timeout" {
                "Тест завершён (1 минута)."
            } else {
                "Тест завершён."
            }
            .into(),
        );
    }
}

fn stop_echo(w: &MainWindow, tell_server: bool) {
    let Some(p) = X3S.with_borrow_mut(|x| x.echo.take()) else {
        return;
    };
    // The media session leaves the test room unless a real call took over.
    let in_call = STATE.with_borrow(|s| s.participation.is_some());
    if !in_call {
        media(MediaCommand::Leave);
    }
    if tell_server && let Some(call) = p.call {
        svc(Command::LeaveCall {
            call_id: call.call_id,
            participation_id: p.participation_id,
        });
    }
    let x = w.global::<X3>();
    x.set_echo_running(false);
    x.set_echo_level(0.0);
}

// ---- Push-to-talk and hotkeys ----

fn ptt_name(key: Option<PttKey>) -> String {
    key.map(PttKey::label).unwrap_or_default()
}

/// Installs or removes the push-to-talk hook to match the setting.
fn sync_ptt(w: &MainWindow) {
    let x = w.global::<X3>();
    let on = x.get_ptt();
    let (key, delay) = X3S.with_borrow(|s| (s.ptt_key, s.ptt_delay));
    X3S.with_borrow_mut(|s| s.ptt = None);
    media(MediaCommand::SetPushToTalkMode(on));
    if !on {
        return;
    }
    let sender = X3S.with_borrow(|s| s.media.clone());
    let weak = w.as_weak();
    let hook = PushToTalk::start(key, delay, move |e| match e {
        PttEvent::Pressed => {
            if let Some(m) = &sender {
                m.send(MediaCommand::PushToTalk(true));
            }
        }
        PttEvent::Released => {
            if let Some(m) = &sender {
                m.send(MediaCommand::PushToTalk(false));
            }
        }
        PttEvent::Captured(k) => {
            let _ = weak.upgrade_in_event_loop(move |w| {
                X3S.with_borrow_mut(|s| s.ptt_key = Some(k));
                crate::app_setting(|s| s.ptt_key = k.to_setting());
                let x = w.global::<X3>();
                x.set_ptt_capturing(false);
                x.set_ptt_key_name(k.label().into());
                // The hook follows the new key (and installs the mouse hook only if
                // the key is a mouse button).
                sync_ptt(&w);
            });
        }
    });
    X3S.with_borrow_mut(|s| s.ptt = hook);
}

fn hotkey_rows(w: &MainWindow) {
    let (bindings, errors) = X3S.with_borrow(|s| (s.bindings.clone(), s.hotkey_errors.clone()));
    let rows: Vec<HotkeyRow> = Action::ALL
        .iter()
        .map(|a| HotkeyRow {
            action: a.key().into(),
            title: a.title().into(),
            keys: bindings
                .iter()
                .find(|(b, _)| b == a)
                .map(|(_, k)| k.to_string())
                .unwrap_or_default()
                .into(),
            error: errors.get(a).cloned().unwrap_or_default().into(),
        })
        .collect();
    let x = w.global::<X3>();
    update_model(x.get_hotkeys(), rows, |m| x.set_hotkeys(m));
}

/// Registers the hotkeys; remembers which another program holds.
fn apply_hotkeys(w: &MainWindow) {
    let bindings = X3S.with_borrow(|s| s.bindings.clone());
    let results = X3S.with_borrow(|s| s.hotkeys.as_ref().map(|h| h.set(bindings.clone())));
    let mut errors = HashMap::new();
    for (a, ok) in results.unwrap_or_default() {
        if !ok {
            errors.insert(
                a,
                "Сочетание занято другой программой — выберите другое.".to_owned(),
            );
        }
    }
    X3S.with_borrow_mut(|s| s.hotkey_errors = errors);
    crate::app_setting(|s| {
        s.hotkeys = bindings
            .iter()
            .map(|(a, b)| (a.key().to_owned(), b.to_string()))
            .collect();
    });
    hotkey_rows(w);
}

/// A global hotkey was pressed (any window in front).
fn hotkey(w: &MainWindow, action: Action) {
    match action {
        Action::ToggleMute => {
            let m = !w.get_muted();
            w.set_muted(m);
            w.invoke_mute_changed(m);
        }
        Action::ToggleDeafen => {
            let d = !w.get_deafened();
            w.set_deafened(d);
            w.invoke_deafen_changed(d);
        }
        Action::Disconnect => {
            if STATE.with_borrow(|s| s.participation.is_some()) {
                w.invoke_leave();
            }
        }
        Action::ToggleShare => {
            if w.get_sharing() {
                w.invoke_stop_share();
            } else if STATE.with_borrow(|s| s.participation.is_some()) {
                // The last source again; the first time the picker opens.
                match X3S.with_borrow(|s| s.last_share) {
                    Some((source, audio)) => {
                        let quality = w.global::<X3>().get_picker_quality();
                        let size = match source {
                            ShareSource::Monitor(i) => turbo_pancake_media_video::monitors()
                                .into_iter()
                                .find(|m| m.index == i)
                                .map_or((0, 0), |m| (m.width, m.height)),
                            _ => (0, 0),
                        };
                        media(MediaCommand::SetShareAudioSource(audio));
                        media(MediaCommand::StartShare(picker_config(
                            source, quality, size, 0,
                        )));
                    }
                    None => {
                        crate::bring_to_front(w);
                        w.global::<X3>().set_picker_open(true);
                        open_picker(w);
                    }
                }
            }
        }
        Action::AnswerCall => {
            if STATE.with_borrow(|s| s.incoming.is_some()) {
                if STATE.with_borrow(|s| s.participation.is_some()) {
                    w.invoke_leave();
                }
                w.invoke_accept_call();
            }
        }
    }
}

// ---- "Now playing" ----

fn sync_activity(w: &MainWindow) {
    let on = w.global::<X3>().get_activity_on() && has("activity");
    let running = X3S.with_borrow(|s| s.watcher.is_some());
    if on == running {
        return;
    }
    if !on {
        X3S.with_borrow_mut(|s| s.watcher = None);
        tell_activity(w, String::new());
        return;
    }
    let weak = w.as_weak();
    let watcher = activity::Watcher::start(move |game| {
        let _ = weak.upgrade_in_event_loop(move |w| tell_activity(&w, game.unwrap_or_default()));
    });
    X3S.with_borrow_mut(|s| s.watcher = watcher);
}

fn tell_activity(w: &MainWindow, text: String) {
    w.global::<X3>().set_activity_now(text.clone().into());
    let changed = X3S.with_borrow_mut(|s| {
        if s.activity_told == text {
            false
        } else {
            s.activity_told = text.clone();
            true
        }
    });
    if changed && has("activity") {
        svc(Command::SetActivity { text });
    }
}

/// Settings and OS hooks at start; the callbacks of the `X3` global.
pub fn wire(window: &MainWindow, service: &Rc<Service>, media_tx: Option<CommandSender>) {
    let settings = crate::app_settings_snapshot().unwrap_or_default();
    let bindings: Vec<(Action, Binding)> = settings
        .hotkeys
        .iter()
        .filter_map(|(a, b)| Some((Action::from_key(a)?, Binding::parse(b)?)))
        .collect();
    let ptt_key = PttKey::parse(&settings.ptt_key);
    X3S.with_borrow_mut(|s| {
        s.media = media_tx;
        s.service = Some(Rc::downgrade(service));
        s.bindings = bindings.clone();
        s.ptt_key = ptt_key;
        s.ptt_delay = settings.ptt_delay;
    });
    let x = window.global::<X3>();
    x.set_ptt(settings.ptt);
    x.set_ptt_delay(settings.ptt_delay as i32);
    x.set_ptt_key_name(ptt_name(ptt_key).into());
    x.set_activity_on(settings.share_activity);
    x.set_picker_quality(settings.share_quality as i32);
    // Hotkeys: the thread exists only when something is bound.
    if !bindings.is_empty() {
        let weak = window.as_weak();
        let hk = Hotkeys::start(move |a| {
            let _ = weak.upgrade_in_event_loop(move |w| hotkey(&w, a));
        });
        X3S.with_borrow_mut(|s| s.hotkeys = hk);
        apply_hotkeys(window);
    } else {
        hotkey_rows(window);
    }
    if settings.ptt {
        sync_ptt(window);
    }

    // Share picker.
    let weak = window.as_weak();
    x.on_picker_opened(move || {
        if let Some(w) = weak.upgrade() {
            open_picker(&w);
        }
    });
    x.on_picker_closed(close_picker);
    let weak = window.as_weak();
    x.on_picker_select(move |id| {
        if let Some(w) = weak.upgrade() {
            w.global::<X3>().set_picker_selected(id);
            audio_note(&w);
        }
    });
    let weak = window.as_weak();
    x.on_picker_start(move || {
        if let Some(w) = weak.upgrade() {
            start_selected(&w, false);
        }
    });
    let weak = window.as_weak();
    x.on_picker_whole_audio(move || {
        if let Some(w) = weak.upgrade() {
            start_selected(&w, true);
        }
    });

    // Group voice: the header's "Войти в голос" / "В голосе".
    let weak = window.as_weak();
    x.on_chat_voice(move || {
        if let Some(w) = weak.upgrade() {
            w.invoke_conversation_call();
        }
    });

    // Push-to-talk.
    let weak = window.as_weak();
    x.on_ptt_changed(move |on| {
        let Some(w) = weak.upgrade() else { return };
        w.global::<X3>().set_ptt(on);
        crate::app_setting(|s| s.ptt = on);
        sync_ptt(&w);
        // The first time: ask for the key at once.
        if on && X3S.with_borrow(|s| s.ptt_key.is_none()) {
            w.global::<X3>().invoke_ptt_capture();
        }
    });
    let weak = window.as_weak();
    x.on_ptt_capture(move || {
        let Some(w) = weak.upgrade() else { return };
        if X3S.with_borrow(|s| s.ptt.is_none()) {
            sync_ptt(&w);
        }
        w.global::<X3>().set_ptt_capturing(true);
        X3S.with_borrow(|s| {
            if let Some(p) = &s.ptt {
                p.capture();
            }
        });
    });
    let weak = window.as_weak();
    x.on_ptt_delay_changed(move |ms| {
        let ms = ms.clamp(0, 2000) as u32;
        X3S.with_borrow_mut(|s| s.ptt_delay = ms);
        crate::app_setting(|s| s.ptt_delay = ms);
        // The hook reads the delay when installed: restart it (debounced by Slint's
        // slider steps of 10 ms — cheap: a thread and two hooks).
        if let Some(w) = weak.upgrade()
            && w.global::<X3>().get_ptt()
        {
            sync_ptt(&w);
        }
    });

    // Global hotkeys.
    let weak = window.as_weak();
    x.on_hotkey_capture(move |action| {
        if let Some(w) = weak.upgrade() {
            w.global::<X3>().set_hotkey_capturing(action);
        }
    });
    let weak = window.as_weak();
    x.on_hotkey_clear(move |action| {
        let Some(w) = weak.upgrade() else { return };
        let Some(a) = Action::from_key(&action) else {
            return;
        };
        X3S.with_borrow_mut(|s| s.bindings.retain(|(b, _)| *b != a));
        apply_hotkeys(&w);
    });
    let weak = window.as_weak();
    x.on_hotkey_key(move |text, ctrl, alt, shift, meta| {
        let Some(w) = weak.upgrade() else { return };
        let x = w.global::<X3>();
        let Some(a) = Action::from_key(&x.get_hotkey_capturing()) else {
            return;
        };
        // Modifiers alone: keep waiting for the key.
        let Some(binding) = Binding::from_ui(&text, ctrl, alt, shift, meta) else {
            return;
        };
        x.set_hotkey_capturing("".into());
        X3S.with_borrow_mut(|s| {
            s.bindings.retain(|(b, k)| *b != a && *k != binding);
            s.bindings.push((a, binding));
        });
        if X3S.with_borrow(|s| s.hotkeys.is_none()) {
            let weak = w.as_weak();
            let hk = Hotkeys::start(move |a| {
                let _ = weak.upgrade_in_event_loop(move |w| hotkey(&w, a));
            });
            X3S.with_borrow_mut(|s| s.hotkeys = hk);
        }
        apply_hotkeys(&w);
    });

    // Connection test.
    let weak = window.as_weak();
    x.on_echo_start(move || {
        let Some(w) = weak.upgrade() else { return };
        if STATE.with_borrow(|s| s.participation.is_some()) {
            w.global::<X3>()
                .set_echo_status("Тест связи доступен вне звонка.".into());
            return;
        }
        let x = w.global::<X3>();
        x.set_echo_ping("".into());
        x.set_echo_loss("".into());
        x.set_echo_jitter("".into());
        x.set_echo_status("Подключаюсь к серверу…".into());
        x.set_echo_running(true);
        svc(Command::StartEchoTest);
    });
    let weak = window.as_weak();
    x.on_echo_stop(move || {
        if let Some(w) = weak.upgrade() {
            stop_echo(&w, true);
            w.global::<X3>().set_echo_status("Тест остановлен.".into());
        }
    });

    // "Now playing".
    let weak = window.as_weak();
    x.on_activity_changed(move |on| {
        let Some(w) = weak.upgrade() else { return };
        w.global::<X3>().set_activity_on(on);
        crate::app_setting(|s| s.share_activity = on);
        sync_activity(&w);
    });
}

/// The user signed out: nothing more goes to the server; hooks that only make sense
/// signed in stay as they are (push-to-talk and hotkeys also work in developer rooms).
pub fn signed_out(w: &MainWindow) {
    X3S.with_borrow_mut(|s| {
        s.watcher = None;
        s.activity_told.clear();
        s.told = None;
        s.echo = None;
    });
    let x = w.global::<X3>();
    x.set_activity_now("".into());
    x.set_echo_running(false);
    x.set_voice_members(ModelRc::new(VecModel::default()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_qualities() {
        let src = ShareSource::Window(1);
        let auto = picker_config(src, 0, (1280, 720), 60);
        assert!((auto.width, auto.height) == (1280, 720) && auto.fps == 60 && auto.adaptive);
        let clarity = picker_config(ShareSource::Monitor(0), 1, (2560, 1440), 144);
        assert_eq!(
            (clarity.width, clarity.height, clarity.fps),
            (2560, 1440, 30)
        );
        let fast = picker_config(ShareSource::Monitor(0), 3, (2560, 1440), 144);
        assert_eq!(fast.fps, 120);
        // A 60 Hz monitor never gets more frames than it shows.
        assert_eq!(
            picker_config(ShareSource::Monitor(0), 3, (1920, 1080), 60).fps,
            60
        );
        // Unknown size (a hotkey restart of a window): the preset as is.
        assert_eq!(picker_config(src, 2, (0, 0), 0).fps, 60);
    }
}
