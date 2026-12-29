//! Text the UI shows for a [`Snapshot`] (formatted on the session thread, so the UI
//! thread only assigns strings) and the machine-readable `--call-log` line.

use turbo_pancake_media_transport::call::CallState;
use turbo_pancake_media_video::{ShareConfig, ShareSource};

use crate::banner::CallLink;
use crate::session::{MediaTransport, Member, ServerStatus, Snapshot, WatchLayer};
use turbo_pancake_protocol::v1::LayerReason;

/// Unified screen-share quality preset index -> [`ShareConfig`]:
/// `0` = 1080p · 60 к/с (8 Мбит/с), `1` = 1440p · 30 к/с (12 Мбит/с, чёткий текст),
/// `2` = 720p · 30 к/с (4 Мбит/с, экономия), `3` = 1440p · 120 к/с (20 Мбит/с).
pub fn share_preset(
    source: ShareSource,
    quality: i32,
    adaptive: bool,
    size: (u32, u32),
    refresh_hz: u32,
) -> ShareConfig {
    share_preset_custom(source, quality, adaptive, (0, 0, 0), size, refresh_hz)
}

/// Unified screen-share quality preset index with optional Discord-style overrides:
/// `res`: `0` preset, `1` 720p, `2` 1080p, `3` 1440p;
/// `fps`: `0` preset, `30`, `60`, or `120`;
/// `bitrate_kbps`: `0` preset/auto, else `2500..=20000`.
pub fn share_preset_custom(
    source: ShareSource,
    quality: i32,
    adaptive: bool,
    (res, fps, bitrate_kbps): (u32, u32, u32),
    size: (u32, u32),
    refresh_hz: u32,
) -> ShareConfig {
    let mut c = match quality {
        1 => {
            let mut c = ShareConfig::qhd120(source);
            c.fps = 30;
            c.bitrate_kbps = 12_000;
            c
        }
        2 => ShareConfig::hd30(source),
        3 => ShareConfig::qhd120(source),
        _ => ShareConfig::hd60(source),
    };
    match res {
        1 => {
            c.width = 1280;
            c.height = 720;
        }
        2 => {
            c.width = 1920;
            c.height = 1080;
        }
        3 => {
            c.width = 2560;
            c.height = 1440;
        }
        _ => {}
    }
    if matches!(fps, 30 | 60 | 120) {
        c.fps = fps;
    }
    if bitrate_kbps > 0 {
        c.bitrate_kbps = bitrate_kbps.clamp(2_500, 20_000);
    } else if res != 0 || fps != 0 {
        c.bitrate_kbps = match (c.height, c.fps) {
            (0..=720, 0..=30) => 4_000,
            (0..=720, 31..=60) => 6_000,
            (0..=720, _) => 8_000,
            (721..=1080, 0..=30) => 6_000,
            (721..=1080, 31..=60) => 8_000,
            (721..=1080, _) => 14_000,
            (_, 0..=30) => 12_000,
            (_, 31..=60) => 16_000,
            _ => 20_000,
        };
    }
    c.adaptive = adaptive;
    if size.0 > 0 && size.1 > 0 {
        // Fit dimensions and frame rate to the source, preserving the selected
        // bitrate budget. The network adapter can still lower the rate at runtime.
        let budget = c.bitrate_kbps;
        c = c.fitted(size, refresh_hz);
        c.bitrate_kbps = budget;
    }
    c
}

/// Human-readable description of a preset index.
pub fn share_preset_note(quality: i32, adaptive: bool) -> String {
    share_preset_note_custom(quality, adaptive, 0, 0, 0)
}

/// Human-readable description of a preset index plus optional custom overrides.
pub fn share_preset_note_custom(
    quality: i32,
    adaptive: bool,
    res: u32,
    fps: u32,
    bitrate_kbps: u32,
) -> String {
    let base = if res == 0 && fps == 0 && bitrate_kbps == 0 {
        match quality {
            1 => "1440p · 30 к/с · до 12 Мбит/с (чёткий текст)".to_owned(),
            2 => "720p · 30 к/с · до 4 Мбит/с (экономия канала)".to_owned(),
            3 => "1440p · 120 к/с · до 20 Мбит/с (максимум плавности)".to_owned(),
            _ => "1080p · 60 к/с · до 8 Мбит/с (сбалансированный)".to_owned(),
        }
    } else {
        let cfg = share_preset_custom(
            ShareSource::Synthetic,
            quality,
            adaptive,
            (res, fps, bitrate_kbps),
            (0, 0),
            0,
        );
        format!(
            "{}p · {} к/с · до {} Мбит/с (вручную)",
            cfg.height,
            cfg.fps,
            (f64::from(cfg.bitrate_kbps) / 1000.0 * 10.0).round() / 10.0
        )
    };
    if adaptive {
        format!("{base} · автоподстройка под сеть")
    } else {
        format!("{base} · фиксированное качество")
    }
}

/// Lowest level on the microphone meter and the voice activation slider, dBFS.
pub const METER_FLOOR_DB: f32 = -60.0;

/// Position 0–1 of a dBFS level on the microphone meter.
pub fn meter_position(db: f32) -> f32 {
    ((db - METER_FLOOR_DB) / -METER_FLOOR_DB).clamp(0.0, 1.0)
}

/// One row of the member list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MemberView {
    pub peer_id: String,
    pub name: String,
    pub speaking: bool,
    /// Their local volume in percent (0–200 on the slider).
    pub volume_pct: f32,
    /// Stream health in one short line ("нет звука" until their stream plays).
    pub info: String,
    /// Their camera's stream while we receive it (key of its pictures).
    pub camera_ssrc: Option<u32>,
    /// Whether this member is currently sharing a screen/window.
    pub sharing: bool,
    /// Local stream volume in percent (0–200), independent of voice volume.
    pub stream_volume_pct: f32,
}

/// One active share of another member.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShareRowView {
    pub peer_id: String,
    pub name: String,
    /// "1920×1080 · 60 к/с".
    pub info: String,
    pub watching: bool,
    /// Its preview stream while we receive it (key of the preview pictures).
    pub preview_ssrc: Option<u32>,
    /// Local stream volume in percent (0–200).
    pub stream_volume_pct: f32,
}

/// The call's stage as the user sees it (the UI shows one plain sentence per stage).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CallPhase {
    /// Not in a call.
    #[default]
    Idle = 0,
    /// Joining the room or setting up the media.
    Connecting = 1,
    /// Connected, nobody else here yet (ringing the others).
    Waiting = 2,
    /// Connected with others.
    Talking = 3,
    /// The media link was lost and is being restored.
    Reconnecting = 4,
    /// The call failed or ended.
    Ended = 5,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CallView {
    pub connection: String,
    pub in_room: bool,
    /// Where the call is, for the big status line: see [`CallPhase`].
    pub phase: CallPhase,
    pub title: String,
    pub detail: String,
    pub stats: String,
    pub devices: String,
    pub error: String,
    /// Microphone level on the meter, 0–1 (dBFS scale from [`METER_FLOOR_DB`]; 0 muted).
    pub mic_level: f32,
    /// Own speaking indicator.
    pub speaking: bool,
    pub deafened: bool,
    pub share_volume_pct: f32,
    pub share_muted: bool,
    pub dsp_available: bool,
    pub members: Vec<MemberView>,
    pub sharing: bool,
    /// Our share's settings and sending stats in one line.
    pub share_info: String,
    pub shares: Vec<ShareRowView>,
    /// Peer id of the watched share ("" = none).
    pub watching: String,
    /// The watched share's receive stats in one line.
    pub viewer_info: String,
    /// Which layer of the watched share flows and why.
    pub layer_info: String,
    /// Previews: on/off, the page and how many pages, decoder stats in one line.
    pub previews_visible: bool,
    pub preview_first: usize,
    pub preview_page: usize,
    pub preview_pages: usize,
    pub preview_info: String,
    /// The call screen's link badge: "32 мс · потерь 0 %" ("" before the first stats).
    pub quality: String,
    /// The microphone check runs.
    pub mic_test: bool,
}

/// "32 мс · потерь 0 %": round trip and the worse direction's loss.
pub fn quality_text(rtt_ms: Option<f64>, egress: Option<f32>, ingress: Option<f32>) -> String {
    let Some(rtt) = rtt_ms else {
        return String::new();
    };
    let loss = egress.unwrap_or(0.0).max(ingress.unwrap_or(0.0)).max(0.0) * 100.0;
    let loss = if loss < 1.0 && loss > 0.0 {
        format!("{loss:.1}")
    } else {
        format!("{loss:.0}")
    };
    format!("{rtt:.0} мс · потерь {loss} %")
}

fn member_view(m: &Member) -> MemberView {
    let info = match &m.stream {
        None if m.ssrc.is_none() => "подключается…".to_string(),
        None => "нет звука".to_string(),
        Some(p) => {
            let j = &p.stats.jitter;
            format!(
                "буфер {} мс · маскировано {:.1} %",
                j.target_delay_ms,
                p.stats.concealed_ratio() * 100.0
            )
        }
    };
    MemberView {
        peer_id: m.peer_id.clone(),
        name: m.name.clone(),
        speaking: m.speaking(),
        volume_pct: m.volume * 100.0,
        info,
        camera_ssrc: None,
        sharing: false,
        stream_volume_pct: 100.0,
    }
}

pub fn render(s: &Snapshot) -> CallView {
    let connection = match &s.server {
        ServerStatus::Idle => "Готов к звонку".to_string(),
        ServerStatus::Connecting => "Подключение к серверу…".to_string(),
        ServerStatus::Connected => match s.signaling_rtt_ms {
            Some(rtt) => format!("В сети · {rtt:.0} мс"),
            None => "В сети".to_string(),
        },
        ServerStatus::Disconnected(why) => format!("Нет связи: {why}"),
    };
    let names = s.member_names().join(", ");
    let (title, detail, phase) = match &s.room {
        None => (
            "Не в звонке".to_string(),
            "Введите id комнаты и нажмите «Войти»; второй участник входит в ту же комнату."
                .to_string(),
            CallPhase::Idle,
        ),
        Some(room) if !s.joined => (
            format!("Комната «{room}»"),
            "Вход в комнату…".to_string(),
            CallPhase::Connecting,
        ),
        Some(room) => {
            let (state, phase) = match s.media.as_ref().map(|m| &m.state) {
                None | Some(CallState::Negotiating | CallState::Connecting) => (
                    "Подключение к медиасерверу…".to_string(),
                    CallPhase::Connecting,
                ),
                Some(CallState::Connected) if s.members.is_empty() => {
                    ("Ожидание собеседника…".to_string(), CallPhase::Waiting)
                }
                Some(CallState::Connected) => (format!("В звонке: {names}"), CallPhase::Talking),
                Some(CallState::Reconnecting) => (
                    "Связь потеряна, восстановление…".to_string(),
                    CallPhase::Reconnecting,
                ),
                Some(CallState::Closed) => ("Звонок завершён".to_string(), CallPhase::Ended),
                Some(CallState::Failed(e)) => (format!("Ошибка звонка: {e}"), CallPhase::Ended),
            };
            (format!("Комната «{room}»"), state, phase)
        }
    };
    let mut stats = String::new();
    let quality = s
        .call
        .as_ref()
        .map(|c| quality_text(c.rtt_ms, c.egress_loss, c.ingress_loss))
        .unwrap_or_default();
    if let Some(c) = &s.call {
        let pct = |l: Option<f32>| l.map_or("—".to_string(), |l| format!("{:.1} %", l * 100.0));
        stats = format!(
            "RTT {} · потери ↑{} ↓{} · пакеты ↑{} ↓{}",
            c.rtt_ms.map_or("—".to_string(), |r| format!("{r:.0} мс")),
            pct(c.egress_loss),
            pct(c.ingress_loss),
            c.packets_sent,
            c.packets_received,
        );
        if let Some(m) = &s.media {
            stats.push_str(match m.transport {
                MediaTransport::Udp => " · через UDP",
                MediaTransport::Tunnel => " · через TCP (WebSocket)",
            });
        }
    }
    let mut devices = String::new();
    let mut mic_level = 0.0;
    let mut speaking = false;
    let mut dsp_available = false;
    let mut error = s.last_error.clone().unwrap_or_default();
    if let Some(e) = &s.engine {
        let dev = |d: &Option<turbo_pancake_media_audio::engine::ActiveDevice>| {
            d.as_ref().map_or("нет устройства".to_string(), |d| {
                format!(
                    "{} ({} Гц{})",
                    d.name,
                    d.sample_rate,
                    if d.fallback { ", замена" } else { "" }
                )
            })
        };
        devices = format!("Микрофон: {} · Вывод: {}", dev(&e.input), dev(&e.output));
        mic_level = if e.muted {
            0.0
        } else {
            meter_position(e.mic_db)
        };
        speaking = e.speaking;
        if let Some(gate) = e.voice_gate {
            devices.push_str(&format!(" · активация голосом от {gate:.0} дБ"));
        }
        if e.encoder_bitrate > 0 {
            devices.push_str(&format!(
                " · голос {} кбит/с, запас на потери {} %",
                e.encoder_bitrate / 1000,
                e.encoder_loss_percent
            ));
        }
        if e.running && !e.realtime && cfg!(windows) {
            devices.push_str(" · звуковой поток без повышенного приоритета");
        }
        dsp_available = e.dsp_available;
        if error.is_empty()
            && let Some(le) = &e.last_error
        {
            error = format!("аудио: {le}");
        }
    }
    let share_info = match (&s.share_config, &s.sharing) {
        (Some(c), Some(st)) => {
            format!(
                "Вы показываете экран: {}×{} → {}×{} · {:.0} к/с · {:.1} из {:.1} Мбит/с{} · кодек {}{}{}",
                st.source_width,
                st.source_height,
                st.width,
                st.height,
                st.encoded_fps,
                st.bitrate_kbps / 1000.0,
                f64::from(st.bitrate_kbps_target) / 1000.0,
                if c.adaptive {
                    format!(" (авто, макс. {}×{} · {} к/с)", c.width, c.height, c.fps)
                } else {
                    " (вручную)".to_string()
                },
                st.encoder,
                if st.hardware {
                    ""
                } else {
                    " (программный)"
                },
                if st.preview_width > 0 {
                    format!(" · превью {}×{}", st.preview_width, st.preview_height)
                } else {
                    String::new()
                },
            ) + &match &s.share_audio {
                Some(a) => match &a.error {
                    Some(e) => format!(" · звук трансляции: ошибка ({e})"),
                    None => format!(
                        " · {} (пик {:.2})",
                        if a.process_only {
                            "звук окна"
                        } else {
                            "звук компьютера (без звука мессенджера)"
                        },
                        a.peak
                    ),
                },
                None => " · без звука трансляции".to_string(),
            }
        }
        _ => String::new(),
    };
    let watching = s.watching.clone().unwrap_or_default();
    let viewer_info = match &s.viewer {
        Some(v) if v.frames_shown == 0 => match &v.error {
            Some(e) => e.clone(),
            None => "Ожидание первого кадра…".to_string(),
        },
        Some(v) => format!(
            "{}×{} · {:.0} к/с · декодер {}{} · потеряно кадров {}",
            v.width,
            v.height,
            v.fps,
            match (v.hardware_decoder, v.gpu_present) {
                (true, true) => "аппаратный, вывод через GPU",
                (true, false) => "аппаратный",
                (false, _) => "программный",
            },
            if v.latency_ms_p50 > 0.0 {
                format!(" · задержка {:.0} мс", v.latency_ms_p50)
            } else {
                String::new()
            },
            v.frames_dropped,
        ),
        None => String::new(),
    };
    let mut shares: Vec<ShareRowView> = Vec::with_capacity(s.shares.len() + 1);
    if let Some(st) = &s.sharing {
        let (w, h, fps) = if st.width > 0 {
            (st.width, st.height, st.encoded_fps.round() as u32)
        } else {
            s.share_config
                .as_ref()
                .map_or((0, 0, 0), |c| (c.width, c.height, c.fps))
        };
        let info = if w > 0 && h > 0 {
            format!("{w}×{h} · {fps} к/с")
        } else {
            "Запуск…".to_string()
        };
        shares.push(ShareRowView {
            peer_id: crate::session::SELF_SHARE.to_owned(),
            name: "Ваш экран".to_owned(),
            info,
            watching: watching == crate::session::SELF_SHARE,
            preview_ssrc: None,
            stream_volume_pct: 100.0,
        });
    }
    shares.extend(s.shares.iter().map(|sh| ShareRowView {
        peer_id: sh.peer_id.clone(),
        name: sh.name.clone(),
        info: format!("{}×{} · {} к/с", sh.width, sh.height, sh.fps),
        watching: watching == sh.peer_id,
        preview_ssrc: sh.preview_ssrc,
        stream_volume_pct: (sh.stream_volume * 100.0).clamp(0.0, 200.0),
    }));
    let requested = match s.watch_layer {
        WatchLayer::Auto => "авто",
        WatchLayer::High => "высокое",
        WatchLayer::Low => "низкое",
    };
    let layer_info = match (&s.watching, &s.layer) {
        (None, _) => String::new(),
        (Some(p), _) if p == crate::session::SELF_SHARE => {
            "Ваш экран · предпросмотр трансляции".to_string()
        }
        (Some(_), None) => format!("Качество: {requested} · ожидание ответа сервера"),
        (Some(_), Some(l)) => {
            let got = if l.high {
                "высокое"
            } else {
                "низкое (превью)"
            };
            let why = match l.reason {
                LayerReason::Network => " — сеть теряет пакеты",
                LayerReason::Admission => " — лимит сервера на трансляции в высоком качестве",
                LayerReason::SingleLayer => " — отправитель передаёт одно качество",
                _ => "",
            };
            format!("Качество: {got} (запрошено: {requested}){why}")
        }
    };
    // Previews: the shares that are not watched, paged by `max_previews`.
    let candidates = s
        .shares
        .iter()
        .filter(|sh| sh.has_preview && s.watching.as_deref() != Some(sh.peer_id.as_str()))
        .count();
    let per_page = s.max_previews.max(1);
    let preview_pages = candidates.div_ceil(per_page);
    let preview_info = match (&s.previews, s.previews_visible) {
        (_, false) => "Миниатюры скрыты: их потоки не принимаются".to_string(),
        (Some(p), true) => format!(
            "Миниатюры: {} потоков · {:.0} кадров/с · декодирование {:.1} мс · занятость {:.0} %",
            p.streams,
            p.fps,
            p.decode_ms_p50,
            p.busy * 100.0
        ),
        (None, true) => String::new(),
    };
    CallView {
        connection,
        in_room: s.room.is_some(),
        phase,
        title,
        detail,
        stats,
        devices,
        error,
        mic_level,
        speaking,
        deafened: s.deafened,
        share_volume_pct: (s.share_volume * 100.0).clamp(0.0, 200.0),
        share_muted: s.share_muted,
        dsp_available,
        members: s
            .members
            .iter()
            .map(|m| {
                let mut v = member_view(m);
                v.camera_ssrc = s
                    .cameras
                    .iter()
                    .find(|c| c.peer_id == m.peer_id)
                    .and_then(|c| c.ssrc);
                if let Some(sh) = s.shares.iter().find(|sh| sh.peer_id == m.peer_id) {
                    v.sharing = true;
                    v.stream_volume_pct = (sh.stream_volume * 100.0).clamp(0.0, 200.0);
                } else {
                    v.stream_volume_pct = 100.0;
                }
                v
            })
            .collect(),
        sharing: s.sharing.is_some(),
        share_info,
        shares,
        watching,
        viewer_info,
        layer_info,
        previews_visible: s.previews_visible,
        preview_first: s.preview_first,
        preview_page: s.preview_first / per_page,
        preview_pages,
        preview_info,
        quality,
        mic_test: s.mic_test,
    }
}

/// The call's link for the connection banner: lost signaling or a recovering media
/// session while in a room is `Reconnecting`; an ended/failed call is the call view's.
pub fn call_link(s: &Snapshot) -> CallLink {
    if s.room.is_none() {
        return CallLink::None;
    }
    if matches!(s.server, ServerStatus::Disconnected(_)) {
        return CallLink::Reconnecting;
    }
    if !s.joined {
        return CallLink::Connecting;
    }
    match s.media.as_ref().map(|m| &m.state) {
        Some(CallState::Connected) => CallLink::Connected,
        Some(CallState::Reconnecting) => CallLink::Reconnecting,
        Some(CallState::Closed | CallState::Failed(_)) => CallLink::None,
        None | Some(CallState::Negotiating | CallState::Connecting) => CallLink::Connecting,
    }
}

/// One `TURBO_PANCAKE_CALL key=value …` line for logs and scripted trials.
pub fn log_line(s: &Snapshot, elapsed_ms: u128) -> String {
    let server = match &s.server {
        ServerStatus::Idle => "idle",
        ServerStatus::Connecting => "connecting",
        ServerStatus::Connected => "connected",
        ServerStatus::Disconnected(_) => "disconnected",
    };
    let state = s.media.as_ref().map_or("none".to_string(), |m| {
        match &m.state {
            CallState::Failed(_) => "failed",
            CallState::Negotiating => "negotiating",
            CallState::Connecting => "connecting",
            CallState::Connected => "connected",
            CallState::Reconnecting => "reconnecting",
            CallState::Closed => "closed",
        }
        .to_string()
    });
    let mut line = format!(
        "TURBO_PANCAKE_CALL t_ms={elapsed_ms} server={server} room={} joined={} others={} media={state} transport={} media_sessions={}",
        s.room.as_deref().unwrap_or("-"),
        s.joined,
        s.members.len(),
        s.media.as_ref().map_or("-", |m| match m.transport {
            MediaTransport::Udp => "udp",
            MediaTransport::Tunnel => "websocket",
        }),
        s.media_sessions,
    );
    if let Some(c) = &s.call {
        line.push_str(&format!(
            " rtt_ms={} sent={} recv={} egress_loss={} ingress_loss={} connected_after_ms={} max_loop_gap_ms={:.1} server_addr={}",
            c.rtt_ms.unwrap_or(-1.0),
            c.packets_sent,
            c.packets_received,
            c.egress_loss.unwrap_or(-1.0),
            c.ingress_loss.unwrap_or(-1.0),
            c.connected_after_ms.map_or(-1, |m| m as i64),
            c.max_loop_gap_ms,
            c.remote_addr.map_or("-".to_string(), |a| a.to_string()),
        ));
    }
    line.push_str(&format!(
        " speaking_members={}",
        s.members.iter().filter(|m| m.speaking()).count()
    ));
    // Per member: name:frames played:concealed %:speaking (0/1), "-" before their stream.
    let per_member: Vec<String> = s
        .members
        .iter()
        .map(|m| match &m.stream {
            Some(p) => format!(
                "{}:{}:{:.1}:{}",
                m.name.replace([' ', ','], "_"),
                p.stats.jitter.played,
                p.stats.concealed_ratio() * 100.0,
                u8::from(p.stats.speaking)
            ),
            None => format!("{}:-", m.name.replace([' ', ','], "_")),
        })
        .collect();
    line.push_str(&format!(" members={}", per_member.join(",")));
    if let Some(e) = &s.engine {
        line.push_str(&format!(
            " streams={} speaking={} vad_db={} frames_gated={} mic_db={:.1}",
            e.peers.len(),
            e.speaking,
            e.voice_gate
                .map_or("off".to_string(), |g| format!("{g:.0}")),
            e.frames_gated,
            e.mic_db,
        ));
        line.push_str(&format!(
            " mic={:?} mic_hz={} out={:?} out_hz={} mic_peak={:.3} muted={} frames_sent={} in_xruns={} out_xruns={} reopens={} ns={} aec={} dsp={} erle_db={}",
            e.input.as_ref().map_or("", |d| d.name.as_str()),
            e.input.as_ref().map_or(0, |d| d.sample_rate),
            e.output.as_ref().map_or("", |d| d.name.as_str()),
            e.output.as_ref().map_or(0, |d| d.sample_rate),
            e.mic_peak,
            e.muted,
            e.frames_sent,
            e.input_xruns,
            e.output_xruns,
            e.reopens,
            e.dsp.noise_suppression,
            e.dsp.echo_cancellation,
            e.dsp_available,
            e.dsp_stats.erle_db.unwrap_or(-1.0),
        ));
        line.push_str(&format!(
            " realtime={} enc_kbps={} enc_loss_pct={} limited_ticks={}",
            e.realtime,
            e.encoder_bitrate / 1000,
            e.encoder_loss_percent,
            e.limited_ticks,
        ));
        if let Some(p) = e.peers.first() {
            let r = &p.stats;
            line.push_str(&format!(
                " played={} fec={} concealed={} late={} underruns={} decode_errors={} target_ms={} rx_peak={:.3}",
                r.jitter.played,
                r.jitter.fec,
                r.jitter.concealed,
                r.jitter.late,
                r.jitter.underruns,
                r.decode_errors,
                r.jitter.target_delay_ms,
                r.last_peak,
            ));
        }
    }
    if let Some(st) = &s.sharing {
        line.push_str(&format!(
            " share={}x{}@{} share_src={}x{} encoder={:?} hw={} captured={} submitted={} repeat={} encoded={} enc_fps={:.1} share_kbps={:.0} keyframes={} kf_requests={} enc_busy={} undelivered={} enc_ms_p50={:.2} enc_ms_p95={:.2} cap_to_enc_ms_p50={:.2} cap_to_enc_ms_p95={:.2}",
            st.width,
            st.height,
            st.fps,
            st.source_width,
            st.source_height,
            st.encoder,
            st.hardware,
            st.captured_frames,
            st.submitted_frames,
            st.submitted_repeat,
            st.encoded_frames,
            st.encoded_fps,
            st.bitrate_kbps,
            st.keyframes,
            st.keyframe_requests,
            st.dropped_encoder_busy,
            st.dropped_delivery,
            st.encode_ms_p50,
            st.encode_ms_p95,
            st.capture_to_encoded_ms_p50,
            st.capture_to_encoded_ms_p95,
        ));
    }
    if let Some(a) = &s.share_audio {
        line.push_str(&format!(
            " share_audio_frames={} share_audio_silent={} share_audio_peak={:.3} share_audio_excludes_self={}",
            a.frames, a.silent_frames, a.peak, a.excludes_self
        ));
    }
    if let Some(p) = &s.watched_audio {
        line.push_str(&format!(
            " watched_audio_played={} watched_audio_concealed={:.1} watched_audio_peak={:.3}",
            p.stats.jitter.played,
            p.stats.concealed_ratio() * 100.0,
            p.stats.last_peak
        ));
    }
    if let Some(st) = &s.sharing {
        line.push_str(&format!(
            " share_target_kbps={} reconfigs={} preview={}x{} preview_frames={} preview_kbps={:.0}",
            st.bitrate_kbps_target,
            st.reconfigurations,
            st.preview_width,
            st.preview_height,
            st.preview_frames,
            st.preview_bitrate_kbps,
        ));
    }
    if let Some(c) = &s.call {
        line.push_str(&format!(
            " video_sent={} video_pkts_sent={} video_pkts_recv={} video_nacks_sent={} video_nacks_recv={} video_paced_drops={} video_egress_loss={:.3} pacing_kbps={} preview_sent={} preview_pkts_recv={} share_audio_pkts_sent={} share_audio_pkts_recv={}",
            c.video_frames_sent,
            c.video_packets_sent,
            c.video_packets_received,
            c.video_nacks_sent,
            c.video_nacks_received,
            c.video_frames_dropped_pacing,
            c.video_egress_loss.unwrap_or(-1.0),
            c.video_pacing_bps / 1000,
            c.preview_frames_sent,
            c.preview_packets_received,
            c.screen_audio_packets_sent,
            c.screen_audio_packets_received,
        ));
    }
    if s.watching.is_some() {
        line.push_str(&format!(
            " watch_layer={:?} layer={} layer_reason={:?}",
            s.watch_layer,
            match &s.layer {
                Some(l) if l.high => "high",
                Some(_) => "low",
                None => "-",
            },
            s.layer.as_ref().map(|l| l.reason)
        ));
    }
    if let Some(p) = &s.previews {
        line.push_str(&format!(
            " previews={} preview_fps={:.1} preview_decoded={} preview_dropped={} preview_decode_ms={:.2} preview_busy={:.3}",
            p.streams, p.fps, p.frames_decoded, p.frames_dropped, p.decode_ms_p50, p.busy
        ));
    }
    line.push_str(&format!(
        " shares={} watching={}",
        s.shares.len(),
        s.watching.as_deref().unwrap_or("-")
    ));
    if let Some(v) = &s.viewer {
        line.push_str(&format!(
            " view={}x{} view_fps={:.1} shown={} decoded={} assembled={} view_dropped={} decode_errors={} view_kf_requests={} decode_ms_p50={:.2} latency_ms_p50={:.1} latency_ms_p95={:.1} hw_decoder={} gpu_present={}",
            v.width,
            v.height,
            v.fps,
            v.frames_shown,
            v.frames_decoded,
            v.frames_assembled,
            v.frames_dropped,
            v.decode_errors,
            v.keyframe_requests,
            v.decode_ms_p50,
            v.latency_ms_p50,
            v.latency_ms_p95,
            v.hardware_decoder,
            v.gpu_present,
        ));
    }
    if let Some(err) = &s.last_error {
        line.push_str(&format!(" error={err:?}"));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_badge_text() {
        assert_eq!(quality_text(None, Some(0.1), None), "");
        assert_eq!(
            quality_text(Some(31.6), Some(0.0), Some(0.0)),
            "32 мс · потерь 0 %"
        );
        assert_eq!(
            quality_text(Some(80.0), Some(0.004), Some(0.02)),
            "80 мс · потерь 2 %"
        );
        assert_eq!(
            quality_text(Some(80.0), Some(0.004), None),
            "80 мс · потерь 0.4 %"
        );
    }
    use crate::session::MediaStatus;

    #[test]
    fn phase_shows_a_lost_and_a_failed_call() {
        let mut s = Snapshot {
            room: Some("r1".into()),
            joined: true,
            ..Snapshot::default()
        };
        for (state, phase) in [
            (CallState::Reconnecting, CallPhase::Reconnecting),
            (CallState::Closed, CallPhase::Ended),
            (CallState::Failed("x".into()), CallPhase::Ended),
        ] {
            s.media = Some(MediaStatus {
                transport: MediaTransport::Udp,
                state,
            });
            assert_eq!(render(&s).phase, phase);
        }
    }

    #[test]
    fn titles_follow_the_call_lifecycle() {
        let mut s = Snapshot::default();
        assert_eq!(call_link(&s), CallLink::None);
        assert_eq!(render(&s).title, "Не в звонке");
        assert!(!render(&s).in_room);
        assert_eq!(render(&s).phase, CallPhase::Idle);
        s.room = Some("r1".into());
        assert_eq!(render(&s).detail, "Вход в комнату…");
        assert_eq!(render(&s).phase, CallPhase::Connecting);
        s.joined = true;
        assert_eq!(render(&s).detail, "Подключение к медиасерверу…");
        assert_eq!(render(&s).phase, CallPhase::Connecting);
        assert_eq!(call_link(&s), CallLink::Connecting);
        s.media = Some(MediaStatus {
            transport: MediaTransport::Tunnel,
            state: CallState::Connected,
        });
        assert_eq!(render(&s).detail, "Ожидание собеседника…");
        assert_eq!(render(&s).phase, CallPhase::Waiting);
        s.members = vec![Member {
            peer_id: "p2".into(),
            name: "Боб".into(),
            ssrc: Some(7),
            volume: 0.5,
            stream: None,
        }];
        let v = render(&s);
        assert_eq!(v.title, "Комната «r1»");
        assert_eq!(v.detail, "В звонке: Боб");
        assert_eq!(v.phase, CallPhase::Talking);
        assert!(v.in_room);
        assert_eq!(v.members.len(), 1);
        assert_eq!(v.members[0].volume_pct, 50.0);
        assert_eq!(v.members[0].info, "нет звука");
        assert!(!v.members[0].speaking);
        assert_eq!(call_link(&s), CallLink::Connected);
        s.server = ServerStatus::Disconnected("x".into());
        assert_eq!(render(&s).connection, "Нет связи: x");
        assert_eq!(call_link(&s), CallLink::Reconnecting);
        let line = log_line(&s, 5);
        assert!(line.starts_with("TURBO_PANCAKE_CALL t_ms=5 server=disconnected room=r1"));
        assert!(line.contains("media=connected transport=websocket"));
        assert!(line.contains("speaking_members=0"));
        assert!(line.contains(" members=Боб:-"), "{line}");
        assert!(line.contains(" shares=0 watching=-"), "{line}");
        s.shares = vec![crate::session::ShareView {
            peer_id: "p2".into(),
            name: "Боб".into(),
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_kbps: 8000,
            has_preview: true,
            preview_ssrc: None,
            stream_volume: 1.4,
        }];
        s.watching = Some("p2".into());
        let v = render(&s);
        assert_eq!(v.shares.len(), 1);
        assert_eq!(v.shares[0].info, "1920×1080 · 60 к/с");
        assert!((v.shares[0].stream_volume_pct - 140.0).abs() < 0.1);
        assert!(v.shares[0].watching);
        assert!(v.members[0].sharing);
        assert!((v.members[0].stream_volume_pct - 140.0).abs() < 0.1);
        assert!(!v.sharing && v.share_info.is_empty());
        assert_eq!(meter_position(-100.0), 0.0);
        assert_eq!(meter_position(-30.0), 0.5);
        assert_eq!(meter_position(3.0), 1.0);
    }

    #[test]
    fn custom_share_presets_override_resolution_fps_and_bitrate() {
        let cfg = share_preset_custom(
            ShareSource::Synthetic,
            0,
            false,
            (1, 120, 12_000),
            (1920, 1080),
            60,
        );
        assert_eq!((cfg.width, cfg.height, cfg.fps), (1280, 720, 60));
        assert_eq!(cfg.bitrate_kbps, 12_000);
        assert!(!cfg.adaptive);

        let auto_br = share_preset_custom(
            ShareSource::Synthetic,
            0,
            true,
            (3, 60, 0),
            (2560, 1440),
            144,
        );
        assert_eq!(
            (auto_br.width, auto_br.height, auto_br.fps),
            (2560, 1440, 60)
        );
        assert_eq!(auto_br.bitrate_kbps, 16_000);
        assert!(share_preset_note_custom(0, true, 3, 60, 0).contains("1440p · 60 к/с"));
        assert!(share_preset_note_custom(0, false, 0, 0, 0).contains("фиксированное качество"));
    }
}
