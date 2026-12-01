//! Local SQLite cache (spec §7, §10; ADR 0013 §11): conversation snapshots, members with
//! receipts, messages, pending operations, drafts, settings.
//!
//! * One file per server and user; the schema version is `PRAGMA user_version`.
//! * Server data is applied idempotently: a message row is replaced only by a newer
//!   `change_seq`, so events, retries and resync pages can arrive in any order.
//! * Deleted messages keep only their tombstone (empty body); `secure_delete` zeroes the
//!   freed pages so the text does not linger in the file.
//! * A file that fails to open, check or migrate is moved aside (`*.corrupt-<n>`) and a
//!   new cache is built from the server.
//! * 2.x (schema 6): the newer message fields (album, reactions, pin, forward, mentions)
//!   are kept as an encoded `ChatMessage` in `messages.extra`; messages "deleted for me"
//!   stay as hidden tombstones (so an older copy cannot come back); an FTS5 index over
//!   the members' own text serves offline search.

use std::path::{Path, PathBuf};

use prost::Message as _;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use turbo_pancake_protocol::v1;

#[derive(Serialize, Deserialize)]
struct AttachmentJson {
    attachment_id: String,
    file_name: String,
    content_type: String,
    size_bytes: u64,
    sha256: String,
    image: bool,
}

fn attachment_json(a: Option<&v1::Attachment>) -> String {
    a.and_then(|a| {
        serde_json::to_string(&AttachmentJson {
            attachment_id: a.attachment_id.clone(),
            file_name: a.file_name.clone(),
            content_type: a.content_type.clone(),
            size_bytes: a.size_bytes,
            sha256: a.sha256.clone(),
            image: a.image,
        })
        .ok()
    })
    .unwrap_or_default()
}

fn read_attachment(text: &str) -> Option<v1::Attachment> {
    serde_json::from_str::<AttachmentJson>(text)
        .ok()
        .map(|a| v1::Attachment {
            attachment_id: a.attachment_id,
            file_name: a.file_name,
            content_type: a.content_type,
            size_bytes: a.size_bytes,
            sha256: a.sha256,
            image: a.image,
            ..Default::default()
        })
}

#[derive(Serialize, Deserialize)]
struct ServiceJson {
    code: i32,
    target_user_id: String,
    target_display_name: String,
    text: String,
    duration_ms: i64,
    #[serde(default)]
    message_id: String,
}

fn service_json(s: Option<&v1::ServiceEvent>) -> String {
    s.and_then(|s| {
        serde_json::to_string(&ServiceJson {
            code: s.code,
            target_user_id: s.target_user_id.clone(),
            target_display_name: s.target_display_name.clone(),
            text: s.text.clone(),
            duration_ms: s.duration_ms,
            message_id: s.message_id.clone(),
        })
        .ok()
    })
    .unwrap_or_default()
}

fn read_service(text: &str) -> Option<v1::ServiceEvent> {
    serde_json::from_str::<ServiceJson>(text)
        .ok()
        .map(|s| v1::ServiceEvent {
            code: s.code,
            target_user_id: s.target_user_id,
            target_display_name: s.target_display_name,
            text: s.text,
            duration_ms: s.duration_ms,
            message_id: s.message_id,
        })
}

/// The 2.x fields of a message, encoded for `messages.extra` (empty = none).
fn extra_of(m: &v1::ChatMessage) -> Option<Vec<u8>> {
    let e = v1::ChatMessage {
        attachment: m.attachment.clone(),
        attachments: m.attachments.clone(),
        forwarded_from: m.forwarded_from.clone(),
        reactions: m.reactions.clone(),
        pinned_at_ms: m.pinned_at_ms,
        pinned_by: m.pinned_by.clone(),
        mentions: m.mentions.clone(),
        mention_all: m.mention_all,
        ..Default::default()
    };
    (e != v1::ChatMessage::default()).then(|| e.encode_to_vec())
}

/// Puts the fields of `messages.extra` back into a message read from its columns.
fn merge_extra(m: &mut v1::ChatMessage, extra: Option<Vec<u8>>) {
    let Some(e) = extra.and_then(|b| v1::ChatMessage::decode(b.as_slice()).ok()) else {
        return;
    };
    if e.attachment.is_some() {
        m.attachment = e.attachment;
    }
    m.attachments = e.attachments;
    m.forwarded_from = e.forwarded_from;
    m.reactions = e.reactions;
    m.pinned_at_ms = e.pinned_at_ms;
    m.pinned_by = e.pinned_by;
    m.mentions = e.mentions;
    m.mention_all = e.mention_all;
}

/// Attachments of a pending album, encoded (as `ChatMessage.attachments`).
fn attachments_blob(list: &[v1::Attachment]) -> Option<Vec<u8>> {
    (!list.is_empty()).then(|| {
        v1::ChatMessage {
            attachments: list.to_vec(),
            ..Default::default()
        }
        .encode_to_vec()
    })
}

fn read_attachments_blob(blob: Option<Vec<u8>>) -> Vec<v1::Attachment> {
    blob.and_then(|b| v1::ChatMessage::decode(b.as_slice()).ok())
        .map(|m| m.attachments)
        .unwrap_or_default()
}

/// FTS5 query of the words of `text` as prefixes (`"word"*`), so nothing typed can reach
/// the FTS5 syntax. Empty when there are no words.
pub fn fts_query(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(8)
        .map(|w| format!("\"{}\"*", w.to_lowercase()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Message columns in the order of [`Cache::msg_row`].
const MSG_COLS: &str = "messages.id, messages.conversation_id, messages.server_sequence, \
     messages.change_seq, messages.author_id, messages.body, messages.reply_to_id, \
     messages.created_at, messages.edited_at, messages.deleted, messages.author_display_name, \
     messages.attachment, messages.service, messages.sticker, messages.extra, messages.hidden";

/// Ordered migrations; index + 1 is the schema version they produce.
const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE conversations (
    id                 TEXT PRIMARY KEY,
    kind               INTEGER NOT NULL,
    title              TEXT NOT NULL,
    last_sequence      INTEGER NOT NULL,
    server_change_seq  INTEGER NOT NULL,
    -- Highest change_seq of the feed applied without a gap (resume cursor).
    applied_change_seq INTEGER NOT NULL DEFAULT 0,
    created_at         INTEGER NOT NULL,
    blocked_by_me      INTEGER NOT NULL,
    can_send           INTEGER NOT NULL
);
CREATE TABLE members (
    conversation_id    TEXT NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    user_id            TEXT NOT NULL,
    username           TEXT NOT NULL,
    display_name       TEXT NOT NULL,
    online             INTEGER NOT NULL,
    role               INTEGER NOT NULL,
    delivered_sequence INTEGER NOT NULL,
    read_sequence      INTEGER NOT NULL,
    PRIMARY KEY (conversation_id, user_id)
);
CREATE TABLE messages (
    id              TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    server_sequence INTEGER NOT NULL,
    change_seq      INTEGER NOT NULL,
    author_id       TEXT NOT NULL,
    body            TEXT NOT NULL,
    reply_to_id     TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    edited_at       INTEGER NOT NULL,
    deleted         INTEGER NOT NULL
);
CREATE INDEX messages_order ON messages (conversation_id, server_sequence);
-- Operations not yet confirmed by the server, oldest first (rowid order).
CREATE TABLE pending (
    nonce           TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    op              INTEGER NOT NULL,
    message_id      TEXT NOT NULL,
    body            TEXT NOT NULL,
    reply_to_id     TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    -- NULL = will be retried; otherwise the server refused it (shown as failed).
    failed          TEXT
);
CREATE TABLE drafts (
    conversation_id TEXT PRIMARY KEY,
    body            TEXT NOT NULL,
    reply_to_id     TEXT NOT NULL
);
"#,
    "ALTER TABLE members ADD COLUMN membership_revision INTEGER NOT NULL DEFAULT 1;",
    "ALTER TABLE messages ADD COLUMN author_display_name TEXT NOT NULL DEFAULT '';
     UPDATE conversations SET applied_change_seq = 0 WHERE kind = 2;",
    "ALTER TABLE messages ADD COLUMN attachment TEXT NOT NULL DEFAULT '';
     ALTER TABLE pending ADD COLUMN attachment TEXT NOT NULL DEFAULT '';
     ALTER TABLE pending ADD COLUMN attachment_path TEXT NOT NULL DEFAULT '';",
    // 2.x phase 1: service lines; the user's own history boundary. Feeds are fetched
    // again so lines written before this version do not stay plain text.
    "ALTER TABLE messages ADD COLUMN service TEXT NOT NULL DEFAULT '';
     ALTER TABLE conversations ADD COLUMN cleared_sequence INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE messages ADD COLUMN sticker TEXT NOT NULL DEFAULT '';
     ALTER TABLE pending ADD COLUMN sticker TEXT NOT NULL DEFAULT '';
     UPDATE conversations SET applied_change_seq = 0;",
    // 2.x phases 2, 4, 5: message extras, "delete for me", chat settings, statuses,
    // friends, offline search. Feeds are fetched again for reactions and pins.
    "ALTER TABLE messages ADD COLUMN extra BLOB;
     ALTER TABLE messages ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE conversations ADD COLUMN unread_mentions INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE conversations ADD COLUMN muted_until INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE conversations ADD COLUMN pinned_at INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE conversations ADD COLUMN saved INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE conversations ADD COLUMN avatar TEXT NOT NULL DEFAULT '';
     ALTER TABLE members ADD COLUMN avatar TEXT NOT NULL DEFAULT '';
     ALTER TABLE members ADD COLUMN presence INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE members ADD COLUMN status_text TEXT NOT NULL DEFAULT '';
     ALTER TABLE members ADD COLUMN status_expires INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE members ADD COLUMN last_seen INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE pending ADD COLUMN extra BLOB;
     ALTER TABLE pending ADD COLUMN paths TEXT NOT NULL DEFAULT '';
     ALTER TABLE pending ADD COLUMN forward_from_id TEXT NOT NULL DEFAULT '';
     CREATE TABLE friends (user_id TEXT PRIMARY KEY, position INTEGER NOT NULL, user BLOB NOT NULL);
     CREATE VIRTUAL TABLE messages_fts USING fts5(body, tokenize = 'unicode61 remove_diacritics 2',
                                                   prefix = '2 3');
     INSERT INTO messages_fts (messages_fts, rank) VALUES ('secure-delete', 1);
     INSERT INTO messages_fts (rowid, body)
          SELECT rowid, body FROM messages
           WHERE deleted = 0 AND service = '' AND sticker = '' AND body <> '';
     UPDATE conversations SET applied_change_seq = 0;",
];

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("cache database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("cache file: {0}")]
    Io(#[from] std::io::Error),
    #[error("cache schema version {0} is newer than this build")]
    TooNew(i64),
}

pub type Result<T> = std::result::Result<T, CacheError>;

/// Kind of a pending operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Op {
    #[default]
    Send = 1,
    Edit = 2,
    Delete = 3,
}

impl Op {
    fn from_i64(v: i64) -> Self {
        match v {
            2 => Op::Edit,
            3 => Op::Delete,
            _ => Op::Send,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingOp {
    pub nonce: String,
    pub conversation_id: String,
    pub op: Op,
    /// Edit/delete target (empty for a send).
    pub message_id: String,
    pub body: String,
    pub reply_to_id: String,
    pub created_at_ms: i64,
    /// The server refused it with this reason; it is not retried.
    pub failed: Option<String>,
    pub attachment: Option<v1::Attachment>,
    /// Local source of a file not yet confirmed by the server; never sent as a path.
    pub attachment_path: String,
    /// A sticker id instead of text (sends only).
    pub sticker: String,
    /// 2.x album: every file in order (the first is also `attachment`); their local
    /// sources, emptied once uploaded.
    pub attachments: Vec<v1::Attachment>,
    pub attachment_paths: Vec<String>,
    /// A forward of this message instead of new content.
    pub forward_from_id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredConversation {
    pub id: String,
    pub kind: i32,
    pub title: String,
    pub last_sequence: i64,
    pub server_change_seq: i64,
    pub applied_change_seq: i64,
    pub created_at_ms: i64,
    pub blocked_by_me: bool,
    pub can_send: bool,
    /// Messages up to this server_sequence were cleared by this user (not shown).
    pub cleared_sequence: i64,
    /// 2.x: the server's count of unread mentions, the caller's mute (-1 = for ever)
    /// and pin, "Saved messages", group avatar hash.
    pub unread_mentions: i64,
    pub muted_until_ms: i64,
    pub pinned_at_ms: i64,
    pub saved: bool,
    pub avatar: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredMember {
    pub user_id: String,
    pub username: String,
    pub display_name: String,
    pub online: bool,
    pub role: i32,
    pub delivered_sequence: i64,
    pub read_sequence: i64,
    pub membership_revision: i64,
    /// 2.x phase 5: avatar hash, presence (`UserPresence`), status line and "last seen".
    pub avatar: String,
    pub presence: i32,
    pub status_text: String,
    pub status_expires_at_ms: i64,
    pub last_seen_at_ms: i64,
}

pub struct Cache {
    conn: Connection,
    path: Option<PathBuf>,
}

impl Cache {
    /// Opens (or creates) the cache at `path`; a broken file is moved aside and replaced.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match Self::open_checked(path) {
            Ok(c) => Ok(c),
            Err(CacheError::TooNew(v)) => Err(CacheError::TooNew(v)),
            Err(e) => {
                tracing::warn!(error = %e, "cache unusable, rebuilding it from the server");
                let mut n = 1;
                let aside = loop {
                    let p = path.with_extension(format!("corrupt-{n}"));
                    if !p.exists() {
                        break p;
                    }
                    n += 1;
                };
                std::fs::rename(path, &aside)?;
                for ext in ["sqlite3-wal", "sqlite3-shm"] {
                    let _ = std::fs::remove_file(path.with_extension(ext));
                }
                Self::open_checked(path)
            }
        }
    }

    /// An in-memory cache (tests, or when no cache directory is available).
    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let mut c = Self { conn, path: None };
        c.prepare()?;
        Ok(c)
    }

    fn open_checked(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        let mut c = Self {
            conn,
            path: Some(path.to_owned()),
        };
        let ok: String = c.conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(CacheError::Sql(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
                Some(ok),
            )));
        }
        c.prepare()?;
        Ok(c)
    }

    fn prepare(&mut self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON; PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )?;
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let latest = MIGRATIONS.len() as i64;
        if version > latest {
            return Err(CacheError::TooNew(version));
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---- Conversations ----

    /// Stores the server's view of a conversation, keeping the local resume cursor.
    pub fn upsert_conversation(&mut self, c: &v1::Conversation) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO conversations (id, kind, title, last_sequence, server_change_seq,
                                        created_at, blocked_by_me, can_send, cleared_sequence,
                                        unread_mentions, muted_until, pinned_at, saved, avatar)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT (id) DO UPDATE SET kind = excluded.kind, title = excluded.title,
                 last_sequence = MAX(last_sequence, excluded.last_sequence),
                 server_change_seq = MAX(server_change_seq, excluded.server_change_seq),
                 blocked_by_me = excluded.blocked_by_me, can_send = excluded.can_send,
                 cleared_sequence = MAX(cleared_sequence, excluded.cleared_sequence),
                 unread_mentions = excluded.unread_mentions,
                 muted_until = excluded.muted_until, pinned_at = excluded.pinned_at,
                 saved = excluded.saved, avatar = excluded.avatar",
            params![
                c.conversation_id,
                c.kind,
                c.title,
                c.last_sequence,
                c.change_seq,
                c.created_at_ms,
                c.blocked_by_me,
                c.can_send,
                c.cleared_sequence,
                c.unread_mentions,
                c.muted_until_ms,
                c.pinned_at_ms,
                c.saved,
                c.avatar
            ],
        )?;
        // Cleared on this or another device: the copies go too (secure_delete zeroes them).
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid IN (SELECT rowid FROM messages
                 WHERE conversation_id = ?1 AND server_sequence <= ?2)",
            params![c.conversation_id, c.cleared_sequence],
        )?;
        tx.execute(
            "DELETE FROM messages WHERE conversation_id = ?1 AND server_sequence <= ?2",
            params![c.conversation_id, c.cleared_sequence],
        )?;
        tx.execute(
            "DELETE FROM members WHERE conversation_id = ?1",
            [&c.conversation_id],
        )?;
        for m in &c.members {
            let u = m.user.clone().unwrap_or_default();
            tx.execute(
                "INSERT INTO members (conversation_id, user_id, username, display_name, online,
                                      role, delivered_sequence, read_sequence, membership_revision,
                                      avatar, presence, status_text, status_expires, last_seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    c.conversation_id,
                    u.user_id,
                    u.username,
                    u.display_name,
                    u.online,
                    m.role,
                    m.delivered_sequence,
                    m.read_sequence,
                    m.membership_revision,
                    u.avatar,
                    u.presence,
                    u.status_text,
                    u.status_expires_at_ms,
                    u.last_seen_at_ms
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Drops conversations the server no longer lists (left / removed).
    pub fn retain_conversations(&self, ids: &[String]) -> Result<usize> {
        let all = self.conversation_ids()?;
        let tx = self.conn.unchecked_transaction()?;
        let mut n = 0;
        for id in all.iter().filter(|id| !ids.contains(id)) {
            // Pending/drafts predate group removal and have no FK. Purge explicitly:
            // a later re-add must not silently send text queued before removal.
            tx.execute("DELETE FROM pending WHERE conversation_id = ?1", [id])?;
            tx.execute("DELETE FROM drafts WHERE conversation_id = ?1", [id])?;
            tx.execute(
                "DELETE FROM messages_fts WHERE rowid IN
                     (SELECT rowid FROM messages WHERE conversation_id = ?1)",
                [id],
            )?;
            n += tx.execute("DELETE FROM conversations WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(n)
    }

    pub fn conversation_ids(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT id FROM conversations")?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Discard the previous membership's local state before rebuilding its snapshot.
    pub fn reset_conversation(&self, id: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM pending WHERE conversation_id = ?1", [id])?;
        tx.execute("DELETE FROM drafts WHERE conversation_id = ?1", [id])?;
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid IN
                 (SELECT rowid FROM messages WHERE conversation_id = ?1)",
            [id],
        )?;
        tx.execute("DELETE FROM conversations WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn conversation(&self, id: &str) -> Result<Option<StoredConversation>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, kind, title, last_sequence, server_change_seq, applied_change_seq,
                        created_at, blocked_by_me, can_send, cleared_sequence, unread_mentions,
                        muted_until, pinned_at, saved, avatar
                   FROM conversations WHERE id = ?1",
                [id],
                Self::conv_row,
            )
            .optional()?)
    }

    pub fn conversations(&self) -> Result<Vec<StoredConversation>> {
        let mut st = self.conn.prepare(
            "SELECT id, kind, title, last_sequence, server_change_seq, applied_change_seq,
                    created_at, blocked_by_me, can_send, cleared_sequence, unread_mentions,
                    muted_until, pinned_at, saved, avatar
               FROM conversations ORDER BY created_at, id",
        )?;
        let rows = st.query_map([], Self::conv_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn conv_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredConversation> {
        Ok(StoredConversation {
            id: r.get(0)?,
            kind: r.get(1)?,
            title: r.get(2)?,
            last_sequence: r.get(3)?,
            server_change_seq: r.get(4)?,
            applied_change_seq: r.get(5)?,
            created_at_ms: r.get(6)?,
            blocked_by_me: r.get(7)?,
            can_send: r.get(8)?,
            cleared_sequence: r.get(9)?,
            unread_mentions: r.get(10)?,
            muted_until_ms: r.get(11)?,
            pinned_at_ms: r.get(12)?,
            saved: r.get(13)?,
            avatar: r.get(14)?,
        })
    }

    pub fn members(&self, conv: &str) -> Result<Vec<StoredMember>> {
        let mut st = self.conn.prepare(
            "SELECT user_id, username, display_name, online, role, delivered_sequence,
                    read_sequence, membership_revision, avatar, presence, status_text,
                    status_expires, last_seen
               FROM members WHERE conversation_id = ?1 ORDER BY user_id",
        )?;
        let rows = st.query_map([conv], |r| {
            Ok(StoredMember {
                user_id: r.get(0)?,
                username: r.get(1)?,
                display_name: r.get(2)?,
                online: r.get(3)?,
                role: r.get(4)?,
                delivered_sequence: r.get(5)?,
                read_sequence: r.get(6)?,
                membership_revision: r.get(7)?,
                avatar: r.get(8)?,
                presence: r.get(9)?,
                status_text: r.get(10)?,
                status_expires_at_ms: r.get(11)?,
                last_seen_at_ms: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Advances the resume cursor (never backwards).
    pub fn set_applied(&self, conv: &str, change_seq: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE conversations
                SET applied_change_seq = MAX(applied_change_seq, ?2),
                    server_change_seq = MAX(server_change_seq, ?2)
              WHERE id = ?1",
            params![conv, change_seq],
        )?;
        Ok(())
    }

    /// A member's receipt (only goes up).
    pub fn apply_receipt(&self, r: &v1::Receipt) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE members
                SET delivered_sequence = MAX(delivered_sequence, ?3),
                    read_sequence = MAX(read_sequence, ?4)
              WHERE conversation_id = ?1 AND user_id = ?2
                AND (delivered_sequence < ?3 OR read_sequence < ?4)",
            params![
                r.conversation_id,
                r.user_id,
                r.delivered_sequence,
                r.read_sequence
            ],
        )? > 0)
    }

    /// Presence of `user` in every conversation it is a member of.
    pub fn set_online(&self, user: &str, online: bool) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE members SET online = ?2 WHERE user_id = ?1 AND online <> ?2",
            params![user, online],
        )? > 0)
    }

    /// A presence event with its 2.x fields (older servers send them empty).
    pub fn apply_presence(&self, p: &v1::PresenceChanged) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE members SET online = ?2, presence = ?3, status_text = ?4,
                    status_expires = ?5, last_seen = ?6
              WHERE user_id = ?1 AND (online <> ?2 OR presence <> ?3 OR status_text <> ?4
                    OR status_expires <> ?5 OR last_seen <> ?6)",
            params![
                p.user_id,
                p.online,
                p.presence,
                p.status_text,
                p.status_expires_at_ms,
                p.last_seen_at_ms
            ],
        )?;
        let mut changed = n > 0;
        // Friends are a separate list with the same people.
        let stored: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT user FROM friends WHERE user_id = ?1",
                [&p.user_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(mut u) = stored.and_then(|b| v1::User::decode(b.as_slice()).ok()) {
            let before = u.clone();
            u.online = p.online;
            u.presence = p.presence;
            u.status_text = p.status_text.clone();
            u.status_expires_at_ms = p.status_expires_at_ms;
            u.last_seen_at_ms = p.last_seen_at_ms;
            // "Now playing" (2.x phase 3) lives in the friend's stored user only.
            u.activity = if p.online {
                p.activity.clone()
            } else {
                String::new()
            };
            if u != before {
                self.conn.execute(
                    "UPDATE friends SET user = ?2 WHERE user_id = ?1",
                    params![p.user_id, u.encode_to_vec()],
                )?;
                changed = true;
            }
        }
        Ok(changed)
    }

    // ---- Friends (2.x phase 5) ----

    /// Replaces the friend list (server order).
    pub fn set_friends(&mut self, users: &[v1::User]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM friends", [])?;
        for (i, u) in users.iter().enumerate() {
            tx.execute(
                "INSERT OR REPLACE INTO friends (user_id, position, user) VALUES (?1, ?2, ?3)",
                params![u.user_id, i as i64, u.encode_to_vec()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn friends(&self) -> Result<Vec<v1::User>> {
        let mut st = self
            .conn
            .prepare("SELECT user FROM friends ORDER BY position")?;
        let rows = st.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
        let mut out = Vec::new();
        for b in rows {
            if let Ok(u) = v1::User::decode(b?.as_slice()) {
                out.push(u);
            }
        }
        Ok(out)
    }

    // ---- Offline search (2.x phase 4) ----

    /// Messages whose text has every word of `text` as a word prefix, newest first;
    /// only in `conv` when given.
    pub fn search(
        &self,
        text: &str,
        conv: Option<&str>,
        limit: u32,
    ) -> Result<Vec<v1::ChatMessage>> {
        let q = fts_query(text);
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let mut st = self.conn.prepare(&format!(
            "SELECT {MSG_COLS} FROM messages_fts JOIN messages ON messages.rowid = messages_fts.rowid
              WHERE messages_fts MATCH ?1 AND messages.hidden = 0 AND messages.deleted = 0
                AND (?2 IS NULL OR messages.conversation_id = ?2)
              ORDER BY messages.created_at DESC, messages.id DESC LIMIT ?3"
        ))?;
        let rows = st.query_map(params![q, conv, limit], Self::msg_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- Messages ----

    /// Stores a message unless the cache already has the same or a newer version.
    /// Returns whether anything changed.
    pub fn apply_message(&self, m: &v1::ChatMessage) -> Result<bool> {
        let Some(conv) = self.conversation(&m.conversation_id)? else {
            return Ok(false);
        };
        if m.server_sequence <= conv.cleared_sequence {
            return Ok(false);
        }
        // "Deleted for me": kept as an empty hidden tombstone.
        let gone = m.deleted || m.hidden;
        let changed = self.conn.execute(
            "INSERT INTO messages (id, conversation_id, server_sequence, change_seq, author_id,
                                   body, reply_to_id, created_at, edited_at, deleted, author_display_name, attachment,
                                   service, sticker, extra, hidden)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT (id) DO UPDATE SET change_seq = excluded.change_seq,
                 body = excluded.body, edited_at = excluded.edited_at,
                 deleted = excluded.deleted, author_display_name = excluded.author_display_name,
                 attachment = excluded.attachment, service = excluded.service,
                 sticker = excluded.sticker, extra = excluded.extra, hidden = excluded.hidden
             WHERE excluded.change_seq > messages.change_seq OR
                 (excluded.change_seq = messages.change_seq AND messages.author_display_name = '' AND excluded.author_display_name <> '')",
            params![
                m.message_id,
                m.conversation_id,
                m.server_sequence,
                m.change_seq,
                m.author_id,
                if gone { "" } else { m.body.as_str() },
                m.reply_to_id,
                m.created_at_ms,
                m.edited_at_ms,
                m.deleted,
                m.author_display_name,
                if gone { String::new() } else { attachment_json(m.attachment.as_ref()) },
                service_json(m.service.as_ref()),
                if gone { "" } else { m.sticker.as_str() },
                if gone { None } else { extra_of(m) },
                m.hidden
            ],
        )? > 0;
        if changed {
            // The search index follows the stored text.
            let rowid: i64 = self.conn.query_row(
                "SELECT rowid FROM messages WHERE id = ?1",
                [&m.message_id],
                |r| r.get(0),
            )?;
            self.conn
                .execute("DELETE FROM messages_fts WHERE rowid = ?1", [rowid])?;
            if !gone && m.service.is_none() && m.sticker.is_empty() && !m.body.is_empty() {
                self.conn.execute(
                    "INSERT INTO messages_fts (rowid, body) VALUES (?1, ?2)",
                    params![rowid, m.body],
                )?;
            }
            self.conn.execute(
                "UPDATE conversations SET last_sequence = MAX(last_sequence, ?2),
                        server_change_seq = MAX(server_change_seq, ?3)
                  WHERE id = ?1",
                params![m.conversation_id, m.server_sequence, m.change_seq],
            )?;
        }
        Ok(changed)
    }

    /// Newest `limit` messages (oldest first), optionally below `before` server_sequence.
    pub fn messages(
        &self,
        conv: &str,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<v1::ChatMessage>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {MSG_COLS} FROM messages
                  WHERE conversation_id = ?1 AND server_sequence < ?2 AND hidden = 0
                  ORDER BY server_sequence DESC LIMIT ?3"
        ))?;
        let rows = st.query_map(
            params![conv, before.unwrap_or(i64::MAX), limit],
            Self::msg_row,
        )?;
        let mut out: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        out.reverse();
        Ok(out)
    }

    pub fn message(&self, id: &str) -> Result<Option<v1::ChatMessage>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"),
                [id],
                Self::msg_row,
            )
            .optional()?)
    }

    /// Highest stored server_sequence of a conversation (0 = none).
    pub fn max_sequence(&self, conv: &str) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(server_sequence), 0) FROM messages WHERE conversation_id = ?1",
            [conv],
            |r| r.get(0),
        )?)
    }

    pub fn message_count(&self, conv: &str) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE conversation_id = ?1",
            [conv],
            |r| r.get(0),
        )?)
    }

    fn msg_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<v1::ChatMessage> {
        let hidden: bool = r.get(15)?;
        let mut m = v1::ChatMessage {
            message_id: r.get(0)?,
            conversation_id: r.get(1)?,
            server_sequence: r.get(2)?,
            change_seq: r.get(3)?,
            author_id: r.get(4)?,
            author_display_name: r.get(10)?,
            client_nonce: String::new(),
            body: r.get(5)?,
            reply_to_id: r.get(6)?,
            created_at_ms: r.get(7)?,
            edited_at_ms: r.get(8)?,
            deleted: r.get(9)?,
            attachment: read_attachment(&r.get::<_, String>(11)?),
            service: read_service(&r.get::<_, String>(12)?),
            sticker: r.get(13)?,
            // A hidden tombstone reads as deleted (replies to it say so).
            hidden,
            ..Default::default()
        };
        m.deleted |= hidden;
        merge_extra(&mut m, r.get(14)?);
        Ok(m)
    }

    // ---- Pending operations ----

    pub fn add_pending(&self, p: &PendingOp) -> Result<()> {
        self.conn.execute(
            "INSERT INTO pending (nonce, conversation_id, op, message_id, body, reply_to_id,
                                  created_at, failed, attachment, attachment_path, sticker,
                                  extra, paths, forward_from_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                p.nonce,
                p.conversation_id,
                p.op as i64,
                p.message_id,
                p.body,
                p.reply_to_id,
                p.created_at_ms,
                p.failed,
                attachment_json(p.attachment.as_ref()),
                p.attachment_path,
                p.sticker,
                attachments_blob(&p.attachments),
                serde_json::to_string(&p.attachment_paths).unwrap_or_default(),
                p.forward_from_id
            ],
        )?;
        Ok(())
    }

    /// All pending operations, oldest first.
    pub fn pending(&self) -> Result<Vec<PendingOp>> {
        let mut st = self.conn.prepare(
            "SELECT nonce, conversation_id, op, message_id, body, reply_to_id, created_at, failed,
                    attachment, attachment_path, sticker, extra, paths, forward_from_id
               FROM pending ORDER BY rowid",
        )?;
        let rows = st.query_map([], |r| {
            Ok(PendingOp {
                nonce: r.get(0)?,
                conversation_id: r.get(1)?,
                op: Op::from_i64(r.get(2)?),
                message_id: r.get(3)?,
                body: r.get(4)?,
                reply_to_id: r.get(5)?,
                created_at_ms: r.get(6)?,
                failed: r.get(7)?,
                attachment: read_attachment(&r.get::<_, String>(8)?),
                attachment_path: r.get(9)?,
                sticker: r.get(10)?,
                attachments: read_attachments_blob(r.get(11)?),
                attachment_paths: serde_json::from_str(&r.get::<_, String>(12)?)
                    .unwrap_or_default(),
                forward_from_id: r.get(13)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_pending_attachment(&self, nonce: &str, attachment: &v1::Attachment) -> Result<()> {
        self.conn.execute(
            "UPDATE pending SET attachment = ?2 WHERE nonce = ?1",
            params![nonce, attachment_json(Some(attachment))],
        )?;
        Ok(())
    }

    /// An album's files after some were uploaded (uploaded ones have an empty path).
    pub fn set_pending_attachments(
        &self,
        nonce: &str,
        attachments: &[v1::Attachment],
        paths: &[String],
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE pending SET extra = ?2, paths = ?3, attachment = ?4 WHERE nonce = ?1",
            params![
                nonce,
                attachments_blob(attachments),
                serde_json::to_string(paths).unwrap_or_default(),
                attachment_json(attachments.first())
            ],
        )?;
        Ok(())
    }

    pub fn remove_pending(&self, nonce: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM pending WHERE nonce = ?1", [nonce])?;
        Ok(())
    }

    pub fn fail_pending(&self, nonce: &str, reason: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE pending SET failed = ?2 WHERE nonce = ?1",
            params![nonce, reason],
        )?;
        Ok(())
    }

    /// Makes a failed operation pending again (user pressed "retry").
    pub fn retry_pending(&self, nonce: &str) -> Result<bool> {
        Ok(self
            .conn
            .execute("UPDATE pending SET failed = NULL WHERE nonce = ?1", [nonce])?
            > 0)
    }

    // ---- Drafts ----

    pub fn draft(&self, conv: &str) -> Result<(String, String)> {
        Ok(self
            .conn
            .query_row(
                "SELECT body, reply_to_id FROM drafts WHERE conversation_id = ?1",
                [conv],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_draft(&self, conv: &str, body: &str, reply_to: &str) -> Result<()> {
        if body.is_empty() && reply_to.is_empty() {
            self.conn
                .execute("DELETE FROM drafts WHERE conversation_id = ?1", [conv])?;
        } else {
            self.conn.execute(
                "INSERT INTO drafts (conversation_id, body, reply_to_id) VALUES (?1, ?2, ?3)
                 ON CONFLICT (conversation_id) DO UPDATE
                    SET body = excluded.body, reply_to_id = excluded.reply_to_id",
                params![conv, body, reply_to],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(id: &str) -> v1::Conversation {
        v1::Conversation {
            conversation_id: id.into(),
            kind: 1,
            members: vec![v1::Member {
                user: Some(v1::User {
                    user_id: "u1".into(),
                    username: "bob".into(),
                    display_name: "Bob".into(),
                    online: true,
                    ..Default::default()
                }),
                role: 2,
                delivered_sequence: 0,
                read_sequence: 0,
                membership_revision: 1,
            }],
            can_send: true,
            ..Default::default()
        }
    }

    fn msg(id: &str, seq: i64, change: i64, body: &str) -> v1::ChatMessage {
        v1::ChatMessage {
            message_id: id.into(),
            conversation_id: "c".into(),
            server_sequence: seq,
            change_seq: change,
            author_id: "u1".into(),
            body: body.into(),
            ..Default::default()
        }
    }

    #[test]
    fn s5_cache_migrates_without_losing_history_drafts_or_pending() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO conversations VALUES ('c', 1, '', 1, 1, 1, 1, 0, 1);
             INSERT INTO members VALUES ('c', 'u1', 'bob', 'Bob', 0, 2, 1, 1);
             INSERT INTO messages VALUES ('m', 'c', 1, 1, 'u1', 'history', '', 1, 0, 0);
             INSERT INTO pending VALUES ('p', 'c', 1, '', 'queued', '', 1, NULL);
             INSERT INTO drafts VALUES ('c', 'draft', '');",
        )
        .unwrap();
        let mut cache = Cache { conn, path: None };
        cache.prepare().unwrap();
        assert_eq!(cache.members("c").unwrap()[0].membership_revision, 1);
        // Migration 5 refetches every feed once (service lines get their structure).
        assert_eq!(
            cache.conversation("c").unwrap().unwrap().applied_change_seq,
            0
        );
        assert_eq!(cache.message("m").unwrap().unwrap().body, "history");
        assert_eq!(cache.pending().unwrap()[0].body, "queued");
        assert_eq!(cache.draft("c").unwrap().0, "draft");
        cache.prepare().unwrap();
        assert_eq!(cache.pending().unwrap().len(), 1, "reopening is idempotent");
    }

    #[test]
    fn schema_6_keeps_extras_hides_tombstones_and_searches_offline() {
        // Old history migrates into the search index.
        let conn = Connection::open_in_memory().unwrap();
        for (i, m) in MIGRATIONS[..5].iter().enumerate() {
            conn.execute_batch(m).unwrap();
            conn.pragma_update(None, "user_version", i as i64 + 1)
                .unwrap();
        }
        conn.execute_batch(
            "INSERT INTO conversations (id, kind, title, last_sequence, server_change_seq,
                                        created_at, blocked_by_me, can_send)
                 VALUES ('c', 1, '', 1, 1, 1, 0, 1);
             INSERT INTO messages (id, conversation_id, server_sequence, change_seq, author_id,
                                   body, reply_to_id, created_at, edited_at, deleted)
                 VALUES ('old', 'c', 1, 1, 'u1', 'Старые Ботинки', '', 1, 0, 0);",
        )
        .unwrap();
        let mut c = Cache { conn, path: None };
        c.prepare().unwrap();
        assert_eq!(c.search("ботин", None, 10).unwrap()[0].message_id, "old");

        c.upsert_conversation(&conv("c")).unwrap();
        let mut m = msg("m1", 2, 2, "Привет, мир");
        m.reactions = vec![v1::Reaction {
            emoji: "👍".into(),
            user_ids: vec!["u1".into()],
        }];
        m.pinned_at_ms = 5;
        m.mentions = vec!["me".into()];
        m.attachments = vec![v1::Attachment {
            attachment_id: "a".into(),
            voice: true,
            waveform: vec![1, 2],
            ..Default::default()
        }];
        m.forwarded_from = Some(v1::ForwardInfo {
            user_id: "u2".into(),
            display_name: "Вера".into(),
        });
        assert!(c.apply_message(&m).unwrap());
        let back = c.message("m1").unwrap().unwrap();
        assert_eq!(back.reactions, m.reactions);
        assert_eq!(
            (back.pinned_at_ms, back.mentions.clone()),
            (5, m.mentions.clone())
        );
        assert_eq!(back.attachments[0].waveform, vec![1, 2]);
        assert_eq!(back.forwarded_from, m.forwarded_from);
        // Case-insensitive Cyrillic prefixes, only whole-word prefixes, no syntax.
        assert_eq!(c.search("ПРИВ", Some("c"), 10).unwrap().len(), 1);
        assert!(c.search("ривет", None, 10).unwrap().is_empty());
        assert!(c.search("\" OR *", None, 10).unwrap().is_empty());
        assert!(c.search("прив", Some("other"), 10).unwrap().is_empty());
        assert_eq!(fts_query("a\"b* c"), "\"a\"* \"b\"* \"c\"*");

        // An edit re-indexes; "delete for me" leaves a hidden tombstone out of the feed
        // and the index, and an older copy cannot bring it back.
        let mut edited = msg("m1", 2, 3, "Пока");
        edited.edited_at_ms = 9;
        c.apply_message(&edited).unwrap();
        assert!(c.search("прив", None, 10).unwrap().is_empty());
        assert_eq!(c.search("пока", None, 10).unwrap().len(), 1);
        let mut hidden = msg("m1", 2, 4, "");
        hidden.hidden = true;
        hidden.deleted = true;
        c.apply_message(&hidden).unwrap();
        assert!(
            c.messages("c", None, 10)
                .unwrap()
                .iter()
                .all(|m| m.message_id != "m1")
        );
        assert!(c.search("пока", None, 10).unwrap().is_empty());
        assert!(!c.apply_message(&edited).unwrap(), "older copy ignored");
        assert!(
            c.message("m1").unwrap().unwrap().deleted,
            "replies see it as deleted"
        );

        // Presence with status reaches members and friends.
        c.set_friends(&[v1::User {
            user_id: "u1".into(),
            username: "bob".into(),
            ..Default::default()
        }])
        .unwrap();
        let p = v1::PresenceChanged {
            user_id: "u1".into(),
            online: false,
            presence: 2,
            status_text: "занят".into(),
            status_expires_at_ms: 0,
            last_seen_at_ms: 77,
            activity: String::new(),
        };
        assert!(c.apply_presence(&p).unwrap());
        assert!(!c.apply_presence(&p).unwrap(), "no change the second time");
        let member = &c.members("c").unwrap()[0];
        assert_eq!(
            (
                member.presence,
                member.status_text.as_str(),
                member.last_seen_at_ms
            ),
            (2, "занят", 77)
        );
        assert_eq!(c.friends().unwrap()[0].status_text, "занят");

        // Pending albums keep every file and their upload progress.
        let files = vec![
            v1::Attachment {
                attachment_id: "f1".into(),
                ..Default::default()
            },
            v1::Attachment {
                attachment_id: "f2".into(),
                ..Default::default()
            },
        ];
        c.add_pending(&PendingOp {
            nonce: "n".into(),
            conversation_id: "c".into(),
            attachments: files.clone(),
            attachment_paths: vec!["a.png".into(), "b.png".into()],
            ..Default::default()
        })
        .unwrap();
        c.set_pending_attachments("n", &files, &[String::new(), "b.png".into()])
            .unwrap();
        let p = &c.pending().unwrap()[0];
        assert_eq!(p.attachments, files);
        assert_eq!(p.attachment_paths, ["", "b.png"]);
        assert_eq!(p.attachment.as_ref().unwrap().attachment_id, "f1");
    }

    #[test]
    fn messages_apply_idempotently_in_any_order() {
        let mut c = Cache::in_memory().unwrap();
        c.upsert_conversation(&conv("c")).unwrap();
        assert!(c.apply_message(&msg("m1", 1, 1, "a")).unwrap());
        assert!(
            !c.apply_message(&msg("m1", 1, 1, "a")).unwrap(),
            "duplicate"
        );
        let mut with_file = msg("file", 2, 2, "");
        with_file.attachment = Some(v1::Attachment {
            attachment_id: "file".into(),
            file_name: "photo.png".into(),
            ..Default::default()
        });
        c.apply_message(&with_file).unwrap();
        assert_eq!(
            c.message("file")
                .unwrap()
                .unwrap()
                .attachment
                .unwrap()
                .file_name,
            "photo.png"
        );
        assert!(c.apply_message(&msg("m1", 1, 3, "edited")).unwrap());
        assert!(
            !c.apply_message(&msg("m1", 1, 2, "older")).unwrap(),
            "stale"
        );
        let mut tomb = msg("m1", 1, 4, "should not be kept");
        tomb.deleted = true;
        assert!(c.apply_message(&tomb).unwrap());
        let m = c.message("m1").unwrap().unwrap();
        assert!(m.deleted && m.body.is_empty());
        // Unknown conversation: ignored (fetched by the sync engine first).
        let mut other = msg("m2", 1, 1, "x");
        other.conversation_id = "nope".into();
        assert!(!c.apply_message(&other).unwrap());
        // Re-listing keeps the cursor.
        c.set_applied("c", 4).unwrap();
        c.upsert_conversation(&conv("c")).unwrap();
        assert_eq!(c.conversation("c").unwrap().unwrap().applied_change_seq, 4);
    }

    #[test]
    fn pending_drafts_receipts() {
        let mut c = Cache::in_memory().unwrap();
        c.upsert_conversation(&conv("c")).unwrap();
        for n in ["a", "b"] {
            c.add_pending(&PendingOp {
                attachment: None,
                attachment_path: String::new(),
                sticker: String::new(),
                nonce: n.into(),
                conversation_id: "c".into(),
                op: Op::Send,
                message_id: String::new(),
                body: n.into(),
                reply_to_id: String::new(),
                created_at_ms: 0,
                failed: None,
                ..Default::default()
            })
            .unwrap();
        }
        c.fail_pending("a", "blocked").unwrap();
        let p = c.pending().unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].failed.as_deref(), Some("blocked"));
        assert!(c.retry_pending("a").unwrap());
        c.remove_pending("b").unwrap();
        assert_eq!(c.pending().unwrap().len(), 1);
        c.set_draft("c", "half-typed", "").unwrap();
        assert_eq!(c.draft("c").unwrap().0, "half-typed");
        c.set_draft("c", "", "").unwrap();
        assert_eq!(c.draft("c").unwrap(), Default::default());
        let r = v1::Receipt {
            conversation_id: "c".into(),
            user_id: "u1".into(),
            delivered_sequence: 5,
            read_sequence: 3,
        };
        assert!(c.apply_receipt(&r).unwrap());
        assert!(!c.apply_receipt(&r).unwrap());
        assert!(c.set_online("u1", false).unwrap());
        let m = &c.members("c").unwrap()[0];
        assert_eq!(
            (m.delivered_sequence, m.read_sequence, m.online),
            (5, 3, false)
        );
    }

    #[test]
    fn corrupted_file_is_moved_aside_and_rebuilt() {
        // Next to the test binary (the build directory), not the system temp dir.
        let exe = std::env::current_exe().unwrap();
        let dir = exe
            .parent()
            .unwrap()
            .join(format!("tp-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("u.sqlite3");
        {
            let mut c = Cache::open(&path).unwrap();
            c.upsert_conversation(&conv("c")).unwrap();
        }
        // Reopen: data kept, schema not re-applied.
        assert_eq!(
            Cache::open(&path).unwrap().conversation_ids().unwrap(),
            vec!["c"]
        );
        std::fs::write(&path, b"this is not a database, just garbage bytes......").unwrap();
        let _ = std::fs::remove_file(path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(path.with_extension("sqlite3-shm"));
        let c = Cache::open(&path).unwrap();
        assert!(c.conversation_ids().unwrap().is_empty(), "fresh cache");
        assert!(
            path.with_extension("corrupt-1").exists(),
            "broken file kept aside"
        );
        drop(c);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
