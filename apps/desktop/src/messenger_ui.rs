//! Wires the messenger service (crates/messenger-client) to the main window: commands
//! from Slint callbacks, views back into models through the event loop. The service
//! thread never touches the UI and the UI never waits on the network.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use turbo_pancake_desktop::alerts::{self, IncomingCall, MessageAlert};
use turbo_pancake_desktop::chat::{self, Compose};
use turbo_pancake_desktop::credentials;
use turbo_pancake_desktop::session::{Command as MediaCommand, CommandSender};
use turbo_pancake_messenger_client::{
    Command, ConversationView, IncomingMessage, MessageView, ServerInfo, Service, ServiceConfig,
    Status, Update,
};
use turbo_pancake_protocol::v1;

use crate::{
    BlockedRow, ConversationRow, EmojiCell, EmojiSection, FriendPick, GroupMemberRow,
    IncomingWindow, MainWindow, MediaItem, MessageRow, ReactionChip, SessionRow, StickerItem,
};
use turbo_pancake_desktop::{emoji, emoji_render, float_window, rich, stickers};

mod x2;
pub(crate) mod x3;
pub(crate) mod x35;

/// Scripted use for trials without input (`--login`, `--chat-with`, `--send`).
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub profile: String,
    pub login: Option<String>,
    pub register: bool,
    pub chat_with: Option<String>,
    pub send: Vec<String>,
    /// Block the `chat_with` user once the conversation is open.
    pub block: bool,
    pub chat_log: bool,
    pub group_title: Option<String>,
    pub group_members: Vec<String>,
    pub open_group: Option<String>,
    pub call: bool,
    pub auto_join: bool,
    pub auto_decline: bool,
    pub leave_after_ms: Option<u64>,
    pub call_cycles: u32,
    pub repeat_call: bool,
    pub trial_switch: bool,
    /// `--trial-input`: unsent text typed once the scripted conversation is open.
    pub trial_input: Option<String>,
    pub send_file: Option<PathBuf>,
}

#[derive(Default)]
struct UiState {
    user_id: String,
    calls: Vec<v1::ConversationCall>,
    participation: Option<v1::CallParticipation>,
    incoming: Option<String>,
    media_seen: bool,
    repeat_on_media_stop: bool,
    script: Script,
    current: Option<String>,
    compose: Compose,
    conversations: Vec<ConversationView>,
    messages: Vec<MessageView>,
    signed_in: bool,
    /// `--send` texts waiting for the first opened conversation.
    queued_sends: Vec<String>,
    queued_block: bool,
    chat_log: bool,
    /// The server link is up: peers' presence is current only then (offline, the
    /// cached "в сети" would be a stale claim, spec §8).
    server_online: bool,
    previews: HashMap<String, slint::Image>,
    preview_order: VecDeque<String>,
    preview_requested: HashSet<String>,
    history_known: HashSet<String>,
    /// The open chat's read position when it was opened: the "НОВОЕ" line goes above
    /// the first newer message from someone else (None: nothing was unread).
    read_before: Option<i64>,
    /// What the server can do (`None` until the first connect answered).
    server: Option<ServerInfo>,
    /// Server HTTP base URL (for helpful connection/TLS error hints on sign-in).
    server_http: String,
    /// The sidebar search text (filters the list).
    search: String,
    // ---- FEATURES_PLAN phase 1, mockup ----
    /// The file waiting for "Отправить" in the attachment preview.
    pending_file: Option<PathBuf>,
    /// The scripted file (trials) is sent at once, without the preview.
    script_file_direct: bool,
    /// The chat was just opened: show it at its "НОВОЕ" line once the rows arrive.
    jump_new_pending: bool,
    /// "Новая группа": friends (username, name, picked).
    picks: Vec<(String, String, bool)>,
    /// The incoming call shown in the card: (call id, conversation id).
    card: Option<(String, String)>,
    /// The files waiting in the attachment preview after the first one (album).
    pending_more: Vec<PathBuf>,
    /// History export waiting for the cache: (conversation, html, target file).
    export: Option<(String, bool, PathBuf)>,
    /// 2.x full interface.
    x: x2::X2State,
}

thread_local! {
    static STATE: RefCell<UiState> = RefCell::new(UiState::default());
    /// Colour emoji pictures (panel, emoji-only messages), made on first use.
    static EMOJI_IMAGES: RefCell<HashMap<(String, u32), Option<slint::Image>>> = RefCell::new(HashMap::new());
    /// Frames of the animated stickers on screen (dropped a few seconds after the last use).
    static ANIMATIONS: RefCell<Animations> = RefCell::new(Animations::default());
    static ANIMATION_SWEEP: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// The incoming call card's own window, created on the first call.
    static CARD: RefCell<Option<IncomingWindow>> = const { RefCell::new(None) };
    /// Decoded sticker pictures for the feed (bounded: a few dozen at 160 px).
    static STICKER_IMAGES: RefCell<StickerCache> = RefCell::new(StickerCache::default());
}

/// (sticker id, size) → picture, with the insertion order for eviction.
type StickerCache = (
    HashMap<(String, u32), slint::Image>,
    VecDeque<(String, u32)>,
);

/// A sticker picture scaled to `max` px, decoded once and kept in a small cache.
fn sticker_image(id: &str, max: u32) -> Option<slint::Image> {
    let key = (id.to_owned(), max);
    if let Some(img) = STICKER_IMAGES.with_borrow(|c| c.0.get(&key).cloned()) {
        return Some(img);
    }
    let (w, h, px) = stickers::decode(&stickers::find(id)?, max)?;
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px, w, h);
    let img = slint::Image::from_rgba8(buffer);
    STICKER_IMAGES.with_borrow_mut(|(map, order)| {
        map.insert(key.clone(), img.clone());
        order.push_back(key);
        while order.len() > 48 {
            if let Some(old) = order.pop_front() {
                map.remove(&old);
            }
        }
    });
    Some(img)
}

/// The sticker panel's model for `query` (thumbnails decoded only while it is open).
fn sticker_items(query: &str) -> ModelRc<StickerItem> {
    let items: Vec<StickerItem> = stickers::offered(query)
        .into_iter()
        .filter_map(|s| {
            let img = sticker_image(s.id.as_ref(), 72)?;
            Some(StickerItem {
                id: s.id.as_ref().into(),
                image: img,
            })
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

pub struct Messenger {
    service: Rc<Service>,
}

fn local_offset_s() -> i32 {
    time::UtcOffset::current_local_offset()
        .map(|o| o.whole_seconds())
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn cache_dir(profile: &str) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("HOME"))?;
    Some(
        std::path::PathBuf::from(base)
            .join("turbo-pancake")
            .join("cache")
            .join(profile),
    )
}

pub fn start(
    window: &MainWindow,
    server: &str,
    script: Script,
    tls: turbo_pancake_messenger_client::api::TlsConfig,
    media: Option<CommandSender>,
) -> Messenger {
    let http = chat::http_base(server);
    window.set_server_label(chat::server_label(&http).into());
    let target = credentials::target(&http, &script.profile);
    STATE.with_borrow_mut(|s| {
        s.server_http = http.clone();
        s.queued_sends = script.send.clone();
        s.queued_block = script.block;
        s.chat_log = script.chat_log;
        s.script = script.clone();
    });

    let weak = window.as_weak();
    let cred_target = target.clone();
    let media_out = media.clone();
    let service = Rc::new(Service::start(
        ServiceConfig {
            server: http,
            device_name: device_name(),
            client_version: format!(
                "turbo-pancake-desktop/{} ({})",
                turbo_pancake_desktop::updater::build_version(),
                std::env::consts::OS
            ),
            cache_dir: cache_dir(&script.profile),
            view_limit: 50,
            tls: Some(tls),
        },
        move |u| {
            if let Update::AttachmentReady { id, path } = &u {
                // The viewer and the voice player get their files; the feed gets
                // thumbnails.
                if x2::take_wanted(id) {
                    let (id, path) = (id.clone(), path.clone());
                    let _ = weak.upgrade_in_event_loop(move |w| x2::wanted_ready(&w, id, path));
                } else {
                    queue_thumbnail(weak.clone(), id.clone(), path.clone());
                }
                return;
            }
            if let Update::ThumbnailReady { id, path } = &u {
                queue_thumbnail(weak.clone(), id.clone(), path.clone());
                return;
            }
            if let Update::Downloaded { id, path, image } = &u
                && *image
            {
                queue_thumbnail(weak.clone(), id.clone(), path.clone());
            }
            // Secrets are stored here, on the service thread, never passed to the UI.
            match &u {
                Update::SignedIn { user, token } => {
                    if let Err(e) = credentials::save(&cred_target, token, user) {
                        eprintln!("could not store the session: {e}");
                    }
                }
                Update::SignedOut { .. } => credentials::delete(&cred_target),
                _ => {}
            }
            if let Some(media) = &media_out {
                match &u {
                    Update::CallReady {
                        participation,
                        token,
                    }
                    | Update::EchoReady {
                        participation,
                        token,
                    } => {
                        media.send(MediaCommand::JoinConversation {
                            token: token.clone(),
                            participation: participation.clone(),
                        });
                    }
                    Update::SignedOut { .. } => {
                        media.send(MediaCommand::SignOut);
                    }
                    _ => {}
                }
            }
            let u = match u {
                Update::SignedIn { user, .. } => Update::SignedIn {
                    user,
                    token: String::new(),
                },
                Update::CallReady { participation, .. } => Update::CallReady {
                    participation,
                    token: String::new(),
                },
                Update::EchoReady { participation, .. } => Update::EchoReady {
                    participation,
                    token: String::new(),
                },
                other => other,
            };
            let media = media_out.clone();
            let _ = weak.upgrade_in_event_loop(move |w| apply(&w, u, media.as_ref()));
        },
    ));

    wire(window, &service, media);

    // Start: scripted sign-in, else the stored session (works offline from the cache).
    if let Some(name) = &script.login {
        let password = std::env::var("TURBO_PANCAKE_PASSWORD").unwrap_or_default();
        window.set_auth_busy(true);
        service.send(if script.register {
            Command::Register {
                username: name.clone(),
                password,
                display_name: String::new(),
            }
        } else {
            Command::Login {
                username: name.clone(),
                password,
            }
        });
    } else if let Some((token, user)) = credentials::load(&target) {
        window.set_user_name(user.display_name.as_str().into());
        window.set_user_initials(chat::initials(&user.display_name).into());
        window.set_user_avatar(chat::avatar_index(&user.user_id));
        service.send(Command::Resume { token, user });
    }
    if let Some(peer) = script.chat_with {
        service.send(Command::StartDirect { username: peer });
    }
    Messenger { service }
}

impl Messenger {
    pub fn stop(self) {
        // The card's window and the decoded pictures go before the event loop is gone.
        CARD.with_borrow_mut(|c| {
            if let Some(card) = c.take() {
                let _ = card.hide();
            }
        });
        ANIMATIONS.with_borrow_mut(|a| a.map.clear());
        drop(self.service);
    }
}

fn device_name() -> String {
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();
    let os = std::env::consts::OS;
    let s = if host.is_empty() {
        format!("desktop ({os})")
    } else {
        format!("{host} ({os})")
    };
    s.chars()
        .take(turbo_pancake_protocol::MAX_DEVICE_NAME_CHARS)
        .collect()
}

/// Looks up the stable account `user_id` for a signaling `peer_id` in the active call.
pub fn user_id_for_peer(peer_id: &str) -> Option<String> {
    STATE.with_borrow(|s| {
        let call_id = s.participation.as_ref()?.call.as_ref()?.call_id.as_str();
        s.calls
            .iter()
            .find(|c| c.call_id == call_id)
            .or_else(|| s.participation.as_ref()?.call.as_ref())
            .and_then(|c| c.participants.iter().find(|p| p.peer_id == peer_id))
            .map(|p| p.user_id.clone())
            .filter(|id| !id.is_empty())
    })
}

/// Looks up the loaded avatar picture for a signaling `peer_id` in the active call.
pub fn picture_for_peer(peer_id: &str) -> Option<slint::Image> {
    let hash = STATE.with_borrow(|s| {
        let call_id = s.participation.as_ref()?.call.as_ref()?.call_id.as_str();
        let call = s
            .calls
            .iter()
            .find(|c| c.call_id == call_id)
            .or_else(|| s.participation.as_ref()?.call.as_ref())?;
        let user_id = call
            .participants
            .iter()
            .find(|p| p.peer_id == peer_id)
            .map(|p| p.user_id.as_str())?;
        s.conversations
            .iter()
            .find_map(|c| c.members.iter().find(|m| m.user_id == user_id))
            .map(|m| m.avatar.clone())
            .filter(|h| !h.is_empty())
    })?;
    x2::avatar(&hash, false)
}

/// Pushes the active call's `peer_id -> user_id` mapping to the media session so saved
/// per-user playback volumes apply automatically when peers join or reconnect.
fn sync_peer_users(media: Option<&CommandSender>) {
    let Some(media) = media else { return };
    let pairs: Vec<(String, String)> = STATE.with_borrow(|s| {
        let Some(call_id) = s
            .participation
            .as_ref()
            .and_then(|p| p.call.as_ref())
            .map(|c| c.call_id.as_str())
        else {
            return Vec::new();
        };
        s.calls
            .iter()
            .find(|c| c.call_id == call_id)
            .or_else(|| s.participation.as_ref().and_then(|p| p.call.as_ref()))
            .map(|c| {
                c.participants
                    .iter()
                    .filter(|p| !p.peer_id.is_empty() && !p.user_id.is_empty())
                    .map(|p| (p.peer_id.clone(), p.user_id.clone()))
                    .collect()
            })
            .unwrap_or_default()
    });
    if !pairs.is_empty() {
        media.send(MediaCommand::SetPeerUsers(pairs));
    }
}

fn wire(window: &MainWindow, service: &Rc<Service>, media: Option<CommandSender>) {
    x3::wire(window, service, media.clone());
    x35::wire(window, media.clone());
    let s = service.clone();
    window.on_create_group(move |title, users| {
        s.send(Command::CreateGroup {
            title: title.to_string(),
            usernames: users
                .split([',', ';', ' ', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        })
    });
    let s = service.clone();
    window.on_rename_group(move |title| {
        if let Some(id) = current() {
            s.send(Command::RenameGroup {
                conversation_id: id,
                title: title.to_string(),
            });
        }
    });
    let s = service.clone();
    window.on_add_group_member(move |username| {
        if let Some(id) = current() {
            s.send(Command::AddGroupMember {
                conversation_id: id,
                username: username.to_string(),
            });
        }
    });
    let s = service.clone();
    window.on_leave_group(move || {
        if let Some(id) = current() {
            s.send(Command::LeaveGroup {
                conversation_id: id,
            });
        }
    });
    let s = service.clone();
    window.on_clear_history(move |hide| {
        if let Some(id) = current() {
            s.send(Command::ClearHistory {
                conversation_id: id,
                hide,
            });
        }
    });
    let weak = window.as_weak();
    window.on_copy_text(move |text| {
        if let Some(w) = weak.upgrade() {
            copy_text(&w, &text);
        }
    });
    window.on_open_link(|link| open_link(&link));
    let weak = window.as_weak();
    window.on_open_stickers(move || {
        if !stickers::available() {
            stickers::reload();
        }
        if let Some(w) = weak.upgrade() {
            w.set_stickers(sticker_items(""));
        }
    });
    let weak = window.as_weak();
    window.on_close_stickers(move || {
        if let Some(w) = weak.upgrade() {
            w.set_stickers(ModelRc::default());
        }
    });
    let weak = window.as_weak();
    window.on_sticker_search(move |q| {
        if let Some(w) = weak.upgrade() {
            w.set_stickers(sticker_items(&q));
        }
    });
    let s = service.clone();
    let weak = window.as_weak();
    window.on_send_sticker(move |id| {
        let (Some(w), Some(conversation_id)) = (weak.upgrade(), current()) else {
            return;
        };
        let reply_to_id = STATE.with_borrow(|st| st.compose.reply_to().to_owned());
        if matches!(
            STATE.with_borrow(|st| st.compose.clone()),
            Compose::Reply { .. }
        ) {
            set_compose(&w, Compose::New);
        }
        w.set_stickers(ModelRc::default());
        s.send(Command::SendSticker {
            conversation_id,
            sticker: id.to_string(),
            reply_to_id,
        });
    });
    let s = service.clone();
    let weak = window.as_weak();
    window.on_load_account(move || {
        if let Some(w) = weak.upgrade() {
            w.set_account_notice("".into());
        }
        s.send(Command::LoadAccount);
    });
    let s = service.clone();
    window.on_set_display_name(move |name| {
        s.send(Command::SetDisplayName {
            display_name: name.to_string(),
        });
    });
    let s = service.clone();
    window.on_change_password(move |old, new| {
        s.send(Command::ChangePassword {
            old_password: old.to_string(),
            new_password: new.to_string(),
        });
    });
    let s = service.clone();
    window.on_revoke_session(move |id| {
        s.send(Command::RevokeSession {
            session_id: id.to_string(),
        });
    });
    let s = service.clone();
    window.on_revoke_other_sessions(move || s.send(Command::RevokeOtherSessions));
    let s = service.clone();
    window.on_unblock_user(move |id| {
        s.send(Command::Block {
            user_id: id.to_string(),
            blocked: false,
        });
        s.send(Command::LoadAccount);
    });
    let weak = window.as_weak();
    window.on_search_changed(move |text| {
        STATE.with_borrow_mut(|s| s.search = text.to_string());
        if let Some(w) = weak.upgrade() {
            show_conversations(&w);
        }
    });
    let s = service.clone();
    window.on_remove_group_member(move |user| {
        if let Some(id) = current() {
            s.send(Command::RemoveGroupMember {
                conversation_id: id,
                user_id: user.to_string(),
            });
        }
    });
    let s = service.clone();
    let weak = window.as_weak();
    window.on_conversation_call(move || {
        let Some(id) = current() else { return };
        let (call, mine) = STATE.with_borrow(|st| {
            (
                st.calls.iter().find(|c| c.conversation_id == id).cloned(),
                st.participation
                    .as_ref()
                    .and_then(|p| p.call.as_ref())
                    .is_some_and(|c| c.conversation_id == id),
            )
        });
        if mine {
            if let Some(w) = weak.upgrade() {
                w.invoke_open_voice();
            }
        } else if let Some(call) = call {
            s.send(Command::JoinCall {
                call_id: call.call_id,
            });
            if let Some(w) = weak.upgrade() {
                w.set_voice_selected(true);
            }
        } else {
            s.send(Command::StartCall {
                conversation_id: id,
            });
            if let Some(w) = weak.upgrade() {
                w.set_voice_selected(true);
            }
        }
    });
    let s = service.clone();
    window.on_accept_call(move || {
        if let Some(call_id) = STATE.with_borrow(|s| s.incoming.clone()) {
            alerts::with(|a| a.call_answered(&call_id));
            s.send(Command::JoinCall { call_id });
        }
    });
    let s = service.clone();
    window.on_decline_call(move || {
        if let Some(call_id) = STATE.with_borrow(|s| s.incoming.clone()) {
            alerts::with(|a| a.call_answered(&call_id));
            s.send(Command::DeclineCall { call_id });
        }
    });
    let s = service.clone();
    let media_leave = media.clone();
    let weak = window.as_weak();
    window.on_leave(move || {
        if let Some(media) = &media_leave {
            media.send(MediaCommand::Leave);
        }
        if let Some(p) = STATE.with_borrow_mut(|s| {
            s.repeat_on_media_stop = s.script.repeat_call && s.script.call_cycles > 1;
            s.participation.take()
        }) && let Some(call) = p.call
        {
            s.send(Command::LeaveCall {
                call_id: call.call_id,
                participation_id: p.participation_id,
            });
        }
        if let Some(w) = weak.upgrade() {
            update_calls(&w);
        }
    });
    window.on_retry_call(move || {
        if let Some(media) = &media {
            media.send(MediaCommand::Reconnect);
        }
    });
    let s = service.clone();
    let weak = window.as_weak();
    window.on_login(move |u, p| {
        if let Some(w) = weak.upgrade() {
            w.set_auth_busy(true);
            w.set_auth_error("".into());
        }
        s.send(Command::Login {
            username: u.trim().to_string(),
            password: p.to_string(),
        });
    });
    let s = service.clone();
    let weak = window.as_weak();
    window.on_register(move |u, p, d| {
        if let Some(w) = weak.upgrade() {
            w.set_auth_busy(true);
            w.set_auth_error("".into());
        }
        s.send(Command::Register {
            username: u.trim().to_string(),
            password: p.to_string(),
            display_name: d.trim().to_string(),
        });
    });
    let s = service.clone();
    window.on_logout(move || s.send(Command::Logout));
    let s = service.clone();
    let weak = window.as_weak();
    window.on_find_user(move |name| {
        if let Some(w) = weak.upgrade() {
            w.set_find_error("".into());
        }
        let name = name.trim().trim_start_matches('@').to_string();
        if !name.is_empty() {
            s.send(Command::StartDirect { username: name });
        }
    });
    let s = service.clone();
    let weak = window.as_weak();
    window.on_open_conversation(move |id| {
        if let Some(w) = weak.upgrade() {
            open(&w, &s, id.as_str());
        }
    });
    let s = service.clone();
    let weak = window.as_weak();
    window.on_open_voice(move || {
        let conversation = STATE.with_borrow(|state| {
            state
                .participation
                .as_ref()
                .and_then(|p| p.call.as_ref())
                .map(|c| c.conversation_id.clone())
        });
        if let Some(w) = weak.upgrade() {
            if w.get_signed_in() {
                if let Some(id) = &conversation {
                    open(&w, &s, id);
                    // The call screen in place of the feed (FEATURES_PLAN 2.5).
                    w.set_voice_selected(true);
                }
            } else {
                w.set_voice_selected(true);
            }
        }
        s.send(Command::Open {
            conversation_id: conversation,
        });
    });
    let s = service.clone();
    let weak = window.as_weak();
    window.on_send_message(move |text| {
        let Some(w) = weak.upgrade() else { return };
        send(&w, &s, text.as_str());
    });
    let weak = window.as_weak();
    window.on_choose_file(move || {
        // Several files make an album (up to 10, FEATURES_PLAN 4.5).
        if let Some(mut paths) = rfd::FileDialog::new()
            .set_title("Отправить фото или файлы")
            .pick_files()
            && let Some(w) = weak.upgrade()
            && !paths.is_empty()
        {
            let first = paths.remove(0);
            let albums = STATE.with_borrow(|s| s.server.as_ref().is_some_and(|i| i.has("albums")));
            if !albums {
                paths.clear();
            }
            paths.truncate(turbo_pancake_protocol::MAX_ALBUM - 1);
            w.invoke_send_file(first.to_string_lossy().into_owned().into());
            if w.get_attachment_open() {
                STATE.with_borrow_mut(|s| s.pending_more = paths.clone());
                w.global::<crate::X2>()
                    .set_pending_count(1 + paths.len() as i32);
            }
        }
    });
    let weak = window.as_weak();
    window.on_paste_image(move || paste_image(&weak));
    window.on_preview_attachment(move |id| {
        let request = STATE.with_borrow_mut(|state| {
            !state.previews.contains_key(id.as_str())
                && state.preview_requested.insert(id.to_string())
        });
        // The server's small thumbnail where it has one (FEATURES_PLAN 4.6).
        if request && let Some(attachment) = find_attachment(id.as_str()) {
            x2::request_thumbnail(&attachment);
        }
    });
    let s = service.clone();
    window.on_download_attachment(move |id| {
        if let Some(attachment) = find_attachment(id.as_str()) {
            let target = download_target(&attachment.file_name);
            s.send(Command::FetchAttachment {
                attachment,
                save_as: Some(target),
            });
        }
    });
    let s = service.clone();
    window.on_load_older(move || {
        if let Some(conversation_id) = current() {
            s.send(Command::LoadOlder { conversation_id });
        }
    });
    let weak = window.as_weak();
    window.on_reply_to(move |key| {
        let Some(w) = weak.upgrade() else { return };
        let Some(m) = find_message(key.as_str()) else {
            return;
        };
        let snippet: String = m
            .body
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(60)
            .collect();
        set_compose(
            &w,
            Compose::Reply {
                message_id: m.message_id.clone(),
                label: format!("Ответ для {}: {snippet}", m.author_name),
            },
        );
    });
    let weak = window.as_weak();
    window.on_edit_message(move |key| {
        let Some(w) = weak.upgrade() else { return };
        let Some(m) = find_message(key.as_str()) else {
            return;
        };
        set_compose(
            &w,
            Compose::Edit {
                message_id: m.message_id.clone(),
            },
        );
        w.set_compose_text(m.body.as_str().into());
    });
    let s = service.clone();
    window.on_delete_message(move |key| {
        let (Some(m), Some(conv)) = (find_message(key.as_str()), current()) else {
            return;
        };
        if !m.message_id.is_empty() {
            s.send(Command::Delete {
                conversation_id: conv,
                message_id: m.message_id,
            });
        }
    });
    // 2.x (minimal interface): reactions, pins, delete for me, forward to saved, mute,
    // typing.
    let s = service.clone();
    window.on_react(move |key, emoji, back| {
        if let (Some(m), Some(conv)) = (find_message(key.as_str()), current())
            && !m.message_id.is_empty()
        {
            s.send(Command::React {
                conversation_id: conv,
                message_id: m.message_id,
                emoji: emoji.into(),
                remove: back,
            });
        }
    });
    let s = service.clone();
    window.on_pin_message(move |key, pinned| {
        if let (Some(m), Some(conv)) = (find_message(key.as_str()), current())
            && !m.message_id.is_empty()
        {
            s.send(Command::Pin {
                conversation_id: conv,
                message_id: m.message_id,
                pinned,
            });
        }
    });
    let s = service.clone();
    window.on_hide_message(move |key| {
        if let (Some(m), Some(conv)) = (find_message(key.as_str()), current())
            && !m.message_id.is_empty()
        {
            s.send(Command::Hide {
                conversation_id: conv,
                message_ids: vec![m.message_id],
            });
        }
    });
    let s = service.clone();
    window.on_forward_saved(move |key| {
        if let Some(m) = find_message(key.as_str())
            && !m.message_id.is_empty()
        {
            s.send(Command::ForwardToSaved {
                message_id: m.message_id,
            });
        }
    });
    let s = service.clone();
    window.on_toggle_mute(move || {
        let Some(conv) = current() else { return };
        let muted = STATE.with_borrow(|st| {
            st.conversations
                .iter()
                .find(|c| c.id == conv)
                .is_some_and(|c| c.muted)
        });
        s.send(Command::ChatSettings {
            conversation_id: conv,
            muted_until_ms: Some(if muted {
                0
            } else {
                turbo_pancake_protocol::MUTED_FOREVER
            }),
            pinned: None,
        });
    });
    let s = service.clone();
    window.on_typing(move || {
        if let Some(conv) = current() {
            s.send(Command::Typing {
                conversation_id: conv,
            });
        }
    });
    let s = service.clone();
    window.on_retry_message(move |key| {
        if let Some(m) = find_message(key.as_str())
            && !m.pending_nonce.is_empty()
        {
            s.send(Command::Retry {
                nonce: m.pending_nonce,
            });
        }
    });
    let s = service.clone();
    window.on_discard_message(move |key| {
        if let Some(m) = find_message(key.as_str())
            && !m.pending_nonce.is_empty()
        {
            s.send(Command::Discard {
                nonce: m.pending_nonce,
            });
        }
    });
    let weak = window.as_weak();
    window.on_cancel_compose(move || {
        let Some(w) = weak.upgrade() else { return };
        if matches!(
            STATE.with_borrow(|s| s.compose.clone()),
            Compose::Edit { .. }
        ) {
            w.set_compose_text("".into());
        }
        set_compose(&w, Compose::New);
    });
    let s = service.clone();
    window.on_toggle_block(move || {
        let Some(conv) = current() else { return };
        let row = STATE.with_borrow(|st| st.conversations.iter().find(|c| c.id == conv).cloned());
        if let Some(c) = row
            && !c.peer_user_id.is_empty()
        {
            s.send(Command::Block {
                user_id: c.peer_user_id,
                blocked: !c.blocked_by_me,
            });
        }
    });
    wire_phase1(window, service);
    x2::wire(window, service);
    // Colour pictures for the quick reactions (the software renderer draws text emoji
    // in one colour), made the first time the bar shows: the emoji renderer stays
    // unloaded at start-up (idle memory budget).
    let weak = window.as_weak();
    window
        .global::<crate::X2>()
        .on_need_quick_reactions(move || {
            let Some(w) = weak.upgrade() else { return };
            let x = w.global::<crate::X2>();
            if x.get_quick_reactions().iter().any(|c| c.has_image) {
                return;
            }
            let quick: Vec<EmojiCell> = ["👍", "❤️", "😂", "😮", "🔥"]
                .into_iter()
                .map(emoji_cell)
                .collect();
            x.set_quick_reactions(ModelRc::new(VecModel::from(quick)));
        });
}

fn current() -> Option<String> {
    STATE.with_borrow(|s| s.current.clone())
}

fn find_message(key: &str) -> Option<MessageView> {
    STATE.with_borrow(|s| s.messages.iter().find(|m| m.key == key).cloned())
}

fn find_attachment(id: &str) -> Option<v1::Attachment> {
    STATE
        .with_borrow(|s| {
            s.messages.iter().find_map(|m| {
                m.attachments
                    .iter()
                    .chain(m.attachment.iter())
                    .find(|a| a.attachment_id == id)
                    .cloned()
            })
        })
        .or_else(|| x2::find_listed_attachment(id))
}

fn file_size(size: u64) -> String {
    if size >= 1024 * 1024 {
        format!("{:.1} МБ", size as f64 / (1024.0 * 1024.0))
    } else if size >= 1024 {
        format!("{} КБ", size.div_ceil(1024))
    } else {
        format!("{size} Б")
    }
}

struct ThumbnailJob {
    window: slint::Weak<MainWindow>,
    id: String,
    path: PathBuf,
}

const PREVIEW_CACHE_LIMIT: usize = 64;

fn remember_preview(state: &mut UiState, id: String, image: slint::Image) {
    if state.previews.insert(id.clone(), image).is_none() {
        state.preview_order.push_back(id);
    }
    while state.preview_order.len() > PREVIEW_CACHE_LIMIT {
        let Some(id) = state.preview_order.pop_front() else {
            break;
        };
        state.previews.remove(&id);
        state.preview_requested.remove(&id);
    }
}

fn queue_thumbnail(window: slint::Weak<MainWindow>, id: String, path: PathBuf) {
    static QUEUE: std::sync::OnceLock<std::sync::mpsc::Sender<ThumbnailJob>> =
        std::sync::OnceLock::new();
    let tx = QUEUE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<ThumbnailJob>();
        std::thread::Builder::new()
            .name("tp-thumbnails".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let result = image::ImageReader::open(&job.path)
                        .and_then(|r| r.with_guessed_format())
                        .ok()
                        .and_then(|r| r.decode().ok())
                        .map(|image| {
                            let image =
                                image.resize(480, 240, image::imageops::FilterType::Triangle);
                            let image = image.to_rgba8();
                            (image.width(), image.height(), image.into_raw())
                        });
                    let _ = job.window.upgrade_in_event_loop(move |w| {
                        if let Some((width, height, pixels)) = result {
                            let buffer =
                                slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                    &pixels, width, height,
                                );
                            let image = slint::Image::from_rgba8(buffer);
                            STATE.with_borrow_mut(|s| {
                                remember_preview(s, job.id.clone(), image.clone());
                            });
                            if crate::TRIAL_MARKERS.load(std::sync::atomic::Ordering::Relaxed) {
                                println!("TURBO_PANCAKE_ATTACHMENT ready=true id={}", job.id);
                            }
                            if let Some(model) = w
                                .get_messages()
                                .as_any()
                                .downcast_ref::<VecModel<MessageRow>>()
                            {
                                for i in 0..model.row_count() {
                                    if let Some(mut row) = model.row_data(i)
                                        && row.attachment_id == job.id
                                    {
                                        row.attachment_image = image.clone();
                                        row.attachment_image_ready = true;
                                        model.set_row_data(i, row);
                                    }
                                }
                            }
                            x2::thumbnail_shown(&w, &job.id);
                        } else {
                            w.set_chat_notice("Не удалось показать превью изображения".into());
                        }
                    });
                }
            })
            .expect("thumbnail worker");
        tx
    });
    let _ = tx.send(ThumbnailJob { window, id, path });
}

/// Puts the conversation list on screen: the search filter, people in voice, presence.
/// Returns every row (unfiltered) for the unread total.
fn show_conversations(w: &MainWindow) -> Vec<ConversationRow> {
    let (list, presence, search, calls) = STATE.with_borrow(|s| {
        (
            s.conversations.clone(),
            s.server_online,
            s.search.clone(),
            s.calls.clone(),
        )
    });
    let rows = chat::conversation_rows(&list, local_offset_s(), now_ms());
    let mut shown = Vec::with_capacity(rows.len());
    let all: Vec<ConversationRow> = rows
        .into_iter()
        .map(|r| {
            let visible = chat::matches_search(&r, &search);
            let voice = calls
                .iter()
                .find(|c| c.conversation_id == r.id)
                .map_or(0, |c| c.participants.len() as i32);
            let row = ConversationRow {
                id: r.id.into(),
                title: r.title.into(),
                username: r.username.into(),
                peer_id: r.peer_id.into(),
                online: r.online && presence,
                unread: r.unread,
                last_text: r.last_text.into(),
                can_send: r.can_send,
                blocked_by_me: r.blocked_by_me,
                has_draft: r.has_draft,
                group: r.group,
                initials: r.initials.into(),
                avatar: r.avatar,
                last_time: r.last_time.into(),
                draft: r.draft.into(),
                voice_count: voice,
                missed: r.missed,
                typing: r.typing.into(),
                muted: r.muted,
                mentions: r.mentions,
                pinned: r.pinned,
                ..Default::default()
            };
            let mut row = row;
            if let Some(c) = list.iter().find(|c| c.id == row.id.as_str()) {
                let pic = x2::avatar(&c.avatar, r.group);
                row.has_picture = pic.is_some();
                row.picture = pic.unwrap_or_default();
                row.saved = c.saved;
                row.dnd = c.peer_presence == v1::UserPresence::Dnd as i32;
                if c.saved {
                    row.title = "Избранное".into();
                }
            }
            if visible {
                shown.push(row.clone());
            }
            row
        })
        .collect();
    update_model(w.get_conversations(), shown, |m| w.set_conversations(m));
    all
}

/// Opens an http(s) link in the default browser (nothing else is ever executed).
#[allow(unsafe_code)]
fn open_link(link: &str) {
    if !(link.starts_with("https://") || link.starts_with("http://")) {
        return;
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, w};
        // SAFETY: plain Win32 call with valid, NUL-terminated strings.
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &HSTRING::from(link),
                None,
                None,
                SW_SHOWNORMAL,
            );
        }
    }
}

/// A prepared feed row (chat.rs) as the Slint model row.
fn to_row(r: chat::MessageRowData) -> MessageRow {
    let preview = r
        .attachment
        .as_ref()
        .and_then(|a| STATE.with_borrow(|s| s.previews.get(&a.attachment_id).cloned()));
    // 1–3 emoji: a colour picture (48 px shown; drawn at 96 px for sharpness).
    let emoji_image = if r.emoji_only && !r.deleted {
        emoji_picture(r.body.trim(), 96, 3)
    } else {
        None
    };
    MessageRow {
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
            .map_or(SharedString::default(), |a| a.attachment_id.clone().into()),
        attachment_name: r
            .attachment
            .as_ref()
            .map_or(SharedString::default(), |a| a.file_name.clone().into()),
        attachment_size: file_size(r.attachment.as_ref().map_or(0, |a| a.size_bytes)).into(),
        attachment_is_image: r
            .attachment
            .as_ref()
            .is_some_and(|a| a.image || a.content_type.starts_with("image/")),
        attachment_image_ready: preview.is_some(),
        attachment_image: preview.unwrap_or_default(),
        service: r.service,
        call_line: r.call_line,
        missed: r.missed,
        series_last: r.series_last,
        ticks: r.ticks,
        new_divider: r.new_divider,
        emoji_only: r.emoji_only,
        link: r.link.into(),
        sticker_animated: stickers::find(&r.sticker).is_some_and(|s| stickers::animated(&s)),
        sticker_id: r.sticker.as_str().into(),
        reply_key: r.reply_key.into(),
        has_emoji_image: emoji_image.is_some(),
        emoji_image: emoji_image.unwrap_or_default(),
        has_sticker: !r.sticker.is_empty(),
        sticker_missing: !r.sticker.is_empty() && stickers::find(&r.sticker).is_none(),
        sticker_image: if r.sticker.is_empty() {
            slint::Image::default()
        } else {
            sticker_image(&r.sticker, 160).unwrap_or_default()
        },
        reactions: slint::ModelRc::new(slint::VecModel::from(
            r.reactions
                .into_iter()
                .map(|(emoji, count, mine, names)| {
                    let picture = emoji_picture(&emoji, 32, 1);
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
    }
}

fn send_file(w: &MainWindow, service: &Service, path: PathBuf, body: String) {
    let Some(conversation_id) = current() else {
        return;
    };
    if !w.get_chat_can_send() {
        return;
    }
    if STATE.with_borrow(|s| s.server.as_ref().is_some_and(|i| !i.has("attachments"))) {
        w.set_chat_notice(
            "Сервер не поддерживает файлы: попросите владельца сервера обновить его".into(),
        );
        return;
    }
    if !std::fs::metadata(&path).is_ok_and(|m| {
        m.is_file() && m.len() <= turbo_pancake_protocol::MAX_ATTACHMENT_BYTES as u64
    }) {
        w.set_chat_notice("Выберите обычный файл размером до 25 МиБ".into());
        return;
    }
    let reply_to_id = STATE.with_borrow(|s| s.compose.reply_to().to_owned());
    set_compose(w, Compose::New);
    w.set_compose_text("".into());
    w.set_chat_notice("".into());
    service.send(Command::SendFile {
        conversation_id,
        path,
        body,
        reply_to_id,
    });
}

pub(super) fn copy_text(w: &MainWindow, text: &str) {
    let ok = arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_owned()));
    w.set_chat_notice(
        if ok.is_ok() {
            "Скопировано"
        } else {
            "Не удалось скопировать"
        }
        .into(),
    );
}

fn paste_image(window: &slint::Weak<MainWindow>) -> bool {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return false;
    };
    let Ok(data) = clipboard.get_image() else {
        return false;
    };
    if data.width == 0
        || data.height == 0
        || data.width > 16_384
        || data.height > 16_384
        || data.width.saturating_mul(data.height) > 16_777_216
    {
        let _ = window.upgrade_in_event_loop(|w| {
            w.set_chat_notice("Изображение в буфере слишком большое".into());
        });
        return true;
    }
    let (Ok(width), Ok(height)) = (u32::try_from(data.width), u32::try_from(data.height)) else {
        return true;
    };
    let Some(image) = image::RgbaImage::from_raw(width, height, data.bytes.into_owned()) else {
        return true;
    };
    let profile = STATE.with_borrow(|s| s.script.profile.clone());
    let window = window.clone();
    std::thread::spawn(move || {
        let path = cache_dir(&profile).map(|p| {
            p.join("clipboard")
                .join(format!("{}.png", uuid::Uuid::new_v4()))
        });
        let result = path.map_or_else(
            || Err(std::io::Error::other("no local cache directory")),
            |path| {
                std::fs::create_dir_all(path.parent().unwrap())?;
                image::DynamicImage::ImageRgba8(image)
                    .save(&path)
                    .map_err(std::io::Error::other)?;
                Ok(path)
            },
        );
        let _ = window.upgrade_in_event_loop(move |w| match result {
            Ok(path) => w.invoke_send_file(path.to_string_lossy().into_owned().into()),
            Err(_) => {
                w.set_chat_notice("Не удалось прочитать изображение из буфера".into());
            }
        });
    });
    true
}

fn download_target(name: &str) -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads"))
        .or_else(|| cache_dir("default").map(|p| p.join("downloads")))
        .unwrap_or_else(std::env::temp_dir);
    let name = Path::new(name)
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("file"));
    let mut candidate = base.join(name);
    let stem = Path::new(name)
        .file_stem()
        .unwrap_or(name)
        .to_string_lossy();
    let extension = Path::new(name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy();
    for i in 1..1000 {
        if !candidate.exists() {
            return candidate;
        }
        let suffix = if extension.is_empty() {
            format!(" ({i})")
        } else {
            format!(" ({i}).{extension}")
        };
        candidate = base.join(format!("{stem}{suffix}"));
    }
    base.join(format!("turbo-pancake-{}.bin", uuid::Uuid::new_v4()))
}

fn set_compose(w: &MainWindow, c: Compose) {
    w.set_compose_mode(c.mode().into());
    w.set_compose_label(c.label().into());
    STATE.with_borrow_mut(|s| s.compose = c);
}

fn open(w: &MainWindow, service: &Service, id: &str) {
    let editing = STATE.with_borrow(|s| {
        (s.current.as_deref() == Some(id) && matches!(s.compose, Compose::Edit { .. }))
            .then(|| (s.compose.clone(), w.get_compose_text()))
    });
    let draft = STATE.with_borrow_mut(|s| {
        s.current = Some(id.to_owned());
        s.messages.clear();
        s.jump_new_pending = true;
        s.compose = Compose::New;
        s.history_known.remove(id);
        s.preview_requested.clear();
        let conv = s.conversations.iter().find(|c| c.id == id).cloned();
        s.read_before = conv.as_ref().filter(|c| c.unread > 0).and_then(|c| {
            c.members
                .iter()
                .find(|m| m.user_id == s.user_id)
                .map(|m| m.read_sequence)
        });
        conv
    });
    w.set_voice_selected(false);
    w.set_current_conversation(id.into());
    w.set_history_more(false);
    w.set_chat_notice("".into());
    w.set_messages(ModelRc::new(VecModel::<MessageRow>::default()));
    w.set_compose_mode("".into());
    w.set_compose_label("".into());
    w.set_compose_text(
        draft
            .as_ref()
            .map(|c| c.draft.as_str())
            .unwrap_or("")
            .into(),
    );
    if let Some((compose, text)) = editing {
        set_compose(w, compose);
        w.set_compose_text(text);
    } else if let Some(c) = &draft
        && !c.draft_reply_to.is_empty()
    {
        set_compose(
            w,
            Compose::Reply {
                message_id: c.draft_reply_to.clone(),
                label: "Ответ на сообщение".into(),
            },
        );
    }
    show_header(w);
    x2::opened(w, id);
    service.send(Command::Open {
        conversation_id: Some(id.to_owned()),
    });
}

fn send(w: &MainWindow, service: &Service, text: &str) {
    let Some(conv) = current() else { return };
    let text = text.trim_end();
    if text.trim().is_empty() {
        return;
    }
    let compose = STATE.with_borrow(|s| s.compose.clone());
    match compose {
        Compose::Edit { message_id } => service.send(Command::Edit {
            conversation_id: conv,
            message_id,
            body: text.to_owned(),
        }),
        other => service.send(Command::Send {
            conversation_id: conv,
            body: text.to_owned(),
            reply_to_id: other.reply_to().to_owned(),
        }),
    }
    w.set_compose_text("".into());
    set_compose(w, Compose::New);
}

/// Peers' presence dots and the header follow the server link (stale while offline).
fn show_presence(w: &MainWindow, server_online: bool) {
    let online: Vec<bool> = STATE.with_borrow(|s| {
        chat::conversation_rows(&s.conversations, 0, 0)
            .into_iter()
            .map(|r| r.online && server_online)
            .collect()
    });
    let model = w.get_conversations();
    if model.row_count() == online.len() {
        for (i, on) in online.into_iter().enumerate() {
            if let Some(mut row) = model.row_data(i)
                && row.online != on
            {
                row.online = on;
                model.set_row_data(i, row);
            }
        }
    }
    show_header(w);
}

fn show_header(w: &MainWindow) {
    let row = STATE.with_borrow(|s| {
        let cur = s.current.clone()?;
        s.conversations.iter().find(|c| c.id == cur).cloned()
    });
    if let Some(c) = row {
        w.set_chat_group(c.kind == v1::ConversationKind::Group);
        w.set_chat_can_manage(c.can_manage);
        w.set_chat_title(c.title.as_str().into());
        w.set_chat_initials(chat::initials(&c.title).into());
        w.set_chat_avatar(chat::avatar_index(
            if c.kind == v1::ConversationKind::Group || c.peer_user_id.is_empty() {
                &c.id
            } else {
                &c.peer_user_id
            },
        ));
        w.set_chat_username(c.peer_username.as_str().into());
        w.set_chat_online(c.online && STATE.with_borrow(|s| s.server_online));
        w.set_chat_can_send(c.can_send);
        w.set_chat_blocked_by_me(c.blocked_by_me);
        let online = c.online && STATE.with_borrow(|s| s.server_online);
        // "печатает…" in the header too (FEATURES_PLAN 2.2).
        let typing = chat::typing_text(&c.typing, c.kind == v1::ConversationKind::Group);
        w.set_chat_status_line(
            if typing.is_empty() {
                chat::status_line(&c, online, local_offset_s(), now_ms())
            } else {
                typing
            }
            .into(),
        );
        w.set_chat_typing_line(chat::typing_line(&c).into());
        w.set_chat_muted(c.muted);
    }
    x2::header(w);
    update_calls(w);
    show_panel(w);
}

fn update_calls(w: &MainWindow) {
    let (title, incoming, incoming_title, label, has, ringback) = STATE.with_borrow(|s| {
        let name = |id: &str| {
            s.conversations
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.title.clone())
                .unwrap_or_else(|| "Звонок".into())
        };
        let own = s.participation.as_ref().and_then(|p| p.call.as_ref());
        let incoming = s.calls.iter().find(|c| {
            c.state == v1::ConversationCallState::Inviting as i32
                && c.started_by != s.user_id
                && !c.participants.iter().any(|p| p.user_id == s.user_id)
        });
        let selected = s
            .calls
            .iter()
            .find(|c| Some(&c.conversation_id) == s.current.as_ref());
        let label = if own.is_some_and(|c| Some(&c.conversation_id) == s.current.as_ref()) {
            "Открыть звонок".into()
        } else if let Some(c) = selected {
            format!("Войти в звонок ({})", c.participants.len())
        } else {
            "Позвонить".into()
        };
        // Our own call still waiting for the others to answer.
        let ringback = own
            .and_then(|o| s.calls.iter().find(|c| c.call_id == o.call_id))
            .filter(|c| {
                c.state == v1::ConversationCallState::Inviting as i32 && c.started_by == s.user_id
            })
            .map(|c| c.call_id.clone());
        (
            own.map(|c| name(&c.conversation_id)).unwrap_or_default(),
            incoming.map(|c| IncomingCall {
                call_id: c.call_id.clone(),
                conversation_id: c.conversation_id.clone(),
                title: name(&c.conversation_id),
            }),
            incoming
                .map(|c| name(&c.conversation_id))
                .unwrap_or_default(),
            label,
            own.is_some(),
            ringback,
        )
    });
    alerts::with(|a| {
        a.incoming_call(incoming.as_ref());
        a.outgoing_call(ringback.as_deref());
    });
    show_card(w, incoming.as_ref());
    STATE.with_borrow_mut(|s| s.incoming = incoming.map(|c| c.call_id));
    w.set_active_call_title(title.into());
    w.set_incoming_title(incoming_title.into());
    w.set_chat_call_label(label.into());
    w.set_has_participation(has);
    x3::voice(w);
}

fn take_repeat(state: &mut UiState) -> bool {
    if !state.repeat_on_media_stop || state.script.call_cycles <= 1 {
        return false;
    }
    state.repeat_on_media_stop = false;
    state.script.call_cycles = state.script.call_cycles.saturating_sub(1);
    println!(
        "TURBO_PANCAKE_CALL_CYCLE remaining={}",
        state.script.call_cycles
    );
    true
}

pub fn media_state(w: &MainWindow, room: Option<String>, error: Option<String>) {
    let ended = STATE.with_borrow_mut(|s| {
        let own = s.participation.as_ref().and_then(|p| p.call.as_ref());
        if own.is_some_and(|c| room.as_deref() == Some(format!("call_{}", c.call_id).as_str())) {
            s.media_seen = true;
        }
        if s.media_seen && room.is_none() {
            s.participation = None;
            s.media_seen = false;
            true
        } else {
            false
        }
    });
    let repeat = room.is_none() && STATE.with_borrow_mut(take_repeat);
    if repeat {
        let weak = w.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(500), move || {
            if let Some(w) = weak.upgrade() {
                w.invoke_conversation_call();
            }
        });
    }
    if ended {
        update_calls(w);
        if let Some(e) = error {
            w.set_find_error(chat::error_text(&e).into());
        }
    }
}

fn status_text(s: &Status) -> String {
    match s {
        Status::SignedOut => "Не в сети".into(),
        Status::Connecting => "Подключение…".into(),
        Status::Online => "В сети".into(),
        Status::Reconnecting { retry_in_ms } => {
            format!("Нет связи, повтор через {} с", retry_in_ms.div_ceil(1000))
        }
    }
}

/// One update from the service, on the UI thread.
fn apply(w: &MainWindow, u: Update, media: Option<&CommandSender>) {
    let log = STATE.with_borrow(|s| s.chat_log);
    match u {
        Update::Calls(calls) => {
            let stop = STATE.with_borrow_mut(|s| {
                let lost = s
                    .participation
                    .as_ref()
                    .and_then(|p| p.call.as_ref())
                    .is_some_and(|own| {
                        !calls.iter().any(|c| {
                            c.call_id == own.call_id
                                && c.participants.iter().any(|p| p.user_id == s.user_id)
                        })
                    });
                if lost {
                    s.participation = None;
                    s.media_seen = false;
                }
                s.calls = calls;
                lost
            });
            if stop && let Some(media) = media {
                media.send(MediaCommand::Leave);
            } else {
                sync_peer_users(media);
            }
            update_calls(w);
            // People in voice are shown next to each conversation.
            show_conversations(w);
            let decline = STATE.with_borrow_mut(|s| {
                if s.script.auto_decline && s.incoming.is_some() {
                    s.script.auto_decline = false;
                    true
                } else {
                    false
                }
            });
            if decline {
                w.invoke_decline_call();
            }
            let auto = STATE.with_borrow_mut(|s| {
                if !s.script.auto_join || s.participation.is_some() {
                    return None;
                }
                let call = s
                    .calls
                    .iter()
                    .find(|c| !c.participants.iter().any(|p| p.user_id == s.user_id))?;
                s.incoming = Some(call.call_id.clone());
                s.script.auto_join = false;
                Some((call.conversation_id.clone(), call.call_id.clone()))
            });
            if let Some((cid, call_id)) = auto {
                w.invoke_open_conversation(cid.into());
                STATE.with_borrow_mut(|s| s.incoming = Some(call_id));
                w.invoke_accept_call();
            }
        }
        Update::CallReady { participation, .. } => {
            STATE.with_borrow_mut(|s| {
                s.participation = Some(participation);
                s.media_seen = false;
                if s.script.call_cycles > 1 && !s.script.repeat_call {
                    s.script.auto_join = true;
                }
            });
            w.invoke_open_voice();
            w.set_find_error("".into());
            sync_peer_users(media);
            update_calls(w);
            if STATE.with_borrow_mut(|s| std::mem::take(&mut s.script.trial_switch)) {
                let weak = w.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(2000), move || {
                    if let Some(w) = weak.upgrade()
                        && let Some(id) = current()
                    {
                        w.invoke_open_conversation(id.clone().into());
                        w.set_compose_text("s6 retained draft".into());
                        w.invoke_draft_changed("s6 retained draft".into());
                        w.invoke_open_voice();
                        let weak = w.as_weak();
                        slint::Timer::single_shot(
                            std::time::Duration::from_millis(1000),
                            move || {
                                if let Some(w) = weak.upgrade() {
                                    w.invoke_open_conversation(id.into());
                                    println!(
                                        "TURBO_PANCAKE_S6_SWITCH draft_preserved={}",
                                        w.get_compose_text() == "s6 retained draft"
                                    );
                                    w.set_group_settings_open(true);
                                }
                            },
                        );
                    }
                });
            }
            if let Some(ms) = STATE.with_borrow_mut(|s| {
                if s.script.call_cycles > 1 {
                    s.script
                        .repeat_call
                        .then_some(s.script.leave_after_ms)
                        .flatten()
                } else {
                    s.script.leave_after_ms.take()
                }
            }) {
                let weak = w.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
                    if let Some(w) = weak.upgrade() {
                        w.invoke_leave();
                        if let Some(id) = current() {
                            w.invoke_open_conversation(id.into());
                        }
                    }
                });
            }
        }
        Update::EchoReady { participation, .. } => {
            x3::echo_ready(w, participation);
        }
        Update::CallEvent(call) => {
            x3::call_event(w, &call);
            if call.echo {
                return;
            }
            if call.state == v1::ConversationCallState::Ended as i32 {
                let mine = STATE.with_borrow(|s| {
                    s.participation
                        .as_ref()
                        .and_then(|p| p.call.as_ref())
                        .is_some_and(|c| c.call_id == call.call_id)
                });
                if mine {
                    if let Some(media) = media {
                        media.send(MediaCommand::Leave);
                    }
                    let text = match call.end_reason.as_str() {
                        "declined" => "Звонок отклонён",
                        "timeout" => "Нет ответа: время ожидания истекло",
                        "blocked" => "Звонок завершён: прямой контакт недоступен",
                        _ => "Звонок завершён",
                    };
                    w.set_find_error(text.into());
                }
            }
            if log {
                println!(
                    "TURBO_PANCAKE_CALL_EVENT revision={} state={} participants={} reason={}",
                    call.revision,
                    call.state,
                    call.participants.len(),
                    call.end_reason
                );
            }
        }
        Update::Status(s) => {
            if STATE.with_borrow(|st| st.signed_in) {
                w.set_connection_status(status_text(&s).into());
                crate::connection_ui::messenger(w, &s);
                let online = matches!(s, Status::Online);
                if STATE.with_borrow_mut(|st| std::mem::replace(&mut st.server_online, online))
                    != online
                {
                    show_presence(w, online);
                }
            }
            if log {
                println!(
                    "TURBO_PANCAKE_CHAT status={}",
                    match s {
                        Status::SignedOut => "signed_out",
                        Status::Connecting => "connecting",
                        Status::Online => "online",
                        Status::Reconnecting { .. } => "reconnecting",
                    }
                );
            }
        }
        Update::SignedIn { user, .. } => {
            STATE.with_borrow_mut(|s| {
                s.signed_in = true;
                s.user_id = user.user_id.clone();
            });
            w.set_signed_in(true);
            w.set_auth_busy(false);
            w.set_auth_error("".into());
            w.set_user_name(user.display_name.as_str().into());
            w.set_user_username(user.username.as_str().into());
            w.set_user_initials(chat::initials(&user.display_name).into());
            w.set_user_avatar(chat::avatar_index(&user.user_id));
            x2::signed_in(w, &user);
            if log {
                println!("TURBO_PANCAKE_CHAT signed_in user={}", user.username);
            }
            let group = STATE.with_borrow_mut(|s| {
                s.script
                    .group_title
                    .take()
                    .map(|t| (t, s.script.group_members.join(",")))
            });
            if let Some((title, users)) = group {
                w.invoke_create_group(title.into(), users.into());
            }
        }
        Update::SignedOut { reason } => {
            x3::signed_out(w);
            x35::signed_out(w);
            let clipboard =
                STATE.with_borrow(|s| cache_dir(&s.script.profile).map(|p| p.join("clipboard")));
            STATE.with_borrow_mut(|s| {
                let (log, queued) = (s.chat_log, std::mem::take(&mut s.queued_sends));
                let http = std::mem::take(&mut s.server_http);
                *s = UiState::default();
                s.chat_log = log;
                s.queued_sends = queued;
                s.server_http = http;
            });
            if let Some(path) = clipboard {
                let _ = std::fs::remove_dir_all(path);
            }
            x2::signed_out(w);
            w.set_signed_in(false);
            w.set_auth_busy(false);
            if reason != "signed out" {
                let http = STATE.with_borrow(|s| s.server_http.clone());
                w.set_auth_error(chat::error_text_for_server(&reason, &http).into());
            }
            alerts::with(|a| {
                a.set_unread_total(0);
                a.incoming_call(None);
                a.outgoing_call(None);
            });
            w.set_current_conversation("".into());
            w.set_conversations(ModelRc::new(VecModel::<ConversationRow>::default()));
            w.set_messages(ModelRc::new(VecModel::<MessageRow>::default()));
            w.set_connection_status("Не в сети".into());
            crate::connection_ui::messenger(w, &Status::SignedOut);
            if log {
                println!("TURBO_PANCAKE_CHAT signed_out reason=\"{reason}\"");
            }
        }
        Update::Conversations(list) => {
            STATE.with_borrow_mut(|s| s.conversations = list);
            let model = show_conversations(w);
            let unread: i32 = model.iter().map(|r| r.unread).sum();
            alerts::with(|a| a.set_unread_total(unread.max(0) as u32));
            if log {
                println!(
                    "TURBO_PANCAKE_CHAT conversations={} unread={unread}",
                    model.len()
                );
            }
            show_header(w);
            x2::conversations(w);
            let open = STATE.with_borrow_mut(|s| {
                let title = s.script.open_group.as_ref()?;
                let id = s
                    .conversations
                    .iter()
                    .find(|c| &c.title == title)?
                    .id
                    .clone();
                s.script.open_group = None;
                Some(id)
            });
            if let Some(id) = open {
                w.invoke_open_conversation(id.into());
            }
        }
        Update::Messages {
            conversation_id,
            messages,
        } => {
            if current().as_deref() != Some(conversation_id.as_str()) {
                return;
            }
            if !STATE.with_borrow(|s| s.history_known.contains(&conversation_id)) {
                w.set_history_more(messages.len() >= 50);
            }
            let read_before = STATE.with_borrow(|s| s.read_before);
            let rows = chat::message_rows_since(&messages, local_offset_s(), now_ms(), read_before);
            STATE.with_borrow_mut(|s| s.messages = messages);
            if log {
                let last = rows.last();
                println!(
                    "TURBO_PANCAKE_CHAT messages={} last_body=\"{}\" last_state=\"{}\" failed={}",
                    rows.len(),
                    last.map_or("", |r| r.body.as_str()).replace('"', "'"),
                    last.map_or("", |r| r.state.as_str()),
                    rows.iter().filter(|r| r.failed).count(),
                );
            }
            let mut model: Vec<MessageRow> = rows.into_iter().map(to_row).collect();
            let shown = STATE.with_borrow(|s| s.messages.clone());
            x2::decorate(w, &mut model, &shown);
            let divider = model.iter().position(|r| r.new_divider);
            let first = !model.is_empty()
                && STATE.with_borrow_mut(|s| std::mem::take(&mut s.jump_new_pending));
            sync_messages(w, model);
            // A chat opens at its "НОВОЕ" line (FEATURES_PLAN 2.3), not at the bottom.
            if first && let Some(i) = divider {
                scroll_to(w, i.saturating_sub(1), None);
            }
            show_panel(w);
            x2::after_messages(w);
        }
        Update::Opened { conversation_id } => {
            w.set_new_group_open(false);
            open_from_service(w, &conversation_id);
        }
        Update::Closed { conversation_id } => {
            if current().as_deref() == Some(conversation_id.as_str()) {
                STATE.with_borrow_mut(|s| {
                    s.current = None;
                    s.messages.clear();
                });
                set_compose(w, Compose::New);
                w.set_current_conversation("".into());
                w.set_compose_text("".into());
                w.set_messages(ModelRc::new(VecModel::<MessageRow>::default()));
                w.set_chat_can_send(false);
            }
        }
        Update::History {
            conversation_id,
            has_more,
        } => {
            STATE.with_borrow_mut(|s| {
                s.history_known.insert(conversation_id.clone());
            });
            if current().as_deref() == Some(conversation_id.as_str()) {
                w.set_history_more(has_more);
                w.set_history_tick(w.get_history_tick().wrapping_add(1));
            }
        }
        Update::Downloaded { path, .. } => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default();
            w.set_chat_notice(format!("Файл сохранён: {name}").into());
        }
        Update::AttachmentReady { .. } => {}
        Update::Account { sessions, blocked } => {
            let now = now_ms();
            let rows: Vec<SessionRow> = sessions
                .iter()
                .map(|s| SessionRow {
                    id: s.session_id.clone().into(),
                    device: if s.device_name.is_empty() {
                        "Устройство без названия".into()
                    } else {
                        s.device_name.clone().into()
                    },
                    last_seen: if s.current {
                        "сейчас".into()
                    } else {
                        chat::format_time(s.last_seen_at_ms, local_offset_s(), now).into()
                    },
                    created: chat::format_time(s.created_at_ms, local_offset_s(), now).into(),
                    current: s.current,
                })
                .collect();
            let blocked: Vec<BlockedRow> = blocked
                .iter()
                .map(|u| {
                    let pic = x2::avatar(&u.avatar, false);
                    BlockedRow {
                        id: u.user_id.clone().into(),
                        name: u.display_name.clone().into(),
                        username: u.username.clone().into(),
                        initials: chat::initials(&u.display_name).into(),
                        avatar: chat::avatar_index(&u.user_id),
                        has_picture: pic.is_some(),
                        picture: pic.unwrap_or_default(),
                    }
                })
                .collect();
            w.set_account_sessions(ModelRc::new(VecModel::from(rows)));
            w.set_blocked_users(ModelRc::new(VecModel::from(blocked)));
        }
        Update::Saved(text) => w.set_account_notice(text.into()),
        Update::Server(info) => {
            w.set_server_about(
                format!(
                    "Версия сервера: {}. {}",
                    if info.version.is_empty() {
                        "неизвестна"
                    } else {
                        info.version.as_str()
                    },
                    chat::features_text(&info.features)
                )
                .into(),
            );
            w.set_server_can_leave(info.has("leave_group"));
            w.set_server_can_clear(info.has("clear_history"));
            w.set_server_members_manage(info.has("member_manage"));
            w.set_server_extras(info.has("reactions"));
            if !stickers::available() {
                stickers::reload();
            }
            w.set_stickers_available(info.has("stickers") && stickers::available());
            x2::server(w, &info);
            x3::server(w, &info);
            x35::server(w, &info);
            if log {
                println!(
                    "TURBO_PANCAKE_CHAT server={} features={}",
                    info.version,
                    info.features.join(",")
                );
            }
            STATE.with_borrow_mut(|s| s.server = Some(info));
        }
        Update::Incoming(m) => alert_message(w, m),
        // 2.x full interface.
        Update::Pins {
            conversation_id,
            pins,
        } => x2::pins(w, conversation_id, pins),
        Update::SearchResults {
            query,
            hits,
            next_cursor,
            offline,
        } => x2::search_results(w, query, hits, next_cursor, offline),
        Update::Media {
            conversation_id,
            kind,
            messages,
            ..
        } => x2::media(w, conversation_id, kind, messages),
        Update::LinkPreview { url, preview } => x2::link_preview(w, url, preview),
        Update::ThumbnailReady { .. } => {}
        Update::AvatarReady { hash, path, .. } => x2::avatar_ready(w, hash, path),
        Update::Friends(list) => x2::friends(w, list),
        Update::Privacy { last_seen_hidden } => {
            w.global::<crate::X2>()
                .set_last_seen_hidden(last_seen_hidden);
        }
        Update::Export {
            conversation_id,
            messages,
        } => x2::export_ready(w, conversation_id, messages),
        Update::VoiceStateFailed {
            call_id,
            muted,
            deafened,
            sharing,
            camera,
        } => x3::voice_state_failed(call_id, muted, deafened, sharing, camera),
        Update::Error(e) => {
            let text: SharedString = chat::error_text(&e).into();
            let x = w.global::<crate::X2>();
            if x.get_search_busy() {
                x.set_search_busy(false);
            }
            if current().is_none() && x.get_friends_tab() == 2 && !x.get_friends_notice().is_empty()
            {
                x.set_friends_notice(text.clone());
            }
            if STATE.with_borrow(|s| s.signed_in) && w.get_app_settings_open() {
                w.set_account_notice(text);
            } else if STATE.with_borrow(|s| s.signed_in) {
                if current().is_some() {
                    w.set_chat_notice(text);
                } else {
                    w.set_find_error(text);
                }
            } else {
                let http = STATE.with_borrow(|s| s.server_http.clone());
                w.set_auth_busy(false);
                w.set_auth_error(chat::error_text_for_server(&e, &http).into());
                if e.starts_with("server unreachable")
                    || e.contains("server certificate is not trusted")
                {
                    w.set_server_settings_open(true);
                }
            }
            if log {
                println!("TURBO_PANCAKE_CHAT error=\"{}\"", e.replace('"', "'"));
            }
        }
    }
}

/// A live message from someone else: sound / notification per the alert policy. The
/// conversation counts as read on screen only while the chat (not the call view) shows it.
fn alert_message(w: &MainWindow, m: IncomingMessage) {
    // A muted chat stays quiet unless the message mentions this user or everyone
    // (FEATURES_PLAN 2.3, 2.6).
    let (muted, me) = STATE.with_borrow(|s| {
        (
            s.conversations
                .iter()
                .find(|c| c.id == m.conversation_id)
                .is_some_and(|c| c.muted),
            s.x.me.username.to_lowercase(),
        )
    });
    if muted {
        let mentions = turbo_pancake_protocol::mentions(&m.body);
        if !mentions.all && !mentions.usernames.contains(&me) {
            return;
        }
    }
    let group = STATE.with_borrow(|s| {
        s.conversations
            .iter()
            .find(|c| c.id == m.conversation_id && c.kind == v1::ConversationKind::Group)
            .map(|c| c.title.clone())
    });
    let title = match group {
        Some(g) => format!("{} · {g}", m.author_name),
        None => m.author_name.clone(),
    };
    let open = if w.get_voice_selected() {
        None
    } else {
        current()
    };
    let alert = MessageAlert {
        conversation_id: m.conversation_id,
        message_id: m.message_id,
        title,
        text: rich::plain(&m.body),
    };
    alerts::with(|a| a.message(&alert, open.as_deref()));
}

/// `StartDirect` found the user: select the conversation (the service already opened it)
/// and send any scripted messages.
fn open_from_service(w: &MainWindow, id: &str) {
    STATE.with_borrow_mut(|s| {
        s.current = Some(id.to_owned());
        s.compose = Compose::New;
    });
    w.set_voice_selected(false);
    w.set_current_conversation(id.into());
    w.set_compose_mode("".into());
    w.set_messages(ModelRc::new(VecModel::<MessageRow>::default()));
    show_header(w);
    x2::opened(w, id);
    if let Some(path) = STATE.with_borrow_mut(|s| s.script.send_file.take()) {
        STATE.with_borrow_mut(|s| s.script_file_direct = true);
        w.invoke_send_file(path.to_string_lossy().into_owned().into());
    }
    if STATE.with_borrow_mut(|s| std::mem::take(&mut s.script.call)) {
        let weak = w.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
            if let Some(w) = weak.upgrade() {
                w.invoke_conversation_call();
            }
        });
    }
    if let Some(text) = STATE.with_borrow_mut(|s| s.script.trial_input.take()) {
        let weak = w.as_weak();
        // After the scripted sends: typed like a user, saved as the draft.
        slint::Timer::single_shot(std::time::Duration::from_millis(1500), move || {
            if let Some(w) = weak.upgrade() {
                w.set_compose_text(text.as_str().into());
                w.invoke_draft_changed(text.as_str().into());
                w.set_room_text(text.as_str().into());
                println!("TURBO_PANCAKE_TRIAL_INPUT set");
            }
        });
    }
    let queued = STATE.with_borrow_mut(|s| std::mem::take(&mut s.queued_sends));
    if STATE.with_borrow_mut(|s| std::mem::take(&mut s.queued_block)) {
        let weak = w.as_weak();
        // After the conversation list (with the peer's id) has arrived.
        slint::Timer::single_shot(std::time::Duration::from_millis(800), move || {
            if let Some(w) = weak.upgrade() {
                w.invoke_toggle_block();
            }
        });
    }
    if !queued.is_empty() {
        let weak = w.as_weak();
        // Runs after the current callbacks: send through the normal input path.
        slint::Timer::single_shot(std::time::Duration::from_millis(10), move || {
            if let Some(w) = weak.upgrade() {
                for t in queued {
                    w.invoke_send_message(t.into());
                }
            }
        });
    }
}

/// Brings the message list to `rows` with the smallest change to the model: the list
/// view keeps its items and its scroll position when a message arrives, a receipt
/// changes a state or older history is loaded, instead of being rebuilt every time.
fn sync_messages(w: &MainWindow, rows: Vec<MessageRow>) {
    let model = w.get_messages();
    let Some(vm) = model.as_any().downcast_ref::<VecModel<MessageRow>>() else {
        w.set_messages(ModelRc::new(VecModel::from(rows)));
        return;
    };
    let old: Vec<slint::SharedString> = vm.iter().map(|r| r.key).collect();
    let new: Vec<slint::SharedString> = rows.iter().map(|r| r.key.clone()).collect();
    let plan = plan_sync(&old, &new);
    // The newest message is shown when one was added at the end or the list is another
    // one; a receipt, an edit or older history leaves the reader where they are.
    let show_newest = match plan {
        SyncPlan::InPlace { prepended } => new.len() > prepended + old.len(),
        SyncPlan::Replace => true,
    };
    match plan {
        SyncPlan::InPlace { prepended } => {
            for (at, r) in rows.into_iter().enumerate() {
                if at < prepended {
                    vm.insert(at, r);
                } else if at >= vm.row_count() {
                    vm.push(r);
                } else if vm.row_data(at).as_ref() != Some(&r) {
                    vm.set_row_data(at, r);
                }
            }
        }
        SyncPlan::Replace => vm.set_vec(rows),
    }
    if show_newest {
        w.set_messages_scroll_tick(w.get_messages_scroll_tick().wrapping_add(1));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SyncPlan {
    /// `prepended` new rows go in front, the old rows follow in order (updated where
    /// they differ), any further rows are appended.
    InPlace { prepended: usize },
    /// The lists do not line up (another conversation, a removed row): new contents.
    Replace,
}

/// How the old list of row keys becomes the new one.
fn plan_sync<K: PartialEq>(old: &[K], new: &[K]) -> SyncPlan {
    if new.len() < old.len() {
        return SyncPlan::Replace;
    }
    // Same rows or new rows at the end first, then older history in front (possibly
    // with new rows at the end as well).
    let grown = new.len() - old.len();
    (0..=grown)
        .find(|&p| new[p..p + old.len()] == *old)
        .map_or(SyncPlan::Replace, |prepended| SyncPlan::InPlace {
            prepended,
        })
}

/// Replaces rows in place when the length is unchanged (keeps the list's scroll position).
fn update_model<T: Clone + PartialEq + 'static>(
    current: ModelRc<T>,
    rows: Vec<T>,
    set: impl FnOnce(ModelRc<T>),
) {
    if let Some(vm) = current.as_any().downcast_ref::<VecModel<T>>()
        && vm.row_count() == rows.len()
    {
        for (i, r) in rows.into_iter().enumerate() {
            if vm.row_data(i).as_ref() != Some(&r) {
                vm.set_row_data(i, r);
            }
        }
        return;
    }
    set(ModelRc::new(VecModel::from(rows)));
}

#[cfg(test)]
mod sync_tests {
    use super::*;

    #[test]
    fn appends_prepends_and_updates_stay_in_place() {
        let p = |old: &[u32], new: &[u32]| plan_sync(old, new);
        assert_eq!(p(&[], &[1, 2]), SyncPlan::InPlace { prepended: 0 });
        assert_eq!(p(&[1, 2], &[1, 2]), SyncPlan::InPlace { prepended: 0 });
        assert_eq!(p(&[1, 2], &[1, 2, 3]), SyncPlan::InPlace { prepended: 0 });
        assert_eq!(
            p(&[3, 4], &[1, 2, 3, 4]),
            SyncPlan::InPlace { prepended: 2 }
        );
        assert_eq!(
            p(&[3, 4], &[1, 2, 3, 4, 5]),
            SyncPlan::InPlace { prepended: 2 }
        );
        // A row went away or the list is another one: start over.
        assert_eq!(p(&[1, 2, 3], &[1, 3]), SyncPlan::Replace);
        assert_eq!(p(&[1, 2], &[7, 8]), SyncPlan::Replace);
        assert_eq!(p(&[1, 2], &[1, 9, 2]), SyncPlan::Replace);
    }

    #[test]
    fn preview_cache_is_bounded_and_evicted_images_can_reload() {
        let mut state = UiState::default();
        for i in 0..100 {
            let id = format!("image-{i}");
            state.preview_requested.insert(id.clone());
            remember_preview(&mut state, id, slint::Image::default());
        }
        assert_eq!(state.previews.len(), PREVIEW_CACHE_LIMIT);
        assert_eq!(state.preview_order.len(), PREVIEW_CACHE_LIMIT);
        assert!(!state.previews.contains_key("image-0"));
        assert!(!state.preview_requested.contains("image-0"));
        assert!(state.previews.contains_key("image-99"));
        remember_preview(&mut state, "image-99".into(), slint::Image::default());
        assert_eq!(state.preview_order.len(), PREVIEW_CACHE_LIMIT);
    }

    #[test]
    fn repeat_cycles_wait_for_an_explicit_leave() {
        let mut state = UiState::default();
        state.script.repeat_call = true;
        state.script.call_cycles = 3;
        assert!(!take_repeat(&mut state));
        assert_eq!(state.script.call_cycles, 3);
        state.repeat_on_media_stop = true;
        assert!(take_repeat(&mut state));
        assert_eq!(state.script.call_cycles, 2);
        assert!(!take_repeat(&mut state));
        assert_eq!(state.script.call_cycles, 2);
    }
}

// ---- FEATURES_PLAN phase 1: the rest of the approved mockup ----

thread_local! {
    /// The service, for the incoming card's "Ответить сообщением". Weak: the service
    /// must end in `Messenger::stop`, never in a thread-local destructor at exit.
    static SERVICE: RefCell<std::rc::Weak<Service>> = const { RefCell::new(std::rc::Weak::new()) };
}

/// Frames of animated stickers: decoded off the UI thread on first sight, played by the
/// feed's timer, dropped soon after the sticker leaves the screen.
#[derive(Default)]
struct Animations {
    started: Option<std::time::Instant>,
    map: HashMap<String, Animation>,
}

struct Animation {
    delays: Vec<u32>,
    /// Empty while the frames are being decoded.
    frames: Vec<slint::Image>,
    used: std::time::Instant,
}

/// Most animated stickers kept decoded at once.
const MAX_ANIMATIONS: usize = 6;
/// An animation not drawn for this long is dropped.
const ANIMATION_IDLE: std::time::Duration = std::time::Duration::from_secs(3);

fn sticker_frame(id: &str) -> slint::Image {
    let now = std::time::Instant::now();
    let (frame, decode) = ANIMATIONS.with_borrow_mut(|a| {
        let start = *a.started.get_or_insert(now);
        let decode = !a.map.contains_key(id);
        if decode {
            while a.map.len() >= MAX_ANIMATIONS {
                let oldest = a
                    .map
                    .iter()
                    .min_by_key(|(_, v)| v.used)
                    .map(|(k, _)| k.clone());
                match oldest {
                    Some(k) => a.map.remove(&k),
                    None => break,
                };
            }
            a.map.insert(
                id.to_owned(),
                Animation {
                    delays: Vec::new(),
                    frames: Vec::new(),
                    used: now,
                },
            );
        }
        let anim = a.map.get_mut(id).expect("inserted above");
        anim.used = now;
        let frame = (!anim.frames.is_empty()).then(|| {
            let elapsed = now.saturating_duration_since(start).as_millis() as u64;
            anim.frames[stickers::frame_at(&anim.delays, elapsed)].clone()
        });
        (frame, decode)
    });
    if decode {
        let id = id.to_owned();
        std::thread::spawn(move || {
            let frames = stickers::find(&id).and_then(|s| stickers::frames(&s, 160));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(frames) = frames else {
                    // A still picture after all: nothing to play.
                    ANIMATIONS.with_borrow_mut(|a| a.map.remove(&id));
                    return;
                };
                ANIMATIONS.with_borrow_mut(|a| {
                    if let Some(anim) = a.map.get_mut(&id) {
                        anim.delays = frames.iter().map(|f| f.delay_ms).collect();
                        anim.frames = frames
                            .iter()
                            .map(|f| {
                                slint::Image::from_rgba8(slint::SharedPixelBuffer::<
                                    slint::Rgba8Pixel,
                                >::clone_from_slice(
                                    &f.rgba, f.width, f.height
                                ))
                            })
                            .collect();
                    }
                });
            });
        });
        start_animation_sweep();
    }
    frame.unwrap_or_else(|| sticker_image(id, 160).unwrap_or_default())
}

/// Drops animations nobody draws any more; runs only while some are kept.
fn start_animation_sweep() {
    ANIMATION_SWEEP.with_borrow_mut(|slot| {
        if slot.is_some() {
            return;
        }
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, ANIMATION_IDLE, || {
            let empty = ANIMATIONS.with_borrow_mut(|a| {
                let now = std::time::Instant::now();
                a.map
                    .retain(|_, v| now.saturating_duration_since(v.used) < ANIMATION_IDLE);
                a.map.is_empty()
            });
            if empty {
                ANIMATION_SWEEP.with_borrow_mut(|slot| slot.take());
            }
        });
        *slot = Some(timer);
    });
}

/// A colour picture of `text` (emoji) `px` high, cropped to what was drawn; cached.
fn emoji_picture(text: &str, px: u32, width_em: u32) -> Option<slint::Image> {
    let key = (text.to_owned(), px);
    if let Some(img) = EMOJI_IMAGES.with_borrow(|c| c.get(&key).cloned()) {
        return img;
    }
    let img = emoji_render::render(text, px, width_em).map(|(w, h, mut px_data)| {
        // Crop empty columns (several emoji drawn in a wide box).
        let used = |x: u32| (0..h).any(|y| px_data[((y * w + x) * 4 + 3) as usize] > 0);
        let first = (0..w).find(|&x| used(x)).unwrap_or(0);
        let last = (0..w).rev().find(|&x| used(x)).unwrap_or(w - 1);
        let (first, last) = (first.saturating_sub(1), (last + 1).min(w - 1));
        let cw = last - first + 1;
        if cw < w {
            let mut out = Vec::with_capacity((cw * h * 4) as usize);
            for y in 0..h {
                let row = ((y * w + first) * 4) as usize;
                out.extend_from_slice(&px_data[row..row + (cw * 4) as usize]);
            }
            px_data = out;
        }
        let w = if cw < w { cw } else { w };
        slint::Image::from_rgba8_premultiplied(
            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px_data, w, h),
        )
    });
    EMOJI_IMAGES.with_borrow_mut(|c| {
        if c.len() > 600 {
            c.clear();
        }
        c.insert(key, img.clone());
    });
    img
}

fn emoji_cell(text: &str) -> EmojiCell {
    let image = emoji_picture(text, 40, 1);
    EmojiCell {
        text: text.into(),
        has_image: image.is_some(),
        image: image.unwrap_or_default(),
    }
}

/// Header and row heights of the emoji panel (shell.slint), for the category jumps.
const EMOJI_HEADER: f32 = 26.0;
const EMOJI_ROW: f32 = 38.0;

fn emoji_sections() -> Vec<EmojiSection> {
    let recent = crate::recent_emoji();
    let mut out = Vec::new();
    let mut offset = 0.0;
    let mut push = |title: &str, icon: &str, items: Vec<EmojiCell>| {
        let rows = items.len().div_ceil(8) as f32;
        out.push(EmojiSection {
            title: title.into(),
            icon: emoji_cell(icon),
            items: ModelRc::new(VecModel::from(items)),
            offset,
        });
        offset += EMOJI_HEADER + rows * EMOJI_ROW;
    };
    if !recent.is_empty() {
        push(
            "НЕДАВНИЕ",
            "🕘",
            recent.iter().map(|e| emoji_cell(e)).collect(),
        );
    }
    for c in emoji::CATEGORIES {
        push(
            c.title,
            c.icon,
            c.items.iter().map(|e| emoji_cell(e.text)).collect(),
        );
    }
    out
}

fn panel_items(messages: &[MessageView]) -> (Vec<MediaItem>, Vec<MediaItem>, Vec<MediaItem>) {
    let (mut media, mut files, mut links) = (Vec::new(), Vec::new(), Vec::new());
    for m in messages.iter().rev().filter(|m| !m.deleted) {
        if let Some(a) = &m.attachment {
            let image = a.image || a.content_type.starts_with("image/");
            if image {
                let picture = STATE.with_borrow(|s| s.previews.get(&a.attachment_id).cloned());
                media.push(MediaItem {
                    key: a.attachment_id.clone().into(),
                    title: a.file_name.clone().into(),
                    detail: SharedString::default(),
                    has_image: picture.is_some(),
                    image: picture.unwrap_or_default(),
                });
            } else {
                files.push(MediaItem {
                    key: a.attachment_id.clone().into(),
                    title: a.file_name.clone().into(),
                    detail: format!("{} · {}", file_size(a.size_bytes), m.author_name).into(),
                    image: slint::Image::default(),
                    has_image: false,
                });
            }
        }
        let link = chat::first_link(&m.body);
        if !link.is_empty() {
            links.push(MediaItem {
                key: link.clone().into(),
                title: link.into(),
                detail: m.author_name.clone().into(),
                image: slint::Image::default(),
                has_image: false,
            });
        }
    }
    media.truncate(60);
    files.truncate(60);
    links.truncate(60);
    (media, files, links)
}

/// The right panel's data for the open conversation (FEATURES_PLAN 2.1).
fn show_panel(w: &MainWindow) {
    let speaking: HashMap<String, bool> = {
        let m = w.get_members();
        (0..m.row_count())
            .filter_map(|i| m.row_data(i))
            .map(|r| (r.name.to_string(), r.speaking))
            .collect()
    };
    // The server's lists first (they may ask for thumbnails: outside the state borrow).
    let listed = current().and_then(|c| x2::panel_lists(&c));
    let (members, common, items) = STATE.with_borrow(|s| {
        let Some(cur) = s.current.as_ref() else {
            return (Vec::new(), String::new(), panel_items(&[]));
        };
        let Some(c) = s.conversations.iter().find(|c| &c.id == cur) else {
            return (Vec::new(), String::new(), panel_items(&[]));
        };
        let voice: HashSet<&str> = s
            .calls
            .iter()
            .filter(|call| &call.conversation_id == cur)
            .flat_map(|call| call.participants.iter().map(|p| p.user_id.as_str()))
            .collect();
        let voice_state = |user: &str| {
            s.calls
                .iter()
                .filter(|call| &call.conversation_id == cur)
                .flat_map(|call| call.participants.iter())
                .find(|p| p.user_id == user)
                .map_or((false, false), |p| (p.muted || p.deafened, p.sharing))
        };
        let ours = s
            .participation
            .as_ref()
            .and_then(|p| p.call.as_ref())
            .is_some_and(|call| &call.conversation_id == cur);
        let list = chat::panel_members(
            c.members
                .iter()
                .map(|m| chat::PanelMember {
                    user_id: m.user_id.clone(),
                    name: m.display_name.clone(),
                    online: (m.online || m.user_id == s.user_id) && s.server_online,
                    in_voice: voice.contains(m.user_id.as_str()),
                })
                .collect(),
        );
        let rows: Vec<GroupMemberRow> = list
            .into_iter()
            .map(|(m, header)| {
                let stored = c.members.iter().find(|x| x.user_id == m.user_id);
                let pic = stored.and_then(|x| s.x.picture(&x.avatar, false));
                let dnd = stored.is_some_and(|x| x.presence == v1::UserPresence::Dnd as i32);
                GroupMemberRow {
                    has_picture: pic.is_some(),
                    picture: pic.unwrap_or_default(),
                    dnd,
                    status: stored
                        .map(|x| {
                            if m.online && dnd && x.status_text.is_empty() {
                                "не беспокоить".to_owned()
                            } else {
                                x.status_text.clone()
                            }
                        })
                        .unwrap_or_default()
                        .into(),
                    id: m.user_id.clone().into(),
                    name: m.name.clone().into(),
                    creator: stored.is_some_and(|x| x.role == v1::MemberRole::Creator as i32),
                    initials: chat::initials(&m.name).into(),
                    avatar: chat::avatar_index(&m.user_id),
                    username: stored.map_or(String::new(), |x| x.username.clone()).into(),
                    online: m.online,
                    in_voice: m.in_voice,
                    speaking: ours && m.in_voice && speaking.get(&m.name).copied().unwrap_or(false),
                    is_self: m.user_id == s.user_id,
                    voice_muted: voice_state(&m.user_id).0,
                    voice_sharing: voice_state(&m.user_id).1,
                    header: header.into(),
                }
            })
            .collect();
        let common = if c.kind == v1::ConversationKind::Group || c.peer_user_id.is_empty() {
            String::new()
        } else {
            s.conversations
                .iter()
                .filter(|g| {
                    g.kind == v1::ConversationKind::Group
                        && g.members.iter().any(|m| m.user_id == c.peer_user_id)
                })
                .map(|g| g.title.clone())
                .collect::<Vec<_>>()
                .join(" · ")
        };
        (
            rows,
            common,
            listed.unwrap_or_else(|| panel_items(&s.messages)),
        )
    });
    update_model(w.get_group_members(), members, |m| w.set_group_members(m));
    w.set_chat_common_groups(common.into());
    let (media, files, links) = items;
    update_model(w.get_chat_media(), media, |m| w.set_chat_media(m));
    update_model(w.get_chat_files(), files, |m| w.set_chat_files(m));
    update_model(w.get_chat_links(), links, |m| w.set_chat_links(m));
}

/// Scrolls the feed to row `index` (and marks it for a moment when `flash`).
fn scroll_to(w: &MainWindow, index: usize, flash: Option<SharedString>) {
    w.set_scroll_target(index as i32);
    w.set_scroll_target_tick(w.get_scroll_target_tick().wrapping_add(1));
    if let Some(key) = flash {
        w.set_flash_key(key.clone());
        let weak = w.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(1600), move || {
            if let Some(w) = weak.upgrade()
                && w.get_flash_key() == key
            {
                w.set_flash_key("".into());
            }
        });
    }
}

fn jump_to(w: &MainWindow, key: &str) {
    let model = w.get_messages();
    match (0..model.row_count()).find(|&i| model.row_data(i).is_some_and(|r| r.key == key)) {
        Some(i) => scroll_to(w, i, Some(key.into())),
        None => {
            w.set_chat_notice("Исходное сообщение ещё не загружено — прокрутите ленту вверх".into())
        }
    }
}

/// "Новая группа": friends are the people with a direct chat (FEATURES_PLAN 2.2).
fn show_picks(w: &MainWindow) {
    let (picks, title): (Vec<(String, String, bool, String)>, String) = STATE.with_borrow(|s| {
        let picks = s
            .picks
            .iter()
            .map(|(username, name, picked)| {
                let hash = s
                    .conversations
                    .iter()
                    .find(|c| c.kind != v1::ConversationKind::Group && c.peer_username == *username)
                    .map(|c| c.avatar.clone())
                    .unwrap_or_default();
                (username.clone(), name.clone(), *picked, hash)
            })
            .collect();
        let names: Vec<String> = s
            .picks
            .iter()
            .filter(|p| p.2)
            .map(|p| p.1.clone())
            .collect();
        (picks, chat::default_group_title(&names))
    });
    let rows: Vec<FriendPick> = picks
        .into_iter()
        .map(|(username, name, picked, hash)| {
            let pic = x2::avatar(&hash, false);
            FriendPick {
                initials: chat::initials(&name).into(),
                avatar: chat::avatar_index(&username),
                username: username.into(),
                name: name.into(),
                has_picture: pic.is_some(),
                picture: pic.unwrap_or_default(),
                picked,
            }
        })
        .collect();
    w.set_friend_picks(ModelRc::new(VecModel::from(rows)));
    w.set_new_group_title(title.into());
}

fn open_new_group(w: &MainWindow, preselect: Option<String>) {
    STATE.with_borrow_mut(|s| {
        let mut picks: Vec<(String, String, bool)> = s
            .conversations
            .iter()
            .filter(|c| c.kind != v1::ConversationKind::Group && !c.peer_username.is_empty())
            .map(|c| {
                (
                    c.peer_username.clone(),
                    c.title.clone(),
                    preselect.as_deref() == Some(c.peer_username.as_str()),
                )
            })
            .collect();
        picks.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
        s.picks = picks;
    });
    show_picks(w);
    w.set_new_group_dialog(true);
}

fn stage_file(w: &MainWindow, path: PathBuf) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let image = matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
    );
    STATE.with_borrow_mut(|s| s.pending_file = Some(path.clone()));
    w.set_attachment_name(name.into());
    w.set_attachment_size(file_size(size).into());
    w.set_attachment_is_image(image);
    w.set_attachment_picture(slint::Image::default());
    w.set_attachment_caption(w.get_compose_text());
    w.set_attachment_open(true);
    if image && size <= turbo_pancake_protocol::MAX_ATTACHMENT_BYTES as u64 {
        // Decoded off the UI thread, scaled down for the preview only.
        let weak = w.as_weak();
        std::thread::spawn(move || {
            let picture = image::open(&path).ok().map(|i| {
                let i = i.thumbnail(800, 600).to_rgba8();
                (i.width(), i.height(), i.into_raw())
            });
            let _ = weak.upgrade_in_event_loop(move |w| {
                let same = STATE.with_borrow(|s| s.pending_file.as_ref() == Some(&path));
                if let (true, Some((pw, ph, px))) = (same, picture) {
                    w.set_attachment_picture(slint::Image::from_rgba8(slint::SharedPixelBuffer::<
                        slint::Rgba8Pixel,
                    >::clone_from_slice(
                        &px, pw, ph
                    )));
                }
            });
        });
    }
}

/// The incoming call card (FEATURES_PLAN 2.5): shown while a call rings for us.
fn show_card(w: &MainWindow, incoming: Option<&IncomingCall>) {
    let wanted = incoming.map(|c| (c.call_id.clone(), c.conversation_id.clone()));
    let changed = STATE.with_borrow_mut(|s| {
        let changed = s.card != wanted;
        s.card = wanted.clone();
        changed
    });
    if !changed {
        return;
    }
    let Some((call_id, conversation_id)) = wanted else {
        CARD.with_borrow(|c| {
            if let Some(card) = c {
                let _ = card.hide();
            }
        });
        return;
    };
    let (caller, caller_avatar, place, group, in_call) = STATE.with_borrow(|s| {
        let conv = s.conversations.iter().find(|c| c.id == conversation_id);
        let call = s.calls.iter().find(|c| c.call_id == call_id);
        let starter = call.map(|c| c.started_by.clone()).unwrap_or_default();
        let group = conv.is_some_and(|c| c.kind == v1::ConversationKind::Group);
        let member = conv.and_then(|c| c.members.iter().find(|m| m.user_id == starter));
        let caller = member
            .map(|m| m.display_name.clone())
            .or_else(|| conv.map(|c| c.title.clone()))
            .unwrap_or_else(|| "Кто-то".into());
        let caller_avatar = member
            .map(|m| m.avatar.clone())
            .or_else(|| (!group).then(|| conv.map(|c| c.avatar.clone())).flatten())
            .unwrap_or_default();
        let place = if group {
            conv.map(|c| c.title.clone()).unwrap_or_default()
        } else {
            String::new()
        };
        (
            caller,
            caller_avatar,
            place,
            group,
            s.participation.is_some(),
        )
    });
    let caller_pic = x2::avatar(&caller_avatar, false);
    let created = CARD.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = IncomingWindow::new().ok();
            if let Some(card) = slot.as_ref() {
                let weak = w.as_weak();
                card.on_accept(move |with_mic| {
                    let Some(w) = weak.upgrade() else { return };
                    if !with_mic {
                        w.set_muted(true);
                        w.invoke_mute_changed(true);
                    }
                    if STATE.with_borrow(|s| s.participation.is_some()) {
                        w.invoke_leave();
                    }
                    w.invoke_accept_call();
                    let weak = w.as_weak();
                    slint::Timer::single_shot(std::time::Duration::from_millis(700), move || {
                        if let Some(w) = weak.upgrade() {
                            w.invoke_open_voice();
                        }
                    });
                });
                let weak = w.as_weak();
                card.on_decline(move || {
                    if let Some(w) = weak.upgrade() {
                        w.invoke_decline_call();
                    }
                });
                let weak = w.as_weak();
                card.on_reply(move |text| {
                    let Some(w) = weak.upgrade() else { return };
                    let target = STATE.with_borrow(|s| s.card.clone());
                    w.invoke_decline_call();
                    if let Some((_, conversation_id)) = target {
                        SERVICE.with_borrow(|s| {
                            if let Some(s) = s.upgrade() {
                                s.send(Command::Send {
                                    conversation_id,
                                    body: text.to_string(),
                                    reply_to_id: String::new(),
                                });
                            }
                        });
                    }
                });
            }
        }
        slot.is_some()
    });
    if !created {
        return;
    }
    let dark = w.global::<crate::Theme>().get_dark();
    let near = crate::native_handle(w.window()).unwrap_or(0);
    CARD.with_borrow(|slot| {
        let Some(card) = slot else { return };
        card.invoke_apply_theme(dark);
        card.invoke_reset();
        card.set_caller(caller.into());
        card.set_place(place.into());
        card.set_initials(chat::initials(&card.get_caller()).into());
        card.set_avatar(chat::avatar_index(&conversation_id));
        card.set_has_picture(caller_pic.is_some());
        card.set_picture(caller_pic.unwrap_or_default());
        card.set_group(group);
        card.set_in_call(in_call);
        if card.show().is_ok() {
            let size = card.window().size();
            if let Some(hwnd) = crate::native_handle(card.window()) {
                float_window::place(hwnd, near, (size.width as i32, size.height as i32));
            }
        }
    });
}

fn wire_phase1(window: &MainWindow, service: &Rc<Service>) {
    SERVICE.with_borrow_mut(|s| *s = Rc::downgrade(service));
    // Emoji panel: pictures made only now (and cached for the next opening).
    let weak = window.as_weak();
    window.on_open_emoji(move || {
        if let Some(w) = weak.upgrade() {
            w.set_emoji_searching(false);
            w.set_emoji_sections(ModelRc::new(VecModel::from(emoji_sections())));
        }
    });
    let weak = window.as_weak();
    window.on_emoji_search(move |q| {
        let Some(w) = weak.upgrade() else { return };
        if q.trim().is_empty() {
            w.set_emoji_searching(false);
            return;
        }
        let cells: Vec<EmojiCell> = emoji::search(&q).into_iter().map(emoji_cell).collect();
        w.set_emoji_results(ModelRc::new(VecModel::from(cells)));
        w.set_emoji_searching(true);
    });
    let weak = window.as_weak();
    window.on_emoji_picked(move |e| {
        let Some(w) = weak.upgrade() else { return };
        let text = format!("{}{}", w.get_compose_text(), e);
        w.set_compose_text(text.as_str().into());
        w.invoke_draft_changed(text.into());
        crate::remember_emoji(&e);
    });
    // `:shortcode:` → emoji as soon as the closing colon is typed.
    let weak = window.as_weak();
    let s = service.clone();
    window.on_draft_changed(move |text| {
        let Some(w) = weak.upgrade() else { return };
        let text = match emoji::replace_shortcode(&text) {
            Some(replaced) => {
                w.set_compose_text(replaced.as_str().into());
                SharedString::from(replaced)
            }
            None => text,
        };
        save_draft(&s, &text);
    });
    // ↑ in the empty composer: edit the last own message.
    let weak = window.as_weak();
    window.on_edit_last(move || {
        let Some(w) = weak.upgrade() else {
            return false;
        };
        let key = STATE.with_borrow(|s| {
            s.messages
                .iter()
                .rev()
                .find(|m| {
                    m.mine
                        && !m.deleted
                        && m.service.is_none()
                        && m.sticker.is_empty()
                        && !m.body.is_empty()
                        && !m.message_id.is_empty()
                })
                .map(|m| m.key.clone())
        });
        match key {
            Some(k) => {
                w.invoke_edit_message(k.into());
                true
            }
            None => false,
        }
    });
    let weak = window.as_weak();
    window.on_jump_to(move |key| {
        if let Some(w) = weak.upgrade()
            && !key.is_empty()
        {
            jump_to(&w, &key);
        }
    });
    let weak = window.as_weak();
    window.on_jump_to_attachment(move |id| {
        let Some(w) = weak.upgrade() else { return };
        let model = w.get_messages();
        if let Some(row) = (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .find(|r| r.attachment_id == id)
        {
            jump_to(&w, &row.key);
        }
    });
    window.on_sticker_frame(|id, _tick| sticker_frame(&id));
    // "👤+" in a direct chat: a group with this person, like Discord.
    let weak = window.as_weak();
    window.on_add_people(move || {
        let Some(w) = weak.upgrade() else { return };
        let peer = STATE.with_borrow(|s| {
            let cur = s.current.as_ref()?;
            s.conversations
                .iter()
                .find(|c| &c.id == cur)
                .map(|c| c.peer_username.clone())
        });
        open_new_group(&w, peer);
    });
    let weak = window.as_weak();
    window.on_new_group_opened(move || {
        if let Some(w) = weak.upgrade() {
            open_new_group(&w, None);
        }
    });
    let weak = window.as_weak();
    window.on_new_group_toggle(move |i| {
        let Some(w) = weak.upgrade() else { return };
        STATE.with_borrow_mut(|s| {
            if let Some(p) = usize::try_from(i).ok().and_then(|i| s.picks.get_mut(i)) {
                p.2 = !p.2;
            }
        });
        show_picks(&w);
    });
    let weak = window.as_weak();
    window.on_new_group_add(move |u| {
        let Some(w) = weak.upgrade() else { return };
        let u = u.trim().trim_start_matches('@').to_owned();
        if u.is_empty() {
            return;
        }
        STATE.with_borrow_mut(|s| match s.picks.iter_mut().find(|p| p.0 == u) {
            Some(p) => p.2 = true,
            None => s.picks.insert(0, (u.clone(), format!("@{u}"), true)),
        });
        show_picks(&w);
    });
    let weak = window.as_weak();
    let s = service.clone();
    window.on_new_group_create(move |title| {
        let Some(w) = weak.upgrade() else { return };
        let (usernames, names) = STATE.with_borrow(|st| {
            let picked: Vec<&(String, String, bool)> = st.picks.iter().filter(|p| p.2).collect();
            (
                picked.iter().map(|p| p.0.clone()).collect::<Vec<_>>(),
                picked.iter().map(|p| p.1.clone()).collect::<Vec<_>>(),
            )
        });
        if usernames.is_empty() {
            w.set_find_error("Отметьте хотя бы одного друга".into());
            return;
        }
        let title = if title.trim().is_empty() {
            chat::default_group_title(&names)
        } else {
            title.trim().to_owned()
        };
        s.send(Command::CreateGroup { title, usernames });
        w.set_new_group_dialog(false);
        w.set_find_error("".into());
    });
    // Alt+↑/↓, Ctrl+Tab: the neighbouring conversation in the list as shown.
    let weak = window.as_weak();
    window.on_switch_conversation(move |delta| {
        let Some(w) = weak.upgrade() else { return };
        let model = w.get_conversations();
        let ids: Vec<SharedString> = (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .map(|r| r.id)
            .collect();
        let cur = w.get_current_conversation();
        let at = ids.iter().position(|id| *id == cur);
        if let Some(next) = chat::step_index(ids.len(), at, delta) {
            w.invoke_open_conversation(ids[next].clone());
        }
    });
    // Files go through the preview with a caption (the scripted trial file goes at once).
    let (s, weak) = (service.clone(), window.as_weak());
    window.on_send_file(move |path| {
        let Some(w) = weak.upgrade() else { return };
        let path = PathBuf::from(path.as_str());
        if STATE.with_borrow_mut(|st| std::mem::take(&mut st.script_file_direct)) {
            let body = w.get_compose_text().to_string();
            send_file(&w, &s, path, body);
        } else if w.get_chat_can_send() && current().is_some() {
            stage_file(&w, path);
        }
    });
    let (s, weak) = (service.clone(), window.as_weak());
    window.on_attachment_send(move |caption| {
        let Some(w) = weak.upgrade() else { return };
        w.set_attachment_open(false);
        w.global::<crate::X2>().set_pending_count(0);
        let (first, more, profile) = STATE.with_borrow_mut(|st| {
            (
                st.pending_file.take(),
                std::mem::take(&mut st.pending_more),
                st.script.profile.clone(),
            )
        });
        if let Some(path) = first {
            let compress = w.global::<crate::X2>().get_compress_photos();
            let mut paths = vec![path];
            paths.extend(more);
            send_prepared(&w, &s, paths, caption.to_string(), compress, profile);
        }
        w.set_attachment_picture(slint::Image::default());
    });
    let weak = window.as_weak();
    window.on_attachment_cancel(move || {
        STATE.with_borrow_mut(|st| {
            st.pending_file = None;
            st.pending_more.clear();
        });
        if let Some(w) = weak.upgrade() {
            w.set_attachment_open(false);
            w.set_attachment_picture(slint::Image::default());
        }
    });
    // "Написать" in the call's member menu: the direct chat with that person.
    let weak = window.as_weak();
    window.on_message_member(move |name| {
        let Some(w) = weak.upgrade() else { return };
        let id = STATE.with_borrow(|s| {
            s.conversations
                .iter()
                .find(|c| c.kind != v1::ConversationKind::Group && c.title == name.as_str())
                .map(|c| c.id.clone())
        });
        match id {
            Some(id) => w.invoke_open_conversation(id.into()),
            None => w.set_find_error(format!("Нет личного чата с {name}").into()),
        }
    });
}

/// Sends the files of the attachment preview: photos made lighter first (off the UI
/// thread), several files as one album.
fn send_prepared(
    w: &MainWindow,
    service: &Rc<Service>,
    paths: Vec<PathBuf>,
    caption: String,
    compress: bool,
    profile: String,
) {
    let Some(conversation_id) = current() else {
        return;
    };
    if paths.len() == 1 && !compress {
        let path = paths.into_iter().next().unwrap_or_default();
        send_file(w, service, path, caption);
        return;
    }
    let reply_to_id = STATE.with_borrow(|s| s.compose.reply_to().to_owned());
    set_compose(w, Compose::New);
    w.set_compose_text("".into());
    w.set_chat_notice("".into());
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let paths = x2::prepare_photos(paths, compress, &profile);
        let _ = weak.upgrade_in_event_loop(move |w| {
            let Some(service) = SERVICE.with_borrow(|s| s.upgrade()) else {
                return;
            };
            if paths.len() == 1 {
                let path = paths.into_iter().next().unwrap_or_default();
                if std::fs::metadata(&path)
                    .is_ok_and(|m| m.len() <= turbo_pancake_protocol::MAX_ATTACHMENT_BYTES as u64)
                {
                    service.send(Command::SendFile {
                        conversation_id,
                        path,
                        body: caption,
                        reply_to_id,
                    });
                } else {
                    w.set_chat_notice("Выберите обычный файл размером до 25 МиБ".into());
                }
            } else {
                service.send(Command::SendFiles {
                    conversation_id,
                    paths,
                    body: caption,
                    reply_to_id,
                });
            }
        });
    });
}

fn save_draft(s: &Service, text: &str) {
    let Some(conv) = current() else { return };
    let compose = STATE.with_borrow(|st| st.compose.clone());
    if matches!(compose, Compose::Edit { .. }) {
        return;
    }
    STATE.with_borrow_mut(|st| {
        if let Some(c) = st.conversations.iter_mut().find(|c| c.id == conv) {
            c.draft = text.to_owned();
            c.draft_reply_to = compose.reply_to().to_owned();
        }
    });
    s.send(Command::SaveDraft {
        conversation_id: conv,
        body: text.to_owned(),
        reply_to_id: compose.reply_to().to_owned(),
    });
}
