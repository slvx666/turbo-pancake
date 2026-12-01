//! Sync engine (ADR 0013 §2–4): keeps the cache equal to the server.
//!
//! * `sync` (after every connect): conversation list, then the change feed of each
//!   conversation from its resume cursor, receipts, then pending operations.
//! * Live events: a message event at or below the cursor is a duplicate (dropped), the
//!   next one advances the cursor, one further ahead means something was missed and the
//!   feed is fetched from the cursor. Applying a message twice is harmless (newer
//!   `change_seq` wins), so races between events, answers and pages are safe.
//! * Writes are queued as pending operations first (optimistic UI: pending → sent, or
//!   failed with the server's reason) and retried after reconnects and restarts; the
//!   `client_nonce` makes a retried send idempotent on the server.
//! * 2.x: reactions, pins and "delete for me" come back through the same change feed;
//!   "typing" is an event only (kept in memory for [`proto::TYPING_TTL_MS`]); search
//!   falls back to the cache's FTS5 index when the server cannot be asked.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use turbo_pancake_protocol::{self as proto, v1};
use v1::server_envelope::Body as S;

use crate::api::{Api, ApiError, SearchQuery, ServerInfo};
use crate::cache::{Cache, CacheError, Op, PendingOp, StoredMember};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Api(#[from] ApiError),
    #[error(transparent)]
    Cache(#[from] CacheError),
    #[error("{0}")]
    Invalid(String),
}

impl Error {
    pub fn is_unauthenticated(&self) -> bool {
        matches!(self, Error::Api(e) if e.is_unauthenticated())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// What the UI should redraw.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Changes {
    pub list: bool,
    pub conversations: BTreeSet<String>,
    /// This session was revoked: sign out.
    pub signed_out: bool,
    /// The open conversation disappeared from the authoritative list.
    pub closed: Option<String>,
    pub calls: bool,
    /// The friend list changed (2.x phase 5).
    pub friends: bool,
}

impl Changes {
    fn conv(&mut self, id: &str) {
        self.list = true;
        self.conversations.insert(id.to_owned());
    }

    pub fn merge(&mut self, other: Changes) {
        self.list |= other.list;
        self.calls |= other.calls;
        self.friends |= other.friends;
        self.signed_out |= other.signed_out;
        self.conversations.extend(other.conversations);
        if other.closed.is_some() {
            self.closed = other.closed;
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.list
            && !self.calls
            && !self.friends
            && self.conversations.is_empty()
            && !self.signed_out
            && self.closed.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConversationView {
    pub id: String,
    pub title: String,
    pub kind: v1::ConversationKind,
    pub members: Vec<StoredMember>,
    /// The group's creator (removes members; adding/renaming is open to every member on
    /// servers with `member_manage`).
    pub can_manage: bool,
    /// Calls to this user nobody answered, after the last read (FEATURES_PLAN 1.7).
    pub missed_calls: i64,
    /// Direct conversations: the other member.
    pub peer_user_id: String,
    pub peer_username: String,
    pub online: bool,
    pub unread: i64,
    pub last_text: String,
    pub last_at_ms: i64,
    pub can_send: bool,
    pub blocked_by_me: bool,
    pub draft: String,
    pub draft_reply_to: String,
    // ---- 2.x ----
    /// Unread messages that mention this user or everyone.
    pub unread_mentions: i64,
    /// Muted now (`muted_until_ms` is -1 = for ever, or a future time).
    pub muted: bool,
    pub muted_until_ms: i64,
    /// Pinned by this user (pinned conversations come first).
    pub pinned_at_ms: i64,
    /// "Saved messages".
    pub saved: bool,
    /// Group avatar hash, or the peer's for a direct conversation ("" = none).
    pub avatar: String,
    /// Names of the members typing now.
    pub typing: Vec<String>,
    /// Direct conversations: the peer's presence (`UserPresence`), status line and
    /// "last seen" (0 = online, unknown or hidden).
    pub peer_presence: i32,
    pub peer_status_text: String,
    pub peer_last_seen_ms: i64,
}

/// Reactions of one emoji on a message.
#[derive(Clone, Debug, PartialEq)]
pub struct ReactionView {
    pub emoji: String,
    pub count: usize,
    /// This user is among them (a click takes it back).
    pub mine: bool,
    /// Who reacted (shown on hover).
    pub names: Vec<String>,
}

/// A pinned message for the pins list.
#[derive(Clone, Debug, PartialEq)]
pub struct PinView {
    pub message_id: String,
    pub author_name: String,
    pub text: String,
    pub pinned_at_ms: i64,
}

/// A search result (online or from the cache).
#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub conversation_id: String,
    pub message_id: String,
    pub server_sequence: i64,
    pub author_name: String,
    pub text: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum MessageState {
    /// Someone else's message.
    #[default]
    Received,
    /// Queued, not yet confirmed by the server.
    Pending,
    /// The server refused it (reason); can be retried or discarded.
    Failed(String),
    Sent,
    Delivered,
    Read,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplyView {
    pub message_id: String,
    pub author_name: String,
    /// First line of the replied message ("" when deleted or not cached).
    pub text: String,
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessageView {
    /// Message id, or the nonce of a pending send.
    pub key: String,
    pub message_id: String,
    pub author_id: String,
    pub author_name: String,
    pub mine: bool,
    pub body: String,
    pub reply: Option<ReplyView>,
    pub created_at_ms: i64,
    pub edited: bool,
    pub deleted: bool,
    pub state: MessageState,
    pub server_sequence: i64,
    /// Nonce of the pending operation shown on this message (retry / discard), or "".
    pub pending_nonce: String,
    pub attachment: Option<v1::Attachment>,
    /// A line written by the server (group event, call); `body` is then its readable
    /// text for this user, built by [`crate::lines::service_text`].
    pub service: Option<v1::ServiceEvent>,
    /// A sticker id from the app's pack ("" = none).
    pub sticker: String,
    // ---- 2.x ----
    /// Every file of the message in order (album); the first is also `attachment`.
    pub attachments: Vec<v1::Attachment>,
    /// "Forwarded from …".
    pub forwarded_from: Option<v1::ForwardInfo>,
    pub reactions: Vec<ReactionView>,
    pub pinned: bool,
    /// Mentions this user (`@username`) or everyone.
    pub mentions_me: bool,
    /// Own messages: the other members who have read it ("who read").
    pub read_by: Vec<String>,
}

/// Feed page size used for catching up.
const PAGE: u32 = 500;

pub struct Engine {
    pub api: Api,
    pub cache: Cache,
    pub me: v1::User,
    pub calls: Vec<v1::ConversationCall>,
    /// The conversation on screen: its new messages count as read.
    open: Option<String>,
    upload_cancel: HashMap<String, Arc<AtomicBool>>,
    /// What the server can do (set after every connect).
    pub server: ServerInfo,
    /// (conversation, member) typing until then.
    typing: HashMap<(String, String), std::time::Instant>,
    /// When this device last told a conversation it is typing.
    typing_sent: HashMap<String, std::time::Instant>,
    /// Link previews asked this session (`None` = the page has none).
    previews: HashMap<String, Option<v1::LinkPreview>>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Engine {
    pub fn new(api: Api, cache: Cache, me: v1::User) -> Self {
        Self {
            api,
            cache,
            me,
            calls: Vec::new(),
            open: None,
            upload_cancel: HashMap::new(),
            server: ServerInfo::default(),
            typing: HashMap::new(),
            typing_sent: HashMap::new(),
            previews: HashMap::new(),
        }
    }

    pub fn open_conversation(&self) -> Option<&str> {
        self.open.as_deref()
    }

    /// Full resync: list, feeds, receipts, pending operations.
    pub async fn sync(&mut self) -> Result<Changes> {
        let mut ch = self.refresh_list().await?;
        ch.merge(self.refresh_calls().await?);
        for id in self.cache.conversation_ids()? {
            ch.merge(self.catch_up(&id).await?);
        }
        ch.merge(self.flush_pending().await?);
        if self.server.has("friends") {
            ch.merge(self.refresh_friends().await?);
        }
        Ok(ch)
    }

    async fn refresh_list(&mut self) -> Result<Changes> {
        let list = self.api.conversations().await?;
        let ids: Vec<String> = list
            .conversations
            .iter()
            .map(|c| c.conversation_id.clone())
            .collect();
        let mut rejoined = BTreeSet::new();
        for c in &list.conversations {
            if c.kind == v1::ConversationKind::Group as i32 {
                let old_revision = self
                    .cache
                    .members(&c.conversation_id)?
                    .into_iter()
                    .find(|m| m.user_id == self.me.user_id)
                    .map(|m| m.membership_revision);
                let new_revision = c
                    .members
                    .iter()
                    .find(|m| {
                        m.user
                            .as_ref()
                            .is_some_and(|u| u.user_id == self.me.user_id)
                    })
                    .map(|m| m.membership_revision);
                if old_revision.is_some() && old_revision != new_revision {
                    self.cache.reset_conversation(&c.conversation_id)?;
                    rejoined.insert(c.conversation_id.clone());
                }
            }
            self.cache.upsert_conversation(c)?;
        }
        let removed: Vec<_> = self
            .cache
            .conversation_ids()?
            .into_iter()
            .filter(|id| !ids.contains(id))
            .collect();
        self.cache.retain_conversations(&ids)?;
        let closed = self
            .open
            .as_ref()
            .filter(|id| !ids.contains(id) || rejoined.contains(*id))
            .cloned();
        if closed.is_some() {
            self.open = None;
        }
        Ok(Changes {
            list: true,
            conversations: ids.into_iter().chain(removed).collect(),
            closed,
            ..Default::default()
        })
    }

    /// Applies the change feed after the resume cursor, then acknowledges delivery.
    async fn catch_up(&mut self, conv: &str) -> Result<Changes> {
        let mut ch = Changes::default();
        let Some(c) = self.cache.conversation(conv)? else {
            return Ok(ch);
        };
        let mut cursor = c.applied_change_seq;
        if c.server_change_seq > cursor || cursor == 0 {
            loop {
                let page = match self.api.changes(conv, cursor, PAGE).await {
                    Ok(page) => page,
                    Err(e) if e.code() == Some(v1::ApiErrorCode::NotFound) => {
                        ch.merge(self.refresh_list().await?);
                        return Ok(ch);
                    }
                    Err(e) => return Err(e.into()),
                };
                for m in &page.messages {
                    if self.cache.apply_message(m)? {
                        ch.conv(conv);
                    }
                    cursor = cursor.max(m.change_seq);
                }
                if !page.has_more {
                    cursor = cursor.max(page.change_seq);
                    break;
                }
            }
            self.cache.set_applied(conv, cursor)?;
        }
        ch.merge(self.ack(conv).await?);
        Ok(ch)
    }

    /// Tells the server what this device has stored (delivered) and shown (read).
    async fn ack(&mut self, conv: &str) -> Result<Changes> {
        let mut ch = Changes::default();
        let newest = self.cache.max_sequence(conv)?;
        let Some(mine) = self
            .cache
            .members(conv)?
            .into_iter()
            .find(|m| m.user_id == self.me.user_id)
        else {
            return Ok(ch);
        };
        let read = if self.open.as_deref() == Some(conv) {
            newest
        } else {
            mine.read_sequence
        };
        if newest > mine.delivered_sequence || read > mine.read_sequence {
            let r = match self.api.mark_read(conv, newest, read).await {
                Ok(r) => r,
                Err(e) if e.code() == Some(v1::ApiErrorCode::NotFound) => {
                    return self.refresh_list().await;
                }
                Err(e) => return Err(e.into()),
            };
            if self.cache.apply_receipt(&r)? {
                ch.conv(conv);
            }
        }
        Ok(ch)
    }

    /// One live event from the WebSocket.
    pub async fn on_event(&mut self, body: S) -> Result<Changes> {
        let mut ch = Changes::default();
        match body {
            S::MessageCreated(e) | S::MessageEdited(e) | S::MessageDeleted(e) => {
                let Some(m) = e.message else { return Ok(ch) };
                let conv = m.conversation_id.clone();
                if self
                    .typing
                    .remove(&(conv.clone(), m.author_id.clone()))
                    .is_some()
                {
                    ch.conv(&conv);
                }
                if !m.client_nonce.is_empty() {
                    // Our own send confirmed through another path (or another device).
                    self.cache.remove_pending(&m.client_nonce)?;
                }
                match self.cache.conversation(&conv)? {
                    None => {
                        ch.merge(self.refresh_list().await?);
                        ch.merge(self.catch_up(&conv).await?);
                    }
                    Some(c) if m.change_seq <= c.applied_change_seq => {
                        // Duplicate (at-least-once delivery, or already fetched).
                        if !m.client_nonce.is_empty() {
                            ch.conv(&conv);
                        }
                    }
                    Some(c) if m.change_seq == c.applied_change_seq + 1 => {
                        self.cache.apply_message(&m)?;
                        self.cache.set_applied(&conv, m.change_seq)?;
                        ch.conv(&conv);
                        if m.author_id != self.me.user_id {
                            ch.merge(self.ack(&conv).await?);
                        }
                    }
                    Some(_) => {
                        // Gap: fetch what we missed (this message included).
                        self.cache.apply_message(&m)?;
                        ch.conv(&conv);
                        ch.merge(self.catch_up(&conv).await?);
                    }
                }
            }
            S::ReadUpdated(r) => {
                if self.cache.apply_receipt(&r)? {
                    ch.conv(&r.conversation_id);
                }
            }
            S::Typing(t) => {
                if t.user_id != self.me.user_id
                    && self.cache.conversation(&t.conversation_id)?.is_some()
                {
                    let until = std::time::Instant::now()
                        + std::time::Duration::from_millis(proto::TYPING_TTL_MS);
                    self.typing
                        .insert((t.conversation_id.clone(), t.user_id), until);
                    ch.conv(&t.conversation_id);
                }
            }
            S::PresenceChanged(p) => {
                if self.cache.apply_presence(&p)? {
                    ch.list = true;
                    ch.friends = true;
                    for id in self.cache.conversation_ids()? {
                        if self
                            .cache
                            .members(&id)?
                            .iter()
                            .any(|m| m.user_id == p.user_id)
                        {
                            ch.conversations.insert(id);
                        }
                    }
                }
            }
            S::ConversationUpdated(u) => {
                ch.merge(self.refresh_list().await?);
                ch.merge(self.refresh_calls().await?);
                ch.merge(self.catch_up(&u.conversation_id).await?);
            }
            S::SessionRevoked(_) => ch.signed_out = true,
            // A connection test is nobody else's business and not a conversation call.
            S::CallStarted(c) | S::CallParticipantJoined(c) | S::CallEnded(c) if c.echo => {}
            S::CallParticipantLeft(c) | S::CallParticipantUpdated(c) if c.echo => {}
            // 2.x phase 3: a voice state change carries the whole call; no refetch.
            S::CallParticipantUpdated(c) => {
                if let Some(old) = self.calls.iter_mut().find(|x| x.call_id == c.call_id) {
                    if c.revision >= old.revision {
                        *old = c;
                    }
                } else {
                    self.calls.push(c);
                }
                ch.calls = true;
            }
            S::CallStarted(_)
            | S::CallParticipantJoined(_)
            | S::CallParticipantLeft(_)
            | S::CallEnded(_) => {
                ch.merge(self.refresh_calls().await?);
            }
            _ => {}
        }
        Ok(ch)
    }

    // ---- Writes ----

    pub async fn refresh_calls(&mut self) -> Result<Changes> {
        self.calls = self.api.calls().await?.calls;
        Ok(Changes {
            calls: true,
            ..Default::default()
        })
    }

    fn queue(
        &mut self,
        op: Op,
        conv: &str,
        message_id: &str,
        body: &str,
        reply_to: &str,
    ) -> Result<String> {
        if self.cache.conversation(conv)?.is_none() {
            return Err(Error::Invalid("unknown conversation".into()));
        }
        let nonce = uuid::Uuid::new_v4().to_string();
        self.cache.add_pending(&PendingOp {
            nonce: nonce.clone(),
            conversation_id: conv.into(),
            op,
            message_id: message_id.into(),
            body: body.into(),
            reply_to_id: reply_to.into(),
            created_at_ms: now_ms(),
            failed: None,
            attachment: None,
            attachment_path: String::new(),
            sticker: String::new(),
            ..Default::default()
        })?;
        Ok(nonce)
    }

    /// Queues a sticker from the app's pack (sent by id).
    pub fn queue_sticker(&mut self, conv: &str, sticker: &str, reply_to: &str) -> Result<String> {
        if !proto::valid_sticker(sticker) {
            return Err(Error::Invalid("unknown sticker".into()));
        }
        if self.cache.conversation(conv)?.is_none() {
            return Err(Error::Invalid("unknown conversation".into()));
        }
        let nonce = uuid::Uuid::new_v4().to_string();
        self.cache.add_pending(&PendingOp {
            nonce: nonce.clone(),
            conversation_id: conv.into(),
            op: Op::Send,
            message_id: String::new(),
            body: String::new(),
            reply_to_id: reply_to.into(),
            created_at_ms: now_ms(),
            failed: None,
            attachment: None,
            attachment_path: String::new(),
            sticker: sticker.into(),
            ..Default::default()
        })?;
        Ok(nonce)
    }

    /// Queues a message (shown as pending at once); `flush_pending` sends it.
    pub fn queue_send(&mut self, conv: &str, body: &str, reply_to: &str) -> Result<String> {
        proto::validate_message_body(body).map_err(|e| Error::Invalid(e.to_string()))?;
        let nonce = self.queue(Op::Send, conv, "", body, reply_to)?;
        self.cache.set_draft(conv, "", "")?;
        Ok(nonce)
    }

    pub fn queue_file(
        &mut self,
        conv: &str,
        body: &str,
        reply_to: &str,
        path: &std::path::Path,
    ) -> Result<String> {
        self.queue_files(conv, body, reply_to, &[path.to_path_buf()], None)
    }

    /// A file of the queue: metadata from the disk, a fresh id.
    fn local_attachment(path: &std::path::Path) -> Result<v1::Attachment> {
        let metadata = std::fs::metadata(path)
            .map_err(|e| Error::Invalid(format!("cannot read the file: {e}")))?;
        if !metadata.is_file() || metadata.len() > proto::MAX_ATTACHMENT_BYTES as u64 {
            return Err(Error::Invalid(
                "file is not regular or exceeds 25 MiB".into(),
            ));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .ok_or_else(|| Error::Invalid("invalid file name".into()))?;
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let image = matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp");
        Ok(v1::Attachment {
            attachment_id: uuid::Uuid::new_v4().to_string(),
            file_name: name,
            content_type: if image {
                format!("image/{extension}")
            } else {
                "application/octet-stream".into()
            },
            size_bytes: metadata.len(),
            sha256: String::new(),
            image,
            ..Default::default()
        })
    }

    /// Queues one message with up to 10 files (an album on servers with "albums"); with
    /// `voice` = (duration, waveform) the single file is a voice message (Ogg Opus).
    pub fn queue_files(
        &mut self,
        conv: &str,
        body: &str,
        reply_to: &str,
        paths: &[std::path::PathBuf],
        voice: Option<(u32, Vec<u8>)>,
    ) -> Result<String> {
        if !body.is_empty() {
            proto::validate_message_body(body).map_err(|e| Error::Invalid(e.to_string()))?;
        }
        if self.cache.conversation(conv)?.is_none() {
            return Err(Error::Invalid("unknown conversation".into()));
        }
        if paths.is_empty() || paths.len() > proto::MAX_ALBUM {
            return Err(Error::Invalid("send 1 to 10 files at once".into()));
        }
        if paths.len() > 1 && !self.server.has("albums") {
            return Err(Error::Invalid(
                "this server takes one file per message".into(),
            ));
        }
        let mut attachments = paths
            .iter()
            .map(|p| Self::local_attachment(p))
            .collect::<Result<Vec<_>>>()?;
        if let Some((duration_ms, waveform)) = voice {
            if paths.len() != 1 || !self.server.has("voice_messages") {
                return Err(Error::Invalid("voice messages are not available".into()));
            }
            let a = &mut attachments[0];
            a.voice = true;
            a.duration_ms = duration_ms;
            a.waveform = waveform
                .into_iter()
                .take(proto::MAX_WAVEFORM_BARS)
                .collect();
            a.content_type = "audio/ogg".into();
        }
        let paths: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let nonce = uuid::Uuid::new_v4().to_string();
        self.cache.add_pending(&PendingOp {
            nonce: nonce.clone(),
            conversation_id: conv.into(),
            op: Op::Send,
            message_id: String::new(),
            body: body.into(),
            reply_to_id: reply_to.into(),
            created_at_ms: now_ms(),
            failed: None,
            attachment: attachments.first().cloned(),
            attachment_path: paths[0].clone(),
            sticker: String::new(),
            attachments: if attachments.len() > 1 || attachments[0].voice {
                attachments
            } else {
                Vec::new()
            },
            attachment_paths: if paths.len() > 1 { paths } else { Vec::new() },
            forward_from_id: String::new(),
        })?;
        self.cache.set_draft(conv, "", "")?;
        self.upload_cancel
            .insert(nonce.clone(), Arc::new(AtomicBool::new(false)));
        Ok(nonce)
    }

    /// Queues a forward of `message_id` (any conversation this user reads) to `conv`.
    pub fn queue_forward(&mut self, conv: &str, message_id: &str) -> Result<String> {
        if !self.server.has("forward") {
            return Err(Error::Invalid(
                "forwarding is not available on this server".into(),
            ));
        }
        proto::validate_id(message_id).map_err(|e| Error::Invalid(e.to_string()))?;
        if self.cache.conversation(conv)?.is_none() {
            return Err(Error::Invalid("unknown conversation".into()));
        }
        let nonce = uuid::Uuid::new_v4().to_string();
        self.cache.add_pending(&PendingOp {
            nonce: nonce.clone(),
            conversation_id: conv.into(),
            op: Op::Send,
            created_at_ms: now_ms(),
            forward_from_id: message_id.into(),
            ..Default::default()
        })?;
        Ok(nonce)
    }

    pub fn queue_edit(&mut self, conv: &str, message_id: &str, body: &str) -> Result<String> {
        proto::validate_message_body(body).map_err(|e| Error::Invalid(e.to_string()))?;
        self.queue(Op::Edit, conv, message_id, body, "")
    }

    pub fn queue_delete(&mut self, conv: &str, message_id: &str) -> Result<String> {
        self.queue(Op::Delete, conv, message_id, "", "")
    }

    /// Sends pending operations in order. A network failure stops the run (kept for the
    /// next one); a refusal marks that operation failed and goes on.
    pub async fn flush_pending(&mut self) -> Result<Changes> {
        let mut ch = Changes::default();
        for p in self.cache.pending()? {
            if p.failed.is_some() {
                continue;
            }
            let result: Result<v1::ChatMessage> = async {
                let mut attachment_id = p
                    .attachment
                    .as_ref()
                    .map(|a| a.attachment_id.clone())
                    .unwrap_or_default();
                let mut album = Vec::new();
                if p.attachment_paths.len() > 1 {
                    // An album: upload what is not uploaded yet, remembering each.
                    let mut files = p.attachments.clone();
                    let mut paths = p.attachment_paths.clone();
                    for i in 0..files.len().min(paths.len()) {
                        if paths[i].is_empty() {
                            continue;
                        }
                        let cancel = self
                            .upload_cancel
                            .entry(p.nonce.clone())
                            .or_insert_with(|| Arc::new(AtomicBool::new(false)))
                            .clone();
                        let uploaded = self
                            .api
                            .upload_attachment(
                                &p.conversation_id,
                                &files[i].attachment_id,
                                std::path::Path::new(&paths[i]),
                                Some(&cancel),
                            )
                            .await?;
                        files[i] = uploaded;
                        paths[i].clear();
                        self.cache
                            .set_pending_attachments(&p.nonce, &files, &paths)?;
                    }
                    album = files.iter().map(|a| a.attachment_id.clone()).collect();
                    attachment_id.clear();
                } else if let Some(file) = &p.attachment
                    && !p.attachment_path.is_empty()
                {
                    let cancel = self
                        .upload_cancel
                        .entry(p.nonce.clone())
                        .or_insert_with(|| Arc::new(AtomicBool::new(false)))
                        .clone();
                    // A voice message carries its length and waveform.
                    let voice = p.attachments.first().filter(|a| a.voice);
                    let extra: Vec<(&str, String)> = match voice {
                        Some(v) => vec![
                            ("voice", "1".into()),
                            ("duration_ms", v.duration_ms.to_string()),
                            ("waveform", hex::encode(&v.waveform)),
                        ],
                        None => Vec::new(),
                    };
                    let uploaded = self
                        .api
                        .upload_attachment_with(
                            &p.conversation_id,
                            &file.attachment_id,
                            std::path::Path::new(&p.attachment_path),
                            Some(&cancel),
                            &extra,
                        )
                        .await?;
                    self.cache.set_pending_attachment(&p.nonce, &uploaded)?;
                    attachment_id = uploaded.attachment_id;
                }
                self.upload_cancel.remove(&p.nonce);
                Ok(match p.op {
                    Op::Send => {
                        self.api
                            .send_message(
                                &p.conversation_id,
                                &v1::SendMessageRequest {
                                    client_nonce: p.nonce.clone(),
                                    body: p.body.clone(),
                                    reply_to_id: p.reply_to_id.clone(),
                                    attachment_id,
                                    sticker: p.sticker.clone(),
                                    attachment_ids: album,
                                    forward_from_id: p.forward_from_id.clone(),
                                },
                            )
                            .await?
                    }
                    Op::Edit => {
                        self.api
                            .edit_message(&p.conversation_id, &p.message_id, &p.body)
                            .await?
                    }
                    Op::Delete => {
                        self.api
                            .delete_message(&p.conversation_id, &p.message_id)
                            .await?
                    }
                })
            }
            .await;
            match result {
                Ok(m) => {
                    self.cache.apply_message(&m)?;
                    self.cache.remove_pending(&p.nonce)?;
                    ch.conv(&p.conversation_id);
                }
                Err(e) if e.is_unauthenticated() => return Err(e),
                Err(Error::Api(e)) if e.is_transient() => break,
                Err(e) => {
                    self.cache.fail_pending(&p.nonce, &e.to_string())?;
                    ch.conv(&p.conversation_id);
                }
            }
        }
        Ok(ch)
    }

    pub fn retry(&mut self, nonce: &str) -> Result<bool> {
        if let Some(cancel) = self.upload_cancel.get(nonce) {
            cancel.store(false, Ordering::Relaxed);
        }
        Ok(self.cache.retry_pending(nonce)?)
    }

    pub fn discard(&mut self, nonce: &str) -> Result<()> {
        self.upload_cancel
            .entry(nonce.into())
            .or_default()
            .store(true, Ordering::Relaxed);
        self.cache.remove_pending(nonce)?;
        self.upload_cancel.remove(nonce);
        Ok(())
    }

    /// Marks `conv` as the one on screen (its messages become read).
    pub async fn open(&mut self, conv: Option<&str>) -> Result<Changes> {
        if let Some(id) = conv
            && self.cache.conversation(id)?.is_none()
        {
            self.open = None;
            return Ok(Changes {
                list: true,
                closed: Some(id.to_owned()),
                ..Default::default()
            });
        }
        self.open = conv.map(str::to_owned);
        match conv {
            Some(c) => self.ack(c).await,
            None => Ok(Changes::default()),
        }
    }

    /// Finds a user by exact username and opens (or creates) the direct conversation.
    pub async fn start_direct(&mut self, username: &str) -> Result<(String, Changes)> {
        proto::validate_username(username).map_err(|_| Error::Invalid("no such user".into()))?;
        let user = self.api.lookup(username).await?;
        let conv = self.api.create_direct(&user.user_id).await?;
        self.cache.upsert_conversation(&conv)?;
        let mut ch = Changes::default();
        ch.conv(&conv.conversation_id);
        ch.merge(self.catch_up(&conv.conversation_id).await?);
        Ok((conv.conversation_id, ch))
    }

    pub async fn set_blocked(&mut self, user_id: &str, blocked: bool) -> Result<Changes> {
        if blocked {
            self.api.block(user_id).await?;
        } else {
            self.api.unblock(user_id).await?;
        }
        self.refresh_list().await
    }

    pub async fn create_group(
        &mut self,
        title: &str,
        usernames: &[String],
    ) -> Result<(String, Changes)> {
        proto::validate_group_title(title).map_err(|e| Error::Invalid(e.to_string()))?;
        let conv = self.api.create_group(title, usernames).await?;
        // Refetch instead of trusting a mutation response that another device may
        // already have superseded by the time its HTTP answer arrives.
        let ch = self.sync().await?;
        Ok((conv.conversation_id, ch))
    }

    pub async fn rename_group(&mut self, conv: &str, title: &str) -> Result<Changes> {
        proto::validate_group_title(title).map_err(|e| Error::Invalid(e.to_string()))?;
        self.api.rename_group(conv, title).await?;
        self.refresh_list().await
    }

    pub async fn add_group_member(&mut self, conv: &str, username: &str) -> Result<Changes> {
        self.api.add_group_member(conv, username).await?;
        self.refresh_list().await
    }

    pub async fn remove_group_member(&mut self, conv: &str, user: &str) -> Result<Changes> {
        self.api.remove_group_member(conv, user).await?;
        self.refresh_list().await
    }

    /// Leaves a group: the server drops our access, the refreshed list drops the cache.
    pub async fn leave_group(&mut self, conv: &str) -> Result<Changes> {
        self.api.leave_group(conv).await?;
        self.refresh_list().await
    }

    /// Clears the history for this user (`hide`: "delete chat" until something new).
    pub async fn clear_history(&mut self, conv: &str, hide: bool) -> Result<Changes> {
        self.api.clear_history(conv, hide).await?;
        let mut ch = self.refresh_list().await?;
        ch.conv(conv);
        Ok(ch)
    }

    // ---- 2.x phase 2: messaging ----

    /// Puts (or takes back) a reaction; the answer and the feed carry the result.
    pub async fn react(
        &mut self,
        conv: &str,
        message_id: &str,
        emoji: &str,
        remove: bool,
    ) -> Result<Changes> {
        proto::validate_reaction(emoji).map_err(|e| Error::Invalid(e.to_string()))?;
        let m = self.api.react(conv, message_id, emoji, remove).await?;
        let mut ch = Changes::default();
        if self.cache.apply_message(&m)? {
            ch.conv(conv);
        }
        Ok(ch)
    }

    pub async fn pin(&mut self, conv: &str, message_id: &str, pinned: bool) -> Result<Changes> {
        let m = self.api.pin(conv, message_id, pinned).await?;
        self.cache.apply_message(&m)?;
        // The "pinned" service line arrives as an event; fetch it now in any case.
        let mut ch = self.catch_up(conv).await?;
        ch.conv(conv);
        Ok(ch)
    }

    /// Pinned messages of a conversation, newest pin first.
    pub async fn pins(&mut self, conv: &str) -> Result<Vec<PinView>> {
        let page = self.api.pins(conv).await?;
        let members = self.cache.members(conv)?;
        Ok(page
            .messages
            .iter()
            .map(|m| PinView {
                message_id: m.message_id.clone(),
                author_name: members
                    .iter()
                    .find(|p| p.user_id == m.author_id)
                    .map_or(m.author_display_name.clone(), |p| p.display_name.clone()),
                text: preview_text(m),
                pinned_at_ms: m.pinned_at_ms,
            })
            .collect())
    }

    /// "Delete for me" (this user's devices only).
    pub async fn hide(&mut self, conv: &str, ids: &[String]) -> Result<Changes> {
        if ids.is_empty() {
            return Ok(Changes::default());
        }
        for chunk in ids.chunks(proto::MAX_HIDE_BATCH) {
            self.api.hide(conv, chunk).await?;
        }
        let mut ch = self.catch_up(conv).await?;
        ch.conv(conv);
        Ok(ch)
    }

    /// Tells the others this user is typing, at most once per
    /// [`proto::TYPING_INTERVAL_MS`] per conversation. Never fails the caller.
    pub async fn typing(&mut self, conv: &str) -> Result<()> {
        if !self.server.has("typing") {
            return Ok(());
        }
        let now = std::time::Instant::now();
        if self.typing_sent.get(conv).is_some_and(|t| {
            now.duration_since(*t) < std::time::Duration::from_millis(proto::TYPING_INTERVAL_MS)
        }) {
            return Ok(());
        }
        self.typing_sent.insert(conv.to_owned(), now);
        match self.api.typing(conv).await {
            Err(e) if e.is_unauthenticated() => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Typing indications that ran out: the views to redraw.
    pub fn expire_typing(&mut self) -> Changes {
        let now = std::time::Instant::now();
        let mut ch = Changes::default();
        self.typing.retain(|(conv, _), until| {
            let live = *until > now;
            if !live {
                ch.list = true;
                ch.conversations.insert(conv.clone());
            }
            live
        });
        ch
    }

    /// When the next typing indication runs out.
    pub fn next_typing_expiry(&self) -> Option<std::time::Instant> {
        self.typing.values().min().copied()
    }

    /// Mute (`Some(0)` unmutes, `Some(-1)` for ever) and pin, for all devices.
    pub async fn chat_settings(
        &mut self,
        conv: &str,
        muted_until_ms: Option<i64>,
        pinned: Option<bool>,
    ) -> Result<Changes> {
        let c = self
            .api
            .conversation_settings(conv, muted_until_ms, pinned)
            .await?;
        self.cache.upsert_conversation(&c)?;
        let mut ch = Changes::default();
        ch.conv(conv);
        Ok(ch)
    }

    /// Opens "Saved messages" (created by the server on first use).
    pub async fn open_saved(&mut self) -> Result<(String, Changes)> {
        let c = self.api.saved().await?;
        self.cache.upsert_conversation(&c)?;
        let mut ch = self.catch_up(&c.conversation_id).await?;
        ch.conv(&c.conversation_id);
        Ok((c.conversation_id, ch))
    }

    // ---- 2.x phase 4: search and media ----

    /// Searches on the server when it can (feature "search"), else in the cache (text
    /// only, word prefixes). Returns the hits, the next cursor and whether it was offline.
    pub async fn search(&mut self, q: &SearchQuery) -> Result<(Vec<SearchHit>, String, bool)> {
        let limit = if q.limit == 0 { 20 } else { q.limit };
        if self.server.has("search") {
            match self.api.search(q).await {
                Ok(r) => {
                    return Ok((
                        r.messages.iter().map(|m| self.hit(m)).collect(),
                        r.next_cursor,
                        false,
                    ));
                }
                Err(ApiError::Network(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let conv = (!q.conversation_id.is_empty()).then_some(q.conversation_id.as_str());
        let found = self.cache.search(&q.text, conv, limit)?;
        Ok((
            found
                .iter()
                .filter(|m| q.from_user_id.is_empty() || m.author_id == q.from_user_id)
                .map(|m| self.hit(m))
                .collect(),
            String::new(),
            true,
        ))
    }

    fn hit(&self, m: &v1::ChatMessage) -> SearchHit {
        let name = self
            .cache
            .members(&m.conversation_id)
            .ok()
            .and_then(|list| list.into_iter().find(|p| p.user_id == m.author_id))
            .map_or(m.author_display_name.clone(), |p| p.display_name);
        SearchHit {
            conversation_id: m.conversation_id.clone(),
            message_id: m.message_id.clone(),
            server_sequence: m.server_sequence,
            author_name: name,
            text: preview_text(m),
            created_at_ms: m.created_at_ms,
        }
    }

    /// One page of a conversation's media / files / voice / links, newest first.
    pub async fn media(
        &mut self,
        conv: &str,
        kind: &str,
        before: i64,
    ) -> Result<(Vec<v1::ChatMessage>, bool)> {
        let page = self.api.media(conv, kind, before, 50).await?;
        Ok((page.messages, page.has_more))
    }

    /// The preview of a link (asked once per session; `None` = none or switched off).
    pub async fn link_preview(&mut self, url: &str) -> Result<Option<v1::LinkPreview>> {
        if let Some(p) = self.previews.get(url) {
            return Ok(p.clone());
        }
        if !self.server.has("link_previews") {
            return Ok(None);
        }
        let p = match self.api.link_preview(url).await {
            Ok(p) => Some(p),
            Err(e) if e.code() == Some(v1::ApiErrorCode::NotFound) => None,
            Err(e) => return Err(e.into()),
        };
        self.previews.insert(url.to_owned(), p.clone());
        Ok(p)
    }

    // ---- 2.x phase 5: profile and friends ----

    pub async fn refresh_friends(&mut self) -> Result<Changes> {
        let list = self.api.friends().await?;
        self.cache.set_friends(&list.users)?;
        Ok(Changes {
            friends: true,
            ..Default::default()
        })
    }

    pub async fn add_friend(&mut self, username: &str) -> Result<Changes> {
        proto::validate_username(username).map_err(|_| Error::Invalid("no such user".into()))?;
        let user = self.api.lookup(username).await?;
        self.api.add_friend(&user.user_id).await?;
        self.refresh_friends().await
    }

    pub async fn remove_friend(&mut self, user_id: &str) -> Result<Changes> {
        self.api.remove_friend(user_id).await?;
        self.refresh_friends().await
    }

    pub fn friends(&self) -> Result<Vec<v1::User>> {
        Ok(self.cache.friends()?)
    }

    /// A group's avatar (`None` removes it); every member gets the service line.
    pub async fn set_group_avatar(
        &mut self,
        conv: &str,
        path: Option<&std::path::Path>,
    ) -> Result<Changes> {
        let c = match path {
            Some(p) => self.api.set_group_avatar(conv, p).await?,
            None => self.api.remove_group_avatar(conv).await?,
        };
        self.cache.upsert_conversation(&c)?;
        let mut ch = self.catch_up(conv).await?;
        ch.conv(conv);
        Ok(ch)
    }

    pub fn save_draft(&mut self, conv: &str, body: &str, reply_to: &str) -> Result<()> {
        if self.cache.conversation(conv)?.is_none() {
            return Err(Error::Invalid("unknown conversation".into()));
        }
        Ok(self.cache.set_draft(conv, body, reply_to)?)
    }

    // ---- Views ----

    pub fn conversation_views(&self) -> Result<Vec<ConversationView>> {
        let mut out = Vec::new();
        for c in self.cache.conversations()? {
            let members = self.cache.members(&c.id)?;
            let me = members.iter().find(|m| m.user_id == self.me.user_id);
            let kind = v1::ConversationKind::try_from(c.kind).unwrap_or_default();
            let peer = members
                .iter()
                .find(|m| kind == v1::ConversationKind::Direct && m.user_id != self.me.user_id);
            let my_read = me.map_or(0, |m| m.read_sequence);
            let msgs = self.cache.messages(&c.id, None, 200)?;
            let unread_msgs = || {
                msgs.iter().filter(|m| {
                    m.server_sequence > my_read && m.author_id != self.me.user_id && !m.deleted
                })
            };
            let unread = unread_msgs().count() as i64;
            let unread_mentions = unread_msgs()
                .filter(|m| m.mention_all || m.mentions.contains(&self.me.user_id))
                .count() as i64;
            let now = now_ms();
            let typing: Vec<String> = members
                .iter()
                .filter(|m| {
                    self.typing
                        .get(&(c.id.clone(), m.user_id.clone()))
                        .is_some_and(|t| *t > std::time::Instant::now())
                })
                .map(|m| m.display_name.clone())
                .collect();
            let missed_calls = unread_msgs()
                .filter(|m| {
                    m.service
                        .as_ref()
                        .is_some_and(|e| crate::lines::is_missed_call(e, false))
                })
                .count() as i64;
            let last = msgs.last();
            let direct = kind == v1::ConversationKind::Direct;
            let (draft, draft_reply_to) = self.cache.draft(&c.id)?;
            out.push(ConversationView {
                title: if c.title.is_empty() {
                    peer.map(|p| p.display_name.clone()).unwrap_or_default()
                } else {
                    c.title.clone()
                },
                peer_user_id: peer.map(|p| p.user_id.clone()).unwrap_or_default(),
                peer_username: peer.map(|p| p.username.clone()).unwrap_or_default(),
                online: peer.is_some_and(|p| p.online),
                unread,
                last_text: last
                    .map(|m| {
                        if let Some(e) = &m.service {
                            let author = members
                                .iter()
                                .find(|p| p.user_id == m.author_id)
                                .map_or(m.author_display_name.as_str(), |p| {
                                    p.display_name.as_str()
                                });
                            crate::lines::service_text(
                                e,
                                &crate::lines::LineContext {
                                    author_name: author,
                                    author_is_me: m.author_id == self.me.user_id,
                                    my_user_id: &self.me.user_id,
                                    direct,
                                },
                            )
                        } else {
                            preview_text(m)
                        }
                    })
                    .unwrap_or_default(),
                last_at_ms: last.map_or(c.created_at_ms, |m| m.created_at_ms),
                can_send: c.can_send,
                blocked_by_me: c.blocked_by_me,
                draft,
                draft_reply_to,
                missed_calls,
                unread_mentions,
                muted: c.muted_until_ms == proto::MUTED_FOREVER || c.muted_until_ms > now,
                muted_until_ms: c.muted_until_ms,
                pinned_at_ms: c.pinned_at_ms,
                saved: c.saved,
                avatar: if direct {
                    peer.map(|p| p.avatar.clone()).unwrap_or_default()
                } else {
                    c.avatar.clone()
                },
                typing,
                peer_presence: peer.map_or(0, |p| p.presence),
                peer_status_text: peer
                    .filter(|p| p.status_expires_at_ms == 0 || p.status_expires_at_ms > now)
                    .map(|p| p.status_text.clone())
                    .unwrap_or_default(),
                peer_last_seen_ms: peer.map_or(0, |p| p.last_seen_at_ms),
                id: c.id,
                kind,
                can_manage: kind == v1::ConversationKind::Group
                    && me.is_some_and(|m| m.role == v1::MemberRole::Creator as i32),
                members,
            });
        }
        // Pinned first (in the order they were pinned), then the most recent activity.
        out.sort_by(|a, b| {
            (b.pinned_at_ms > 0)
                .cmp(&(a.pinned_at_ms > 0))
                .then(a.pinned_at_ms.cmp(&b.pinned_at_ms))
                .then(b.last_at_ms.cmp(&a.last_at_ms))
                .then(a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// The newest `limit` messages of `conv` plus pending operations, oldest first.
    pub fn message_views(&self, conv: &str, limit: u32) -> Result<Vec<MessageView>> {
        let members = self.cache.members(conv)?;
        let direct = self
            .cache
            .conversation(conv)?
            .is_some_and(|c| c.kind == v1::ConversationKind::Direct as i32);
        let name = |id: &str| {
            members
                .iter()
                .find(|m| m.user_id == id)
                .map(|m| m.display_name.clone())
                .unwrap_or_else(|| "?".into())
        };
        // Own message state from the other members' receipts (lowest of them).
        let others: Vec<_> = members
            .iter()
            .filter(|m| m.user_id != self.me.user_id)
            .collect();
        let read = others.iter().map(|m| m.read_sequence).min().unwrap_or(0);
        let delivered = others
            .iter()
            .map(|m| m.delivered_sequence)
            .min()
            .unwrap_or(0);
        let pending = self.cache.pending()?;
        let reply_view = |id: &str| -> Result<Option<ReplyView>> {
            if id.is_empty() {
                return Ok(None);
            }
            Ok(Some(match self.cache.message(id)? {
                Some(r) => ReplyView {
                    message_id: id.into(),
                    author_name: if !members.iter().any(|m| m.user_id == r.author_id)
                        && !r.author_display_name.is_empty()
                    {
                        r.author_display_name.clone()
                    } else {
                        name(&r.author_id)
                    },
                    text: first_line(&r.body),
                    deleted: r.deleted,
                },
                None => ReplyView {
                    message_id: id.into(),
                    author_name: String::new(),
                    text: String::new(),
                    deleted: false,
                },
            }))
        };
        let reactions = |m: &v1::ChatMessage| -> Vec<ReactionView> {
            m.reactions
                .iter()
                .map(|r| ReactionView {
                    emoji: r.emoji.clone(),
                    count: r.user_ids.len(),
                    mine: r.user_ids.contains(&self.me.user_id),
                    names: r.user_ids.iter().map(|u| name(u)).collect(),
                })
                .collect()
        };
        let mut out = Vec::new();
        for m in self.cache.messages(conv, None, limit)? {
            let mine = m.author_id == self.me.user_id;
            let read_by: Vec<String> = if mine && m.service.is_none() {
                others
                    .iter()
                    .filter(|o| o.read_sequence >= m.server_sequence)
                    .map(|o| o.display_name.clone())
                    .collect()
            } else {
                Vec::new()
            };
            let mut v = MessageView {
                key: m.message_id.clone(),
                message_id: m.message_id.clone(),
                author_name: if !members.iter().any(|p| p.user_id == m.author_id)
                    && !m.author_display_name.is_empty()
                {
                    m.author_display_name.clone()
                } else {
                    name(&m.author_id)
                },
                author_id: m.author_id.clone(),
                mine,
                body: m.body.clone(),
                reply: reply_view(&m.reply_to_id)?,
                created_at_ms: m.created_at_ms,
                edited: m.edited_at_ms > 0,
                deleted: m.deleted,
                state: if !mine {
                    MessageState::Received
                } else if read >= m.server_sequence {
                    MessageState::Read
                } else if delivered >= m.server_sequence {
                    MessageState::Delivered
                } else {
                    MessageState::Sent
                },
                server_sequence: m.server_sequence,
                pending_nonce: String::new(),
                attachment: m.attachment.clone(),
                service: m.service.clone(),
                sticker: m.sticker.clone(),
                attachments: if m.attachments.is_empty() {
                    m.attachment.iter().cloned().collect()
                } else {
                    m.attachments.clone()
                },
                forwarded_from: m.forwarded_from.clone(),
                reactions: reactions(&m),
                pinned: m.pinned_at_ms > 0,
                mentions_me: !mine && (m.mention_all || m.mentions.contains(&self.me.user_id)),
                read_by,
            };
            if let Some(e) = &v.service {
                v.body = crate::lines::service_text(
                    e,
                    &crate::lines::LineContext {
                        author_name: &v.author_name,
                        author_is_me: mine,
                        my_user_id: &self.me.user_id,
                        direct,
                    },
                );
            }
            // A queued edit or delete shows its result, marked pending/failed.
            for p in pending.iter().filter(|p| p.message_id == m.message_id) {
                let state = p
                    .failed
                    .clone()
                    .map_or(MessageState::Pending, MessageState::Failed);
                match p.op {
                    Op::Edit => {
                        v.body = p.body.clone();
                        v.edited = true;
                    }
                    Op::Delete => {
                        v.body.clear();
                        v.deleted = true;
                    }
                    Op::Send => {}
                }
                v.state = state;
                v.pending_nonce = p.nonce.clone();
            }
            out.push(v);
        }
        for p in pending
            .iter()
            .filter(|p| p.op == Op::Send && p.conversation_id == conv)
        {
            // A queued forward shows the forwarded text if it is cached.
            let source = (!p.forward_from_id.is_empty())
                .then(|| self.cache.message(&p.forward_from_id).ok().flatten())
                .flatten();
            out.push(MessageView {
                key: p.nonce.clone(),
                message_id: String::new(),
                author_id: self.me.user_id.clone(),
                author_name: self.me.display_name.clone(),
                mine: true,
                body: source.as_ref().map_or(p.body.clone(), |m| m.body.clone()),
                reply: reply_view(&p.reply_to_id)?,
                created_at_ms: p.created_at_ms,
                edited: false,
                deleted: false,
                state: p
                    .failed
                    .clone()
                    .map_or(MessageState::Pending, MessageState::Failed),
                server_sequence: 0,
                pending_nonce: p.nonce.clone(),
                attachment: p.attachment.clone(),
                service: None,
                sticker: p.sticker.clone(),
                attachments: if p.attachments.is_empty() {
                    p.attachment.iter().cloned().collect()
                } else {
                    p.attachments.clone()
                },
                forwarded_from: source.as_ref().map(|m| {
                    m.forwarded_from.clone().unwrap_or(v1::ForwardInfo {
                        user_id: m.author_id.clone(),
                        display_name: m.author_display_name.clone(),
                    })
                }),
                reactions: Vec::new(),
                pinned: false,
                mentions_me: false,
                read_by: Vec::new(),
            });
        }
        Ok(out)
    }
}

/// One line about a message for lists (last message, pins, search).
fn preview_text(m: &v1::ChatMessage) -> String {
    if !m.sticker.is_empty() {
        "Стикер".into()
    } else if m.body.is_empty() && !m.deleted {
        let files = if m.attachments.is_empty() {
            m.attachment.iter().collect::<Vec<_>>()
        } else {
            m.attachments.iter().collect()
        };
        match files.first() {
            None => String::new(),
            Some(a) if a.voice => "Голосовое сообщение".into(),
            Some(_) if files.len() > 1 && files.iter().all(|f| f.image) => {
                format!("Альбом · {}", files.len())
            }
            Some(a) if a.image => "Фото".into(),
            Some(_) => "Файл".into(),
        }
    } else {
        first_line(&m.body)
    }
}

fn first_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or("");
    let mut out: String = line.chars().take(80).collect();
    if line.chars().count() > 80 || s.lines().nth(1).is_some() {
        out.push('…');
    }
    out
}
