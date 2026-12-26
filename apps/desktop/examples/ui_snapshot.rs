//! Offscreen UI snapshots (dev tool): renders `MainWindow` with Slint's software renderer
//! into PNG files, filled with generic fake data. No window is created, nothing is shown
//! on the desktop and no input is sent to the system.
//!
//! ```text
//! cargo run -p turbo-pancake-desktop --example ui_snapshot -- [out-dir]
//! (default: .local/logs/ui-snapshots under the current directory)
//! ```
//!
//! Every scene is written in dark and light at 1280×760 (plus a narrow 760 px window and
//! one at 150 % scale); the file names are printed.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{
    ComponentHandle, Image, LogicalPosition, ModelRc, PhysicalSize, Rgb8Pixel, SharedPixelBuffer,
    VecModel,
};
use turbo_pancake_desktop::chat;
use turbo_pancake_messenger_client::{MessageState, MessageView, ReplyView};

slint::include_modules!();

thread_local! {
    static WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
    static CLOCK: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// A platform without a windowing system: windows are software framebuffers and time
/// moves only when the tool advances it.
struct Offscreen;

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        WINDOW.with_borrow_mut(|w| *w = Some(window.clone()));
        Ok(window)
    }

    fn duration_since_start(&self) -> Duration {
        CLOCK.get()
    }
}

/// Lets timers, change handlers and animations run as if `ms` had passed.
fn advance(ms: u64) {
    for _ in 0..ms / 20 {
        CLOCK.set(CLOCK.get() + Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
    }
}

const NOW_MS: i64 = 1_795_179_600_000; // 2026-11-20 12:00 UTC
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    SignIn,
    Empty,
    Chat,
    Group,
    Call,
    CallWaiting,
    CallMuted,
    CallShares,
    CallSettings,
    Incoming,
    SettingsLook,
    SettingsAlerts,
    SettingsVoice,
    SettingsAccount,
    // FEATURES_PLAN phase 1, approved mockup.
    GroupVoice,
    Emoji,
    MicMenu,
    MemberMenu,
    Attachment,
    NewGroup,
    Narrow,
    // 2.x phases 2, 4, 5: the minimal interface of the new functions.
    Messaging2x,
    // 2.x full interface (phases 2, 4, 5, 6).
    Friends,
    Feed2x,
    Select2x,
    Mention2x,
    Forward2x,
    Viewer2x,
    Crop2x,
    Card2x,
    Search2x,
    ChatSearch2x,
    Recording2x,
    Pins2x,
    StatusMenu,
    SettingsProfile,
    SettingsAdvanced,
    // 2.x phase 3: voice and screen.
    SharePicker,
    SharePickerNoAudio,
    ConnectionTest,
    SettingsHotkeys,
    SettingsPtt,
    SettingsPrivacy,
    GroupVoiceChannel,
    // 2.x phase 3.5: webcam.
    CallCameras,
    SettingsCamera,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Scene::SignIn => "signin",
            Scene::Empty => "empty",
            Scene::Chat => "chat",
            Scene::Group => "group",
            Scene::Call => "call",
            Scene::CallWaiting => "call-waiting",
            Scene::CallMuted => "call-muted",
            Scene::CallShares => "call-shares",
            Scene::CallSettings => "call-voice-panel",
            Scene::Incoming => "incoming",
            Scene::SettingsLook => "settings-appearance",
            Scene::SettingsAlerts => "settings-general",
            Scene::SettingsVoice => "settings-voice",
            Scene::SettingsAccount => "settings-account",
            Scene::GroupVoice => "group-voice",
            Scene::Emoji => "emoji-panel",
            Scene::MicMenu => "mic-menu",
            Scene::MemberMenu => "call-member-menu",
            Scene::Attachment => "attachment-preview",
            Scene::NewGroup => "new-group",
            Scene::Narrow => "narrow-column",
            Scene::Messaging2x => "messaging-2x",
            Scene::Friends => "friends",
            Scene::Feed2x => "feed-2x",
            Scene::Select2x => "multi-select",
            Scene::Mention2x => "mention-popup",
            Scene::Forward2x => "forward-dialog",
            Scene::Viewer2x => "photo-viewer",
            Scene::Crop2x => "avatar-crop",
            Scene::Card2x => "profile-card",
            Scene::Search2x => "search-all",
            Scene::ChatSearch2x => "search-chat",
            Scene::Recording2x => "voice-recording",
            Scene::Pins2x => "pins",
            Scene::StatusMenu => "status-menu",
            Scene::SettingsProfile => "settings-profile",
            Scene::SettingsAdvanced => "settings-advanced",
            Scene::SharePicker => "share-picker",
            Scene::SharePickerNoAudio => "share-picker-window",
            Scene::ConnectionTest => "connection-test",
            Scene::SettingsHotkeys => "settings-hotkeys",
            Scene::SettingsPtt => "settings-voice-ptt",
            Scene::SettingsPrivacy => "settings-privacy",
            Scene::GroupVoiceChannel => "group-voice-channel",
            Scene::CallCameras => "call-cameras",
            Scene::SettingsCamera => "settings-voice-camera",
        }
    }
}

fn message(
    key: &str,
    author: (&str, &str),
    at: i64,
    body: &str,
    state: MessageState,
) -> MessageView {
    MessageView {
        key: key.into(),
        message_id: key.into(),
        author_id: author.0.into(),
        author_name: author.1.into(),
        mine: author.0 == "u-me",
        body: body.into(),
        reply: None,
        created_at_ms: at,
        edited: false,
        deleted: false,
        state,
        server_sequence: 1,
        pending_nonce: String::new(),
        attachment: None,
        service: None,
        sticker: String::new(),
        ..Default::default()
    }
}

/// A service line (group event or call) with its Russian text, as the engine builds it.
fn service_line(
    key: &str,
    author: (&str, &str),
    at: i64,
    code: turbo_pancake_protocol::v1::ServiceCode,
    direct: bool,
) -> MessageView {
    let event = turbo_pancake_protocol::v1::ServiceEvent {
        code: code as i32,
        target_user_id: "u-gleb".into(),
        target_display_name: "Глеб".into(),
        text: "Команда проекта".into(),
        duration_ms: 4_360_000,
        ..Default::default()
    };
    let body = turbo_pancake_messenger_client::lines::service_text(
        &event,
        &turbo_pancake_messenger_client::lines::LineContext {
            author_name: author.1,
            author_is_me: author.0 == "u-me",
            my_user_id: "u-me",
            direct,
        },
    );
    let mut m = message(key, author, at, &body, MessageState::Received);
    m.service = Some(event);
    m
}

fn direct_messages() -> Vec<MessageView> {
    let me = ("u-me", "Алиса");
    let bob = ("u-bob", "Борис");
    let t0 = NOW_MS - 8 * DAY - 3 * HOUR;
    let y = NOW_MS - DAY - 2 * HOUR;
    let t = NOW_MS - 40 * MIN;
    let mut list = vec![
        message(
            "1",
            bob,
            t0,
            "Привет! Как продвигается новый интерфейс?",
            MessageState::Received,
        ),
        message(
            "2",
            me,
            t0 + 4 * MIN,
            "Почти готов: осталось нарисовать окно звонка.",
            MessageState::Read,
        ),
        message(
            "3",
            bob,
            y,
            "Посмотрел сборку — список диалогов стал гораздо аккуратнее.",
            MessageState::Received,
        ),
        message(
            "4",
            bob,
            y + MIN,
            "И тёмная тема приятная, глаза не устают 👍",
            MessageState::Received,
        ),
        message(
            "5",
            me,
            y + 20 * MIN,
            "Спасибо! Сегодня пришлю обновление.",
            MessageState::Read,
        ),
        message(
            "6",
            bob,
            t,
            "Созвонимся вечером, обсудим планы на следующую неделю?",
            MessageState::Received,
        ),
        message(
            "7",
            me,
            t + 2 * MIN,
            "Да, давай в семь. Я заодно покажу демонстрацию экрана.",
            MessageState::Read,
        ),
        message(
            "8",
            me,
            t + 3 * MIN,
            "Это сообщение было удалено",
            MessageState::Read,
        ),
        message(
            "9",
            me,
            t + 30 * MIN,
            "Захвати, пожалуйста, заметки со вчерашней встречи.",
            MessageState::Delivered,
        ),
        message(
            "10",
            me,
            t + 31 * MIN,
            "И ссылку на макеты",
            MessageState::Failed("server unreachable".into()),
        ),
    ];
    list[3].edited = true;
    list[7].deleted = true;
    list[6].reply = Some(ReplyView {
        message_id: "6".into(),
        author_name: "Борис".into(),
        text: "Созвонимся вечером, обсудим планы на следующую неделю?".into(),
        deleted: false,
    });
    list[9].server_sequence = 0;
    let mut sticker = message("st", bob, t + MIN, "", MessageState::Received);
    sticker.sticker = "sad_smile".into();
    list.insert(6, sticker);
    list.insert(
        5,
        service_line(
            "c1",
            bob,
            t - 20 * MIN,
            turbo_pancake_protocol::v1::ServiceCode::CallMissed,
            true,
        ),
    );
    list.insert(
        5,
        service_line(
            "c2",
            me,
            y + 25 * MIN,
            turbo_pancake_protocol::v1::ServiceCode::CallEnded,
            true,
        ),
    );
    list[2].attachment = Some(turbo_pancake_protocol::v1::Attachment {
        attachment_id: "file-1".into(),
        file_name: "Макет интерфейса.pdf".into(),
        content_type: "application/octet-stream".into(),
        size_bytes: 2_400_000,
        sha256: String::new(),
        image: false,
        ..Default::default()
    });
    list
}

fn group_messages() -> Vec<MessageView> {
    let me = ("u-me", "Алиса");
    let bob = ("u-bob", "Борис");
    let vera = ("u-vera", "Вера Смирнова");
    let gleb = ("u-gleb", "Глеб");
    let t = NOW_MS - 3 * HOUR;
    let mut list = vec![
        message(
            "g1",
            vera,
            t,
            "Всем привет! Сборка 0.1.5 готова к проверке.",
            MessageState::Received,
        ),
        message(
            "g2",
            vera,
            t + MIN,
            "Список изменений в описании релиза.",
            MessageState::Received,
        ),
        message(
            "g3",
            gleb,
            t + 12 * MIN,
            "Проверю звонки на ноутбуке после обеда.",
            MessageState::Received,
        ),
        message(
            "g4",
            bob,
            t + 30 * MIN,
            "У меня всё работает, задержка звука около 40 мс.",
            MessageState::Received,
        ),
        message(
            "g5",
            me,
            t + 50 * MIN,
            "Отлично, тогда вечером выпускаем 🎉",
            MessageState::Read,
        ),
        message(
            "g6",
            me,
            t + 51 * MIN,
            "Отправляется…",
            MessageState::Pending,
        ),
    ];
    list[3].reply = Some(ReplyView {
        message_id: "g3".into(),
        author_name: "Глеб".into(),
        text: "Проверю звонки на ноутбуке после обеда.".into(),
        deleted: false,
    });
    list[5].server_sequence = 0;
    list[0].attachment = Some(turbo_pancake_protocol::v1::Attachment {
        attachment_id: "image-1".into(),
        file_name: "Макет.png".into(),
        content_type: "image/png".into(),
        size_bytes: 1_200_000,
        sha256: String::new(),
        image: true,
        ..Default::default()
    });
    list.insert(
        0,
        service_line(
            "s1",
            vera,
            t - MIN,
            turbo_pancake_protocol::v1::ServiceCode::MemberAdded,
            false,
        ),
    );
    list
}

fn rows(list: &[MessageView]) -> ModelRc<MessageRow> {
    let rows: Vec<MessageRow> = chat::message_rows(list, 0, NOW_MS)
        .into_iter()
        .map(|r| {
            // Emoji-only messages: the colour picture, as the app draws it.
            let emoji = r
                .emoji_only
                .then(|| turbo_pancake_desktop::emoji_render::render(r.body.trim(), 96, 3))
                .flatten()
                .map(|(w, h, px)| {
                    Image::from_rgba8_premultiplied(
                        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px, w, h),
                    )
                });
            let mut row = MessageRow {
                key: r.key.into(),
                author: r.author.into(),
                time: r.time.into(),
                body: r.body.into(),
                mine: r.mine,
                grouped: r.grouped,
                has_reply: r.has_reply,
                reply_author: r.reply_author.into(),
                reply_text: r.reply_text.into(),
                edited: r.edited,
                deleted: r.deleted,
                state: r.state.into(),
                failed: r.failed,
                error: chat::error_text(&r.error).into(),
                initials: r.initials.into(),
                avatar: r.avatar,
                clock: r.clock.into(),
                day: r.day.into(),
                attachment_id: r
                    .attachment
                    .as_ref()
                    .map_or("".into(), |a| a.attachment_id.clone().into()),
                attachment_name: r
                    .attachment
                    .as_ref()
                    .map_or("".into(), |a| a.file_name.clone().into()),
                attachment_size: r.attachment.as_ref().map_or("".into(), |a| {
                    format!("{:.1} МБ", a.size_bytes as f64 / 1048576.0).into()
                }),
                attachment_is_image: r.attachment.as_ref().is_some_and(|a| a.image),
                attachment_image: if r.attachment.as_ref().is_some_and(|a| a.image) {
                    fake_screen(320, 180)
                } else {
                    Image::default()
                },
                attachment_image_ready: r.attachment.as_ref().is_some_and(|a| a.image),
                service: r.service,
                call_line: r.call_line,
                missed: r.missed,
                series_last: r.series_last,
                ticks: r.ticks,
                new_divider: r.new_divider,
                emoji_only: r.emoji_only,
                link: r.link.into(),
                has_sticker: !r.sticker.is_empty(),
                sticker_image: turbo_pancake_desktop::stickers::find(&r.sticker)
                    .and_then(|s| turbo_pancake_desktop::stickers::decode(&s, 160))
                    .map(|(w, h, px)| {
                        Image::from_rgba8(
                            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                &px, w, h,
                            ),
                        )
                    })
                    .unwrap_or_default(),
                sticker_missing: turbo_pancake_desktop::stickers::find(&r.sticker).is_none(),
                sticker_id: r.sticker.as_str().into(),
                sticker_animated: false,
                reply_key: r.reply_key.into(),
                has_emoji_image: false,
                emoji_image: Image::default(),
                reactions: ModelRc::new(VecModel::from(
                    r.reactions
                        .into_iter()
                        .map(|(emoji, count, mine, names)| {
                            let picture = emoji_image(&emoji);
                            ReactionChip {
                                has_image: picture.is_some(),
                                image: picture.unwrap_or_default(),
                                emoji: emoji.into(),
                                count,
                                mine,
                                names: names.into(),
                            }
                        })
                        .collect::<Vec<_>>(),
                )),
                forwarded: r.forwarded.into(),
                pinned: r.pinned,
                mention: r.mention,
                read_by: r.read_by.into(),
                more_files: r.more_files,
                ..Default::default()
            };
            if let Some(img) = emoji {
                row.has_emoji_image = true;
                row.emoji_image = img;
            }
            row
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

#[allow(clippy::too_many_arguments)]
fn conversation(
    id: &str,
    title: &str,
    peer: &str,
    online: bool,
    unread: i32,
    last: &str,
    ago_ms: i64,
    group: bool,
) -> ConversationRow {
    ConversationRow {
        id: id.into(),
        title: title.into(),
        username: if group {
            "".into()
        } else {
            peer.trim_start_matches("u-").into()
        },
        peer_id: if group { "".into() } else { peer.into() },
        online,
        unread,
        last_text: last.into(),
        can_send: true,
        blocked_by_me: false,
        has_draft: false,
        group,
        initials: chat::initials(title).into(),
        avatar: chat::avatar_index(if group { id } else { peer }),
        last_time: chat::short_when(NOW_MS - ago_ms, 0, NOW_MS).into(),
        draft: "".into(),
        voice_count: 0,
        missed: 0,
        ..Default::default()
    }
}

fn conversations() -> ModelRc<ConversationRow> {
    let mut list = vec![
        conversation(
            "c-bob",
            "Борис",
            "u-bob",
            true,
            0,
            "Созвонимся вечером?",
            9 * MIN,
            false,
        ),
        conversation(
            "c-team",
            "Команда проекта",
            "",
            false,
            4,
            "Вера: Сборка 0.1.5 готова",
            2 * HOUR,
            true,
        ),
        conversation(
            "c-vera",
            "Вера Смирнова",
            "u-vera",
            true,
            2,
            "Посмотри, пожалуйста, макет",
            3 * HOUR,
            false,
        ),
        conversation(
            "c-gleb",
            "Глеб",
            "u-gleb",
            false,
            0,
            "Хорошо, до завтра!",
            DAY,
            false,
        ),
        conversation("c-dina", "Дина", "u-dina", false, 0, "", 4 * DAY, false),
        conversation(
            "c-family",
            "Семейный чат",
            "",
            false,
            128,
            "Кто заберёт посылку?",
            6 * DAY,
            true,
        ),
        conversation(
            "c-egor",
            "Егор",
            "u-egor",
            true,
            0,
            "Спасибо!",
            40 * DAY,
            false,
        ),
    ];
    list[4].has_draft = true;
    list[4].draft = "Скинь, пожалуйста, ссылку на релиз".into();
    // The group talks right now; Борис has a missed call.
    list[1].voice_count = 3;
    list[0].missed = 1;
    ModelRc::new(VecModel::from(list))
}

/// The right panel's members: sorted and titled as `chat::panel_members` does it.
fn group_members() -> ModelRc<GroupMemberRow> {
    let m = |id: &str, name: &str, online: bool, in_voice: bool| chat::PanelMember {
        user_id: id.into(),
        name: name.into(),
        online,
        in_voice,
    };
    let list = chat::panel_members(vec![
        m("u-vera", "Вера Смирнова", true, false),
        m("u-me", "Алиса", true, true),
        m("u-bob", "Борис", true, true),
        m("u-gleb", "Глеб", true, true),
        m("u-dina", "Дина", false, false),
    ]);
    let rows: Vec<GroupMemberRow> = list
        .into_iter()
        .map(|(m, header)| GroupMemberRow {
            id: m.user_id.clone().into(),
            name: m.name.clone().into(),
            creator: m.user_id == "u-vera",
            initials: chat::initials(&m.name).into(),
            avatar: chat::avatar_index(&m.user_id),
            username: m.user_id.trim_start_matches("u-").into(),
            online: m.online,
            in_voice: m.in_voice,
            speaking: m.user_id == "u-bob",
            is_self: m.user_id == "u-me",
            header: header.into(),
            status: if m.user_id == "u-gleb" {
                "делаю звук".into()
            } else {
                "".into()
            },
            dnd: m.user_id == "u-gleb",
            voice_muted: m.user_id == "u-bob",
            voice_sharing: m.user_id == "u-gleb",
            ..Default::default()
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// The emoji panel as the app fills it (colour pictures where the system draws them).
fn emoji_sections() -> ModelRc<EmojiSection> {
    let cell = |t: &str| {
        let img = turbo_pancake_desktop::emoji_render::render(t, 40, 1).map(|(w, h, px)| {
            Image::from_rgba8_premultiplied(
                slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px, w, h),
            )
        });
        EmojiCell {
            text: t.into(),
            has_image: img.is_some(),
            image: img.unwrap_or_default(),
        }
    };
    let mut offset = 0.0;
    let mut out = Vec::new();
    let recent = ["👍", "😂", "🔥", "❤️", "🎉", "😮", "🙏", "👀"];
    let mut sections: Vec<(&str, &str, Vec<&str>)> = vec![("НЕДАВНИЕ", "🕘", recent.to_vec())];
    for c in turbo_pancake_desktop::emoji::CATEGORIES {
        sections.push((c.title, c.icon, c.items.iter().map(|e| e.text).collect()));
    }
    for (title, icon, items) in sections {
        let n = items.len();
        out.push(EmojiSection {
            title: title.into(),
            icon: cell(icon),
            items: ModelRc::new(VecModel::from(
                items.into_iter().map(cell).collect::<Vec<_>>(),
            )),
            offset,
        });
        offset += 26.0 + n.div_ceil(8) as f32 * 38.0;
    }
    ModelRc::new(VecModel::from(out))
}

fn members() -> ModelRc<MemberRow> {
    let m = |id: &str, name: &str, speaking: bool, volume: f32, info: &str| MemberRow {
        peer_id: id.into(),
        name: name.into(),
        speaking,
        volume,
        info: info.into(),
        initials: chat::initials(name).into(),
        avatar: chat::avatar_index(id),
        picture: Image::default(),
        has_picture: false,
        sharing: false,
        stream_volume: 100.0,
        video: Image::default(),
        has_video: false,
        video_ssrc: 0,
    };
    ModelRc::new(VecModel::from(vec![
        m("u-bob", "Борис", true, 100.0, "звук · 38 мс"),
        m("u-vera", "Вера Смирнова", false, 140.0, "звук · 52 мс"),
        m("u-gleb", "Глеб", false, 80.0, "нет звука"),
    ]))
}

/// Members with cameras: Борис and Вера send video, Глеб only voice.
fn camera_members() -> ModelRc<MemberRow> {
    let m = |id: &str, name: &str, speaking: bool, video: Option<(u8, u8, u8)>| MemberRow {
        peer_id: id.into(),
        name: name.into(),
        speaking,
        volume: 100.0,
        info: "звук · 38 мс".into(),
        initials: chat::initials(name).into(),
        avatar: chat::avatar_index(id),
        picture: Image::default(),
        has_picture: false,
        sharing: false,
        stream_volume: 100.0,
        video: video.map(|c| fake_face(640, 360, c)).unwrap_or_default(),
        has_video: video.is_some(),
        video_ssrc: if video.is_some() { 11 } else { 0 },
    };
    ModelRc::new(VecModel::from(vec![
        m("u-bob", "Борис", true, Some((176, 120, 90))),
        m("u-vera", "Вера Смирнова", false, Some((120, 140, 170))),
        m("u-gleb", "Глеб", false, None),
    ]))
}

/// A made-up camera picture: a room with a head-and-shoulders silhouette.
fn fake_face(w: u32, h: u32, tone: (u8, u8, u8)) -> Image {
    let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
    let width = w as usize;
    for (i, p) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % width) as f32 / w as f32, (i / width) as f32 / h as f32);
        let wall = 70.0 + 50.0 * y;
        let mut c = Rgb8Pixel {
            r: (wall * 0.9) as u8,
            g: (wall * 0.85) as u8,
            b: (wall * 0.75) as u8,
        };
        let (dx, dy) = ((x - 0.5) * 16.0 / 9.0, y - 0.42);
        let head = dx * dx / 0.028 + dy * dy / 0.05 < 1.0;
        let body = y > 0.7 && (x - 0.5).abs() < 0.28 - (y - 0.7) * -0.3;
        if head {
            c = Rgb8Pixel {
                r: tone.0,
                g: tone.1,
                b: tone.2,
            };
        } else if body {
            c = Rgb8Pixel {
                r: 40,
                g: 60,
                b: 90,
            };
        }
        *p = c;
    }
    Image::from_rgb8(buf)
}

/// A made-up "desktop" picture for the watched share.
fn fake_screen(w: u32, h: u32) -> Image {
    let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
    let width = w as usize;
    for (i, p) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % width) as u32, (i / width) as u32);
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let mut c = Rgb8Pixel {
            r: (30.0 + 60.0 * fx) as u8,
            g: (40.0 + 50.0 * fy) as u8,
            b: (90.0 + 80.0 * (1.0 - fx)) as u8,
        };
        // Two "windows" and a task bar.
        let in_win = |x0: f32, y0: f32, x1: f32, y1: f32| fx > x0 && fx < x1 && fy > y0 && fy < y1;
        if in_win(0.08, 0.1, 0.55, 0.7) {
            c = if fy < 0.15 {
                Rgb8Pixel {
                    r: 60,
                    g: 63,
                    b: 72,
                }
            } else {
                Rgb8Pixel {
                    r: 236,
                    g: 238,
                    b: 242,
                }
            };
            if fy > 0.2 && (y / 12) % 2 == 0 && fx < 0.45 {
                c = Rgb8Pixel {
                    r: 170,
                    g: 176,
                    b: 190,
                };
            }
        } else if in_win(0.5, 0.3, 0.92, 0.85) {
            c = if fy < 0.35 {
                Rgb8Pixel {
                    r: 50,
                    g: 52,
                    b: 60,
                }
            } else {
                Rgb8Pixel {
                    r: 37,
                    g: 38,
                    b: 44,
                }
            };
        } else if fy > 0.94 {
            c = Rgb8Pixel {
                r: 20,
                g: 21,
                b: 25,
            };
        }
        *p = c;
    }
    Image::from_rgb8(buf)
}

fn fill(ui: &MainWindow, scene: Scene) {
    ui.set_build_info("turbo-pancake 0.1.4 · снимок интерфейса".into());
    ui.set_server_label("messenger.example:7878".into());
    ui.set_inputs(ModelRc::new(VecModel::from(vec![
        "По умолчанию".into(),
        "Микрофон (USB Audio)".into(),
    ])));
    ui.set_outputs(ModelRc::new(VecModel::from(vec![
        "По умолчанию".into(),
        "Наушники".into(),
    ])));
    ui.set_dsp_available(true);
    ui.set_mic_level(0.62);
    ui.set_monitors(ModelRc::new(VecModel::from(vec![
        "Монитор 1 · 2560×1440".into(),
        "Монитор 2 · 1920×1080".into(),
    ])));
    if scene == Scene::SignIn {
        ui.set_connection_status("Не в сети".into());
        return;
    }
    ui.set_signed_in(true);
    ui.set_user_name("Алиса".into());
    ui.set_user_initials(chat::initials("Алиса").into());
    ui.set_user_avatar(chat::avatar_index("u-me"));
    ui.set_connection_status("В сети".into());
    ui.set_conversations(conversations());
    fill_voice_members(ui, scene == Scene::GroupVoiceChannel);
    ui.set_unread_total(134);
    ui.set_update_available(true);
    ui.set_update_text("Доступна версия 0.1.5: проверена и готова к установке".into());
    ui.set_update_button("Установить".into());
    ui.set_tray_available(true);
    match scene {
        Scene::Chat | Scene::Incoming => {
            ui.set_current_conversation("c-bob".into());
            ui.set_chat_title("Борис".into());
            ui.set_chat_username("bob".into());
            ui.set_chat_initials("Б".into());
            ui.set_chat_avatar(chat::avatar_index("u-bob"));
            ui.set_chat_online(true);
            ui.set_messages(rows(&direct_messages()));
            ui.set_compose_mode("reply".into());
            ui.set_compose_label("Ответ Борису: Созвонимся вечером, обсудим планы…".into());
            ui.set_compose_text("Конечно, в семь удобно".into());
            ui.set_chat_common_groups("Команда проекта · Семейный чат".into());
            ui.set_chat_media(ModelRc::new(VecModel::from(
                (0..5)
                    .map(|i| MediaItem {
                        key: format!("a{i}").into(),
                        title: "фото.png".into(),
                        detail: "".into(),
                        image: fake_screen(160, 120),
                        has_image: true,
                    })
                    .collect::<Vec<_>>(),
            )));
        }
        Scene::Messaging2x => {
            ui.set_current_conversation("c-bob".into());
            ui.set_chat_title("Борис".into());
            ui.set_chat_username("bob".into());
            ui.set_chat_initials("Б".into());
            ui.set_chat_avatar(chat::avatar_index("u-bob"));
            ui.set_chat_online(true);
            ui.set_server_extras(true);
            let mut list = direct_messages();
            let reaction = |emoji: &str, names: &[&str], mine: bool| {
                turbo_pancake_messenger_client::ReactionView {
                    emoji: emoji.into(),
                    count: names.len(),
                    mine,
                    names: names.iter().map(|n| (*n).to_owned()).collect(),
                }
            };
            let mut by_key = |key: &str, f: &mut dyn FnMut(&mut MessageView)| {
                if let Some(m) = list.iter_mut().find(|m| m.key == key) {
                    f(m);
                }
            };
            by_key("4", &mut |m| {
                m.reactions = vec![
                    reaction("👍", &["Алиса"], true),
                    reaction("🔥", &["Вера", "Глеб"], false),
                ]
            });
            by_key("5", &mut |m| {
                m.reactions = vec![reaction("❤️", &["Борис"], false)]
            });
            by_key("6", &mut |m| {
                m.pinned = true;
                m.mentions_me = true;
            });
            by_key("7", &mut |m| {
                m.forwarded_from = Some(turbo_pancake_protocol::v1::ForwardInfo {
                    user_id: "u-vera".into(),
                    display_name: "Вера Смирнова".into(),
                })
            });
            by_key("9", &mut |m| m.read_by = vec!["Борис".into()]);
            ui.set_messages(rows(&list));
            let view = turbo_pancake_messenger_client::ConversationView {
                peer_username: "bob".into(),
                peer_presence: turbo_pancake_protocol::v1::UserPresence::Dnd as i32,
                peer_status_text: "делаю звук".into(),
                typing: vec!["Борис".into()],
                ..Default::default()
            };
            ui.set_chat_status_line(chat::status_line(&view, true, 0, NOW_MS).into());
            ui.set_chat_typing_line(chat::typing_line(&view).into());
            ui.set_chat_muted(true);
            ui.set_right_panel_open(true);
            ui.set_chat_common_groups("Команда проекта".into());
            // List: typing, muted with a mention, pinned.
            let model = conversations();
            let mut rows_list: Vec<ConversationRow> = (0..slint::Model::row_count(&model))
                .filter_map(|i| slint::Model::row_data(&model, i))
                .collect();
            if let Some(r) = rows_list.iter_mut().find(|r| r.id == "c-bob") {
                r.typing = "печатает…".into();
                r.pinned = true;
                r.muted = true;
            }
            if let Some(r) = rows_list.iter_mut().find(|r| r.id == "c-team") {
                r.mentions = 1;
                r.typing = "Вера печатает…".into();
            }
            if let Some(r) = rows_list.iter_mut().find(|r| r.id == "c-family") {
                r.muted = true;
            }
            ui.set_conversations(ModelRc::new(VecModel::from(rows_list)));
        }
        Scene::Friends | Scene::StatusMenu => fill_friends(ui),
        Scene::Feed2x
        | Scene::Select2x
        | Scene::Mention2x
        | Scene::Forward2x
        | Scene::Viewer2x
        | Scene::Card2x
        | Scene::ChatSearch2x
        | Scene::Recording2x
        | Scene::Pins2x
        | Scene::Search2x => fill_feed_2x(ui, scene),
        Scene::Crop2x | Scene::SettingsProfile | Scene::SettingsAdvanced => {
            let x = ui.global::<X2>();
            x.set_can_avatars(true);
            x.set_can_statuses(true);
            x.set_self_about("Делаю интерфейс и звук".into());
            x.set_self_presence(1);
            x.set_self_status_text("доделываю макет".into());
            x.set_self_picture(round_picture(chat::avatar_index("u-me"), false));
            x.set_self_has_picture(true);
            x.set_autostart(true);
            x.set_quiet_hours(true);
            ui.set_app_settings_open(true);
            ui.set_user_username("alice".into());
            ui.set_settings_section(match scene {
                Scene::SettingsAdvanced => 6,
                _ => 8,
            });
            if scene == Scene::Crop2x {
                x.set_crop_image(fake_screen(900, 600));
                x.set_crop_left(0.2);
                x.set_crop_top(0.05);
                x.set_crop_side(0.85);
                x.set_crop_open(true);
            }
        }
        Scene::Emoji | Scene::Attachment | Scene::NewGroup | Scene::Narrow => {
            ui.set_current_conversation("c-bob".into());
            ui.set_chat_title("Борис".into());
            ui.set_chat_username("bob".into());
            ui.set_chat_initials("Б".into());
            ui.set_chat_avatar(chat::avatar_index("u-bob"));
            ui.set_chat_online(true);
            ui.set_messages(rows(&direct_messages()));
            ui.set_compose_text("Ок, гляну вечером 👍".into());
            ui.set_emoji_sections(emoji_sections());
            ui.set_right_panel_open(scene != Scene::Emoji);
            ui.set_chat_common_groups("Команда проекта".into());
            if scene == Scene::Narrow {
                ui.set_sidebar_narrow(true);
            }
            if scene == Scene::Attachment {
                ui.set_attachment_open(true);
                ui.set_attachment_name("скриншот-сборки.png".into());
                ui.set_attachment_size("1.2 МБ".into());
                ui.set_attachment_is_image(true);
                ui.set_attachment_picture(fake_screen(800, 450));
                ui.set_attachment_caption("Новая сборка — посмотри список".into());
            }
            if scene == Scene::NewGroup {
                let pick = |u: &str, n: &str, picked: bool| FriendPick {
                    username: u.into(),
                    name: n.into(),
                    initials: chat::initials(n).into(),
                    avatar: chat::avatar_index(u),
                    picture: Image::default(),
                    has_picture: false,
                    picked,
                };
                ui.set_friend_picks(ModelRc::new(VecModel::from(vec![
                    pick("bob", "Борис", true),
                    pick("vera", "Вера Смирнова", true),
                    pick("gleb", "Глеб", false),
                    pick("dina", "Дина", false),
                ])));
                ui.set_new_group_title("Борис, Вера Смирнова".into());
                ui.set_new_group_dialog(true);
            }
        }
        Scene::Group | Scene::GroupVoice => {
            ui.set_current_conversation("c-team".into());
            ui.set_chat_title("Команда проекта".into());
            ui.set_chat_group(true);
            ui.set_chat_can_manage(true);
            ui.set_chat_initials("КП".into());
            ui.set_chat_avatar(chat::avatar_index("c-team"));
            ui.set_chat_call_label("Войти в звонок (3)".into());
            ui.set_active_call_title("Команда проекта".into());
            ui.set_has_participation(true);
            ui.set_in_room(true);
            ui.set_muted(true);
            if scene == Scene::Group {
                ui.set_banner_kind(2);
                ui.set_banner_text("Нет связи с сервером, повтор через 3 с".into());
            } else {
                ui.set_call_phase(3);
                ui.set_muted(false);
            }
            ui.set_group_members(group_members());
            ui.set_messages(rows(&group_messages()));
        }
        Scene::Call
        | Scene::CallWaiting
        | Scene::CallMuted
        | Scene::CallShares
        | Scene::CallSettings
        | Scene::CallCameras
        | Scene::MicMenu
        | Scene::MemberMenu => {
            // The call screen in place of the feed (FEATURES_PLAN 2.5).
            ui.set_voice_selected(true);
            ui.set_call_quality("32 мс · потерь 0 %".into());
            ui.set_current_conversation("c-team".into());
            ui.set_chat_title("Команда проекта".into());
            ui.set_chat_group(true);
            ui.set_messages(rows(&group_messages()));
            ui.set_in_room(true);
            ui.set_has_participation(true);
            ui.set_call_stats("RTT 38 мс · потери 0,1 % · джиттер 4 мс · 64 кбит/с".into());
            ui.set_call_devices("Микрофон: USB Audio · вывод: наушники · 48 кГц".into());
            if scene == Scene::CallWaiting {
                ui.set_active_call_title("Борис".into());
                ui.set_call_phase(2);
            } else {
                ui.set_active_call_title("Команда проекта".into());
                ui.set_call_phase(3);
                ui.set_members(if scene == Scene::CallCameras {
                    camera_members()
                } else {
                    members()
                });
            }
            if scene == Scene::CallCameras {
                let x = ui.global::<X3>();
                x.set_can_camera(true);
                x.set_cameras(ModelRc::new(VecModel::from(vec![
                    slint::SharedString::from("HD Pro Webcam C920"),
                ])));
                x.set_camera_on(true);
                x.set_camera_self(fake_face(320, 180, (200, 160, 130)));
                x.set_has_camera_self(true);
            }
            ui.set_muted(scene == Scene::CallMuted);
            ui.set_voice_activation(true);
            ui.set_self_speaking(scene == Scene::CallSettings);
            if scene == Scene::CallSettings {
                ui.set_app_settings_open(true);
                ui.set_settings_section(3);
            }
            if scene == Scene::CallShares {
                let shares = vec![
                    ShareRow {
                        peer_id: "u-vera".into(),
                        name: "Вера Смирнова".into(),
                        info: "1080p · 60 к/с".into(),
                        watching: true,
                        preview: Image::default(),
                        has_preview: false,
                        preview_ssrc: 0,
                        stream_volume: 100.0,
                    },
                    ShareRow {
                        peer_id: "u-gleb".into(),
                        name: "Глеб".into(),
                        info: "1440p · 30 к/с".into(),
                        watching: false,
                        preview: fake_screen(320, 180),
                        has_preview: true,
                        preview_ssrc: 7,
                        stream_volume: 80.0,
                    },
                ];
                ui.set_shares(ModelRc::new(VecModel::from(shares)));
                ui.set_watching("u-vera".into());
                ui.set_watching_name("Вера Смирнова".into());
                ui.set_screen_picture(fake_screen(1280, 720));
                ui.set_has_picture(true);
                ui.set_layer_info("высокое качество · 1920×1080 · 60 к/с".into());
                ui.set_viewer_info("задержка 70 мс".into());
                ui.set_sharing(true);
            }
        }
        Scene::SettingsLook
        | Scene::SettingsAlerts
        | Scene::SettingsVoice
        | Scene::SettingsAccount => {
            ui.set_current_conversation("c-bob".into());
            ui.set_chat_title("Борис".into());
            ui.set_chat_username("bob".into());
            ui.set_chat_initials("Б".into());
            ui.set_chat_avatar(chat::avatar_index("u-bob"));
            ui.set_messages(rows(&direct_messages()));
            ui.set_app_settings_open(true);
            ui.set_user_username("alice".into());
            ui.set_account_sessions(ModelRc::new(VecModel::from(vec![
                SessionRow {
                    id: "s1".into(),
                    device: "Рабочий ПК".into(),
                    last_seen: "сейчас".into(),
                    created: "01.11.2026 10:00".into(),
                    current: true,
                },
                SessionRow {
                    id: "s2".into(),
                    device: "Ноутбук".into(),
                    last_seen: "вчера в 22:14".into(),
                    created: "12.11.2026 18:30".into(),
                    current: false,
                },
            ])));
            ui.global::<X2>().set_quiet_hours(true);
            ui.set_settings_section(match scene {
                Scene::SettingsLook => 5,
                Scene::SettingsAlerts => 4,
                Scene::SettingsAccount => 0,
                _ => 3,
            });
            ui.set_input_gain(120.0);
            ui.set_mic_test(scene == Scene::SettingsVoice);
            ui.set_self_speaking(scene == Scene::SettingsVoice);
            ui.set_voice_activation(true);
            ui.set_cues(ModelRc::new(VecModel::from(
                turbo_pancake_desktop::alerts::CUE_GROUPS
                    .iter()
                    .enumerate()
                    .map(|(i, (title, sounds))| CueRow {
                        key: sounds[0].name().into(),
                        title: (*title).into(),
                        enabled: i != 2,
                    })
                    .collect::<Vec<_>>(),
            )));
        }
        Scene::SignIn | Scene::Empty => {}
        Scene::SharePicker | Scene::SharePickerNoAudio | Scene::GroupVoiceChannel => {
            ui.set_current_conversation("c-team".into());
            ui.set_chat_title("Команда проекта".into());
            ui.set_chat_group(true);
            ui.set_chat_can_manage(true);
            ui.set_chat_initials("КП".into());
            ui.set_chat_avatar(chat::avatar_index("c-team"));
            ui.set_active_call_title("Команда проекта".into());
            ui.set_call_detail("05:12 · 32 мс".into());
            ui.set_has_participation(true);
            ui.set_in_room(true);
            ui.set_call_phase(3);
            ui.set_group_members(group_members());
            ui.set_messages(rows(&group_messages()));
            ui.set_right_panel_open(true);
            let x = ui.global::<X3>();
            x.set_chat_voice_count(3);
            x.set_chat_in_voice(true);
            if scene != Scene::GroupVoiceChannel {
                fill_picker(ui, scene == Scene::SharePickerNoAudio);
            }
        }
        Scene::ConnectionTest
        | Scene::SettingsHotkeys
        | Scene::SettingsPtt
        | Scene::SettingsCamera
        | Scene::SettingsPrivacy => {
            ui.set_app_settings_open(true);
            ui.set_user_username("alice".into());
            ui.set_voice_activation(true);
            ui.set_settings_section(match scene {
                Scene::SettingsHotkeys => 9,
                Scene::SettingsPrivacy => 1,
                _ => 3,
            });
            let x = ui.global::<X3>();
            x.set_can_echo(true);
            x.set_can_activity(true);
            x.set_can_voice_state(true);
            match scene {
                Scene::ConnectionTest => {
                    x.set_echo_open(true);
                    x.set_echo_running(true);
                    x.set_echo_ping("34 мс".into());
                    x.set_echo_loss("0 %".into());
                    x.set_echo_jitter("60 мс".into());
                    x.set_echo_level(0.55);
                    x.set_echo_status(
                        "Связь в порядке. Вы слышите себя — так вас слышат другие.".into(),
                    );
                }
                Scene::SettingsCamera => {
                    x.set_can_camera(true);
                    x.set_cameras(ModelRc::new(VecModel::from(vec![
                        slint::SharedString::from("HD Pro Webcam C920"),
                        slint::SharedString::from("Встроенная камера"),
                    ])));
                    x.set_camera_preview(true);
                    x.set_camera_self(fake_face(320, 180, (200, 160, 130)));
                    x.set_has_camera_self(true);
                }
                Scene::SettingsPtt => {
                    x.set_ptt(true);
                    x.set_ptt_key_name("Кнопка мыши 4 (назад)".into());
                    x.set_ptt_delay(200);
                    x.set_ptt_open(true);
                }
                Scene::SettingsHotkeys => {
                    let row = |a: &str, t: &str, k: &str, e: &str| HotkeyRow {
                        action: a.into(),
                        title: t.into(),
                        keys: k.into(),
                        error: e.into(),
                    };
                    x.set_hotkeys(ModelRc::new(VecModel::from(vec![
                        row("mute", "Микрофон вкл/выкл", "Ctrl+Shift+M", ""),
                        row("deafen", "Звук вкл/выкл", "Ctrl+Shift+D", ""),
                        row("leave", "Отключиться от звонка", "", ""),
                        row(
                            "share",
                            "Показ экрана: начать/остановить",
                            "F9",
                            "Сочетание занято другой программой — выберите другое.",
                        ),
                        row("answer", "Принять входящий звонок", "", ""),
                    ])));
                    x.set_hotkey_capturing("leave".into());
                }
                _ => {
                    x.set_activity_on(true);
                    x.set_activity_now("Dota 2".into());
                }
            }
        }
    }
}

/// The people in "Команда проекта"'s voice (sidebar under the group's row).
fn fill_voice_members(ui: &MainWindow, speaking: bool) {
    let m = |id: &str, name: &str, muted: bool, sharing: bool, talk: bool| VoiceMemberRow {
        conv: "c-team".into(),
        user_id: id.into(),
        name: name.into(),
        initials: chat::initials(name).into(),
        avatar: chat::avatar_index(id),
        muted,
        sharing,
        speaking: talk,
        ..Default::default()
    };
    ui.global::<X3>()
        .set_voice_members(ModelRc::new(VecModel::from(vec![
            m("u-me", "Алиса", false, false, speaking),
            m("u-bob", "Борис", true, false, false),
            m("u-gleb", "Глеб", false, true, false),
        ])));
}

/// The share picker: two screens and three windows with pictures.
fn fill_picker(ui: &MainWindow, window_without_sound: bool) {
    let x = ui.global::<X3>();
    let src = |id: &str, name: &str, detail: &str, window: bool, pic: bool| ShareSourceRow {
        id: id.into(),
        name: name.into(),
        detail: detail.into(),
        window,
        has_picture: pic,
        picture: if pic {
            fake_screen(320, 180)
        } else {
            Image::default()
        },
    };
    x.set_screens(ModelRc::new(VecModel::from(vec![
        src(
            "m:0",
            "Экран 1 (основной)",
            "2560 × 1440 · 144 Гц",
            false,
            true,
        ),
        src("m:1", "Экран 2", "1920 × 1080 · 60 Гц", false, true),
    ])));
    x.set_windows(ModelRc::new(VecModel::from(vec![
        src("w:1", "Dota 2", "dota2.exe", true, true),
        src("w:2", "Документ — Блокнот", "notepad.exe", true, true),
        src("w:3", "Музыка", "player.exe · свёрнуто", true, false),
    ])));
    x.set_picker_quality(0);
    x.set_picker_adaptive(true);
    x.set_picker_quality_note(turbo_pancake_desktop::view::share_preset_note(0, true).into());
    if window_without_sound {
        x.set_picker_tab(1);
        x.set_picker_selected("w:2".into());
        x.set_picker_audio_unavailable(true);
        x.set_picker_audio_note(
            "Звук этого окна недоступен: приложение не выводит звук само (например, звук идёт через другую программу). Можно показать окно со звуком всего экрана.".into(),
        );
    } else {
        x.set_picker_tab(1);
        x.set_picker_selected("w:1".into());
        x.set_picker_audio_note(
            "Звук только этого приложения (dota2.exe) — без остального компьютера.".into(),
        );
    }
    x.set_picker_open(true);
}

fn render(
    out: &Path,
    file: &str,
    scene: Scene,
    dark: bool,
    (w, h): (u32, u32),
    scale: f32,
    pointer: Option<(f32, f32)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let ui = MainWindow::new()?;
    let window = WINDOW
        .with_borrow(|w| w.clone())
        .ok_or("no window adapter")?;
    window.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    });
    let (pw, ph) = ((w as f32 * scale) as u32, (h as f32 * scale) as u32);
    window.set_size(PhysicalSize::new(pw, ph));
    ui.invoke_apply_theme(dark);
    fill(&ui, scene);
    ui.show()?;
    ui.window().set_size(PhysicalSize::new(pw, ph));
    advance(600);
    let popup = match scene {
        Scene::Emoji => "emoji",
        Scene::MicMenu => "mic",
        Scene::MemberMenu => "member",
        Scene::StatusMenu => "status",
        Scene::Pins2x => "pins",
        _ => "",
    };
    if !popup.is_empty() {
        ui.set_snapshot_popup(popup.into());
        advance(400);
    }
    if let Some((x, y)) = pointer {
        window.dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(x, y),
        });
        advance(600);
    }
    save(&window, &out.join(file), pw, ph)?;
    ui.hide()?;
    Ok(())
}

/// Draws the window into a buffer and writes it as an RGB PNG.
fn save(
    window: &MinimalSoftwareWindow,
    path: &Path,
    pw: u32,
    ph: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; (pw * ph) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, pw as usize);
    });
    let writer = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(writer, pw, ph);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    encoder.write_header()?.write_image_data(&bytes)?;
    println!("{}", path.display());
    Ok(())
}

/// The separate share window with its overlay bar (pointer over the window).
fn render_share_window(out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let ui = ShareWindow::new()?;
    let window = WINDOW
        .with_borrow(|w| w.clone())
        .ok_or("no window adapter")?;
    let (pw, ph) = (1280, 720);
    window.set_size(PhysicalSize::new(pw, ph));
    ui.set_share_name("Вера Смирнова".into());
    ui.set_info("1080p · 60 к/с · задержка 70 мс".into());
    ui.set_picture(fake_screen(1280, 720));
    ui.set_has_picture(true);
    ui.show()?;
    advance(300);
    window.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(640.0, 400.0),
    });
    advance(600);
    save(&window, &out.join("share-window.png"), pw, ph)?;
    // Picture-in-picture (FEATURES_PLAN 3.6): the same window, small and frameless.
    let (pw, ph) = (400, 225);
    window.set_size(PhysicalSize::new(pw, ph));
    ui.set_pip(true);
    ui.set_share_name("Камера: Борис".into());
    ui.set_info("".into());
    ui.set_picture(fake_face(400, 225, (176, 120, 90)));
    advance(300);
    window.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(200.0, 120.0),
    });
    advance(600);
    save(&window, &out.join("pip-window.png"), pw, ph)?;
    ui.hide()?;
    Ok(())
}

/// The incoming call card's own window (always on top in the app; here offscreen).
fn render_incoming(
    out: &Path,
    dark: bool,
    in_call: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let ui = IncomingWindow::new()?;
    let window = WINDOW
        .with_borrow(|w| w.clone())
        .ok_or("no window adapter")?;
    let (pw, ph) = (340, 160);
    window.set_size(PhysicalSize::new(pw, ph));
    ui.invoke_apply_theme(dark);
    ui.set_caller("Борис".into());
    ui.set_place("Команда проекта".into());
    ui.set_initials("Б".into());
    ui.set_avatar(chat::avatar_index("u-bob"));
    ui.set_in_call(in_call);
    ui.show()?;
    advance(7000);
    let theme = if dark { "dark" } else { "light" };
    let busy = if in_call { "-in-call" } else { "" };
    save(
        &window,
        &out.join(format!("incoming-card{busy}-{theme}.png")),
        pw,
        ph,
    )?;
    ui.hide()?;
    Ok(())
}

/// FEATURES_PLAN part 6 budget: a feed of 1000 bubbles scrolled with the wheel, every
/// frame drawn in full by the software renderer at 1280×760; prints frame times.
fn scroll_bench() -> Result<(), Box<dyn std::error::Error>> {
    let ui = MainWindow::new()?;
    let window = WINDOW
        .with_borrow(|w| w.clone())
        .ok_or("no window adapter")?;
    let (pw, ph) = (1280u32, 760u32);
    window.set_size(PhysicalSize::new(pw, ph));
    ui.invoke_apply_theme(true);
    fill(&ui, Scene::Chat);
    let bodies = [
        "Короткое сообщение",
        "Сообщение подлиннее, чтобы пузырь занял две строки и перенос слов работал как в настоящей переписке друзей.",
        "👍🔥",
        "Ссылка https://example.com/build/123 на сборку",
        "Ок",
    ];
    let list: Vec<MessageView> = (0..1000)
        .map(|i| {
            let who = if i % 3 == 0 {
                ("u-me", "Алиса")
            } else {
                ("u-bob", "Борис")
            };
            let mut m = message(
                &format!("m{i}"),
                who,
                NOW_MS - (1000 - i) * 7 * MIN,
                bodies[i as usize % bodies.len()],
                MessageState::Read,
            );
            if i % 7 == 0 && i > 0 {
                m.reply = Some(ReplyView {
                    message_id: format!("m{}", i - 1),
                    author_name: "Борис".into(),
                    text: bodies[0].into(),
                    deleted: false,
                });
            }
            m
        })
        .collect();
    ui.set_messages(rows(&list));
    ui.show()?;
    ui.window().set_size(PhysicalSize::new(pw, ph));
    advance(600);
    let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; (pw * ph) as usize];
    let mut times = Vec::new();
    for step in 0..600 {
        // Up through the history, then back down.
        let dy = if step < 300 { 120.0 } else { -120.0 };
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(600.0, 400.0),
            delta_x: 0.0,
            delta_y: dy,
        });
        advance(20);
        window.request_redraw();
        let t = std::time::Instant::now();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, pw as usize);
        });
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let pct = |p: f64| times[((times.len() - 1) as f64 * p) as usize];
    println!(
        "TURBO_PANCAKE_SCROLL messages=1000 frames={} p50_ms={:.2} p95_ms={:.2} p99_ms={:.2} max_ms={:.2} over_16ms={}",
        times.len(),
        pct(0.5),
        pct(0.95),
        pct(0.99),
        times[times.len() - 1],
        times.iter().filter(|t| **t > 16.7).count()
    );
    ui.hide()?;
    Ok(())
}

/// A round avatar picture made the way the app makes them (a coloured gradient instead
/// of somebody's photo: no real pictures in the repository).
fn round_picture(seed: i32, group: bool) -> Image {
    let size = 128u32;
    let mut img = image::RgbaImage::new(size, size);
    let hue = (seed.unsigned_abs() % 6) as u8;
    for (x, y, p) in img.enumerate_pixels_mut() {
        let a = (x * 255 / size) as u8;
        let b = (y * 255 / size) as u8;
        *p = match hue {
            0 => image::Rgba([200, 120 + a / 4, 60 + b / 3, 255]),
            1 => image::Rgba([70 + a / 4, 120, 190 + b / 5, 255]),
            2 => image::Rgba([90, 160 + a / 5, 110 + b / 4, 255]),
            3 => image::Rgba([170 + b / 4, 100, 190, 255]),
            4 => image::Rgba([210, 170 + a / 6, 80, 255]),
            _ => image::Rgba([90 + b / 4, 190, 180, 255]),
        };
    }
    let mut png_bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut png_bytes, image::ImageFormat::Png)
        .expect("png");
    let (w, h, px) =
        turbo_pancake_desktop::pictures::avatar(png_bytes.get_ref(), 128, group).expect("avatar");
    Image::from_rgba8(SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &px, w, h,
    ))
}

/// A colour emoji picture as the app draws it.
fn emoji_image(text: &str) -> Option<Image> {
    turbo_pancake_desktop::emoji_render::render(text, 32, 1).map(|(w, h, px)| {
        Image::from_rgba8_premultiplied(SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            &px, w, h,
        ))
    })
}

/// The Friends page (FEATURES_PLAN 2.2, mockup «4. Друзья»).
fn fill_friends(ui: &MainWindow) {
    ui.set_current_conversation("".into());
    let x = ui.global::<X2>();
    x.set_can_friends(true);
    x.set_can_saved(true);
    x.set_can_search(true);
    x.set_missed_total(1);
    x.set_self_presence(0);
    x.set_self_status_text("в отпуске до понедельника".into());
    let friend =
        |id: &str, name: &str, line: &str, online: bool, dnd: bool, voice: bool, pic: bool| {
            FriendRow {
                id: id.into(),
                name: name.into(),
                username: id.trim_start_matches("u-").into(),
                initials: chat::initials(name).into(),
                avatar: chat::avatar_index(id),
                picture: if pic {
                    round_picture(chat::avatar_index(id), false)
                } else {
                    Image::default()
                },
                has_picture: pic,
                online,
                dnd,
                line: line.into(),
                in_voice: voice,
            }
        };
    x.set_friends(ModelRc::new(VecModel::from(vec![
        friend(
            "u-bob",
            "Борис",
            "в голосе: Команда проекта",
            true,
            false,
            true,
            true,
        ),
        friend(
            "u-vera",
            "Вера Смирнова",
            "Не беспокоить · «доделываю макет»",
            true,
            true,
            false,
            false,
        ),
        friend("u-gleb", "Глеб", "в сети", true, false, false, true),
    ])));
    x.set_voice_rooms(ModelRc::new(VecModel::from(vec![VoiceRoom {
        conversation_id: "c-team".into(),
        title: "Команда проекта".into(),
        people: ModelRc::new(VecModel::from(vec![
            slint::SharedString::from("Борис"),
            "Глеб".into(),
            "Дина".into(),
        ])),
        count: 3,
        joined: false,
    }])));
    x.set_missed_calls(ModelRc::new(VecModel::from(vec![MissedCall {
        conversation_id: "c-gleb".into(),
        name: "Глеб".into(),
        initials: "Г".into(),
        avatar: chat::avatar_index("u-gleb"),
        picture: round_picture(chat::avatar_index("u-gleb"), false),
        has_picture: true,
        when: "вчера в 21:30".into(),
    }])));
    // Pictures in the list, "Избранное" on top.
    let model = conversations();
    let mut list: Vec<ConversationRow> = (0..slint::Model::row_count(&model))
        .filter_map(|i| slint::Model::row_data(&model, i))
        .collect();
    for r in list.iter_mut() {
        if r.id == "c-bob" || r.id == "c-gleb" {
            r.picture = round_picture(r.avatar, false);
            r.has_picture = true;
        }
        if r.id == "c-vera" {
            r.dnd = true;
        }
    }
    list.insert(
        0,
        ConversationRow {
            id: "c-saved".into(),
            title: "Избранное".into(),
            last_text: "Ссылка на макеты".into(),
            saved: true,
            pinned: true,
            ..Default::default()
        },
    );
    ui.set_conversations(ModelRc::new(VecModel::from(list)));
}

/// The feed with the 2.x parts: formatting, mentions, links with a preview card, a voice
/// message, an album, reactions; and the overlays over it.
fn fill_feed_2x(ui: &MainWindow, scene: Scene) {
    let x = ui.global::<X2>();
    let quick: Vec<EmojiCell> = ["👍", "❤️", "😂", "😮", "🔥"]
        .into_iter()
        .map(|e| {
            let picture = emoji_image(e);
            EmojiCell {
                text: e.into(),
                has_image: picture.is_some(),
                image: picture.unwrap_or_default(),
            }
        })
        .collect();
    x.set_quick_reactions(ModelRc::new(VecModel::from(quick)));
    for f in [
        X2::set_can_search,
        X2::set_can_pins,
        X2::set_can_forward,
        X2::set_can_voice,
        X2::set_can_avatars,
        X2::set_can_hide,
        X2::set_can_chat_settings,
        X2::set_can_mentions,
        X2::set_can_saved,
    ] {
        f(&x, true);
    }
    let group = scene == Scene::Mention2x;
    if group {
        ui.set_current_conversation("c-team".into());
        ui.set_chat_title("Команда проекта".into());
        ui.set_chat_group(true);
        ui.set_chat_initials("КП".into());
        ui.set_chat_avatar(chat::avatar_index("c-team"));
        ui.set_group_members(group_members());
        ui.set_messages(rows(&group_messages()));
        ui.set_compose_text("Глеб, глянь @гл".into());
        let m = |u: &str, n: &str| MentionItem {
            username: u.into(),
            name: n.into(),
            initials: chat::initials(n).into(),
            avatar: chat::avatar_index(u),
            ..Default::default()
        };
        x.set_mentions(ModelRc::new(VecModel::from(vec![
            m("gleb", "Глеб"),
            m("glasha", "Глафира"),
        ])));
        ui.set_server_extras(true);
        return;
    }
    ui.set_current_conversation("c-bob".into());
    ui.set_chat_title("Борис".into());
    ui.set_chat_username("bob".into());
    ui.set_chat_initials("Б".into());
    ui.set_chat_avatar(chat::avatar_index("u-bob"));
    ui.set_chat_online(true);
    ui.set_server_extras(true);
    ui.set_right_panel_open(true);
    ui.set_chat_common_groups("Команда проекта".into());
    x.set_chat_picture(round_picture(chat::avatar_index("u-bob"), false));
    x.set_chat_has_picture(true);
    x.set_chat_about("Делаю звук и сборки. Пишите вечером.".into());
    let me = ("u-me", "Алиса");
    let bob = ("u-bob", "Борис");
    let t = NOW_MS - 30 * MIN;
    let mut list = vec![
        message(
            "f1",
            bob,
            t,
            "**Важно:** релиз в __пятницу__, ~~в четверг~~ не успеваем. Команда `cargo test` зелёная, @alice глянь ||спойлер: будет торт||",
            MessageState::Received,
        ),
        message(
            "f2",
            me,
            t + MIN,
            "Отлично! Вот макет: https://example.com/mockup",
            MessageState::Read,
        ),
        message("f3", bob, t + 2 * MIN, "", MessageState::Received),
        message("f4", me, t + 3 * MIN, "Фото со встречи", MessageState::Read),
    ];
    list.insert(
        0,
        message(
            "f5",
            bob,
            t - 2 * MIN,
            "```\nfn main() {\n    println!(\"ok\");\n}\n```",
            MessageState::Received,
        ),
    );
    list[3].attachment = Some(turbo_pancake_protocol::v1::Attachment {
        attachment_id: "voice-1".into(),
        file_name: "voice.ogg".into(),
        voice: true,
        duration_ms: 14_000,
        waveform: (0..60u32).map(|i| ((i * 37 % 200) + 40) as u8).collect(),
        ..Default::default()
    });
    let pic = |id: &str| turbo_pancake_protocol::v1::Attachment {
        attachment_id: id.into(),
        file_name: format!("{id}.jpg"),
        image: true,
        content_type: "image/jpeg".into(),
        ..Default::default()
    };
    list[4].attachments = vec![pic("p1"), pic("p2"), pic("p3")];
    list[4].attachment = Some(pic("p1"));
    list[1].reactions = vec![turbo_pancake_messenger_client::ReactionView {
        emoji: "🔥".into(),
        count: 2,
        mine: true,
        names: vec!["Алиса".into(), "Вера".into()],
    }];
    list[1].mentions_me = true;
    list[2].pinned = true;
    let model = rows(&list);
    let shown: Vec<MessageRow> = (0..slint::Model::row_count(&model))
        .filter_map(|i| slint::Model::row_data(&model, i))
        .map(|mut r| {
            let m = list
                .iter()
                .find(|m| m.key == r.key.as_str())
                .cloned()
                .unwrap_or_default();
            if turbo_pancake_desktop::rich::needs_markup(&m.body) {
                let markup = turbo_pancake_desktop::rich::markup(
                    &m.body,
                    "alice",
                    false,
                    turbo_pancake_desktop::rich::Colors {
                        mention: "#6fb3e0",
                        mention_me: "#f2ac5c",
                    },
                );
                r.rich = true;
                r.styled = slint::StyledText::from_markdown(&markup).expect("markup");
            }
            if let Some(a) = m.attachment.as_ref().filter(|a| a.voice) {
                r.voice = true;
                r.voice_ms = a.duration_ms as i32;
                r.wave = ModelRc::new(VecModel::from(
                    a.waveform
                        .iter()
                        .map(|&b| f32::from(b) / 255.0)
                        .collect::<Vec<_>>(),
                ));
            }
            if m.attachments.len() > 1 {
                r.album = ModelRc::new(VecModel::from(
                    m.attachments
                        .iter()
                        .map(|a| AlbumCell {
                            id: a.attachment_id.clone().into(),
                            image: fake_screen(240, 180),
                            ready: true,
                        })
                        .collect::<Vec<_>>(),
                ));
            }
            if r.key == "f2" {
                r.link_title = "Макет итогового интерфейса".into();
                r.link_desc =
                    "Компоновка Discord, переписка как в Telegram: пузыри, ✓✓, ответ внутри."
                        .into();
                r.link_site = "example.com".into();
            }
            if r.key == "f1" {
                r.picture = round_picture(chat::avatar_index("u-bob"), false);
                r.has_picture = true;
                r.author_id = "u-bob".into();
            }
            if scene == Scene::Select2x && (r.key == "f2" || r.key == "f4") {
                r.selected = true;
            }
            r
        })
        .collect();
    ui.set_messages(ModelRc::new(VecModel::from(shown)));
    ui.set_chat_media(ModelRc::new(VecModel::from(
        (0..4)
            .map(|i| MediaItem {
                key: format!("p{i}").into(),
                title: "фото.jpg".into(),
                detail: "".into(),
                image: fake_screen(160, 120),
                has_image: true,
            })
            .collect::<Vec<_>>(),
    )));
    x.set_playing_key("f3".into());
    x.set_play_progress(0.35);
    x.set_play_ms(4_900);
    x.set_play_speed(150);
    ui.set_chat_status_line("печатает…".into());
    ui.set_chat_typing_line("Борис печатает…".into());
    match scene {
        Scene::Select2x => {
            x.set_selected_count(2);
            x.set_selected_mine(true);
        }
        Scene::Forward2x => {
            let target = |id: &str, title: &str, group: bool, picked: bool| ForwardTarget {
                id: id.into(),
                title: title.into(),
                initials: chat::initials(title).into(),
                avatar: chat::avatar_index(id),
                group,
                picked,
                ..Default::default()
            };
            x.set_forward_what("Борис: Важно: релиз в пятницу…".into());
            x.set_forward_targets(ModelRc::new(VecModel::from(vec![
                ForwardTarget {
                    id: "saved".into(),
                    title: "Избранное".into(),
                    initials: "★".into(),
                    picked: true,
                    ..Default::default()
                },
                target("c-team", "Команда проекта", true, true),
                target("c-vera", "Вера Смирнова", false, false),
                target("c-gleb", "Глеб", false, false),
            ])));
            x.set_forward_open(true);
        }
        Scene::Viewer2x => {
            x.set_viewer_image(fake_screen(1600, 1000));
            x.set_viewer_ready(true);
            x.set_viewer_title("p2.jpg".into());
            x.set_viewer_info("2 из 3 · Алиса · сегодня в 11:33".into());
            x.set_viewer_open(true);
        }
        Scene::Card2x => {
            x.set_card_name("Борис".into());
            x.set_card_username("bob".into());
            x.set_card_status("в сети · делаю звук".into());
            x.set_card_about("Делаю звук и сборки. Пишите вечером.".into());
            x.set_card_initials("Б".into());
            x.set_card_avatar(chat::avatar_index("u-bob"));
            x.set_card_picture(round_picture(chat::avatar_index("u-bob"), false));
            x.set_card_has_picture(true);
            x.set_card_presence(1);
            x.set_card_x(380.0);
            x.set_card_y(120.0);
            x.set_card_open(true);
        }
        Scene::ChatSearch2x => {
            x.set_chat_search_open(true);
            x.set_chat_search_status("1 из 3".into());
            ui.set_flash_key("f2".into());
        }
        Scene::Recording2x => {
            x.set_recording(true);
            x.set_rec_ms(7_400);
            x.set_rec_level(0.6);
            x.set_rec_locked(true);
            ui.set_compose_text("".into());
        }
        Scene::Pins2x => {
            x.set_pins(ModelRc::new(VecModel::from(vec![
                PinItem {
                    message_id: "f2".into(),
                    author: "Алиса".into(),
                    text: "Отлично! Вот макет: https://example.com/mockup".into(),
                    when: "сегодня в 11:31".into(),
                },
                PinItem {
                    message_id: "x".into(),
                    author: "Вера Смирнова".into(),
                    text: "Релиз в пятницу".into(),
                    when: "вчера в 18:02".into(),
                },
            ])));
        }
        Scene::Search2x => {
            x.set_search_open(true);
            x.set_search_text("макет".into());
            x.set_search_offline(true);
            let hit = |chat: &str, author: &str, text: &str, when: &str| SearchItem {
                conversation_id: "c-bob".into(),
                message_id: "f2".into(),
                sequence: 1,
                chat: chat.into(),
                author: author.into(),
                text: text.into(),
                when: when.into(),
            };
            x.set_search_hits(ModelRc::new(VecModel::from(vec![
                hit(
                    "Борис",
                    "Алиса",
                    "Отлично! Вот макет: https://example.com/mockup",
                    "сегодня в 11:31",
                ),
                hit(
                    "Команда проекта",
                    "Вера Смирнова",
                    "Макет главного окна утвердили, делаем ленту",
                    "вчера в 18:02",
                ),
                hit("Избранное", "Алиса", "Ссылка на макеты", "12.11.2026 22:17"),
            ])));
        }
        _ => {}
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|a| a == "--scroll-bench") {
        slint::platform::set_platform(Box::new(Offscreen)).map_err(|e| format!("{e:?}"))?;
        return scroll_bench();
    }
    let out: PathBuf = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/logs/ui-snapshots"));
    std::fs::create_dir_all(&out)?;
    slint::platform::set_platform(Box::new(Offscreen)).map_err(|e| format!("{e:?}"))?;
    let full = (1280, 760);
    render_share_window(&out)?;
    render_incoming(&out, true, false)?;
    render_incoming(&out, false, false)?;
    render_incoming(&out, true, true)?;
    let scenes = [
        (Scene::SignIn, None),
        (Scene::Empty, None),
        // The pointer over a message shows the hover toolbar and grouped-line times.
        (Scene::Chat, Some((900.0, 420.0))),
        (Scene::Group, None),
        (Scene::Call, None),
        (Scene::CallWaiting, None),
        (Scene::CallMuted, None),
        (Scene::CallShares, None),
        (Scene::CallSettings, None),
        (Scene::Incoming, None),
        (Scene::SettingsLook, None),
        (Scene::SettingsAlerts, None),
        (Scene::SettingsVoice, None),
        (Scene::SettingsAccount, None),
        (Scene::GroupVoice, None),
        (Scene::Emoji, None),
        (Scene::MicMenu, None),
        (Scene::MemberMenu, None),
        (Scene::Attachment, None),
        (Scene::NewGroup, None),
        (Scene::Narrow, None),
        (Scene::Messaging2x, None),
        (Scene::Friends, None),
        // The pointer over Борис' message shows the quick reactions.
        (Scene::Feed2x, Some((560.0, 300.0))),
        (Scene::Select2x, None),
        (Scene::Mention2x, None),
        (Scene::Forward2x, None),
        (Scene::Viewer2x, None),
        (Scene::Crop2x, None),
        (Scene::Card2x, None),
        (Scene::Search2x, None),
        (Scene::ChatSearch2x, None),
        (Scene::Recording2x, None),
        (Scene::Pins2x, None),
        (Scene::StatusMenu, None),
        (Scene::SettingsProfile, None),
        (Scene::SettingsAdvanced, None),
        (Scene::SharePicker, None),
        (Scene::SharePickerNoAudio, None),
        (Scene::ConnectionTest, None),
        (Scene::SettingsHotkeys, None),
        (Scene::SettingsPtt, None),
        (Scene::SettingsPrivacy, None),
        (Scene::GroupVoiceChannel, None),
        (Scene::CallCameras, None),
        (Scene::SettingsCamera, None),
    ];
    for (scene, pointer) in scenes {
        for dark in [true, false] {
            let theme = if dark { "dark" } else { "light" };
            render(
                &out,
                &format!("{}-{theme}.png", scene.name()),
                scene,
                dark,
                full,
                1.0,
                pointer,
            )?;
        }
    }
    for dark in [true, false] {
        let theme = if dark { "dark" } else { "light" };
        render(
            &out,
            &format!("compact-chat-{theme}.png"),
            Scene::Chat,
            dark,
            (760, 760),
            1.0,
            None,
        )?;
        render(
            &out,
            &format!("compact-friends-{theme}.png"),
            Scene::Friends,
            dark,
            (760, 760),
            1.0,
            None,
        )?;
        render(
            &out,
            &format!("compact-feed-2x-{theme}.png"),
            Scene::Feed2x,
            dark,
            (760, 760),
            1.0,
            None,
        )?;
        render(
            &out,
            &format!("compact-call-{theme}.png"),
            Scene::Call,
            dark,
            (760, 760),
            1.0,
            None,
        )?;
    }
    render(
        &out,
        "scale150-chat-dark.png",
        Scene::Chat,
        true,
        full,
        1.5,
        None,
    )?;
    render(
        &out,
        "scale150-call-dark.png",
        Scene::Call,
        true,
        full,
        1.5,
        None,
    )?;
    Ok(())
}
