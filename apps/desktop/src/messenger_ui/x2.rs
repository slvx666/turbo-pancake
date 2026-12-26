//! The 2.x full interface (FEATURES_PLAN phases 2, 4, 5, 6) on top of the messenger
//! service's `Command` / `Update` API: the `X2` global's callbacks and the models it
//! shows. Heavy work (decoding pictures and voice, writing files) runs off the UI thread
//! and comes back through the event loop; the UI never waits on the network.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use turbo_pancake_desktop::{autostart, chat, export, pictures, quiet, rich, toast};
use turbo_pancake_media_audio::voice_note::{Player, Recorder};
use turbo_pancake_messenger_client::{
    Command, MessageView, PinView, SearchHit, SearchQuery, Service, api::ServerInfo,
};
use turbo_pancake_protocol::v1;

use super::{
    STATE, cache_dir, current, download_target, jump_to, local_offset_s, now_ms, open_link,
    show_conversations, show_header, show_panel,
};
use crate::{
    AlbumCell, ForwardTarget, FriendRow, MainWindow, MediaItem, MentionItem, MessageRow,
    MissedCall, PinItem, SearchItem, VoiceRoom, X2,
};

/// State of the 2.x interface (part of the UI thread's `UiState`).
#[derive(Default)]
pub struct X2State {
    pub me: v1::User,
    pub server: Option<ServerInfo>,
    /// Round avatar pictures by (hash, group shape).
    avatars: HashMap<(String, bool), slint::Image>,
    /// Downloaded avatar files by hash (so group square shape can be rendered later
    /// without re-fetching).
    avatar_files: HashMap<String, PathBuf>,
    avatar_requested: HashSet<String>,
    group_shapes: HashSet<String>,
    friends: Vec<v1::User>,
    friends_filter: String,
    /// Search in the open chat: hits (newest first) and the shown one.
    chat_hits: Vec<SearchHit>,
    chat_hit: usize,
    global_query: Option<SearchQuery>,
    global_hits: Vec<SearchHit>,
    global_cursor: String,
    /// Messages to forward (ids) and the chosen chats.
    forward: Vec<String>,
    forward_picked: HashSet<String>,
    forward_filter: String,
    /// Multi-select: keys in pick order, and the last clicked one (Shift+click range).
    selected: Vec<String>,
    anchor: Option<String>,
    /// Messages whose spoilers are shown.
    revealed: HashSet<String>,
    /// The photo viewer: (attachment id, message key, file name, line) of the chat's
    /// pictures, the shown one, the decoded pixels (for "copy").
    viewer: Vec<(String, String, String, String)>,
    viewer_at: usize,
    viewer_pixels: Option<pictures::Pixels>,
    /// Downloaded attachment files (viewer, voice) by id.
    files: HashMap<String, PathBuf>,
    link_previews: HashMap<String, Option<v1::LinkPreview>>,
    link_requested: HashSet<String>,
    thumb_requested: HashSet<String>,
    blurred: HashMap<String, slint::Image>,
    /// The right panel lists from the server (conversation, kind) → messages.
    media: HashMap<(String, String), Vec<v1::ChatMessage>>,
    /// Jump to this message once it is loaded: (conversation, message id, tries left).
    pending_jump: Option<(String, String, u32)>,
    /// Call this user as soon as the direct chat opens.
    pending_call: Option<String>,
    /// Mentions being typed: where the `@word` starts and the cursor.
    mention_at: Option<(usize, usize)>,
    crop_source: Option<PathBuf>,
    pins: Vec<PinView>,
}

impl X2State {
    /// A loaded avatar picture (no request: safe inside a state borrow).
    pub fn picture(&self, hash: &str, group: bool) -> Option<slint::Image> {
        self.avatars.get(&(hash.to_owned(), group)).cloned()
    }
}

thread_local! {
    static RECORDER: std::cell::RefCell<Option<Recorder>> = const { std::cell::RefCell::new(None) };
    static PLAYER: std::cell::RefCell<Option<(String, Player)>> = const { std::cell::RefCell::new(None) };
    static TICKER: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) };
    static QUIET_TIMER: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) };
}

/// Attachments the viewer or the voice player waits for (the service thread routes their
/// `AttachmentReady` here instead of the feed thumbnails).
pub static WANTED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn want(id: &str) {
    WANTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert(id.to_owned());
}

/// Called on the service thread: whether this download is for the viewer / player.
pub fn take_wanted(id: &str) -> bool {
    WANTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .is_some_and(|s| s.remove(id))
}

fn svc(cmd: Command) {
    super::SERVICE.with_borrow(|s| {
        if let Some(s) = s.upgrade() {
            s.send(cmd);
        }
    });
}

fn has(feature: &str) -> bool {
    STATE.with_borrow(|s| s.x.server.as_ref().is_some_and(|i| i.has(feature)))
}

fn image(px: &pictures::Pixels) -> slint::Image {
    slint::Image::from_rgba8(
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px.2, px.0, px.1),
    )
}

// ---- Avatars ----

/// The round (or square for groups) picture for `hash` (`None` until it is loaded; asks for it once).
pub fn avatar(hash: &str, group: bool) -> Option<slint::Image> {
    if hash.is_empty() {
        return None;
    }
    let (found, existing_path) = STATE.with_borrow(|s| {
        (
            s.x.avatars.get(&(hash.to_owned(), group)).cloned(),
            s.x.avatar_files.get(hash).cloned(),
        )
    });
    if found.is_some() {
        return found;
    }
    if group {
        STATE.with_borrow_mut(|s| {
            s.x.group_shapes.insert(hash.to_owned());
        });
    }
    if !has("avatars") {
        // Do not mark requested before the server confirms avatar support (otherwise a
        // cached SignedIn before Update::Server permanently poisons the hash).
        return None;
    }
    if let Some(path) = existing_path {
        if let Ok(bytes) = std::fs::read(&path)
            && let Some(p) = pictures::avatar(&bytes, 128, group)
        {
            let img = image(&p);
            STATE.with_borrow_mut(|s| {
                s.x.avatars.insert((hash.to_owned(), group), img.clone());
            });
            return Some(img);
        }
    }
    let ask = STATE.with_borrow_mut(|s| s.x.avatar_requested.insert(hash.to_owned()));
    if ask {
        svc(Command::FetchAvatar {
            hash: hash.to_owned(),
            size: turbo_pancake_protocol::AVATAR_LARGE,
        });
    }
    None
}

pub fn avatar_ready(w: &MainWindow, hash: String, path: PathBuf) {
    let group = STATE.with_borrow_mut(|s| {
        s.x.avatar_files.insert(hash.clone(), path.clone());
        s.x.group_shapes.contains(&hash)
    });
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let Ok(bytes) = std::fs::read(&path) else {
            let _ = weak.upgrade_in_event_loop(move |_| {
                STATE.with_borrow_mut(|s| {
                    s.x.avatar_requested.remove(&hash);
                    s.x.avatar_files.remove(&hash);
                });
            });
            return;
        };
        let round = pictures::avatar(&bytes, 128, false);
        let square = if group {
            pictures::avatar(&bytes, 128, true)
        } else {
            None
        };
        let _ = weak.upgrade_in_event_loop(move |w| {
            STATE.with_borrow_mut(|s| {
                if let Some(p) = &round {
                    s.x.avatars.insert((hash.clone(), false), image(p));
                }
                if let Some(p) = &square {
                    s.x.avatars.insert((hash.clone(), true), image(p));
                }
                if round.is_none() && square.is_none() {
                    s.x.avatar_requested.remove(&hash);
                    s.x.avatar_files.remove(&hash);
                }
            });
            refresh_all(&w);
        });
    });
}

/// Everything that shows avatars, after a picture arrived or the people changed.
fn refresh_all(w: &MainWindow) {
    show_conversations(w);
    show_header(w);
    refresh_rows(w);
    show_self(w);
    show_friends(w);
}

fn show_self(w: &MainWindow) {
    let me = STATE.with_borrow(|s| s.x.me.clone());
    let pic = avatar(&me.avatar, false);
    let x = w.global::<X2>();
    x.set_self_has_picture(pic.is_some());
    x.set_self_picture(pic.unwrap_or_default());
    x.set_self_presence(match v1::UserPresence::try_from(me.presence) {
        Ok(v1::UserPresence::Dnd) => 1,
        Ok(v1::UserPresence::Invisible) => 2,
        _ => 0,
    });
    x.set_self_status_text(me.status_text.as_str().into());
    x.set_self_about(me.about.as_str().into());
    update_quiet();
}

// ---- Sign-in, server, conversations ----

pub fn signed_in(w: &MainWindow, user: &v1::User) {
    STATE.with_borrow_mut(|s| s.x.me = user.clone());
    show_self(w);
}

pub fn signed_out(w: &MainWindow) {
    stop_voice(w);
    RECORDER.with_borrow_mut(|r| r.take());
    let x = w.global::<X2>();
    x.set_friends(ModelRc::default());
    x.set_voice_rooms(ModelRc::default());
    x.set_missed_calls(ModelRc::default());
    x.set_missed_total(0);
    x.set_self_has_picture(false);
    x.set_search_open(false);
    x.set_chat_search_open(false);
    x.set_selected_count(0);
    x.set_viewer_open(false);
    x.set_card_open(false);
    x.set_forward_open(false);
    x.set_recording(false);
}

pub fn server(w: &MainWindow, info: &ServerInfo) {
    STATE.with_borrow_mut(|s| s.x.server = Some(info.clone()));
    let x = w.global::<X2>();
    x.set_can_search(info.has("search"));
    x.set_can_pins(info.has("pins"));
    x.set_can_forward(info.has("forward"));
    x.set_can_voice(info.has("voice_messages"));
    x.set_can_avatars(info.has("avatars"));
    x.set_can_statuses(info.has("statuses") || info.has("last_seen"));
    x.set_can_friends(info.has("friends"));
    x.set_can_saved(info.has("saved_messages"));
    x.set_can_hide(info.has("hide_messages"));
    x.set_can_chat_settings(info.has("chat_settings"));
    x.set_can_mentions(info.has("mentions"));
    if info.has("friends") {
        svc(Command::LoadFriends);
    }
    refresh_all(w);
}

/// The header's picture and "Избранное" for the open chat.
pub fn header(w: &MainWindow) {
    let (pic, saved, dnd, about) = STATE.with_borrow(|s| {
        let Some(c) = s
            .current
            .as_ref()
            .and_then(|id| s.conversations.iter().find(|c| &c.id == id))
        else {
            return (None, false, false, String::new());
        };
        let group = c.kind == v1::ConversationKind::Group;
        let about =
            s.x.friends
                .iter()
                .find(|f| f.user_id == c.peer_user_id)
                .map(|f| f.about.clone())
                .unwrap_or_default();
        (
            Some((c.avatar.clone(), group)),
            c.saved,
            c.peer_presence == v1::UserPresence::Dnd as i32,
            about,
        )
    });
    let pic = pic.and_then(|(h, g)| avatar(&h, g));
    let x = w.global::<X2>();
    x.set_chat_has_picture(pic.is_some());
    x.set_chat_picture(pic.unwrap_or_default());
    x.set_chat_saved(saved);
    x.set_chat_dnd(dnd);
    x.set_chat_about(about.into());
    if saved {
        w.set_chat_title("Избранное".into());
    }
}

/// After the conversation list changed: friends page, missed calls, a call waiting for
/// its chat.
pub fn conversations(w: &MainWindow) {
    // Ask for every member's picture once (groups' member lists, the feed).
    let hashes: Vec<String> = STATE.with_borrow(|s| {
        s.conversations
            .iter()
            .flat_map(|c| c.members.iter().map(|m| m.avatar.clone()))
            .filter(|h| !h.is_empty())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect()
    });
    for h in hashes {
        avatar(&h, false);
    }
    show_friends(w);
    let pending = STATE.with_borrow(|s| s.x.pending_call.clone());
    if let Some(user) = pending {
        let id = STATE.with_borrow(|s| {
            s.conversations
                .iter()
                .find(|c| c.peer_user_id == user || c.peer_username == user)
                .map(|c| c.id.clone())
        });
        if let Some(id) = id {
            STATE.with_borrow_mut(|s| s.x.pending_call = None);
            call_in(w, &id);
        }
    }
}

fn call_in(w: &MainWindow, conv: &str) {
    w.invoke_open_conversation(conv.into());
    let weak = w.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
        if let Some(w) = weak.upgrade() {
            w.invoke_conversation_call();
        }
    });
}

/// Opens the direct chat with `user_id` (or starts it by username).
fn open_direct(w: &MainWindow, user_id: &str, then_call: bool) {
    let (conv, username) = STATE.with_borrow(|s| {
        let conv = s
            .conversations
            .iter()
            .find(|c| c.kind != v1::ConversationKind::Group && c.peer_user_id == user_id)
            .map(|c| c.id.clone());
        let username =
            s.x.friends
                .iter()
                .find(|f| f.user_id == user_id)
                .map(|f| f.username.clone())
                .or_else(|| {
                    s.conversations
                        .iter()
                        .flat_map(|c| c.members.iter())
                        .find(|m| m.user_id == user_id)
                        .map(|m| m.username.clone())
                });
        (conv, username)
    });
    w.global::<X2>().set_search_open(false);
    match conv {
        Some(id) if then_call => call_in(w, &id),
        Some(id) => w.invoke_open_conversation(id.into()),
        None => {
            if let Some(u) = username {
                if then_call {
                    STATE.with_borrow_mut(|s| s.x.pending_call = Some(user_id.to_owned()));
                }
                svc(Command::StartDirect { username: u });
            }
        }
    }
}

// ---- Friends page ----

pub fn friends(w: &MainWindow, list: Vec<v1::User>) {
    STATE.with_borrow_mut(|s| s.x.friends = list);
    if w.global::<X2>().get_friends_tab() == 2 && !w.global::<X2>().get_friends_notice().is_empty()
    {
        w.global::<X2>()
            .set_friends_notice("Готово: друг в списке «Все».".into());
    }
    show_friends(w);
    header(w);
}

fn show_friends(w: &MainWindow) {
    let x = w.global::<X2>();
    let tab = x.get_friends_tab();
    let now = now_ms();
    let offset = local_offset_s();
    let (people, rooms, missed) = STATE.with_borrow(|s| {
        let filter = s.x.friends_filter.to_lowercase();
        let voice_of = |user: &str| -> Option<String> {
            s.calls
                .iter()
                .find(|c| c.participants.iter().any(|p| p.user_id == user))
                .and_then(|c| s.conversations.iter().find(|v| v.id == c.conversation_id))
                .map(|c| c.title.clone())
        };
        let people: Vec<(v1::User, String, bool)> =
            s.x.friends
                .iter()
                .filter(|f| tab != 0 || (f.online && s.server_online))
                .filter(|f| {
                    filter.is_empty()
                        || f.display_name.to_lowercase().contains(&filter)
                        || f.username.to_lowercase().contains(&filter)
                })
                .map(|f| {
                    let online = f.online && s.server_online;
                    let dnd = f.presence == v1::UserPresence::Dnd as i32;
                    let (line, in_voice) = if let Some(t) = voice_of(&f.user_id) {
                        (format!("в голосе: {t}"), true)
                    } else if online && !f.activity.is_empty() {
                        (format!("Играет в {}", f.activity), false)
                    } else if online && dnd {
                        (
                            if f.status_text.is_empty() {
                                "Не беспокоить".into()
                            } else {
                                format!("Не беспокоить · «{}»", f.status_text)
                            },
                            false,
                        )
                    } else if online {
                        (
                            if f.status_text.is_empty() {
                                "в сети".into()
                            } else {
                                f.status_text.clone()
                            },
                            false,
                        )
                    } else if f.last_seen_at_ms > 0 {
                        (chat::last_seen_text(f.last_seen_at_ms, offset, now), false)
                    } else {
                        ("не в сети".into(), false)
                    };
                    (f.clone(), line, in_voice)
                })
                .collect();
        let own_call = s
            .participation
            .as_ref()
            .and_then(|p| p.call.as_ref())
            .map(|c| c.call_id.clone());
        let rooms: Vec<VoiceRoom> = s
            .calls
            .iter()
            .filter(|c| !c.participants.is_empty())
            .filter_map(|c| {
                let conv = s.conversations.iter().find(|v| v.id == c.conversation_id)?;
                let names: Vec<SharedString> = c
                    .participants
                    .iter()
                    .map(|p| {
                        conv.members
                            .iter()
                            .find(|m| m.user_id == p.user_id)
                            .map(|m| m.display_name.clone())
                            .unwrap_or_else(|| "…".into())
                            .into()
                    })
                    .collect();
                Some(VoiceRoom {
                    conversation_id: conv.id.clone().into(),
                    title: if conv.kind == v1::ConversationKind::Group {
                        conv.title.clone().into()
                    } else {
                        format!("Звонок · {}", conv.title).into()
                    },
                    count: names.len() as i32,
                    people: ModelRc::new(VecModel::from(names)),
                    joined: own_call.as_deref() == Some(c.call_id.as_str()),
                })
            })
            .collect();
        let missed: Vec<(String, String, String, i64, String)> = s
            .conversations
            .iter()
            .filter(|c| c.missed_calls > 0)
            .map(|c| {
                let key = if c.peer_user_id.is_empty() {
                    c.id.clone()
                } else {
                    c.peer_user_id.clone()
                };
                (
                    c.id.clone(),
                    c.title.clone(),
                    key,
                    c.last_at_ms,
                    c.avatar.clone(),
                )
            })
            .collect();
        (people, rooms, missed)
    });
    let rows: Vec<FriendRow> = people
        .into_iter()
        .map(|(f, line, in_voice)| {
            let pic = avatar(&f.avatar, false);
            FriendRow {
                id: f.user_id.clone().into(),
                name: f.display_name.clone().into(),
                username: f.username.clone().into(),
                initials: chat::initials(&f.display_name).into(),
                avatar: chat::avatar_index(&f.user_id),
                has_picture: pic.is_some(),
                picture: pic.unwrap_or_default(),
                online: f.online,
                dnd: f.presence == v1::UserPresence::Dnd as i32,
                line: line.into(),
                in_voice,
            }
        })
        .collect();
    let total: i32 = STATE.with_borrow(|s| {
        s.conversations
            .iter()
            .map(|c| c.missed_calls.min(99) as i32)
            .sum()
    });
    let missed_rows: Vec<MissedCall> = missed
        .into_iter()
        .map(|(id, title, key, at, hash)| {
            let pic = avatar(&hash, false);
            MissedCall {
                conversation_id: id.into(),
                initials: chat::initials(&title).into(),
                name: title.into(),
                avatar: chat::avatar_index(&key),
                has_picture: pic.is_some(),
                picture: pic.unwrap_or_default(),
                when: if at > 0 {
                    chat::format_time(at, offset, now).into()
                } else {
                    SharedString::default()
                },
            }
        })
        .collect();
    x.set_friends(ModelRc::new(VecModel::from(rows)));
    x.set_voice_rooms(ModelRc::new(VecModel::from(rooms)));
    x.set_missed_calls(ModelRc::new(VecModel::from(missed_rows)));
    x.set_missed_total(total);
}

// ---- Feed rows ----

fn mention_colors(w: &MainWindow) -> rich::Colors<'static> {
    if w.global::<crate::Theme>().get_dark() {
        rich::Colors {
            mention: "#6fb3e0",
            mention_me: "#f2ac5c",
        }
    } else {
        rich::Colors {
            mention: "#22709f",
            mention_me: "#9b4a08",
        }
    }
}

/// Adds the 2.x parts to prepared rows (same order as `messages`).
pub fn decorate(w: &MainWindow, rows: &mut [MessageRow], messages: &[MessageView]) {
    let by_key: HashMap<&str, &MessageView> =
        messages.iter().map(|m| (m.key.as_str(), m)).collect();
    for row in rows.iter_mut() {
        if let Some(m) = by_key.get(row.key.as_str()) {
            decorate_row(w, row, m);
        }
    }
}

fn decorate_row(w: &MainWindow, row: &mut MessageRow, m: &MessageView) {
    let (me, selected, revealed, author_hash, preview) = STATE.with_borrow(|s| {
        let hash = s
            .current
            .as_ref()
            .and_then(|id| s.conversations.iter().find(|c| &c.id == id))
            .and_then(|c| c.members.iter().find(|x| x.user_id == m.author_id))
            .map(|x| x.avatar.clone())
            .unwrap_or_default();
        let link = chat::first_link(&m.body);
        (
            s.x.me.username.clone(),
            s.x.selected.iter().any(|k| k == &m.key),
            s.x.revealed.contains(&m.key),
            hash,
            s.x.link_previews.get(&link).cloned().flatten(),
        )
    });
    row.author_id = m.author_id.clone().into();
    row.selected = selected;
    let pic = avatar(&author_hash, false);
    row.has_picture = pic.is_some();
    row.picture = pic.unwrap_or_default();
    let formatted = !m.deleted
        && m.service.is_none()
        && m.sticker.is_empty()
        && !row.emoji_only
        && rich::needs_markup(&m.body);
    row.rich = formatted;
    row.styled = if formatted {
        let markup = rich::markup(&m.body, &me, revealed, mention_colors(w));
        slint::StyledText::from_markdown(&markup)
            .unwrap_or_else(|_| slint::StyledText::from_plain_text(&m.body))
    } else {
        slint::StyledText::default()
    };
    // Voice message.
    let voice = m.attachment.as_ref().filter(|a| a.voice);
    row.voice = voice.is_some();
    row.voice_ms = voice.map_or(0, |a| a.duration_ms.min(i32::MAX as u32) as i32);
    let wave: Vec<f32> = voice
        .map(|a| {
            if a.waveform.is_empty() {
                vec![0.3; 40]
            } else {
                a.waveform.iter().map(|&b| f32::from(b) / 255.0).collect()
            }
        })
        .unwrap_or_default();
    row.wave = ModelRc::new(VecModel::from(wave));
    // Album.
    let pictures: Vec<&v1::Attachment> = m
        .attachments
        .iter()
        .filter(|a| a.image || a.content_type.starts_with("image/"))
        .collect();
    let cells: Vec<AlbumCell> = if m.attachments.len() > 1 && !m.deleted {
        pictures.iter().map(|a| album_cell(a)).collect()
    } else {
        Vec::new()
    };
    row.album = ModelRc::new(VecModel::from(cells));
    // Link preview.
    if !row.link.is_empty() && !m.deleted && has("link_previews") {
        let url = row.link.to_string();
        let ask = STATE.with_borrow_mut(|s| s.x.link_requested.insert(url.clone()));
        if ask {
            svc(Command::LinkPreview { url });
        }
    }
    match preview {
        Some(p) if !p.title.is_empty() => {
            row.link_title = p.title.into();
            row.link_desc = p.description.chars().take(160).collect::<String>().into();
            row.link_site = p.site_name.into();
        }
        _ => {
            row.link_title = SharedString::default();
            row.link_desc = SharedString::default();
            row.link_site = SharedString::default();
        }
    }
}

/// An album cell: the thumbnail when loaded, else the blurred preview (and ask once).
fn album_cell(a: &v1::Attachment) -> AlbumCell {
    let id = a.attachment_id.clone();
    if let Some(img) = STATE.with_borrow(|s| s.previews.get(&id).cloned()) {
        return AlbumCell {
            id: id.into(),
            image: img,
            ready: true,
        };
    }
    request_thumbnail(a);
    let blurred = STATE
        .with_borrow(|s| s.x.blurred.get(&id).cloned())
        .or_else(|| {
            if a.preview.is_empty() {
                return None;
            }
            let px = pictures::decode_bytes(&a.preview, 32)?;
            let img = image(&px);
            STATE.with_borrow_mut(|s| {
                if s.x.blurred.len() > 256 {
                    s.x.blurred.clear();
                }
                s.x.blurred.insert(id.clone(), img.clone());
            });
            Some(img)
        });
    AlbumCell {
        id: id.into(),
        ready: blurred.is_some(),
        image: blurred.unwrap_or_default(),
    }
}

/// Asks for the server's small JPEG (or the whole picture on servers without
/// thumbnails); the feed's thumbnail worker decodes it into `previews`.
pub fn request_thumbnail(a: &v1::Attachment) -> bool {
    let ask = STATE.with_borrow_mut(|s| {
        !s.previews.contains_key(&a.attachment_id)
            && s.x.thumb_requested.insert(a.attachment_id.clone())
    });
    if !ask {
        return true;
    }
    if a.thumbnail && has("thumbnails") {
        svc(Command::FetchThumbnail {
            attachment_id: a.attachment_id.clone(),
        });
    } else {
        svc(Command::FetchAttachment {
            attachment: a.clone(),
            save_as: None,
        });
    }
    true
}

/// Re-decorates the rows on screen (avatar, preview, selection, spoiler changed).
pub fn refresh_rows(w: &MainWindow) {
    let messages = STATE.with_borrow(|s| s.messages.clone());
    let by_key: HashMap<&str, &MessageView> =
        messages.iter().map(|m| (m.key.as_str(), m)).collect();
    let model = w.get_messages();
    for i in 0..model.row_count() {
        let Some(mut row) = model.row_data(i) else {
            continue;
        };
        let Some(m) = by_key.get(row.key.as_str()) else {
            continue;
        };
        let before = row.clone();
        decorate_row(w, &mut row, m);
        if row != before {
            model.set_row_data(i, row);
        }
    }
}

/// A thumbnail decoded by the feed worker: album cells and the panel show it now.
pub fn thumbnail_shown(w: &MainWindow, id: &str) {
    let model = w.get_messages();
    for i in 0..model.row_count() {
        if let Some(row) = model.row_data(i)
            && row.album.iter().any(|c| c.id == id)
        {
            let mut row = row;
            let cells: Vec<AlbumCell> = row
                .album
                .iter()
                .map(|mut c| {
                    if c.id == id
                        && let Some(img) = STATE.with_borrow(|s| s.previews.get(id).cloned())
                    {
                        c.image = img;
                        c.ready = true;
                    }
                    c
                })
                .collect();
            row.album = ModelRc::new(VecModel::from(cells));
            model.set_row_data(i, row);
        }
    }
    show_panel(w);
}

pub fn link_preview(w: &MainWindow, url: String, preview: Option<v1::LinkPreview>) {
    STATE.with_borrow_mut(|s| {
        s.x.link_previews.insert(url, preview);
    });
    refresh_rows(w);
}

/// After new rows: a pending jump (search hit, pin) loads older history until found.
pub fn after_messages(w: &MainWindow) {
    let pending = STATE.with_borrow(|s| s.x.pending_jump.clone());
    let Some((conv, message, tries)) = pending else {
        return;
    };
    if current().as_deref() != Some(conv.as_str()) {
        return;
    }
    let found = STATE.with_borrow(|s| s.messages.iter().any(|m| m.message_id == message));
    if found {
        STATE.with_borrow_mut(|s| s.x.pending_jump = None);
        let weak = w.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(60), move || {
            if let Some(w) = weak.upgrade() {
                jump_to(&w, &message);
            }
        });
    } else if tries > 0 && w.get_history_more() {
        STATE.with_borrow_mut(|s| s.x.pending_jump = Some((conv.clone(), message, tries - 1)));
        svc(Command::LoadOlder {
            conversation_id: conv,
        });
    } else {
        STATE.with_borrow_mut(|s| s.x.pending_jump = None);
        w.set_chat_notice("Сообщение слишком далеко в истории или удалено".into());
    }
}

fn jump_to_message(w: &MainWindow, conv: &str, message_id: &str) {
    if current().as_deref() != Some(conv) {
        STATE.with_borrow_mut(|s| {
            s.x.pending_jump = Some((conv.to_owned(), message_id.to_owned(), 40))
        });
        w.invoke_open_conversation(conv.into());
        return;
    }
    let loaded = STATE.with_borrow(|s| s.messages.iter().any(|m| m.message_id == message_id));
    if loaded {
        jump_to(w, message_id);
    } else {
        STATE.with_borrow_mut(|s| {
            s.x.pending_jump = Some((conv.to_owned(), message_id.to_owned(), 40))
        });
        after_messages(w);
    }
}

/// The chat opened: selection, search and panel lists start fresh.
pub fn opened(w: &MainWindow, id: &str) {
    STATE.with_borrow_mut(|s| {
        s.x.selected.clear();
        s.x.anchor = None;
        s.x.chat_hits.clear();
        s.x.mention_at = None;
    });
    let x = w.global::<X2>();
    x.set_selected_count(0);
    x.set_chat_search_open(false);
    x.set_chat_search_status("".into());
    x.set_mentions(ModelRc::default());
    x.set_search_open(false);
    x.set_pins(ModelRc::default());
    if has("media_lists") {
        for kind in ["media", "file", "link"] {
            svc(Command::LoadMedia {
                conversation_id: id.to_owned(),
                kind: kind.into(),
                before: 0,
            });
        }
    }
    header(w);
}

// ---- Right panel lists (server pages) ----

pub fn media(w: &MainWindow, conv: String, kind: String, messages: Vec<v1::ChatMessage>) {
    STATE.with_borrow_mut(|s| {
        s.x.media.insert((conv, kind), messages);
    });
    show_panel(w);
}

/// The panel's media / files / links from the server's lists, when it sent them.
pub fn panel_lists(conv: &str) -> Option<(Vec<MediaItem>, Vec<MediaItem>, Vec<MediaItem>)> {
    let (media, files, links) = STATE.with_borrow(|s| {
        (
            s.x.media.get(&(conv.to_owned(), "media".into())).cloned(),
            s.x.media.get(&(conv.to_owned(), "file".into())).cloned(),
            s.x.media.get(&(conv.to_owned(), "link".into())).cloned(),
        )
    });
    if media.is_none() && files.is_none() && links.is_none() {
        return None;
    }
    let name = |m: &v1::ChatMessage| {
        if m.author_display_name.is_empty() {
            "…".to_owned()
        } else {
            m.author_display_name.clone()
        }
    };
    let mut pics = Vec::new();
    for m in media.unwrap_or_default().iter().filter(|m| !m.deleted) {
        let all: Vec<&v1::Attachment> = if m.attachments.is_empty() {
            m.attachment.iter().collect()
        } else {
            m.attachments.iter().collect()
        };
        for a in all.into_iter().filter(|a| a.image) {
            let img = STATE.with_borrow(|s| s.previews.get(&a.attachment_id).cloned());
            if img.is_none() {
                request_thumbnail(a);
            }
            pics.push(MediaItem {
                key: a.attachment_id.clone().into(),
                title: a.file_name.clone().into(),
                detail: SharedString::default(),
                has_image: img.is_some(),
                image: img.unwrap_or_default(),
            });
        }
    }
    let mut docs = Vec::new();
    for m in files.unwrap_or_default().iter().filter(|m| !m.deleted) {
        for a in m
            .attachments
            .iter()
            .chain(m.attachment.iter())
            .filter(|a| !a.image)
        {
            if docs
                .iter()
                .any(|d: &MediaItem| d.key == a.attachment_id.as_str())
            {
                continue;
            }
            docs.push(MediaItem {
                key: a.attachment_id.clone().into(),
                title: a.file_name.clone().into(),
                detail: format!("{} · {}", super::file_size(a.size_bytes), name(m)).into(),
                image: slint::Image::default(),
                has_image: false,
            });
        }
    }
    let mut hrefs = Vec::new();
    for m in links.unwrap_or_default().iter().filter(|m| !m.deleted) {
        let link = chat::first_link(&m.body);
        if !link.is_empty() {
            hrefs.push(MediaItem {
                key: link.clone().into(),
                title: link.into(),
                detail: name(m).into(),
                image: slint::Image::default(),
                has_image: false,
            });
        }
    }
    Some((pics, docs, hrefs))
}

/// Remembers attachments of the server lists so downloads find them.
pub fn find_listed_attachment(id: &str) -> Option<v1::Attachment> {
    STATE.with_borrow(|s| {
        s.x.media.values().flatten().find_map(|m| {
            m.attachments
                .iter()
                .chain(m.attachment.iter())
                .find(|a| a.attachment_id == id)
                .cloned()
        })
    })
}

// ---- Pins, search ----

pub fn pins(w: &MainWindow, conv: String, list: Vec<PinView>) {
    if current().as_deref() != Some(conv.as_str()) {
        return;
    }
    let (offset, now) = (local_offset_s(), now_ms());
    let rows: Vec<PinItem> = list
        .iter()
        .map(|p| PinItem {
            message_id: p.message_id.clone().into(),
            author: p.author_name.clone().into(),
            text: rich::plain(&p.text).replace('\n', " ").into(),
            when: chat::format_time(p.pinned_at_ms, offset, now).into(),
        })
        .collect();
    STATE.with_borrow_mut(|s| s.x.pins = list);
    w.global::<X2>()
        .set_pins(ModelRc::new(VecModel::from(rows)));
}

/// "@имя слово": the author filter and the rest of the text.
fn split_author(text: &str, conv: Option<&str>) -> (String, String) {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('@') {
        let (name, words) = rest.split_once(' ').unwrap_or((rest, ""));
        let id = STATE.with_borrow(|s| {
            s.conversations
                .iter()
                .filter(|c| conv.is_none_or(|id| c.id == id))
                .flat_map(|c| c.members.iter())
                .find(|m| m.username.eq_ignore_ascii_case(name))
                .map(|m| m.user_id.clone())
        });
        if let Some(id) = id {
            return (id, words.trim().to_owned());
        }
    }
    (String::new(), text.to_owned())
}

pub fn search_results(
    w: &MainWindow,
    query: SearchQuery,
    hits: Vec<SearchHit>,
    next: String,
    offline: bool,
) {
    let x = w.global::<X2>();
    if !query.conversation_id.is_empty()
        && x.get_chat_search_open()
        && !x.get_search_open()
        && current().as_deref() == Some(query.conversation_id.as_str())
    {
        let n = hits.len();
        STATE.with_borrow_mut(|s| {
            s.x.chat_hits = hits;
            s.x.chat_hit = 0;
        });
        if n == 0 {
            x.set_chat_search_status("не найдено".into());
        } else {
            show_chat_hit(w);
        }
        return;
    }
    let (offset, now) = (local_offset_s(), now_ms());
    let more_page = STATE.with_borrow(|s| {
        s.x.global_query
            .as_ref()
            .is_some_and(|q| !query.cursor.is_empty() && q.text == query.text)
    });
    STATE.with_borrow_mut(|s| {
        if more_page {
            s.x.global_hits.extend(hits);
        } else {
            s.x.global_hits = hits;
        }
        s.x.global_cursor = next.clone();
    });
    let rows: Vec<SearchItem> = STATE.with_borrow(|s| {
        s.x.global_hits
            .iter()
            .map(|h| SearchItem {
                conversation_id: h.conversation_id.clone().into(),
                message_id: h.message_id.clone().into(),
                sequence: h.server_sequence.min(i64::from(i32::MAX)) as i32,
                chat: s
                    .conversations
                    .iter()
                    .find(|c| c.id == h.conversation_id)
                    .map(|c| {
                        if c.saved {
                            "Избранное".to_owned()
                        } else {
                            c.title.clone()
                        }
                    })
                    .unwrap_or_else(|| "Чат".into())
                    .into(),
                author: h.author_name.clone().into(),
                text: rich::plain(&h.text).replace('\n', " ").into(),
                when: chat::format_time(h.created_at_ms, offset, now).into(),
            })
            .collect()
    });
    x.set_search_hits(ModelRc::new(VecModel::from(rows)));
    x.set_search_offline(offline);
    x.set_search_more(!next.is_empty());
    x.set_search_busy(false);
}

fn show_chat_hit(w: &MainWindow) {
    let (hit, i, n) = STATE.with_borrow(|s| {
        (
            s.x.chat_hits.get(s.x.chat_hit).cloned(),
            s.x.chat_hit,
            s.x.chat_hits.len(),
        )
    });
    w.global::<X2>()
        .set_chat_search_status(format!("{} из {n}", i + 1).into());
    if let Some(h) = hit {
        jump_to_message(w, &h.conversation_id, &h.message_id);
    }
}

fn run_global(w: &MainWindow, cursor: String) {
    let x = w.global::<X2>();
    let (from, text) = split_author(&x.get_search_text(), None);
    if text.is_empty() && from.is_empty() && x.get_search_kind() == 0 {
        return;
    }
    let day = 86_400_000i64;
    let after = match x.get_search_period() {
        1 => now_ms() - 7 * day,
        2 => now_ms() - 30 * day,
        3 => now_ms() - 365 * day,
        _ => 0,
    };
    let query = SearchQuery {
        text,
        conversation_id: String::new(),
        from_user_id: from,
        kind: match x.get_search_kind() {
            1 => "media",
            2 => "file",
            3 => "voice",
            4 => "link",
            _ => "",
        }
        .into(),
        after_ms: after,
        before_ms: 0,
        cursor,
        limit: 50,
    };
    STATE.with_borrow_mut(|s| s.x.global_query = Some(query.clone()));
    x.set_search_busy(true);
    svc(Command::Search { query });
}

// ---- Selection ----

fn show_selection(w: &MainWindow) {
    let (count, mine) = STATE.with_borrow(|s| {
        let mine = !s.x.selected.is_empty()
            && s.x.selected.iter().all(|k| {
                s.messages
                    .iter()
                    .find(|m| &m.key == k)
                    .is_some_and(|m| m.mine && !m.deleted && !m.message_id.is_empty())
            });
        (s.x.selected.len() as i32, mine)
    });
    let x = w.global::<X2>();
    x.set_selected_count(count);
    x.set_selected_mine(mine);
    refresh_rows(w);
}

fn selected_messages() -> Vec<MessageView> {
    STATE.with_borrow(|s| {
        s.messages
            .iter()
            .filter(|m| s.x.selected.contains(&m.key))
            .cloned()
            .collect()
    })
}

fn clear_selection(w: &MainWindow) {
    STATE.with_borrow_mut(|s| {
        s.x.selected.clear();
        s.x.anchor = None;
    });
    show_selection(w);
}

// ---- Forward ----

fn show_forward_targets(w: &MainWindow) {
    let rows: Vec<ForwardTarget> = STATE.with_borrow(|s| {
        let filter = s.x.forward_filter.to_lowercase();
        let mut rows = Vec::new();
        let saved = s.conversations.iter().find(|c| c.saved);
        if saved.is_none() && has("saved_messages") && ("избранное".contains(&filter)) {
            rows.push(ForwardTarget {
                id: "saved".into(),
                title: "Избранное".into(),
                initials: "★".into(),
                picked: s.x.forward_picked.contains("saved"),
                ..Default::default()
            });
        }
        for c in &s.conversations {
            let title = if c.saved {
                "Избранное".to_owned()
            } else {
                c.title.clone()
            };
            if !filter.is_empty() && !title.to_lowercase().contains(&filter) {
                continue;
            }
            if !c.can_send && !c.saved {
                continue;
            }
            let group = c.kind == v1::ConversationKind::Group;
            let pic = s.x.avatars.get(&(c.avatar.clone(), group)).cloned();
            rows.push(ForwardTarget {
                id: c.id.clone().into(),
                initials: if c.saved {
                    "★".into()
                } else {
                    chat::initials(&title).into()
                },
                title: title.into(),
                avatar: chat::avatar_index(if c.peer_user_id.is_empty() {
                    &c.id
                } else {
                    &c.peer_user_id
                }),
                has_picture: pic.is_some(),
                picture: pic.unwrap_or_default(),
                group,
                picked: s.x.forward_picked.contains(&c.id),
            });
        }
        rows
    });
    w.global::<X2>()
        .set_forward_targets(ModelRc::new(VecModel::from(rows)));
}

fn start_forward(w: &MainWindow, ids: Vec<String>, what: String) {
    if ids.is_empty() {
        return;
    }
    STATE.with_borrow_mut(|s| {
        s.x.forward = ids;
        s.x.forward_picked.clear();
        s.x.forward_filter.clear();
    });
    let x = w.global::<X2>();
    x.set_forward_what(what.into());
    show_forward_targets(w);
    x.set_forward_open(true);
}

// ---- Voice messages ----

fn start_ticker(w: &MainWindow) {
    TICKER.with_borrow_mut(|t| {
        if t.is_some() {
            return;
        }
        let timer = slint::Timer::default();
        let weak = w.as_weak();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(50),
            move || {
                if let Some(w) = weak.upgrade() {
                    tick(&w);
                }
            },
        );
        *t = Some(timer);
    });
}

fn tick(w: &MainWindow) {
    let x = w.global::<X2>();
    let recording = RECORDER.with_borrow(|r| {
        r.as_ref()
            .map(|r| (r.elapsed_ms(), r.level(), r.at_limit()))
    });
    if let Some((ms, level, limit)) = recording {
        x.set_rec_ms(ms.min(i32::MAX as u32) as i32);
        x.set_rec_level(level);
        if limit {
            finish_recording(w, true);
        }
    }
    let playing = PLAYER.with_borrow(|p| {
        p.as_ref().map(|(k, p)| {
            (
                k.clone(),
                p.position_ms(),
                p.duration_ms,
                p.finished(),
                p.paused(),
            )
        })
    });
    let is_playing = playing.is_some();
    if let Some((key, pos, len, finished, paused)) = playing {
        x.set_play_ms(pos.min(len) as i32);
        x.set_play_progress(if len > 0 {
            pos as f32 / len as f32
        } else {
            0.0
        });
        x.set_play_paused(paused || finished);
        if finished && !paused {
            // Autoplay the next voice message of the chat (FEATURES_PLAN 4.4).
            let next = STATE.with_borrow(|s| {
                let at = s.messages.iter().position(|m| m.key == key)?;
                s.messages[at + 1..]
                    .iter()
                    .find(|m| m.attachment.as_ref().is_some_and(|a| a.voice) && !m.deleted)
                    .map(|m| m.key.clone())
            });
            stop_voice(w);
            if let Some(next) = next {
                play_voice(w, &next);
            }
        }
    }
    if recording.is_none() && !is_playing {
        TICKER.with_borrow_mut(|t| t.take());
    }
}

fn stop_voice(w: &MainWindow) {
    PLAYER.with_borrow_mut(|p| p.take());
    let x = w.global::<X2>();
    x.set_playing_key("".into());
    x.set_play_progress(0.0);
    x.set_play_ms(0);
}

fn play_voice(w: &MainWindow, key: &str) {
    let Some(m) = super::find_message(key) else {
        return;
    };
    let Some(a) = m.attachment.clone().filter(|a| a.voice) else {
        return;
    };
    stop_voice(w);
    let x = w.global::<X2>();
    x.set_playing_key(key.into());
    x.set_play_paused(true);
    let cached = STATE.with_borrow(|s| s.x.files.get(&a.attachment_id).cloned());
    match cached {
        Some(path) if path.is_file() => start_player(w, key, &path),
        _ => {
            want(&a.attachment_id);
            svc(Command::FetchAttachment {
                attachment: a,
                save_as: None,
            });
        }
    }
}

fn start_player(w: &MainWindow, key: &str, path: &std::path::Path) {
    let speed = w.global::<X2>().get_play_speed() as f32 / 100.0;
    let output = crate::app_settings_snapshot()
        .map(|s| s.output_device)
        .filter(|id| !id.is_empty());
    let started = std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|ogg| Player::start(ogg, output, speed).map_err(|e| e.to_string()));
    match started {
        Ok(p) => {
            PLAYER.with_borrow_mut(|slot| *slot = Some((key.to_owned(), p)));
            w.global::<X2>().set_play_paused(false);
            start_ticker(w);
        }
        Err(e) => {
            stop_voice(w);
            w.set_chat_notice(format!("Не удалось воспроизвести: {e}").into());
        }
    }
}

/// A file the viewer or the voice player asked for has been downloaded.
pub fn wanted_ready(w: &MainWindow, id: String, path: PathBuf) {
    STATE.with_borrow_mut(|s| {
        s.x.files.insert(id.clone(), path.clone());
    });
    let key = w.global::<X2>().get_playing_key().to_string();
    let playing_this = !key.is_empty()
        && super::find_message(&key)
            .and_then(|m| m.attachment)
            .is_some_and(|a| a.attachment_id == id);
    if playing_this && PLAYER.with_borrow(|p| p.is_none()) {
        start_player(w, &key, &path);
    }
    let viewer_this =
        STATE.with_borrow(|s| s.x.viewer.get(s.x.viewer_at).is_some_and(|v| v.0 == id));
    if viewer_this && w.global::<X2>().get_viewer_open() {
        decode_viewer(w, id, path);
    }
}

fn finish_recording(w: &MainWindow, send: bool) {
    let Some(rec) = RECORDER.with_borrow_mut(|r| r.take()) else {
        return;
    };
    let x = w.global::<X2>();
    x.set_recording(false);
    x.set_rec_locked(false);
    x.set_rec_ms(0);
    x.set_rec_level(0.0);
    if !send {
        rec.cancel();
        return;
    }
    let Some(conv) = current() else {
        rec.cancel();
        return;
    };
    let dir = STATE
        .with_borrow(|s| cache_dir(&s.script.profile))
        .map(|d| d.join("voice"));
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let note = rec.finish();
        let _ = weak.upgrade_in_event_loop(move |w| match note {
            Ok(n) if n.duration_ms < 600 => {
                w.set_chat_notice("Удерживайте 🎤, чтобы записать голосовое".into());
            }
            Ok(n) => {
                let Some(dir) = dir else { return };
                let path = dir.join(format!("{}.ogg", uuid::Uuid::new_v4()));
                let written =
                    std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, &n.ogg));
                match written {
                    Ok(()) => svc(Command::SendVoice {
                        conversation_id: conv,
                        path,
                        duration_ms: n.duration_ms,
                        waveform: n.waveform,
                    }),
                    Err(e) => w.set_chat_notice(format!("Не удалось сохранить запись: {e}").into()),
                }
            }
            Err(e) => w.set_chat_notice(format!("Запись не получилась: {e}").into()),
        });
    });
}

// ---- Photo viewer ----

fn viewer_list() -> Vec<(String, String, String, String)> {
    let (offset, now) = (local_offset_s(), now_ms());
    STATE.with_borrow(|s| {
        let mut out = Vec::new();
        for m in s.messages.iter().filter(|m| !m.deleted) {
            let list: Vec<&v1::Attachment> = if m.attachments.is_empty() {
                m.attachment.iter().collect()
            } else {
                m.attachments.iter().collect()
            };
            for a in list
                .into_iter()
                .filter(|a| a.image || a.content_type.starts_with("image/"))
            {
                out.push((
                    a.attachment_id.clone(),
                    m.key.clone(),
                    a.file_name.clone(),
                    format!(
                        "{} · {}",
                        m.author_name,
                        chat::format_time(m.created_at_ms, offset, now)
                    ),
                ));
            }
        }
        out
    })
}

fn show_viewer(w: &MainWindow) {
    let (item, at, n) = STATE.with_borrow(|s| {
        (
            s.x.viewer.get(s.x.viewer_at).cloned(),
            s.x.viewer_at,
            s.x.viewer.len(),
        )
    });
    let Some((id, _key, name, line)) = item else {
        return;
    };
    let x = w.global::<X2>();
    x.set_viewer_title(name.into());
    x.set_viewer_info(format!("{} из {n} · {line}", at + 1).into());
    // The thumbnail at once, the full picture when it arrives.
    let thumb = STATE.with_borrow(|s| s.previews.get(&id).cloned());
    x.set_viewer_ready(thumb.is_some());
    x.set_viewer_image(thumb.unwrap_or_default());
    STATE.with_borrow_mut(|s| s.x.viewer_pixels = None);
    let cached = STATE.with_borrow(|s| s.x.files.get(&id).cloned());
    match cached {
        Some(path) if path.is_file() => decode_viewer(w, id, path),
        _ => {
            if let Some(a) = super::find_attachment(&id).or_else(|| find_listed_attachment(&id)) {
                want(&id);
                svc(Command::FetchAttachment {
                    attachment: a,
                    save_as: None,
                });
            }
        }
    }
}

fn decode_viewer(w: &MainWindow, id: String, path: PathBuf) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let px = pictures::decode_fit(&path, 2560, 1600);
        let _ = weak.upgrade_in_event_loop(move |w| {
            let still =
                STATE.with_borrow(|s| s.x.viewer.get(s.x.viewer_at).is_some_and(|v| v.0 == id));
            if !still {
                return;
            }
            match px {
                Some(px) => {
                    let x = w.global::<X2>();
                    x.set_viewer_image(image(&px));
                    x.set_viewer_ready(true);
                    STATE.with_borrow_mut(|s| s.x.viewer_pixels = Some(px));
                }
                None => w
                    .global::<X2>()
                    .set_viewer_info("Не удалось открыть изображение".into()),
            }
        });
    });
}

// ---- Status ----

fn send_status(presence: i32, text: String, expires: i64) {
    let p = match presence {
        1 => v1::UserPresence::Dnd,
        2 => v1::UserPresence::Invisible,
        _ => v1::UserPresence::Online,
    };
    STATE.with_borrow_mut(|s| {
        s.x.me.presence = p as i32;
        s.x.me.status_text = text.clone();
        s.x.me.status_expires_at_ms = expires;
    });
    svc(Command::SetStatus {
        presence: p,
        text,
        expires_at_ms: expires,
    });
}

/// "Не беспокоить": the status or the schedule (checked every minute).
pub fn update_quiet() {
    let dnd = STATE.with_borrow(|s| s.x.me.presence == v1::UserPresence::Dnd as i32);
    let schedule =
        crate::app_settings_snapshot().map_or(quiet::Schedule::default(), |s| quiet::Schedule {
            enabled: s.quiet_hours,
            from_min: s.quiet_from,
            to_min: s.quiet_to,
        });
    let q = dnd || schedule.quiet_at(quiet::local_minute(local_offset_s()));
    turbo_pancake_desktop::alerts::with(|a| a.set_quiet(q));
}

// ---- Profile card ----

fn show_card(w: &MainWindow, user_id: &str, x_pos: f32, y_pos: f32) {
    let info = STATE.with_borrow(|s| {
        let me = &s.x.me;
        if user_id == me.user_id {
            return Some((me.clone(), true, true));
        }
        if let Some(f) = s.x.friends.iter().find(|f| f.user_id == user_id) {
            return Some((f.clone(), f.online && s.server_online, false));
        }
        s.conversations
            .iter()
            .flat_map(|c| c.members.iter())
            .find(|m| m.user_id == user_id)
            .map(|m| {
                (
                    v1::User {
                        user_id: m.user_id.clone(),
                        username: m.username.clone(),
                        display_name: m.display_name.clone(),
                        online: m.online,
                        avatar: m.avatar.clone(),
                        presence: m.presence,
                        status_text: m.status_text.clone(),
                        last_seen_at_ms: m.last_seen_at_ms,
                        ..Default::default()
                    },
                    m.online && s.server_online,
                    false,
                )
            })
    });
    let Some((u, online, me)) = info else {
        return;
    };
    let x = w.global::<X2>();
    let dnd = u.presence == v1::UserPresence::Dnd as i32;
    let status = if online && dnd {
        "не беспокоить".to_owned()
    } else if online {
        "в сети".to_owned()
    } else if u.last_seen_at_ms > 0 {
        chat::last_seen_text(u.last_seen_at_ms, local_offset_s(), now_ms())
    } else {
        "не в сети".to_owned()
    };
    let status = if u.status_text.is_empty() {
        status
    } else {
        format!("{status} · {}", u.status_text)
    };
    let pic = avatar(&u.avatar, false);
    x.set_card_user_id(u.user_id.as_str().into());
    x.set_card_name(u.display_name.as_str().into());
    x.set_card_username(u.username.as_str().into());
    x.set_card_status(status.into());
    x.set_card_about(u.about.as_str().into());
    x.set_card_initials(chat::initials(&u.display_name).into());
    x.set_card_avatar(chat::avatar_index(&u.user_id));
    x.set_card_has_picture(pic.is_some());
    x.set_card_picture(pic.unwrap_or_default());
    x.set_card_presence(if online { if dnd { 3 } else { 1 } } else { 2 });
    x.set_card_self(me);
    x.set_card_x(x_pos);
    x.set_card_y(y_pos);
    x.set_card_open(true);
}

// ---- Export ----

pub fn export_ready(w: &MainWindow, conv: String, messages: Vec<MessageView>) {
    let pending = STATE.with_borrow_mut(|s| s.export.take());
    let Some((want_conv, html, path)) = pending else {
        return;
    };
    if want_conv != conv {
        return;
    }
    let title = STATE.with_borrow(|s| {
        s.conversations
            .iter()
            .find(|c| c.id == conv)
            .map(|c| {
                if c.saved {
                    "Избранное".to_owned()
                } else {
                    c.title.clone()
                }
            })
            .unwrap_or_else(|| "Чат".into())
    });
    let offset = local_offset_s();
    let lines: Vec<export::Line> = messages
        .iter()
        .filter(|m| !m.deleted && m.server_sequence > 0)
        .map(|m| export::Line {
            when: chat::format_time(m.created_at_ms, offset, i64::MAX / 2),
            author: m.author_name.clone(),
            text: if m.sticker.is_empty() {
                m.body.clone()
            } else {
                "[стикер]".into()
            },
            files: m
                .attachments
                .iter()
                .chain(m.attachment.iter().filter(|_| m.attachments.is_empty()))
                .map(|a| {
                    if a.voice {
                        format!("Голосовое сообщение ({} с)", a.duration_ms / 1000)
                    } else {
                        a.file_name.clone()
                    }
                })
                .collect(),
            service: m.service.is_some(),
        })
        .collect();
    let stamp = chat::format_time(now_ms(), offset, i64::MAX / 2);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let text = if html {
            export::to_html(&title, &stamp, &lines)
        } else {
            export::to_txt(&title, &stamp, &lines)
        };
        let result = std::fs::write(&path, text);
        let _ = weak.upgrade_in_event_loop(move |w| {
            w.set_chat_notice(
                match result {
                    Ok(()) => format!(
                        "История сохранена: {} ({} сообщений)",
                        path.file_name()
                            .map(|n| n.to_string_lossy())
                            .unwrap_or_default(),
                        lines.len()
                    ),
                    Err(e) => format!("Не удалось сохранить историю: {e}"),
                }
                .into(),
            );
        });
    });
}

// ---- Wiring ----

pub fn wire(window: &MainWindow, service: &Rc<Service>) {
    let _ = service;
    let x = window.global::<X2>();
    if let Some(s) = crate::app_settings_snapshot() {
        x.set_compress_photos(s.compress_photos);
        x.set_play_speed(s.voice_speed as i32);
        x.set_quiet_hours(s.quiet_hours);
        x.set_quiet_from(quiet::hhmm(s.quiet_from).into());
        x.set_quiet_to(quiet::hhmm(s.quiet_to).into());
    }
    x.set_autostart(autostart::enabled());
    // The quiet schedule is checked once a minute (no timer work otherwise).
    QUIET_TIMER.with_borrow_mut(|t| {
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_secs(60),
            update_quiet,
        );
        *t = Some(timer);
    });
    update_quiet();
    wire_toasts(window);

    // Friends.
    x.on_load_friends(|| svc(Command::LoadFriends));
    let weak = window.as_weak();
    x.on_friends_filter(move |t| {
        STATE.with_borrow_mut(|s| s.x.friends_filter = t.to_string());
        if let Some(w) = weak.upgrade() {
            show_friends(&w);
        }
    });
    let weak = window.as_weak();
    x.on_add_friend(move |t| {
        let name = t.trim().trim_start_matches('@').to_owned();
        if name.is_empty() {
            return;
        }
        if let Some(w) = weak.upgrade() {
            w.global::<X2>()
                .set_friends_notice(format!("Добавляем @{name}…").into());
        }
        svc(Command::AddFriend { username: name });
    });
    x.on_remove_friend(|id| svc(Command::RemoveFriend { user_id: id.into() }));
    let weak = window.as_weak();
    x.on_message_user(move |id| {
        if let Some(w) = weak.upgrade() {
            open_direct(&w, &id, false);
        }
    });
    let weak = window.as_weak();
    x.on_call_user(move |id| {
        if let Some(w) = weak.upgrade() {
            open_direct(&w, &id, true);
        }
    });
    let weak = window.as_weak();
    x.on_join_voice(move |conv| {
        let Some(w) = weak.upgrade() else { return };
        let call = STATE.with_borrow(|s| {
            s.calls
                .iter()
                .find(|c| c.conversation_id == conv.as_str())
                .cloned()
        });
        if let Some(c) = call {
            w.invoke_open_conversation(conv.clone());
            svc(Command::JoinCall { call_id: c.call_id });
            w.set_voice_selected(true);
        }
    });
    let weak = window.as_weak();
    x.on_call_back(move |conv| {
        if let Some(w) = weak.upgrade() {
            call_in(&w, &conv);
        }
    });
    let weak = window.as_weak();
    x.on_open_friends(move || {
        let Some(w) = weak.upgrade() else { return };
        STATE.with_borrow_mut(|s| {
            s.current = None;
            s.messages.clear();
        });
        w.set_voice_selected(false);
        w.set_current_conversation("".into());
        w.set_messages(ModelRc::new(VecModel::<MessageRow>::default()));
        let x = w.global::<X2>();
        x.set_search_open(false);
        x.set_chat_saved(false);
        svc(Command::Open {
            conversation_id: None,
        });
        if has("friends") {
            svc(Command::LoadFriends);
        }
        show_friends(&w);
    });
    x.on_open_saved(|| svc(Command::OpenSaved));

    // Pins.
    x.on_load_pins(|| {
        if let Some(conversation_id) = current() {
            svc(Command::LoadPins { conversation_id });
        }
    });
    let weak = window.as_weak();
    x.on_jump_pin(move |id| {
        if let (Some(w), Some(conv)) = (weak.upgrade(), current()) {
            jump_to_message(&w, &conv, &id);
        }
    });
    x.on_unpin(|id| {
        if let Some(conv) = current() {
            svc(Command::Pin {
                conversation_id: conv.clone(),
                message_id: id.into(),
                pinned: false,
            });
            svc(Command::LoadPins {
                conversation_id: conv,
            });
        }
    });

    // Search.
    let weak = window.as_weak();
    x.on_chat_search(move |text| {
        let (Some(w), Some(conv)) = (weak.upgrade(), current()) else {
            return;
        };
        let (from, text) = split_author(&text, Some(&conv));
        if text.is_empty() && from.is_empty() {
            return;
        }
        w.global::<X2>().set_chat_search_status("ищем…".into());
        svc(Command::Search {
            query: SearchQuery {
                text,
                conversation_id: conv,
                from_user_id: from,
                limit: 50,
                ..Default::default()
            },
        });
    });
    let weak = window.as_weak();
    x.on_chat_search_step(move |d| {
        let Some(w) = weak.upgrade() else { return };
        let moved = STATE.with_borrow_mut(|s| {
            let n = s.x.chat_hits.len();
            if n == 0 {
                return false;
            }
            // Hits are newest first: ↑ (−1) goes to older ones.
            s.x.chat_hit = if d < 0 {
                (s.x.chat_hit + 1).min(n - 1)
            } else {
                s.x.chat_hit.saturating_sub(1)
            };
            true
        });
        if moved {
            show_chat_hit(&w);
        }
    });
    let weak = window.as_weak();
    x.on_chat_search_close(move || {
        STATE.with_borrow_mut(|s| s.x.chat_hits.clear());
        if let Some(w) = weak.upgrade() {
            let x = w.global::<X2>();
            x.set_chat_search_open(false);
            x.set_chat_search_status("".into());
        }
    });
    let weak = window.as_weak();
    x.on_run_search(move || {
        if let Some(w) = weak.upgrade() {
            run_global(&w, String::new());
        }
    });
    let weak = window.as_weak();
    x.on_search_next_page(move || {
        let cursor = STATE.with_borrow(|s| s.x.global_cursor.clone());
        if let (Some(w), false) = (weak.upgrade(), cursor.is_empty()) {
            run_global(&w, cursor);
        }
    });
    let weak = window.as_weak();
    x.on_open_hit(move |conv, message, _seq| {
        if let Some(w) = weak.upgrade() {
            w.global::<X2>().set_search_open(false);
            jump_to_message(&w, &conv, &message);
        }
    });

    // Forward.
    let weak = window.as_weak();
    x.on_forward_start(move |key| {
        let Some(w) = weak.upgrade() else { return };
        if let Some(m) = super::find_message(&key)
            && !m.message_id.is_empty()
        {
            let what = format!(
                "{}: {}",
                m.author_name,
                rich::plain(&m.body)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(60)
                    .collect::<String>()
            );
            start_forward(&w, vec![m.message_id], what);
        }
    });
    let weak = window.as_weak();
    x.on_forward_toggle(move |id| {
        STATE.with_borrow_mut(|s| {
            if !s.x.forward_picked.remove(id.as_str()) {
                s.x.forward_picked.insert(id.to_string());
            }
        });
        if let Some(w) = weak.upgrade() {
            show_forward_targets(&w);
        }
    });
    let weak = window.as_weak();
    x.on_forward_filter(move |t| {
        STATE.with_borrow_mut(|s| s.x.forward_filter = t.to_string());
        if let Some(w) = weak.upgrade() {
            show_forward_targets(&w);
        }
    });
    let weak = window.as_weak();
    x.on_forward_send(move || {
        let Some(w) = weak.upgrade() else { return };
        let (ids, picked) =
            STATE.with_borrow(|s| (s.x.forward.clone(), s.x.forward_picked.clone()));
        if picked.is_empty() {
            return;
        }
        let to_saved = picked.contains("saved");
        let convs: Vec<String> = picked.into_iter().filter(|p| p != "saved").collect();
        for id in &ids {
            if !convs.is_empty() {
                svc(Command::Forward {
                    message_id: id.clone(),
                    conversation_ids: convs.clone(),
                });
            }
            if to_saved {
                svc(Command::ForwardToSaved {
                    message_id: id.clone(),
                });
            }
        }
        w.global::<X2>().set_forward_open(false);
        clear_selection(&w);
        w.set_chat_notice(format!("Переслано сообщений: {}", ids.len()).into());
    });

    // Chats.
    x.on_mute_chat(|conv, minutes| {
        let Some(conv) = (if conv.is_empty() {
            current()
        } else {
            Some(conv.to_string())
        }) else {
            return;
        };
        let until = match minutes {
            0 => 0,
            m if m < 0 => turbo_pancake_protocol::MUTED_FOREVER,
            m => now_ms() + i64::from(m) * 60_000,
        };
        svc(Command::ChatSettings {
            conversation_id: conv,
            muted_until_ms: Some(until),
            pinned: None,
        });
    });
    x.on_pin_chat(|conv, pinned| {
        svc(Command::ChatSettings {
            conversation_id: conv.into(),
            muted_until_ms: None,
            pinned: Some(pinned),
        });
    });
    x.on_mark_read(|conv| {
        // Opening a chat marks it read; the open one is restored right after.
        svc(Command::Open {
            conversation_id: Some(conv.into()),
        });
        svc(Command::Open {
            conversation_id: current(),
        });
    });
    let weak = window.as_weak();
    x.on_chat_profile(move |conv| {
        let Some(w) = weak.upgrade() else { return };
        let conv = if conv.is_empty() {
            current()
        } else {
            Some(conv.to_string())
        };
        let Some(conv) = conv else { return };
        let info = STATE.with_borrow(|s| {
            s.conversations.iter().find(|c| c.id == conv).map(|c| {
                (
                    c.kind == v1::ConversationKind::Group,
                    c.peer_user_id.clone(),
                )
            })
        });
        match info {
            Some((false, peer)) if !peer.is_empty() => {
                let size = w.window().size();
                let scale = w.window().scale_factor();
                show_card(&w, &peer, size.width as f32 / scale / 2.0 - 150.0, 80.0);
            }
            Some(_) => {
                if current().as_deref() != Some(conv.as_str()) {
                    w.invoke_open_conversation(conv.into());
                }
                w.set_right_panel_open(true);
                w.invoke_right_panel_changed(true);
            }
            None => {}
        }
    });
    let weak = window.as_weak();
    x.on_list_confirm(move |conv, kind| {
        let Some(w) = weak.upgrade() else { return };
        let title = STATE.with_borrow(|s| {
            s.conversations
                .iter()
                .find(|c| c.id == conv.as_str())
                .map(|c| {
                    if c.saved {
                        "Избранное".to_owned()
                    } else {
                        c.title.clone()
                    }
                })
                .unwrap_or_default()
        });
        let x = w.global::<X2>();
        x.set_confirm_conv(conv);
        x.set_confirm_title(title.into());
        x.set_confirm_kind(kind);
    });
    let weak = window.as_weak();
    x.on_confirm_yes(move || {
        let Some(w) = weak.upgrade() else { return };
        let x = w.global::<X2>();
        let (conv, kind) = (
            x.get_confirm_conv().to_string(),
            x.get_confirm_kind().to_string(),
        );
        x.set_confirm_kind("".into());
        match kind.as_str() {
            "leave" => svc(Command::LeaveGroup {
                conversation_id: conv,
            }),
            "clear" | "delete" => svc(Command::ClearHistory {
                conversation_id: conv,
                hide: kind == "delete",
            }),
            _ => {}
        }
    });
    let weak = window.as_weak();
    x.on_export_chat(move |html| {
        let (Some(w), Some(conv)) = (weak.upgrade(), current()) else {
            return;
        };
        let title = w.get_chat_title().to_string();
        let Some(path) = rfd::FileDialog::new()
            .set_title("Экспорт истории")
            .set_file_name(export::file_name(&title, html))
            .add_filter(
                if html { "HTML" } else { "Текст" },
                &[if html { "html" } else { "txt" }],
            )
            .save_file()
        else {
            return;
        };
        STATE.with_borrow_mut(|s| s.export = Some((conv.clone(), html, path)));
        w.set_chat_notice("Готовим историю…".into());
        svc(Command::ExportHistory {
            conversation_id: conv,
        });
    });

    // Multi-select.
    let weak = window.as_weak();
    x.on_select_toggle(move |key, range| {
        let Some(w) = weak.upgrade() else { return };
        STATE.with_borrow_mut(|s| {
            let key = key.to_string();
            let anchor = s.x.anchor.clone();
            if range && let Some(a) = anchor {
                let keys: Vec<String> = s
                    .messages
                    .iter()
                    .filter(|m| m.service.is_none())
                    .map(|m| m.key.clone())
                    .collect();
                if let (Some(i), Some(j)) = (
                    keys.iter().position(|k| *k == a),
                    keys.iter().position(|k| *k == key),
                ) {
                    for k in &keys[i.min(j)..=i.max(j)] {
                        if !s.x.selected.contains(k) {
                            s.x.selected.push(k.clone());
                        }
                    }
                }
            } else if let Some(p) = s.x.selected.iter().position(|k| *k == key) {
                s.x.selected.remove(p);
            } else {
                s.x.selected.push(key.clone());
            }
            s.x.anchor = Some(key);
        });
        show_selection(&w);
    });
    let weak = window.as_weak();
    x.on_selection_forward(move || {
        let Some(w) = weak.upgrade() else { return };
        let ids: Vec<String> = selected_messages()
            .into_iter()
            .filter(|m| !m.message_id.is_empty() && !m.deleted)
            .map(|m| m.message_id)
            .collect();
        let n = ids.len();
        start_forward(&w, ids, format!("Сообщений: {n}"));
    });
    let weak = window.as_weak();
    x.on_selection_copy(move || {
        let Some(w) = weak.upgrade() else { return };
        let (offset, now) = (local_offset_s(), now_ms());
        let text = selected_messages()
            .iter()
            .filter(|m| !m.deleted)
            .map(|m| {
                format!(
                    "{}, {}:\n{}",
                    m.author_name,
                    chat::format_time(m.created_at_ms, offset, now),
                    m.body
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        super::copy_text(&w, &text);
        clear_selection(&w);
    });
    let weak = window.as_weak();
    x.on_copy_text(move |text| {
        if let Some(w) = weak.upgrade() {
            super::copy_text(&w, &text);
        }
    });
    let weak = window.as_weak();
    x.on_selection_delete(move |for_all| {
        let (Some(w), Some(conv)) = (weak.upgrade(), current()) else {
            return;
        };
        let list = selected_messages();
        if for_all {
            for m in list.iter().filter(|m| m.mine && !m.message_id.is_empty()) {
                svc(Command::Delete {
                    conversation_id: conv.clone(),
                    message_id: m.message_id.clone(),
                });
            }
        } else {
            let ids: Vec<String> = list
                .iter()
                .filter(|m| !m.message_id.is_empty())
                .map(|m| m.message_id.clone())
                .collect();
            if !ids.is_empty() {
                svc(Command::Hide {
                    conversation_id: conv,
                    message_ids: ids,
                });
            }
        }
        clear_selection(&w);
    });
    let weak = window.as_weak();
    x.on_selection_cancel(move || {
        if let Some(w) = weak.upgrade() {
            clear_selection(&w);
        }
    });

    // Composer: mentions, formatting keys, links and spoilers.
    let weak = window.as_weak();
    x.on_composer_edited(move |text, cursor| {
        let Some(w) = weak.upgrade() else { return };
        let x = w.global::<X2>();
        let found = rich::mention_at(&text, usize::try_from(cursor).unwrap_or(0));
        let rows: Vec<MentionItem> = match (&found, x.get_can_mentions()) {
            (Some((_, word)), true) => STATE.with_borrow(|s| {
                let Some(c) = s
                    .current
                    .as_ref()
                    .and_then(|id| s.conversations.iter().find(|c| &c.id == id))
                    .filter(|c| c.kind == v1::ConversationKind::Group)
                else {
                    return Vec::new();
                };
                let w = word.to_lowercase();
                let mut rows: Vec<MentionItem> = c
                    .members
                    .iter()
                    .filter(|m| m.user_id != s.user_id)
                    .filter(|m| {
                        m.username.to_lowercase().starts_with(&w)
                            || m.display_name.to_lowercase().starts_with(&w)
                    })
                    .take(5)
                    .map(|m| {
                        let pic = s.x.avatars.get(&(m.avatar.clone(), false)).cloned();
                        MentionItem {
                            username: m.username.clone().into(),
                            name: m.display_name.clone().into(),
                            initials: chat::initials(&m.display_name).into(),
                            avatar: chat::avatar_index(&m.user_id),
                            has_picture: pic.is_some(),
                            picture: pic.unwrap_or_default(),
                        }
                    })
                    .collect();
                if "все".starts_with(&w) || "all".starts_with(&w) {
                    rows.push(MentionItem {
                        username: "все".into(),
                        name: "Все участники".into(),
                        initials: "@".into(),
                        ..Default::default()
                    });
                }
                rows
            }),
            _ => Vec::new(),
        };
        STATE.with_borrow_mut(|s| {
            s.x.mention_at = found
                .as_ref()
                .map(|(start, _)| (*start, usize::try_from(cursor).unwrap_or(0)));
        });
        x.set_mention_index(0);
        x.set_mentions(ModelRc::new(VecModel::from(rows)));
    });
    let weak = window.as_weak();
    x.on_mention_pick(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let x = w.global::<X2>();
        let Some(item) = usize::try_from(i)
            .ok()
            .and_then(|i| x.get_mentions().row_data(i))
        else {
            return;
        };
        let Some((start, cursor)) = STATE.with_borrow(|s| s.x.mention_at) else {
            return;
        };
        let text = w.get_compose_text().to_string();
        if start > text.len()
            || cursor > text.len()
            || start > cursor
            || !text.is_char_boundary(cursor)
        {
            return;
        }
        let insert = format!("@{} ", item.username);
        let new = format!("{}{}{}", &text[..start], insert, &text[cursor..]);
        w.set_compose_text(new.as_str().into());
        w.invoke_draft_changed(new.into());
        x.set_mentions(ModelRc::default());
        x.set_cursor_request((start + insert.len()) as i32);
        x.set_cursor_tick(x.get_cursor_tick().wrapping_add(1));
    });
    let weak = window.as_weak();
    x.on_format_wrap(move |text, a, c, mark| {
        let Some(w) = weak.upgrade() else { return };
        let (new, cursor) = rich::wrap_selection(
            &text,
            usize::try_from(a).unwrap_or(0),
            usize::try_from(c).unwrap_or(0),
            &mark,
        );
        w.set_compose_text(new.as_str().into());
        w.invoke_draft_changed(new.into());
        let x = w.global::<X2>();
        x.set_cursor_request(cursor as i32);
        x.set_cursor_tick(x.get_cursor_tick().wrapping_add(1));
    });
    let weak = window.as_weak();
    x.on_styled_link(move |key, url| {
        let Some(w) = weak.upgrade() else { return };
        if url == rich::SPOILER_LINK {
            STATE.with_borrow_mut(|s| {
                if !s.x.revealed.remove(key.as_str()) {
                    s.x.revealed.insert(key.to_string());
                }
            });
            refresh_rows(&w);
        } else {
            open_link(&url);
        }
    });

    // Photo viewer.
    let weak = window.as_weak();
    x.on_open_viewer(move |id| {
        let Some(w) = weak.upgrade() else { return };
        let list = viewer_list();
        let at = list.iter().position(|v| v.0 == id.as_str());
        let (list, at) = match at {
            Some(at) => (list, at),
            // A picture of the right panel outside the loaded part of the chat.
            None => match find_listed_attachment(&id) {
                Some(a) => (
                    vec![(
                        a.attachment_id.clone(),
                        String::new(),
                        a.file_name.clone(),
                        String::new(),
                    )],
                    0,
                ),
                None => return,
            },
        };
        STATE.with_borrow_mut(|s| {
            s.x.viewer = list;
            s.x.viewer_at = at;
        });
        w.global::<X2>().set_viewer_open(true);
        show_viewer(&w);
    });
    let weak = window.as_weak();
    x.on_viewer_step(move |d| {
        let Some(w) = weak.upgrade() else { return };
        let moved = STATE.with_borrow_mut(|s| {
            let n = s.x.viewer.len() as i32;
            let next = s.x.viewer_at as i32 + d;
            if n == 0 || next < 0 || next >= n {
                return false;
            }
            s.x.viewer_at = next as usize;
            true
        });
        if moved {
            show_viewer(&w);
        }
    });
    let weak = window.as_weak();
    x.on_viewer_save(move || {
        let id = STATE.with_borrow(|s| s.x.viewer.get(s.x.viewer_at).map(|v| v.0.clone()));
        if let Some(a) =
            id.and_then(|id| super::find_attachment(&id).or_else(|| find_listed_attachment(&id)))
        {
            let target = download_target(&a.file_name);
            svc(Command::FetchAttachment {
                attachment: a,
                save_as: Some(target),
            });
            if let Some(w) = weak.upgrade() {
                w.global::<X2>()
                    .set_viewer_info("Сохраняем в «Загрузки»…".into());
            }
        }
    });
    let weak = window.as_weak();
    x.on_viewer_copy(move || {
        let Some(w) = weak.upgrade() else { return };
        let px = STATE.with_borrow(|s| s.x.viewer_pixels.clone());
        let ok = px.is_some_and(|(width, height, bytes)| {
            arboard::Clipboard::new()
                .and_then(|mut c| {
                    c.set_image(arboard::ImageData {
                        width: width as usize,
                        height: height as usize,
                        bytes: bytes.into(),
                    })
                })
                .is_ok()
        });
        w.global::<X2>().set_viewer_info(
            if ok {
                "Скопировано в буфер обмена"
            } else {
                "Подождите, пока фото загрузится"
            }
            .into(),
        );
    });
    let weak = window.as_weak();
    x.on_viewer_forward(move || {
        let Some(w) = weak.upgrade() else { return };
        let key = STATE.with_borrow(|s| s.x.viewer.get(s.x.viewer_at).map(|v| v.1.clone()));
        w.global::<X2>().set_viewer_open(false);
        if let Some(key) = key.filter(|k| !k.is_empty()) {
            w.global::<X2>().invoke_forward_start(key.into());
        }
    });
    let weak = window.as_weak();
    x.on_viewer_show_in_chat(move || {
        let Some(w) = weak.upgrade() else { return };
        let key = STATE.with_borrow(|s| s.x.viewer.get(s.x.viewer_at).map(|v| v.1.clone()));
        w.global::<X2>().set_viewer_open(false);
        if let Some(key) = key.filter(|k| !k.is_empty()) {
            jump_to(&w, &key);
        }
    });
    let weak = window.as_weak();
    x.on_viewer_close(move || {
        if let Some(w) = weak.upgrade() {
            let x = w.global::<X2>();
            x.set_viewer_open(false);
            x.set_viewer_image(slint::Image::default());
            STATE.with_borrow_mut(|s| s.x.viewer_pixels = None);
        }
    });

    // Voice messages.
    let weak = window.as_weak();
    x.on_rec_start(move || {
        let Some(w) = weak.upgrade() else { return };
        if RECORDER.with_borrow(|r| r.is_some()) || current().is_none() {
            return;
        }
        stop_voice(&w);
        let input = crate::app_settings_snapshot()
            .map(|s| s.input_device)
            .filter(|id| !id.is_empty());
        match Recorder::start(input) {
            Ok(r) => {
                RECORDER.with_borrow_mut(|slot| *slot = Some(r));
                let x = w.global::<X2>();
                x.set_recording(true);
                x.set_rec_locked(false);
                x.set_rec_ms(0);
                start_ticker(&w);
            }
            Err(e) => w.set_chat_notice(format!("Микрофон недоступен: {e}").into()),
        }
    });
    let weak = window.as_weak();
    x.on_rec_finish(move |send| {
        if let Some(w) = weak.upgrade() {
            finish_recording(&w, send);
        }
    });
    let weak = window.as_weak();
    x.on_rec_lock(move || {
        if let Some(w) = weak.upgrade() {
            w.global::<X2>().set_rec_locked(true);
        }
    });
    let weak = window.as_weak();
    x.on_voice_toggle(move |key| {
        let Some(w) = weak.upgrade() else { return };
        let same = PLAYER.with_borrow(|p| {
            p.as_ref()
                .filter(|(k, _)| k.as_str() == key.as_str())
                .map(|(_, p)| {
                    if p.finished() {
                        p.seek_ms(0);
                        p.set_paused(false);
                    } else {
                        p.set_paused(!p.paused());
                    }
                })
        });
        if same.is_some() {
            start_ticker(&w);
            return;
        }
        play_voice(&w, &key);
    });
    let weak = window.as_weak();
    x.on_voice_speed(move || {
        let Some(w) = weak.upgrade() else { return };
        let x = w.global::<X2>();
        let next = match x.get_play_speed() {
            100 => 150,
            150 => 200,
            _ => 100,
        };
        x.set_play_speed(next);
        PLAYER.with_borrow(|p| {
            if let Some((_, p)) = p {
                p.set_speed(next as f32 / 100.0);
            }
        });
        crate::app_setting(move |s| s.voice_speed = next as u32);
    });
    x.on_voice_seek(|key, frac| {
        PLAYER.with_borrow(|p| {
            if let Some((k, p)) = p
                && k.as_str() == key.as_str()
            {
                p.seek_ms((frac.clamp(0.0, 1.0) * p.duration_ms as f32) as u32);
                p.set_paused(false);
            }
        });
    });
    x.on_compress_changed(|on| crate::app_setting(move |s| s.compress_photos = on));

    // Profile card.
    let weak = window.as_weak();
    x.on_show_profile(move |id, x_pos, y_pos| {
        if let Some(w) = weak.upgrade()
            && !id.is_empty()
        {
            show_card(&w, &id, x_pos, y_pos);
        }
    });
    let weak = window.as_weak();
    x.on_card_message(move || {
        if let Some(w) = weak.upgrade() {
            let id = w.global::<X2>().get_card_user_id().to_string();
            open_direct(&w, &id, false);
        }
    });
    let weak = window.as_weak();
    x.on_card_call(move || {
        if let Some(w) = weak.upgrade() {
            let id = w.global::<X2>().get_card_user_id().to_string();
            open_direct(&w, &id, true);
        }
    });

    // Status, about, privacy.
    let weak = window.as_weak();
    x.on_set_presence(move |p| {
        let (text, expires) =
            STATE.with_borrow(|s| (s.x.me.status_text.clone(), s.x.me.status_expires_at_ms));
        send_status(p, text, expires);
        if let Some(w) = weak.upgrade() {
            show_self(&w);
        }
    });
    let weak = window.as_weak();
    x.on_set_status_text(move |text, expiry| {
        let now = now_ms();
        let expires = match expiry {
            1 => now + 3_600_000,
            2 => now + 4 * 3_600_000,
            3 => {
                let offset = i64::from(local_offset_s()) * 1000;
                let day = 86_400_000;
                ((now + offset) / day + 1) * day - offset
            }
            _ => 0,
        };
        let presence = STATE.with_borrow(|s| match v1::UserPresence::try_from(s.x.me.presence) {
            Ok(v1::UserPresence::Dnd) => 1,
            Ok(v1::UserPresence::Invisible) => 2,
            _ => 0,
        });
        let text: String = text
            .trim()
            .chars()
            .take(turbo_pancake_protocol::MAX_STATUS_TEXT_CHARS)
            .collect();
        send_status(presence, text, if expiry == 0 { 0 } else { expires });
        if let Some(w) = weak.upgrade() {
            show_self(&w);
        }
    });
    let weak = window.as_weak();
    x.on_set_about(move |about| {
        let about: String = about
            .chars()
            .take(turbo_pancake_protocol::MAX_ABOUT_CHARS)
            .collect();
        STATE.with_borrow_mut(|s| s.x.me.about = about.clone());
        svc(Command::SetAbout { about });
        if let Some(w) = weak.upgrade() {
            show_self(&w);
        }
    });
    x.on_set_last_seen_hidden(|hidden| svc(Command::SetLastSeenHidden { hidden }));

    // Avatar crop.
    let weak = window.as_weak();
    x.on_pick_avatar(move |group| {
        let Some(w) = weak.upgrade() else { return };
        let Some(path) = rfd::FileDialog::new()
            .set_title(if group {
                "Аватар группы"
            } else {
                "Ваш аватар"
            })
            .add_filter("Изображения", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
            .pick_file()
        else {
            return;
        };
        STATE.with_borrow_mut(|s| s.x.crop_source = Some(path.clone()));
        let weak = w.as_weak();
        std::thread::spawn(move || {
            let px = pictures::decode_fit(&path, 900, 900);
            let _ = weak.upgrade_in_event_loop(move |w| {
                let x = w.global::<X2>();
                match px {
                    Some(px) => {
                        let (pw, ph) = (px.0 as f32, px.1 as f32);
                        let short = pw.min(ph);
                        x.set_crop_side(1.0);
                        x.set_crop_left((pw - short) / 2.0 / pw);
                        x.set_crop_top((ph - short) / 2.0 / ph);
                        x.set_crop_image(image(&px));
                        x.set_crop_group(group);
                        x.set_crop_open(true);
                    }
                    None => w.set_account_notice("Не удалось открыть изображение".into()),
                }
            });
        });
    });
    let weak = window.as_weak();
    x.on_crop_apply(move || {
        let Some(w) = weak.upgrade() else { return };
        let x = w.global::<X2>();
        let crop = pictures::Crop {
            left: x.get_crop_left(),
            top: x.get_crop_top(),
            side: x.get_crop_side(),
        };
        let group = x.get_crop_group();
        x.set_crop_open(false);
        x.set_crop_image(slint::Image::default());
        let (source, dir, conv) = STATE.with_borrow(|s| {
            (
                s.x.crop_source.clone(),
                cache_dir(&s.script.profile).map(|d| d.join("avatar-upload")),
                s.current.clone(),
            )
        });
        let (Some(source), Some(dir)) = (source, dir) else {
            return;
        };
        let weak = w.as_weak();
        std::thread::spawn(move || {
            let out = dir.join(format!("{}.png", uuid::Uuid::new_v4()));
            let result = pictures::crop_avatar(&source, crop, &out);
            let _ = weak.upgrade_in_event_loop(move |w| match result {
                Ok(()) => {
                    if group {
                        if let Some(conversation_id) = conv {
                            svc(Command::SetGroupAvatar {
                                conversation_id,
                                path: Some(out),
                            });
                        }
                    } else {
                        svc(Command::SetAvatar { path: Some(out) });
                    }
                    w.set_account_notice("Аватар загружается…".into());
                }
                Err(e) => {
                    w.set_account_notice(format!("Не удалось подготовить аватар: {e}").into())
                }
            });
        });
    });
    let weak = window.as_weak();
    x.on_crop_cancel(move || {
        if let Some(w) = weak.upgrade() {
            let x = w.global::<X2>();
            x.set_crop_open(false);
            x.set_crop_image(slint::Image::default());
        }
    });
    x.on_remove_avatar(|group| {
        if group {
            if let Some(conversation_id) = current() {
                svc(Command::SetGroupAvatar {
                    conversation_id,
                    path: None,
                });
            }
        } else {
            svc(Command::SetAvatar { path: None });
        }
    });

    // Windows (phase 6).
    let weak = window.as_weak();
    x.on_autostart_changed(move |on| {
        let result = autostart::set(on);
        if let Some(w) = weak.upgrade() {
            w.global::<X2>().set_autostart(autostart::enabled());
            if let Err(e) = result {
                w.set_account_notice(format!("Автозапуск не изменён: {e}").into());
            }
        }
    });
    let weak = window.as_weak();
    x.on_quiet_changed(move |on, from, to| {
        let Some(w) = weak.upgrade() else { return };
        let x = w.global::<X2>();
        let (Some(f), Some(t)) = (quiet::parse_hhmm(&from), quiet::parse_hhmm(&to)) else {
            w.set_account_notice("Время в виде 23:00".into());
            return;
        };
        x.set_quiet_hours(on);
        x.set_quiet_from(quiet::hhmm(f).into());
        x.set_quiet_to(quiet::hhmm(t).into());
        crate::app_setting(move |s| {
            s.quiet_hours = on;
            s.quiet_from = f;
            s.quiet_to = t;
        });
        let weak = w.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
            update_quiet();
            if let Some(w) = weak.upgrade() {
                w.set_account_notice("Сохранено".into());
            }
        });
    });
}

/// Clicks on Windows notifications (FEATURES_PLAN 6.1): reply, mark read, accept,
/// decline, open.
fn wire_toasts(window: &MainWindow) {
    let weak = window.as_weak();
    toast::set_handler(move |action| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            let target =
                |tag: u64| turbo_pancake_desktop::alerts::get().and_then(|a| a.target(tag));
            use turbo_pancake_desktop::alerts::Target;
            match action {
                toast::ToastAction::Open(tag) => {
                    crate::bring_to_front(&w);
                    match target(tag) {
                        Some(Target::Conversation(c)) => w.invoke_open_conversation(c.into()),
                        Some(Target::Call(_)) => {}
                        None => {}
                    }
                }
                toast::ToastAction::Reply(tag, text) => {
                    if let Some(Target::Conversation(c)) = target(tag) {
                        svc(Command::Send {
                            conversation_id: c.clone(),
                            body: text,
                            reply_to_id: String::new(),
                        });
                        svc(Command::Open {
                            conversation_id: Some(c),
                        });
                        svc(Command::Open {
                            conversation_id: current(),
                        });
                    }
                }
                toast::ToastAction::MarkRead(tag) => {
                    if let Some(Target::Conversation(c)) = target(tag) {
                        svc(Command::Open {
                            conversation_id: Some(c),
                        });
                        svc(Command::Open {
                            conversation_id: current(),
                        });
                    }
                }
                toast::ToastAction::Accept(_) => {
                    crate::bring_to_front(&w);
                    w.invoke_accept_call();
                    let weak = w.as_weak();
                    slint::Timer::single_shot(std::time::Duration::from_millis(700), move || {
                        if let Some(w) = weak.upgrade() {
                            w.invoke_open_voice();
                        }
                    });
                }
                toast::ToastAction::Decline(_) => w.invoke_decline_call(),
            }
        });
    });
}

/// Photos chosen for sending: lighter copies when "Сжать фото" is on.
pub fn prepare_photos(paths: Vec<PathBuf>, compress: bool, profile: &str) -> Vec<PathBuf> {
    if !compress {
        return paths;
    }
    let dir = cache_dir(profile).map(|d| d.join("outgoing"));
    paths
        .into_iter()
        .map(|p| {
            dir.as_ref()
                .and_then(|d| {
                    pictures::compress_photo(&p, &d.join(uuid::Uuid::new_v4().to_string()))
                })
                .unwrap_or(p)
        })
        .collect()
}
