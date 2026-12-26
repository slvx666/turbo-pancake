//! Local application settings (spec §9: tray mode, theme), one small `key=value` file per
//! profile. Unknown keys and bad values fall back to the defaults, so a damaged or newer
//! file never stops the client from starting; writes go to a temporary file first and
//! replace the old one in one rename, so a crash leaves either the old or the new file.

use std::path::{Path, PathBuf};

pub const UI_SCALE_MIN: u32 = 100;
pub const UI_SCALE_MAX: u32 = 200;
/// The conversation column can be dragged between these widths (FEATURES_PLAN 2.1).
pub const SIDEBAR_MIN: u32 = 240;
pub const SIDEBAR_MAX: u32 = 360;
/// Recently used emoji kept for the panel's first row.
pub const RECENT_EMOJI_MAX: usize = 16;

/// The main window's last place on the screen, physical pixels (FEATURES_PLAN 1.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl WindowPlace {
    /// A place that can be restored: a sane size whose top-left area lies on one of the
    /// given screens (x, y, width, height), so a window never reopens off-screen after a
    /// monitor was unplugged.
    pub fn usable(&self, screens: &[(i32, i32, u32, u32)]) -> bool {
        if !(480..=16_384).contains(&self.width) || !(320..=16_384).contains(&self.height) {
            return false;
        }
        // The title bar's left part (100 × 40 px) must be visible somewhere.
        let (px, py) = (self.x.saturating_add(100), self.y.saturating_add(40));
        screens.iter().any(|&(x, y, w, h)| {
            px > x
                && py > y
                && i64::from(px) < i64::from(x) + i64::from(w)
                && i64::from(py) < i64::from(y) + i64::from(h)
        })
    }
}

/// Microphone processing presets (FEATURES_PLAN 2.6 "профиль ввода").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InputProfile {
    /// Noise and echo removed, automatic gain: speech only.
    #[default]
    VoiceIsolation,
    /// Untouched sound for a good microphone in a quiet room (music, instruments).
    Studio,
    /// The user's own switches.
    Custom,
}

impl InputProfile {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::Studio,
            2 => Self::Custom,
            _ => Self::VoiceIsolation,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Self::VoiceIsolation => 0,
            Self::Studio => 1,
            Self::Custom => 2,
        }
    }

    /// (noise suppression, echo cancellation, auto gain) of the preset; `None` for the
    /// custom profile (the user's switches apply). RNNoise: [`InputProfile::isolation`].
    /// "Изоляция голоса" also runs RNNoise (FEATURES_PLAN 3.9).
    pub fn isolation(self) -> bool {
        self == Self::VoiceIsolation
    }

    pub fn processing(self) -> Option<(bool, bool, bool)> {
        match self {
            Self::VoiceIsolation => Some((true, true, true)),
            Self::Studio => Some((false, false, false)),
            Self::Custom => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::VoiceIsolation => "Изоляция голоса",
            Self::Studio => "Студия",
            Self::Custom => "Пользовательский",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSettings {
    /// Closing the main window hides it to the notification area (the app keeps running,
    /// calls continue); off — closing the window exits.
    pub close_to_tray: bool,
    pub dark_theme: bool,
    /// Interface scale on top of the system DPI, percent (100–200); applied at start.
    pub ui_scale: u32,
    /// The one-time notification "the app keeps running in the tray" was shown.
    pub tray_hint_shown: bool,
    /// Desktop notifications for messages and calls while the window is not in front.
    pub notifications: bool,
    /// UI sounds (messages, ringtone, call cues).
    pub sounds: bool,
    /// Volume of the UI sounds, percent (0–100).
    pub sound_volume: u8,
    pub input_device: String,
    pub output_device: String,
    pub remote_volume: u8,
    pub voice_activation: bool,
    pub vad_threshold: i32,
    pub noise_suppression: bool,
    pub echo_cancellation: bool,
    /// The feed as bubbles (FEATURES_PLAN 2.3); off — the compact list.
    pub feed_bubbles: bool,
    /// Width of the conversation column, logical px (240–360).
    pub sidebar_width: u32,
    /// The conversation column shows avatars only.
    pub sidebar_narrow: bool,
    /// The right profile / members panel is open.
    pub right_panel: bool,
    pub window: Option<WindowPlace>,
    /// Microphone gain, percent (0–200).
    pub input_gain: u8,
    pub input_profile: InputProfile,
    pub auto_gain: bool,
    /// Volume of a watched share's sound, percent (0–200).
    pub share_volume: u8,
    /// Watched share audio muted independently of speaker mute.
    pub share_muted: bool,
    /// Saved per-user stream playback volumes (`user_id` -> percent 0..=200; 100 omitted).
    pub stream_volumes: Vec<(String, u8)>,
    /// Recently sent emoji, newest first.
    pub recent_emoji: Vec<String>,
    /// UI sounds the user switched off, by `sounds::Cue` key.
    pub muted_cues: Vec<String>,
    /// "Не беспокоить" by schedule (FEATURES_PLAN 6.3), minutes after local midnight.
    pub quiet_hours: bool,
    pub quiet_from: u32,
    pub quiet_to: u32,
    /// Photos are made lighter before sending (FEATURES_PLAN 4.5).
    pub compress_photos: bool,
    /// Voice message playback speed, percent (100, 150, 200).
    pub voice_speed: u32,
    // ---- 2.x phase 3 ----
    /// Push-to-talk instead of voice activation (FEATURES_PLAN 3.2).
    pub ptt: bool,
    /// The push-to-talk key as `hotkeys::PttKey` text ("" = none chosen yet).
    pub ptt_key: String,
    /// The microphone stays open this long after the key is released, ms (0–2000).
    pub ptt_delay: u32,
    /// Global hotkeys (FEATURES_PLAN 3.3) as `hotkeys::Binding` text, by action key.
    pub hotkeys: Vec<(String, String)>,
    /// "Now playing" is shared with friends (FEATURES_PLAN 3.10, off by default).
    pub share_activity: bool,
    /// Share picker quality: 0 1080p60, 1 1440p30, 2 720p30, 3 1440p120.
    pub share_quality: u32,
    /// Optional custom share resolution: 0 preset, 1 720p, 2 1080p, 3 1440p.
    pub share_res: u32,
    /// Optional custom share frame rate: 0 preset, 30, 60, or 120.
    pub share_fps: u32,
    /// Optional custom share bitrate in kbps: 0 preset/auto, else 2500..=20000.
    pub share_bitrate_kbps: u32,
    /// Send computer / window audio with screen shares.
    pub share_audio: bool,
    /// Adapt screen share quality to network conditions.
    pub share_adaptive: bool,
    /// Preferred watched layer: 0 auto, 1 high, 2 low.
    pub watch_layer: u32,
    /// Show preview thumbnails grid of other shares.
    pub previews_visible: bool,
    /// Microphone muted state remembered across restarts.
    pub muted: bool,
    /// Output deafened state remembered across restarts.
    pub deafened: bool,
    /// Last selected share picker tab: 0 screens, 1 windows.
    pub picker_tab: u32,
    /// Saved per-user playback volumes (`user_id` -> percent 0..=200; 100 omitted).
    pub member_volumes: Vec<(String, u8)>,
    // ---- 2.x phase 3.5 ----
    /// The chosen camera's device id ("" = the first one).
    pub camera: String,
    /// Saved server signaling URL (`""` = build-time default or local loopback).
    pub server_url: String,
    /// Saved path to a private CA PEM file (`""` = build-time CA or public web PKI).
    pub server_ca: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            dark_theme: true,
            ui_scale: 100,
            tray_hint_shown: false,
            notifications: true,
            sounds: true,
            sound_volume: 70,
            input_device: String::new(),
            output_device: String::new(),
            remote_volume: 100,
            voice_activation: false,
            vad_threshold: -45,
            noise_suppression: true,
            echo_cancellation: true,
            feed_bubbles: true,
            sidebar_width: 264,
            sidebar_narrow: false,
            right_panel: true,
            window: None,
            input_gain: 100,
            input_profile: InputProfile::default(),
            auto_gain: false,
            share_volume: 100,
            share_muted: false,
            stream_volumes: Vec::new(),
            recent_emoji: Vec::new(),
            muted_cues: Vec::new(),
            quiet_hours: false,
            quiet_from: 23 * 60,
            quiet_to: 8 * 60,
            compress_photos: true,
            voice_speed: 100,
            ptt: false,
            ptt_key: String::new(),
            ptt_delay: 200,
            hotkeys: Vec::new(),
            share_activity: false,
            share_quality: 0,
            share_res: 0,
            share_fps: 0,
            share_bitrate_kbps: 0,
            share_audio: true,
            share_adaptive: true,
            watch_layer: 0,
            previews_visible: true,
            muted: false,
            deafened: false,
            picker_tab: 0,
            member_volumes: Vec::new(),
            camera: String::new(),
            server_url: String::new(),
            server_ca: String::new(),
        }
    }
}

/// Key for saved per-user volumes (UUID or short id, no separators).
fn volume_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ';' | ':' | '='))
        .take(64)
        .collect()
}

fn parse_volumes(raw: &str) -> Vec<(String, u8)> {
    raw.split(';')
        .filter_map(|pair| pair.split_once(':'))
        .filter_map(|(uid, pct)| {
            let uid = volume_key(uid.trim());
            let pct = pct.trim().parse::<u16>().ok()?.min(200) as u8;
            (!uid.is_empty() && pct != 100).then_some((uid, pct))
        })
        .take(200)
        .collect()
}

fn format_volumes(list: &[(String, u8)]) -> String {
    list.iter()
        .map(|(u, v)| format!("{}:{}", volume_key(u), (*v).min(200)))
        .collect::<Vec<_>>()
        .join(";")
}

fn set_volume_entry(list: &mut Vec<(String, u8)>, user_id: &str, percent: u8) {
    let key = volume_key(user_id);
    if key.is_empty() {
        return;
    }
    let pct = percent.min(200);
    list.retain(|(u, _)| u != &key);
    if pct != 100 {
        list.push((key, pct));
        if list.len() > 200 {
            list.remove(0);
        }
    }
}

/// A short single-line value (key names, hotkey texts).
fn short_value(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ';' | '='))
        .take(32)
        .collect()
}

/// A device id (a camera's symbolic link is long): one line, no separators.
fn long_value(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && *c != '=')
        .take(512)
        .collect()
}

fn parse_bool(v: &str) -> Option<bool> {
    match v {
        "true" | "1" | "on" => Some(true),
        "false" | "0" | "off" => Some(false),
        _ => None,
    }
}

/// A comma-separated list of short tokens (emoji, cue keys); no separators inside.
fn token_list(value: &str, max: usize) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty() && t.chars().count() <= 16 && !t.contains(['=', '\r', '\n']))
        .take(max)
        .map(str::to_owned)
        .collect()
}

fn window_place(value: &str) -> Option<WindowPlace> {
    let mut parts = value.split(',').map(str::trim);
    let x = parts.next()?.parse().ok()?;
    let y = parts.next()?.parse().ok()?;
    let width = parts.next()?.parse().ok()?;
    let height = parts.next()?.parse().ok()?;
    let maximized = parse_bool(parts.next().unwrap_or("false")).unwrap_or(false);
    Some(WindowPlace {
        x,
        y,
        width,
        height,
        maximized,
    })
}

fn device_id(value: &str) -> String {
    value
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
        .take(1024)
        .collect()
}

impl AppSettings {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let raw = value.trim();
            let value = parse_bool(raw);
            match key.trim() {
                "ui_scale" => {
                    if let Ok(p) = raw.parse::<u32>() {
                        s.ui_scale = p.clamp(UI_SCALE_MIN, UI_SCALE_MAX);
                    }
                }
                "close_to_tray" => s.close_to_tray = value.unwrap_or(s.close_to_tray),
                "dark_theme" => s.dark_theme = value.unwrap_or(s.dark_theme),
                "tray_hint_shown" => s.tray_hint_shown = value.unwrap_or(s.tray_hint_shown),
                "notifications" => s.notifications = value.unwrap_or(s.notifications),
                "sounds" => s.sounds = value.unwrap_or(s.sounds),
                "input_device" => s.input_device = device_id(raw),
                "output_device" => s.output_device = device_id(raw),
                "remote_volume" => {
                    if let Ok(v) = raw.parse::<u16>() {
                        s.remote_volume = v.min(200) as u8;
                    }
                }
                "voice_activation" => {
                    s.voice_activation = value.unwrap_or(s.voice_activation);
                }
                "vad_threshold" => {
                    if let Ok(v) = raw.parse::<i32>() {
                        s.vad_threshold = v.clamp(-60, 0);
                    }
                }
                "noise_suppression" => {
                    s.noise_suppression = value.unwrap_or(s.noise_suppression);
                }
                "echo_cancellation" => {
                    s.echo_cancellation = value.unwrap_or(s.echo_cancellation);
                }
                "feed_bubbles" => s.feed_bubbles = value.unwrap_or(s.feed_bubbles),
                "sidebar_width" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.sidebar_width = v.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
                    }
                }
                "sidebar_narrow" => s.sidebar_narrow = value.unwrap_or(s.sidebar_narrow),
                "right_panel" => s.right_panel = value.unwrap_or(s.right_panel),
                "window" => s.window = window_place(raw),
                "input_gain" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.input_gain = v.min(200) as u8;
                    }
                }
                "input_profile" => {
                    if let Ok(v) = raw.parse::<i32>() {
                        s.input_profile = InputProfile::from_index(v);
                    }
                }
                "auto_gain" => s.auto_gain = value.unwrap_or(s.auto_gain),
                "share_volume" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.share_volume = v.min(200) as u8;
                    }
                }
                "share_muted" => s.share_muted = value.unwrap_or(s.share_muted),
                "stream_volumes" => {
                    s.stream_volumes = parse_volumes(raw);
                }
                "recent_emoji" => s.recent_emoji = token_list(raw, RECENT_EMOJI_MAX),
                "muted_cues" => s.muted_cues = token_list(raw, 32),
                "quiet_hours" => s.quiet_hours = value.unwrap_or(s.quiet_hours),
                "quiet_from" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.quiet_from = v % 1440;
                    }
                }
                "quiet_to" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.quiet_to = v % 1440;
                    }
                }
                "compress_photos" => s.compress_photos = value.unwrap_or(s.compress_photos),
                "voice_speed" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.voice_speed = match v {
                            150 | 200 => v,
                            _ => 100,
                        };
                    }
                }
                "sound_volume" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.sound_volume = v.min(100) as u8;
                    }
                }
                "ptt" => s.ptt = value.unwrap_or(s.ptt),
                "ptt_key" => s.ptt_key = short_value(raw),
                "ptt_delay" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.ptt_delay = v.min(2000);
                    }
                }
                "hotkeys" => {
                    s.hotkeys = raw
                        .split(';')
                        .filter_map(|pair| pair.split_once(':'))
                        .map(|(a, b)| (short_value(a.trim()), short_value(b.trim())))
                        .filter(|(a, b)| !a.is_empty() && !b.is_empty())
                        .take(16)
                        .collect();
                }
                "share_activity" => s.share_activity = value.unwrap_or(s.share_activity),
                "share_quality" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.share_quality = v.min(3);
                    }
                }
                "share_res" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.share_res = v.min(3);
                    }
                }
                "share_fps" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.share_fps = match v {
                            30 | 60 | 120 => v,
                            _ => 0,
                        };
                    }
                }
                "share_bitrate_kbps" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.share_bitrate_kbps = if v == 0 { 0 } else { v.clamp(2_500, 20_000) };
                    }
                }
                "share_audio" => s.share_audio = value.unwrap_or(s.share_audio),
                "share_adaptive" => s.share_adaptive = value.unwrap_or(s.share_adaptive),
                "watch_layer" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.watch_layer = v.min(2);
                    }
                }
                "previews_visible" => s.previews_visible = value.unwrap_or(s.previews_visible),
                "muted" => s.muted = value.unwrap_or(s.muted),
                "deafened" => s.deafened = value.unwrap_or(s.deafened),
                "picker_tab" => {
                    if let Ok(v) = raw.parse::<u32>() {
                        s.picker_tab = v.min(1);
                    }
                }
                "member_volumes" => {
                    s.member_volumes = parse_volumes(raw);
                }
                "camera" => s.camera = long_value(raw),
                "server_url" => s.server_url = device_id(raw),
                "server_ca" => s.server_ca = device_id(raw),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        format!(
            "# turbo-pancake settings\nclose_to_tray={}\ndark_theme={}\nui_scale={}\n\
             tray_hint_shown={}\nnotifications={}\nsounds={}\nsound_volume={}\n\
             input_device={}\noutput_device={}\nremote_volume={}\nvoice_activation={}\n\
             vad_threshold={}\nnoise_suppression={}\necho_cancellation={}\nfeed_bubbles={}\n",
            self.close_to_tray,
            self.dark_theme,
            self.ui_scale,
            self.tray_hint_shown,
            self.notifications,
            self.sounds,
            self.sound_volume,
            device_id(&self.input_device),
            device_id(&self.output_device),
            self.remote_volume,
            self.voice_activation,
            self.vad_threshold,
            self.noise_suppression,
            self.echo_cancellation,
            self.feed_bubbles,
        ) + &format!(
            "sidebar_width={}\nsidebar_narrow={}\nright_panel={}\nwindow={}\ninput_gain={}\n\
             input_profile={}\nauto_gain={}\nshare_volume={}\nshare_muted={}\nstream_volumes={}\nrecent_emoji={}\nmuted_cues={}\n",
            self.sidebar_width,
            self.sidebar_narrow,
            self.right_panel,
            self.window.map_or(String::new(), |w| format!(
                "{},{},{},{},{}",
                w.x, w.y, w.width, w.height, w.maximized
            )),
            self.input_gain,
            self.input_profile.index(),
            self.auto_gain,
            self.share_volume,
            self.share_muted,
            format_volumes(&self.stream_volumes),
            self.recent_emoji.join(","),
            self.muted_cues.join(","),
        ) + &format!(
            "quiet_hours={}
quiet_from={}
quiet_to={}
compress_photos={}
voice_speed={}
",
            self.quiet_hours,
            self.quiet_from,
            self.quiet_to,
            self.compress_photos,
            self.voice_speed,
        ) + &format!(
            "ptt={}
ptt_key={}
ptt_delay={}
hotkeys={}
share_activity={}
share_quality={}
share_res={}
share_fps={}
share_bitrate_kbps={}
share_audio={}
share_adaptive={}
watch_layer={}
previews_visible={}
muted={}
deafened={}
picker_tab={}
member_volumes={}
camera={}
server_url={}
server_ca={}
",
            self.ptt,
            short_value(&self.ptt_key),
            self.ptt_delay,
            self.hotkeys
                .iter()
                .map(|(a, b)| format!("{}:{}", short_value(a), short_value(b)))
                .collect::<Vec<_>>()
                .join(";"),
            self.share_activity,
            self.share_quality,
            self.share_res,
            self.share_fps,
            self.share_bitrate_kbps,
            self.share_audio,
            self.share_adaptive,
            self.watch_layer,
            self.previews_visible,
            self.muted,
            self.deafened,
            self.picker_tab,
            format_volumes(&self.member_volumes),
            long_value(&self.camera),
            device_id(&self.server_url),
            device_id(&self.server_ca),
        )
    }

    /// Saves a user's playback volume (percent 0..=200); 100 removes the override.
    pub fn set_member_volume(&mut self, user_id: &str, percent: u8) {
        set_volume_entry(&mut self.member_volumes, user_id, percent);
    }

    /// Saves a user's stream playback volume (percent 0..=200); 100 removes the override.
    pub fn set_stream_volume(&mut self, user_id: &str, percent: u8) {
        set_volume_entry(&mut self.stream_volumes, user_id, percent);
    }

    /// Puts `emoji` first in the recent list (no duplicates, bounded).
    pub fn remember_emoji(&mut self, emoji: &str) {
        if emoji.is_empty() || emoji.contains([',', '=', '\n']) || emoji.chars().count() > 16 {
            return;
        }
        self.recent_emoji.retain(|e| e != emoji);
        self.recent_emoji.insert(0, emoji.to_owned());
        self.recent_emoji.truncate(RECENT_EMOJI_MAX);
    }

    /// The stored settings; defaults when the file is missing or unreadable.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .map(|b| Self::parse(&String::from_utf8_lossy(&b)))
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.to_text())?;
        std::fs::rename(&tmp, path)
    }
}

/// `%LOCALAPPDATA%\turbo-pancake\settings\<profile>.conf`.
pub fn path(profile: &str) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("HOME"))?;
    Some(
        PathBuf::from(base)
            .join("turbo-pancake")
            .join("settings")
            .join(format!("{profile}.conf")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let s = AppSettings {
            close_to_tray: false,
            dark_theme: false,
            ui_scale: 150,
            tray_hint_shown: true,
            notifications: false,
            sounds: false,
            sound_volume: 35,
            input_device: "microphone=1".into(),
            output_device: "speakers=2".into(),
            remote_volume: 140,
            voice_activation: true,
            vad_threshold: -38,
            noise_suppression: false,
            echo_cancellation: false,
            feed_bubbles: false,
            sidebar_width: 300,
            sidebar_narrow: true,
            right_panel: false,
            window: Some(WindowPlace {
                x: -1900,
                y: 40,
                width: 1280,
                height: 800,
                maximized: true,
            }),
            input_gain: 150,
            input_profile: InputProfile::Studio,
            auto_gain: true,
            share_volume: 60,
            share_muted: true,
            stream_volumes: vec![("user-1".into(), 120)],
            recent_emoji: vec!["👍".into(), "😂".into()],
            muted_cues: vec!["message".into()],
            quiet_hours: true,
            quiet_from: 22 * 60 + 30,
            quiet_to: 7 * 60,
            compress_photos: false,
            voice_speed: 150,
            ptt: true,
            ptt_key: "mouse:5".into(),
            ptt_delay: 350,
            hotkeys: vec![
                ("mute".into(), "Ctrl+Shift+M".into()),
                ("share".into(), "F9".into()),
            ],
            share_activity: true,
            share_quality: 3,
            share_res: 2,
            share_fps: 60,
            share_bitrate_kbps: 12_000,
            share_audio: false,
            share_adaptive: false,
            watch_layer: 2,
            previews_visible: false,
            muted: true,
            deafened: true,
            picker_tab: 1,
            member_volumes: vec![("user-1".into(), 45), ("user-2".into(), 160)],
            camera: r"\\?\USB#VID_046D&PID_085C&MI_00#7&1B2C#{e5323777-f976-4f5b-9b55-b94699c46e44}\global".into(),
            server_url: "wss://example.com:7878/v1/signal".into(),
            server_ca: r"C:\keys\ca.pem".into(),
        };
        assert_eq!(AppSettings::parse(&s.to_text()), s);
        assert_eq!(AppSettings::parse(""), AppSettings::default());
        // Phase 3 defaults: no push-to-talk, nothing shared, delay clamped.
        let d = AppSettings::default();
        assert!(!d.ptt && !d.share_activity && d.hotkeys.is_empty());
        assert!(d.share_audio && d.share_adaptive && d.previews_visible);
        assert!(!d.share_muted && d.stream_volumes.is_empty());
        assert_eq!((d.share_res, d.share_fps, d.share_bitrate_kbps), (0, 0, 0));
        assert!(!d.muted && !d.deafened && d.member_volumes.is_empty());
        assert_eq!(d.ptt_delay, 200);
        assert_eq!(AppSettings::parse("ptt_delay=99999").ptt_delay, 2000);
        assert_eq!(AppSettings::parse("share_quality=9").share_quality, 3);
        assert_eq!(AppSettings::parse("share_res=9").share_res, 3);
        assert_eq!(AppSettings::parse("share_fps=77").share_fps, 0);
        assert_eq!(
            AppSettings::parse("share_bitrate_kbps=99999").share_bitrate_kbps,
            20_000
        );
        assert_eq!(
            AppSettings::parse("share_bitrate_kbps=100").share_bitrate_kbps,
            2_500
        );
        assert_eq!(AppSettings::parse("watch_layer=9").watch_layer, 2);
        assert_eq!(AppSettings::parse("picker_tab=9").picker_tab, 1);
        assert_eq!(
            AppSettings::parse("member_volumes=u1:250;u2:100;bad;:10;u3:0").member_volumes,
            vec![("u1".to_owned(), 200), ("u3".to_owned(), 0)]
        );
        assert_eq!(
            AppSettings::parse("stream_volumes=u1:250;u2:100;u3:35").stream_volumes,
            vec![("u1".to_owned(), 200), ("u3".to_owned(), 35)]
        );
        let mut mv = AppSettings::default();
        mv.set_member_volume("abc", 75);
        mv.set_member_volume("abc", 100);
        assert!(mv.member_volumes.is_empty());
        mv.set_stream_volume("abc", 40);
        mv.set_stream_volume("abc", 100);
        assert!(mv.stream_volumes.is_empty());
        assert_eq!(
            AppSettings::parse("hotkeys=mute:Ctrl+M;bad;:x;leave:").hotkeys,
            vec![("mute".to_owned(), "Ctrl+M".to_owned())]
        );
    }

    #[test]
    fn files_without_alert_keys_get_the_defaults() {
        // A file written before notifications existed.
        let s = AppSettings::parse("close_to_tray=false\ndark_theme=true\nui_scale=125\n");
        assert!(s.notifications && s.sounds);
        assert_eq!(s.sound_volume, 70);
        assert_eq!(AppSettings::parse("sound_volume=400").sound_volume, 100);
        assert_eq!(AppSettings::parse("sound_volume=-3").sound_volume, 70);
        assert!(!AppSettings::parse("sounds=off").sounds);
        let s = AppSettings::default();
        assert!(s.input_device.is_empty() && s.output_device.is_empty());
        assert!(s.noise_suppression && s.echo_cancellation);
        assert_eq!(s.remote_volume, 100);
        assert_eq!(s.vad_threshold, -45);
        assert_eq!(AppSettings::parse("remote_volume=900").remote_volume, 200);
        assert_eq!(AppSettings::parse("vad_threshold=-100").vad_threshold, -60);
    }

    #[test]
    fn layout_keys_are_clamped_and_the_window_place_is_checked() {
        let s = AppSettings::parse("sidebar_width=9000\ninput_gain=900\nshare_volume=-1\n");
        assert_eq!(s.sidebar_width, SIDEBAR_MAX);
        assert_eq!(s.input_gain, 200);
        assert_eq!(s.share_volume, 100);
        assert_eq!(
            AppSettings::parse("sidebar_width=10").sidebar_width,
            SIDEBAR_MIN
        );
        assert_eq!(AppSettings::parse("window=1,2,oops").window, None);
        assert_eq!(
            AppSettings::parse("input_profile=7").input_profile,
            InputProfile::VoiceIsolation
        );
        let screens = [(0, 0, 1920, 1080), (1920, 0, 1920, 1080)];
        let place = |x, y, width, height| WindowPlace {
            x,
            y,
            width,
            height,
            maximized: false,
        };
        assert!(place(100, 100, 1280, 800).usable(&screens));
        assert!(
            place(2000, 50, 1280, 800).usable(&screens),
            "second monitor"
        );
        assert!(
            !place(4000, 50, 1280, 800).usable(&screens),
            "unplugged monitor"
        );
        assert!(!place(100, 100, 100, 100).usable(&screens), "too small");
        assert!(
            !place(-200, -60, 1280, 800).usable(&screens[..1]),
            "title bar off-screen"
        );
        let mut s = AppSettings::default();
        for e in ["😀", "👍", "😀", "a,b"] {
            s.remember_emoji(e);
        }
        assert_eq!(s.recent_emoji, ["😀", "👍"]);
        assert_eq!(
            InputProfile::Studio.processing(),
            Some((false, false, false))
        );
        assert_eq!(InputProfile::Custom.processing(), None);
    }

    #[test]
    fn damaged_or_newer_files_fall_back_per_key() {
        let s = AppSettings::parse(
            "close_to_tray=maybe\n\u{fffd}garbage\nfuture_key=1\ndark_theme=off",
        );
        assert!(s.close_to_tray, "bad value keeps the default");
        assert!(!s.dark_theme);
        assert_eq!(AppSettings::parse("ui_scale=500").ui_scale, UI_SCALE_MAX);
        assert_eq!(AppSettings::parse("ui_scale=50").ui_scale, UI_SCALE_MIN);
        assert_eq!(AppSettings::parse("ui_scale=big").ui_scale, 100);
    }

    #[test]
    fn save_replaces_the_file_atomically() {
        let dir = std::env::temp_dir().join(format!("tp-settings-{}", std::process::id()));
        let file = dir.join("p.conf");
        assert_eq!(
            AppSettings::load(&file),
            AppSettings::default(),
            "missing file"
        );
        let mut s = AppSettings::default();
        s.save(&file).unwrap();
        s.close_to_tray = false;
        s.save(&file).unwrap();
        assert_eq!(AppSettings::load(&file), s);
        assert!(!file.with_extension("tmp").exists());
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(
            AppSettings::load(&file),
            AppSettings::default(),
            "corrupted file"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
