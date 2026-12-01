//! Users, blocks, direct conversations, messages and receipts (spec §7, §8, §10;
//! ADR 0013 §2–4, §7). Rights are checked here on every call, never by the UI.
//!
//! Message writes lock the conversation row by bumping its counters first, so writers
//! of one conversation are serialised and `server_sequence` / `change_seq` are gap-free.
//! Events are sent after the commit; their loss is repaired by the change feed.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use sqlx::{PgPool, Postgres, Transaction};
use turbo_pancake_protocol::{self as proto, v1};
use uuid::Uuid;
use v1::server_envelope::Body as S;

use crate::AppState;
use crate::api::{ApiError, ApiResult, AuthUser, Db, Proto, ms, parse_id};
use crate::auth::{UserRow, user_by_id, user_cols};

/// `key=value` pairs of a query string (values here never need percent-decoding:
/// numbers and `[A-Za-z0-9_]` usernames; anything else is invalid input anyway).
pub(crate) fn query_param<'a>(raw: &'a Option<String>, key: &str) -> Option<&'a str> {
    raw.as_deref()?
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

pub(crate) fn query_num<T: std::str::FromStr>(
    raw: &Option<String>,
    key: &str,
) -> ApiResult<Option<T>> {
    query_param(raw, key)
        .map(|v| {
            v.parse()
                .map_err(|_| ApiError::bad_request(format!("{key} must be a number")))
        })
        .transpose()
}

/// `(a blocked b, b blocked a)`.
pub(crate) async fn blocks_between(pool: &PgPool, a: Uuid, b: Uuid) -> sqlx::Result<(bool, bool)> {
    let rows: Vec<(Uuid,)> = sqlx::query_as(
        "SELECT blocker_user_id FROM blocks
          WHERE (blocker_user_id = $1 AND blocked_user_id = $2)
             OR (blocker_user_id = $2 AND blocked_user_id = $1)",
    )
    .bind(a)
    .bind(b)
    .fetch_all(pool)
    .await?;
    Ok((
        rows.iter().any(|(x,)| *x == a),
        rows.iter().any(|(x,)| *x == b),
    ))
}

/// Presence as `viewer` may see it.
async fn visible_online(
    state: &AppState,
    pool: &PgPool,
    viewer: Uuid,
    user: Uuid,
) -> sqlx::Result<bool> {
    if viewer == user {
        return Ok(true);
    }
    let (x, y) = blocks_between(pool, viewer, user).await?;
    Ok(!x && !y && state.registry.is_online(user))
}

// ---- Users and blocks ----

pub async fn lookup(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    RawQuery(q): RawQuery,
) -> ApiResult<Proto<v1::User>> {
    if !state.limiters.lookup.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    let name = query_param(&q, "username").unwrap_or("");
    if name.is_empty() || name.len() > proto::MAX_USERNAME_LEN {
        return Err(ApiError::bad_request("username is required"));
    }
    let row: Option<UserRow> = sqlx::query_as(&format!(
        "SELECT {} FROM users WHERE username_key = $1 AND status = 'active'",
        user_cols("")
    ))
    .bind(proto::username_key(name))
    .fetch_optional(&pool)
    .await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    if row.id == me.user_id {
        return Ok(Proto(row.to_self()));
    }
    let (x, y) = blocks_between(&pool, me.user_id, row.id).await?;
    if x || y {
        return Ok(Proto(row.to_blocked_proto()));
    }
    Ok(Proto(state.registry.with_activity(
        row.to_proto(state.registry.is_online(row.id)),
    )))
}

pub async fn list_blocks(Db(pool): Db, me: AuthUser) -> ApiResult<Proto<v1::UserList>> {
    let rows: Vec<UserRow> = sqlx::query_as(&format!(
        "SELECT {} FROM blocks b JOIN users u ON u.id = b.blocked_user_id
          WHERE b.blocker_user_id = $1 ORDER BY b.created_at",
        user_cols("u.")
    ))
    .bind(me.user_id)
    .fetch_all(&pool)
    .await?;
    Ok(Proto(v1::UserList {
        users: rows.iter().map(UserRow::to_blocked_proto).collect(),
    }))
}

async fn direct_between(pool: &PgPool, a: Uuid, b: Uuid) -> sqlx::Result<Option<Uuid>> {
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    sqlx::query_scalar(
        "SELECT id FROM conversations WHERE kind = 'direct' AND direct_low = $1 AND direct_high = $2",
    )
    .bind(low)
    .bind(high)
    .fetch_optional(pool)
    .await
}

/// After a block change: both sides refetch their direct conversation and see the
/// presence the new state allows.
async fn after_block_change(
    state: &AppState,
    pool: &PgPool,
    me: Uuid,
    other: Uuid,
) -> sqlx::Result<()> {
    if let Some(conv) = direct_between(pool, me, other).await? {
        let body = S::ConversationUpdated(v1::ConversationUpdated {
            conversation_id: conv.to_string(),
        });
        state.registry.send(me, body.clone());
        state.registry.send(other, body);
    }
    for (viewer, user) in [(me, other), (other, me)] {
        let Some(row) = user_by_id(pool, user).await? else {
            continue;
        };
        let (x, y) = blocks_between(pool, viewer, user).await?;
        let u = if x || y {
            row.to_blocked_proto()
        } else {
            state
                .registry
                .with_activity(row.to_proto(visible_online(state, pool, viewer, user).await?))
        };
        state
            .registry
            .send(viewer, S::PresenceChanged(crate::events::presence_of(u)));
    }
    Ok(())
}

pub async fn block(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Proto<v1::Empty>> {
    let other = parse_id(&id)?;
    let mut calls = state.calls.lock().await;
    if other == me.user_id {
        return Err(ApiError::bad_request("cannot block yourself"));
    }
    user_by_id(&pool, other)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let added = sqlx::query(
        "INSERT INTO blocks (blocker_user_id, blocked_user_id) VALUES ($1, $2)
         ON CONFLICT DO NOTHING",
    )
    .bind(me.user_id)
    .bind(other)
    .execute(&pool)
    .await?
    .rows_affected()
        > 0;
    if added {
        tracing::info!(target: "security", event = "blocked", user = %me.user_id, blocked = %other);
        after_block_change(&state, &pool, me.user_id, other).await?;
        if let Some(conv) = direct_between(&pool, me.user_id, other).await? {
            calls.end_conversation(&state, conv, "blocked");
        }
    }
    Ok(Proto(v1::Empty {}))
}

pub async fn unblock(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Proto<v1::Empty>> {
    let other = parse_id(&id)?;
    let removed =
        sqlx::query("DELETE FROM blocks WHERE blocker_user_id = $1 AND blocked_user_id = $2")
            .bind(me.user_id)
            .bind(other)
            .execute(&pool)
            .await?
            .rows_affected()
            > 0;
    if removed {
        tracing::info!(target: "security", event = "unblocked", user = %me.user_id, unblocked = %other);
        after_block_change(&state, &pool, me.user_id, other).await?;
    }
    Ok(Proto(v1::Empty {}))
}

// ---- Conversations ----

struct ConvRow {
    id: Uuid,
    kind: String,
    title: String,
    created_at: time::OffsetDateTime,
    message_seq: i64,
    change_seq: i64,
    cleared_sequence: i64,
    avatar: Option<String>,
    unread_mentions: i64,
    muted_until_ms: i64,
    pinned_at_ms: i64,
}

impl<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> for ConvRow {
    fn from_row(row: &'r sqlx::postgres::PgRow) -> sqlx::Result<Self> {
        use sqlx::Row as _;
        Ok(Self {
            id: row.try_get("id")?,
            kind: row.try_get("kind")?,
            title: row.try_get("title")?,
            created_at: row.try_get("created_at")?,
            message_seq: row.try_get("message_seq")?,
            change_seq: row.try_get("change_seq")?,
            cleared_sequence: row.try_get("cleared_sequence")?,
            avatar: row.try_get("avatar")?,
            unread_mentions: row.try_get("unread_mentions")?,
            muted_until_ms: row.try_get("muted_until_ms")?,
            pinned_at_ms: row.try_get("pinned_at_ms")?,
        })
    }
}

struct MemberRow {
    conversation_id: Uuid,
    user_id: Uuid,
    role: String,
    delivered_sequence: i64,
    read_sequence: i64,
    membership_revision: i64,
    user: UserRow,
}

impl<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> for MemberRow {
    fn from_row(row: &'r sqlx::postgres::PgRow) -> sqlx::Result<Self> {
        use sqlx::Row as _;
        let user = UserRow::from_row(row)?;
        Ok(Self {
            conversation_id: row.try_get("conversation_id")?,
            user_id: user.id,
            role: row.try_get("role")?,
            delivered_sequence: row.try_get("delivered_sequence")?,
            read_sequence: row.try_get("read_sequence")?,
            membership_revision: row.try_get("membership_revision")?,
            user,
        })
    }
}

/// Milliseconds of a timestamp column in SQL (`'infinity'` = -1, NULL / past = 0).
pub(crate) fn sql_ms(col: &str, past_is_zero: bool) -> String {
    let past = if past_is_zero {
        format!(" WHEN {col} <= now() THEN 0")
    } else {
        String::new()
    };
    format!(
        "CASE WHEN {col} IS NULL THEN 0{past} WHEN {col} = 'infinity' THEN -1 \
         ELSE (extract(epoch FROM {col}) * 1000)::bigint END"
    )
}

/// Conversations of `me` (all, or just `only`) as `me` sees them.
pub(crate) async fn conversations_for(
    state: &AppState,
    pool: &PgPool,
    me: Uuid,
    only: Option<Uuid>,
) -> sqlx::Result<Vec<v1::Conversation>> {
    let convs: Vec<ConvRow> = sqlx::query_as(&format!(
        "SELECT c.id, c.kind, c.title, c.created_at, c.message_seq, c.change_seq, c.avatar,
                m.cleared_sequence,
                {} AS muted_until_ms, {} AS pinned_at_ms,
                (SELECT count(*) FROM messages x
                  WHERE x.conversation_id = c.id
                    AND x.server_sequence > GREATEST(m.read_sequence, m.cleared_sequence)
                    AND x.deleted_at IS NULL AND x.author_id <> $1
                    AND (x.mention_all OR EXISTS (SELECT 1 FROM message_mentions mm
                                                   WHERE mm.message_id = x.id AND mm.user_id = $1))
                    AND NOT EXISTS (SELECT 1 FROM message_hidden h
                                     WHERE h.user_id = $1 AND h.message_id = x.id)
                ) AS unread_mentions
           FROM conversations c JOIN conversation_members m ON m.conversation_id = c.id
          WHERE m.user_id = $1 AND m.left_at IS NULL AND ($2::uuid IS NULL OR c.id = $2)
            AND NOT (m.hidden AND c.message_seq <= m.cleared_sequence)
          ORDER BY c.created_at, c.id",
        sql_ms("m.muted_until", true),
        sql_ms("m.pinned_at", false)
    ))
    .bind(me)
    .bind(only)
    .fetch_all(pool)
    .await?;
    if convs.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = convs.iter().map(|c| c.id).collect();
    let members: Vec<MemberRow> = sqlx::query_as(&format!(
        "SELECT m.conversation_id, m.role, m.delivered_sequence, m.read_sequence,
                m.membership_revision, {}
           FROM conversation_members m JOIN users u ON u.id = m.user_id
          WHERE m.conversation_id = ANY($1) AND m.left_at IS NULL
          ORDER BY m.joined_at, m.user_id",
        user_cols("u.")
    ))
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    let blocks: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT blocker_user_id, blocked_user_id FROM blocks
          WHERE blocker_user_id = $1 OR blocked_user_id = $1",
    )
    .bind(me)
    .fetch_all(pool)
    .await?;
    let blocked_by_me: HashSet<Uuid> = blocks
        .iter()
        .filter(|(a, _)| *a == me)
        .map(|(_, b)| *b)
        .collect();
    let in_block: HashSet<Uuid> = blocks
        .iter()
        .map(|(a, b)| if *a == me { *b } else { *a })
        .collect();
    let mut by_conv: HashMap<Uuid, Vec<&MemberRow>> = HashMap::new();
    for m in &members {
        by_conv.entry(m.conversation_id).or_default().push(m);
    }
    // 2.x phase 3: who is in each conversation's call (voice chat) right now. Callers
    // never hold the call lock here (it is always released before a snapshot).
    let voice: HashMap<Uuid, v1::ConversationCall> = {
        let book = state.calls.lock().await;
        convs
            .iter()
            .filter_map(|c| book.of_conversation(c.id).map(|v| (c.id, v)))
            .collect()
    };
    Ok(convs
        .iter()
        .map(|c| {
            let ms_ = by_conv.remove(&c.id).unwrap_or_default();
            let direct = c.kind == "direct";
            let other = ms_.iter().map(|m| m.user_id).find(|u| *u != me);
            let (blocked, can_send) = match (direct, other) {
                (true, Some(o)) => (blocked_by_me.contains(&o), !in_block.contains(&o)),
                (true, None) => (false, false),
                (false, _) => (false, true),
            };
            v1::Conversation {
                conversation_id: c.id.to_string(),
                kind: if direct {
                    v1::ConversationKind::Direct
                } else {
                    v1::ConversationKind::Group
                } as i32,
                title: c.title.clone(),
                members: ms_
                    .iter()
                    .map(|m| v1::Member {
                        user: Some(if m.user_id == me {
                            m.user.to_self()
                        } else if in_block.contains(&m.user_id) {
                            m.user.to_blocked_proto()
                        } else {
                            state
                                .registry
                                .with_activity(m.user.to_proto(state.registry.is_online(m.user_id)))
                        }),
                        role: if m.role == "creator" {
                            v1::MemberRole::Creator
                        } else {
                            v1::MemberRole::Member
                        } as i32,
                        delivered_sequence: m.delivered_sequence,
                        read_sequence: m.read_sequence,
                        membership_revision: m.membership_revision,
                    })
                    .collect(),
                last_sequence: c.message_seq,
                change_seq: c.change_seq,
                created_at_ms: ms(c.created_at),
                blocked_by_me: blocked,
                can_send,
                cleared_sequence: c.cleared_sequence,
                unread_mentions: c.unread_mentions,
                muted_until_ms: c.muted_until_ms,
                pinned_at_ms: c.pinned_at_ms,
                saved: c.kind == "saved",
                avatar: c.avatar.clone().unwrap_or_default(),
                voice: voice.get(&c.id).cloned(),
            }
        })
        .collect())
}

pub async fn list_conversations(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
) -> ApiResult<Proto<v1::ConversationList>> {
    let conversations = conversations_for(&state, &pool, me.user_id, None).await?;
    Ok(Proto(v1::ConversationList { conversations }))
}

pub async fn create_direct(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Proto(req): Proto<v1::CreateDirectRequest>,
) -> ApiResult<Proto<v1::Conversation>> {
    proto::validate_id(&req.user_id)?;
    let other = Uuid::parse_str(&req.user_id).map_err(|_| ApiError::bad_request("malformed id"))?;
    if other == me.user_id {
        return Err(ApiError::bad_request(
            "cannot start a conversation with yourself",
        ));
    }
    if !state.limiters.create_conversation.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    user_by_id(&pool, other)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (low, high) = if me.user_id < other {
        (me.user_id, other)
    } else {
        (other, me.user_id)
    };
    let mut tx = pool.begin().await?;
    let created: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO conversations (id, kind, created_by, direct_low, direct_high)
         VALUES ($1, 'direct', $2, $3, $4)
         ON CONFLICT (direct_low, direct_high) WHERE kind = 'direct' DO NOTHING
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(me.user_id)
    .bind(low)
    .bind(high)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(id) = created {
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id, user_id, role)
             VALUES ($1, $2, 'member'), ($1, $3, 'member')",
        )
        .bind(id)
        .bind(low)
        .bind(high)
        .execute(&mut *tx)
        .await?;
    } else {
        // Opening a chat the caller deleted for themselves brings it back (empty).
        sqlx::query(
            "UPDATE conversation_members m SET hidden = false
               FROM conversations c
              WHERE c.id = m.conversation_id AND c.kind = 'direct'
                AND c.direct_low = $1 AND c.direct_high = $2 AND m.user_id = $3",
        )
        .bind(low)
        .bind(high)
        .bind(me.user_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let id = match created {
        Some(id) => {
            let body = S::ConversationUpdated(v1::ConversationUpdated {
                conversation_id: id.to_string(),
            });
            state.registry.send(me.user_id, body.clone());
            state.registry.send(other, body);
            // Both now see each other's presence.
            crate::events::announce_presence(pool.clone(), state.registry.clone(), me.user_id);
            crate::events::announce_presence(pool.clone(), state.registry.clone(), other);
            id
        }
        None => direct_between(&pool, low, high)
            .await?
            .ok_or_else(ApiError::internal)?,
    };
    let conv = conversations_for(&state, &pool, me.user_id, Some(id))
        .await?
        .pop()
        .ok_or_else(ApiError::internal)?;
    Ok(Proto(conv))
}

/// Display name of `user` changed: every conversation partner refetches.
pub async fn notify_contacts_changed(
    pool: &PgPool,
    state: &AppState,
    user: Uuid,
) -> sqlx::Result<()> {
    let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT m2.conversation_id, m2.user_id
           FROM conversation_members m1
           JOIN conversation_members m2 ON m2.conversation_id = m1.conversation_id
          WHERE m1.user_id = $1 AND m1.left_at IS NULL AND m2.left_at IS NULL",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    for (conv, member) in rows {
        state.registry.send(
            member,
            S::ConversationUpdated(v1::ConversationUpdated {
                conversation_id: conv.to_string(),
            }),
        );
    }
    Ok(())
}

// ---- Messages ----

pub(crate) struct Access {
    /// Direct conversation: sending is allowed (no block either way).
    pub(crate) can_send: bool,
    pub(crate) members: Vec<Uuid>,
    /// The caller's history boundary: messages up to it are not served to them.
    pub(crate) cleared: i64,
}

/// `me` is a member of `conv` (else 404, so non-members learn nothing).
pub(crate) async fn access(pool: &PgPool, conv: Uuid, me: Uuid) -> ApiResult<Access> {
    access_on(&mut *pool.acquire().await?, conv, me).await
}

pub(crate) async fn access_on(
    conn: &mut sqlx::PgConnection,
    conv: Uuid,
    me: Uuid,
) -> ApiResult<Access> {
    let rows: Vec<(Uuid, String, i64)> = sqlx::query_as(
        "SELECT m.user_id, c.kind, m.cleared_sequence FROM conversation_members m
           JOIN conversations c ON c.id = m.conversation_id
          WHERE m.conversation_id = $1 AND m.left_at IS NULL",
    )
    .bind(conv)
    .fetch_all(&mut *conn)
    .await?;
    let members: Vec<Uuid> = rows.iter().map(|(u, _, _)| *u).collect();
    let Some(cleared) = rows.iter().find(|(u, _, _)| *u == me).map(|r| r.2) else {
        return Err(ApiError::not_found());
    };
    let direct = rows.first().is_some_and(|(_, k, _)| k == "direct");
    let can_send = if direct {
        match members.iter().find(|u| **u != me) {
            Some(other) => {
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM blocks
                     WHERE (blocker_user_id = $1 AND blocked_user_id = $2)
                        OR (blocker_user_id = $2 AND blocked_user_id = $1))",
                )
                .bind(me)
                .bind(other)
                .fetch_one(&mut *conn)
                .await?;
                !blocked
            }
            None => false,
        }
    } else {
        true
    };
    Ok(Access {
        can_send,
        members,
        cleared,
    })
}

const BLOCKED: &str = "you cannot message this user";

pub(crate) struct MsgRow {
    pub(crate) id: Uuid,
    pub(crate) conversation_id: Uuid,
    pub(crate) server_sequence: i64,
    change_seq: i64,
    pub(crate) author_id: Uuid,
    author_display_name: String,
    client_nonce: String,
    pub(crate) body: Option<String>,
    reply_to_id: Option<Uuid>,
    created_at: time::OffsetDateTime,
    edited_at: Option<time::OffsetDateTime>,
    pub(crate) deleted_at: Option<time::OffsetDateTime>,
    pub(crate) attachment_id: Option<Uuid>,
    /// JSON array of the message's attachments in order (see [`attachments_of`]).
    attachments_json: Option<String>,
    pub(crate) service_code: Option<String>,
    service_user: Option<Uuid>,
    service_user_name: Option<String>,
    service_text: String,
    service_value: i64,
    service_message: Option<Uuid>,
    pub(crate) sticker: String,
    /// JSON array of `[emoji, user_id]` in order of use.
    reactions_json: Option<String>,
    /// JSON array of mentioned user ids.
    mentions_json: Option<String>,
    mention_all: bool,
    pinned_at: Option<time::OffsetDateTime>,
    pinned_by: Option<Uuid>,
    pub(crate) forwarded_from_user: Option<Uuid>,
    pub(crate) forwarded_from_name: String,
    /// JSON array of users who deleted the message for themselves.
    hidden_json: Option<String>,
}

impl<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> for MsgRow {
    fn from_row(row: &'r sqlx::postgres::PgRow) -> sqlx::Result<Self> {
        use sqlx::Row as _;
        Ok(Self {
            id: row.try_get("id")?,
            conversation_id: row.try_get("conversation_id")?,
            server_sequence: row.try_get("server_sequence")?,
            change_seq: row.try_get("change_seq")?,
            author_id: row.try_get("author_id")?,
            author_display_name: row.try_get("author_display_name")?,
            client_nonce: row.try_get("client_nonce")?,
            body: row.try_get("body")?,
            reply_to_id: row.try_get("reply_to_id")?,
            created_at: row.try_get("created_at")?,
            edited_at: row.try_get("edited_at")?,
            deleted_at: row.try_get("deleted_at")?,
            attachment_id: row.try_get("attachment_id")?,
            attachments_json: row.try_get("attachments_json")?,
            service_code: row.try_get("service_code")?,
            service_user: row.try_get("service_user")?,
            service_user_name: row.try_get("service_user_name")?,
            service_text: row.try_get("service_text")?,
            service_value: row.try_get("service_value")?,
            service_message: row.try_get("service_message")?,
            sticker: row.try_get("sticker")?,
            reactions_json: row.try_get("reactions_json")?,
            mentions_json: row.try_get("mentions_json")?,
            mention_all: row.try_get("mention_all")?,
            pinned_at: row.try_get("pinned_at")?,
            pinned_by: row.try_get("pinned_by")?,
            forwarded_from_user: row.try_get("forwarded_from_user")?,
            forwarded_from_name: row.try_get("forwarded_from_name")?,
            hidden_json: row.try_get("hidden_json")?,
        })
    }
}

pub(crate) const MSG_COLS: &str = "messages.id, messages.conversation_id, messages.server_sequence, messages.change_seq, messages.author_id, messages.client_nonce, \
                        messages.body, messages.reply_to_id, messages.created_at, messages.edited_at, messages.deleted_at, \
                        (SELECT u.display_name FROM users u WHERE u.id = messages.author_id) AS author_display_name, \
                        messages.attachment_id, \
                        (SELECT json_agg(json_build_object('id', a.id, 'name', a.file_name, 'type', a.content_type, \
                                'size', a.size_bytes, 'sha', a.sha256, 'image', a.image, 'w', a.width, 'h', a.height, \
                                'thumb', a.thumbnail, 'preview', encode(a.preview, 'hex'), 'voice', a.voice, \
                                'ms', a.duration_ms, 'wave', encode(a.waveform, 'hex')) ORDER BY ma.position) \
                           FROM message_attachments ma JOIN attachments a ON a.id = ma.attachment_id \
                          WHERE ma.message_id = messages.id)::text AS attachments_json, \
                        messages.service_code, messages.service_user, \
                        (SELECT u.display_name FROM users u WHERE u.id = messages.service_user) AS service_user_name, \
                        messages.service_text, messages.service_value, messages.service_message, messages.sticker, \
                        (SELECT json_agg(json_build_array(r.emoji, r.user_id) ORDER BY r.created_at, r.user_id) \
                           FROM message_reactions r WHERE r.message_id = messages.id)::text AS reactions_json, \
                        (SELECT json_agg(mm.user_id) FROM message_mentions mm \
                          WHERE mm.message_id = messages.id)::text AS mentions_json, \
                        messages.mention_all, messages.pinned_at, messages.pinned_by, \
                        messages.forwarded_from_user, messages.forwarded_from_name, \
                        (SELECT json_agg(h.user_id) FROM message_hidden h \
                          WHERE h.message_id = messages.id)::text AS hidden_json";

/// Attachments from the `attachments_json` column.
pub(crate) fn attachments_of(json: Option<&str>) -> Vec<v1::Attachment> {
    let Some(list) = json.and_then(|j| serde_json::from_str::<Vec<serde_json::Value>>(j).ok())
    else {
        return Vec::new();
    };
    let bytes = |v: &serde_json::Value| {
        v.as_str()
            .and_then(|h| hex::decode(h).ok())
            .unwrap_or_default()
    };
    list.iter()
        .map(|a| v1::Attachment {
            attachment_id: a["id"].as_str().unwrap_or("").to_owned(),
            file_name: a["name"].as_str().unwrap_or("").to_owned(),
            content_type: a["type"].as_str().unwrap_or("").to_owned(),
            size_bytes: a["size"].as_i64().unwrap_or(0).max(0) as u64,
            sha256: a["sha"].as_str().unwrap_or("").to_owned(),
            image: a["image"].as_bool().unwrap_or(false),
            width: a["w"].as_u64().unwrap_or(0) as u32,
            height: a["h"].as_u64().unwrap_or(0) as u32,
            thumbnail: a["thumb"].as_bool().unwrap_or(false),
            preview: bytes(&a["preview"]),
            voice: a["voice"].as_bool().unwrap_or(false),
            duration_ms: a["ms"].as_u64().unwrap_or(0) as u32,
            waveform: bytes(&a["wave"]),
        })
        .collect()
}

fn uuid_list(json: Option<&str>) -> Vec<String> {
    json.and_then(|j| serde_json::from_str::<Vec<String>>(j).ok())
        .unwrap_or_default()
}

/// Reactions grouped by emoji in order of first use.
fn reactions_of(json: Option<&str>) -> Vec<v1::Reaction> {
    let pairs: Vec<(String, String)> = json
        .and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_default();
    let mut out: Vec<v1::Reaction> = Vec::new();
    for (emoji, user) in pairs {
        match out.iter_mut().find(|r| r.emoji == emoji) {
            Some(r) => r.user_ids.push(user),
            None => out.push(v1::Reaction {
                emoji,
                user_ids: vec![user],
            }),
        }
    }
    out
}

impl MsgRow {
    /// Creation time in microseconds (search cursor).
    pub(crate) fn created_at_us(&self) -> i64 {
        (self.created_at.unix_timestamp_nanos() / 1_000) as i64
    }

    /// The message as `viewer` sees it. The nonce is the author's own idempotency key:
    /// others do not get it. A message the viewer deleted for themself is a tombstone.
    pub(crate) fn to_proto(&self, viewer: Uuid) -> v1::ChatMessage {
        let hidden = uuid_list(self.hidden_json.as_deref())
            .iter()
            .any(|u| *u == viewer.to_string());
        let gone = self.deleted_at.is_some() || hidden;
        let attachments = if gone {
            Vec::new()
        } else {
            attachments_of(self.attachments_json.as_deref())
        };
        v1::ChatMessage {
            message_id: self.id.to_string(),
            conversation_id: self.conversation_id.to_string(),
            server_sequence: self.server_sequence,
            change_seq: self.change_seq,
            author_id: self.author_id.to_string(),
            author_display_name: self.author_display_name.clone(),
            client_nonce: if viewer == self.author_id {
                self.client_nonce.clone()
            } else {
                String::new()
            },
            body: if gone {
                String::new()
            } else {
                self.body.clone().unwrap_or_default()
            },
            reply_to_id: self.reply_to_id.map(|r| r.to_string()).unwrap_or_default(),
            created_at_ms: ms(self.created_at),
            edited_at_ms: self.edited_at.map(ms).unwrap_or(0),
            deleted: gone,
            attachment: attachments.first().cloned(),
            service: if hidden {
                None
            } else {
                self.service_code.as_deref().map(|code| v1::ServiceEvent {
                    code: Service::from_db(code).map_or(0, |s| s.code() as i32),
                    target_user_id: self.service_user.map(|u| u.to_string()).unwrap_or_default(),
                    target_display_name: self.service_user_name.clone().unwrap_or_default(),
                    text: self.service_text.clone(),
                    duration_ms: self.service_value,
                    message_id: self
                        .service_message
                        .map(|m| m.to_string())
                        .unwrap_or_default(),
                })
            },
            sticker: if gone {
                String::new()
            } else {
                self.sticker.clone()
            },
            attachments,
            forwarded_from: match (gone, self.forwarded_from_user) {
                (false, Some(u)) => Some(v1::ForwardInfo {
                    user_id: u.to_string(),
                    display_name: self.forwarded_from_name.clone(),
                }),
                _ => None,
            },
            reactions: if gone {
                Vec::new()
            } else {
                reactions_of(self.reactions_json.as_deref())
            },
            pinned_at_ms: match (gone, self.pinned_at) {
                (false, Some(t)) => ms(t),
                _ => 0,
            },
            pinned_by: match (gone, self.pinned_by) {
                (false, Some(u)) if self.pinned_at.is_some() => u.to_string(),
                _ => String::new(),
            },
            mentions: if gone {
                Vec::new()
            } else {
                uuid_list(self.mentions_json.as_deref())
            },
            mention_all: !gone && self.mention_all,
            hidden,
        }
    }
}

/// What a service message records (stored as `service_code` + parameters).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Service {
    GroupCreated {
        title: String,
    },
    MemberAdded {
        user: Uuid,
        name: String,
    },
    MemberRemoved {
        user: Uuid,
        name: String,
    },
    MemberLeft,
    GroupRenamed {
        title: String,
    },
    CallEnded {
        duration_ms: i64,
    },
    CallMissed,
    CallDeclined,
    /// 2.x phase 2: `text` = the start of the pinned message's text.
    MessagePinned {
        message: Uuid,
        text: String,
    },
    /// 2.x phase 5: the group avatar changed to `hash` ("" = removed).
    GroupAvatar {
        hash: String,
    },
    /// 2.x phase 3: the author started the group's voice chat.
    VoiceStarted,
}

impl Service {
    fn db_code(&self) -> &'static str {
        match self {
            Self::GroupCreated { .. } => "group_created",
            Self::MemberAdded { .. } => "member_added",
            Self::MemberRemoved { .. } => "member_removed",
            Self::MemberLeft => "member_left",
            Self::GroupRenamed { .. } => "group_renamed",
            Self::CallEnded { .. } => "call_ended",
            Self::CallMissed => "call_missed",
            Self::CallDeclined => "call_declined",
            Self::MessagePinned { .. } => "message_pinned",
            Self::GroupAvatar { .. } => "group_avatar",
            Self::VoiceStarted => "voice_started",
        }
    }

    /// Enough to map a stored code to its protocol value (parameters come from columns).
    fn from_db(code: &str) -> Option<Self> {
        Some(match code {
            "group_created" => Self::GroupCreated {
                title: String::new(),
            },
            "member_added" => Self::MemberAdded {
                user: Uuid::nil(),
                name: String::new(),
            },
            "member_removed" => Self::MemberRemoved {
                user: Uuid::nil(),
                name: String::new(),
            },
            "member_left" => Self::MemberLeft,
            "group_renamed" => Self::GroupRenamed {
                title: String::new(),
            },
            "call_ended" => Self::CallEnded { duration_ms: 0 },
            "call_missed" => Self::CallMissed,
            "call_declined" => Self::CallDeclined,
            "message_pinned" => Self::MessagePinned {
                message: Uuid::nil(),
                text: String::new(),
            },
            "group_avatar" => Self::GroupAvatar {
                hash: String::new(),
            },
            "voice_started" => Self::VoiceStarted,
            _ => return None,
        })
    }

    fn code(&self) -> v1::ServiceCode {
        use v1::ServiceCode as C;
        match self {
            Self::GroupCreated { .. } => C::GroupCreated,
            Self::MemberAdded { .. } => C::MemberAdded,
            Self::MemberRemoved { .. } => C::MemberRemoved,
            Self::MemberLeft => C::MemberLeft,
            Self::GroupRenamed { .. } => C::GroupRenamed,
            Self::CallEnded { .. } => C::CallEnded,
            Self::CallMissed => C::CallMissed,
            Self::CallDeclined => C::CallDeclined,
            Self::MessagePinned { .. } => C::MessagePinned,
            Self::GroupAvatar { .. } => C::GroupAvatar,
            Self::VoiceStarted => C::VoiceStarted,
        }
    }

    /// Readable text for clients that do not know service messages (shown after the
    /// author's name). The app speaks Russian; the author's gender is unknown.
    pub(crate) fn fallback(&self) -> String {
        match self {
            Self::GroupCreated { title } => format!("создал(а) группу «{title}»"),
            Self::MemberAdded { name, .. } => format!("добавил(а) в группу: {name}"),
            Self::MemberRemoved { name, .. } => format!("удалил(а) из группы: {name}"),
            Self::MemberLeft => "покинул(а) группу".into(),
            Self::GroupRenamed { title } => format!("переименовал(а) группу в «{title}»"),
            Self::CallEnded { duration_ms } => {
                format!("📞 Звонок · {}", call_duration(*duration_ms))
            }
            Self::CallMissed => "📞 Пропущенный звонок".into(),
            Self::CallDeclined => "📞 Звонок отклонён".into(),
            Self::MessagePinned { text, .. } if text.is_empty() => "закрепил(а) сообщение".into(),
            Self::MessagePinned { text, .. } => format!("закрепил(а) «{text}»"),
            Self::GroupAvatar { hash } if hash.is_empty() => "удалил(а) аватар группы".into(),
            Self::GroupAvatar { .. } => "изменил(а) аватар группы".into(),
            Self::VoiceStarted => "📞 начал(а) голосовой чат".into(),
        }
    }

    fn user(&self) -> Option<Uuid> {
        match self {
            Self::MemberAdded { user, .. } | Self::MemberRemoved { user, .. } => Some(*user),
            _ => None,
        }
    }

    fn text(&self) -> &str {
        match self {
            Self::GroupCreated { title } | Self::GroupRenamed { title } => title,
            Self::MessagePinned { text, .. } | Self::GroupAvatar { hash: text } => text,
            _ => "",
        }
    }

    fn message(&self) -> Option<Uuid> {
        match self {
            Self::MessagePinned { message, .. } => Some(*message),
            _ => None,
        }
    }

    fn value(&self) -> i64 {
        match self {
            Self::CallEnded { duration_ms } => *duration_ms,
            _ => 0,
        }
    }
}

/// `0:42`, `12:05`, `1:12:40`.
pub(crate) fn call_duration(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Writes a service message inside `tx` (the conversation row is locked by the bump, so
/// it is ordered with every other write). The author has seen it. Send the returned row
/// to the members with [`fan_out_created`] after the commit.
pub(crate) async fn insert_service(
    tx: &mut Transaction<'_, Postgres>,
    conv: Uuid,
    author: Uuid,
    service: &Service,
) -> sqlx::Result<MsgRow> {
    let (seq, change) = bump(tx, conv, true).await?;
    let row: MsgRow = sqlx::query_as(&format!(
        "INSERT INTO messages (id, conversation_id, server_sequence, change_seq, author_id,
                               client_nonce, body, service_code, service_user, service_text,
                               service_value, service_message)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING {MSG_COLS}"
    ))
    .bind(Uuid::new_v4())
    .bind(conv)
    .bind(seq)
    .bind(change)
    .bind(author)
    .bind(format!("service-{}", Uuid::new_v4()))
    .bind(service.fallback())
    .bind(service.db_code())
    .bind(service.user())
    .bind(service.text())
    .bind(service.value())
    .bind(service.message())
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE conversation_members
            SET delivered_sequence = GREATEST(delivered_sequence, $3),
                read_sequence = GREATEST(read_sequence, $3)
          WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv)
    .bind(author)
    .bind(seq)
    .execute(&mut **tx)
    .await?;
    Ok(row)
}

pub(crate) fn fan_out_created(state: &AppState, members: &[Uuid], row: &MsgRow) {
    fan_out(state, members, row, S::MessageCreated);
}

/// A service message in its own transaction (call history: no other write to join).
pub(crate) async fn post_service(
    state: &AppState,
    pool: &PgPool,
    conv: Uuid,
    author: Uuid,
    service: Service,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    let row = insert_service(&mut tx, conv, author, &service).await?;
    let members: Vec<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM conversation_members WHERE conversation_id = $1 AND left_at IS NULL",
    )
    .bind(conv)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    fan_out_created(state, &members, &row);
    Ok(())
}

pub(crate) fn fan_out(
    state: &AppState,
    members: &[Uuid],
    row: &MsgRow,
    kind: fn(v1::MessageEvent) -> S,
) {
    for m in members {
        state.registry.send(
            *m,
            kind(v1::MessageEvent {
                message: Some(row.to_proto(*m)),
            }),
        );
    }
}

pub async fn history(
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    RawQuery(q): RawQuery,
) -> ApiResult<Proto<v1::MessagePage>> {
    let conv = parse_id(&conv)?;
    let cleared = access(&pool, conv, me.user_id).await?.cleared;
    let before = query_num::<i64>(&q, "before")?
        .filter(|b| *b > 0)
        .unwrap_or(i64::MAX);
    let limit = query_num::<u32>(&q, "limit")?
        .unwrap_or(50)
        .clamp(1, proto::MAX_HISTORY_PAGE);
    let upto = committed_change_seq(&pool, conv).await?;
    let mut rows: Vec<MsgRow> = sqlx::query_as(&format!(
        "SELECT {MSG_COLS} FROM messages
          WHERE conversation_id = $1 AND server_sequence < $2 AND change_seq <= $4
            AND server_sequence > $5
            AND NOT EXISTS (SELECT 1 FROM message_hidden h
                             WHERE h.user_id = $6 AND h.message_id = messages.id)
          ORDER BY server_sequence DESC LIMIT $3"
    ))
    .bind(conv)
    .bind(before)
    .bind(i64::from(limit) + 1)
    .bind(upto)
    .bind(cleared)
    .bind(me.user_id)
    .fetch_all(&pool)
    .await?;
    let has_more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Ok(page(me.user_id, rows, has_more, upto))
}

pub async fn changes(
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    RawQuery(q): RawQuery,
) -> ApiResult<Proto<v1::MessagePage>> {
    let conv = parse_id(&conv)?;
    let cleared = access(&pool, conv, me.user_id).await?.cleared;
    let after = query_num::<i64>(&q, "after")?.unwrap_or(0).max(0);
    let limit = query_num::<u32>(&q, "limit")?
        .unwrap_or(200)
        .clamp(1, proto::MAX_CHANGES_PAGE);
    let upto = committed_change_seq(&pool, conv).await?;
    let mut rows: Vec<MsgRow> = sqlx::query_as(&format!(
        "SELECT {MSG_COLS} FROM messages
          WHERE conversation_id = $1 AND change_seq > $2 AND change_seq <= $4
            AND server_sequence > $5
          ORDER BY change_seq LIMIT $3"
    ))
    .bind(conv)
    .bind(after)
    .bind(i64::from(limit) + 1)
    .bind(upto)
    .bind(cleared)
    .fetch_all(&pool)
    .await?;
    let has_more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Ok(page(me.user_id, rows, has_more, upto))
}

/// The conversation's committed change_seq, read *before* the page. Writers of one
/// conversation commit in change_seq order (row lock), so every change up to this value
/// is visible and the page is a gap-free prefix; a change committed meanwhile has a
/// larger value and comes with the next call or its event. (Reading the counter after
/// the page let a client's cursor jump over a message committed in between.)
pub(crate) async fn committed_change_seq(pool: &PgPool, conv: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT change_seq FROM conversations WHERE id = $1")
        .bind(conv)
        .fetch_one(pool)
        .await
}

pub(crate) fn page(
    me: Uuid,
    rows: Vec<MsgRow>,
    has_more: bool,
    change_seq: i64,
) -> Proto<v1::MessagePage> {
    Proto(v1::MessagePage {
        messages: rows.iter().map(|r| r.to_proto(me)).collect(),
        has_more,
        change_seq,
    })
}

/// Locks the conversation row and takes the next change_seq (and message_seq when
/// `new_message`). Rolled back with the transaction if the write fails.
pub(crate) async fn bump(
    tx: &mut Transaction<'_, Postgres>,
    conv: Uuid,
    new_message: bool,
) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as(
        "UPDATE conversations
            SET change_seq = change_seq + 1,
                message_seq = message_seq + CASE WHEN $2 THEN 1 ELSE 0 END
          WHERE id = $1 RETURNING message_seq, change_seq",
    )
    .bind(conv)
    .bind(new_message)
    .fetch_one(&mut **tx)
    .await
}

/// What a forwarded copy takes from its source (2.x phase 2).
struct Forward {
    body: String,
    sticker: String,
    attachments: Vec<Uuid>,
    from_user: Uuid,
    from_name: String,
}

/// The source of a forward, if `me` may read it: an ordinary message (not a service line,
/// not deleted, not hidden for `me`) in a conversation of `me` after their boundary.
async fn forward_source(pool: &PgPool, me: Uuid, id: &str) -> ApiResult<Forward> {
    let id = parse_id(id).map_err(|_| ApiError::bad_request("malformed forward_from_id"))?;
    let row: Option<MsgRow> =
        sqlx::query_as(&format!("SELECT {MSG_COLS} FROM messages WHERE id = $1"))
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let Some(row) = row else {
        return Err(ApiError::not_found());
    };
    let acc = access(pool, row.conversation_id, me).await?;
    let readable = row.server_sequence > acc.cleared
        && row.deleted_at.is_none()
        && row.service_code.is_none()
        && !row.to_proto(me).hidden;
    if !readable {
        return Err(ApiError::not_found());
    }
    let attachments = attachments_of(row.attachments_json.as_deref())
        .iter()
        .filter_map(|a| Uuid::parse_str(&a.attachment_id).ok())
        .collect();
    let (from_user, from_name) = match row.forwarded_from_user {
        Some(u) => (u, row.forwarded_from_name.clone()),
        None => (row.author_id, row.author_display_name.clone()),
    };
    Ok(Forward {
        body: row.body.clone().unwrap_or_default(),
        sticker: row.sticker.clone(),
        attachments,
        from_user,
        from_name,
    })
}

/// Records who `body` mentions (members only) and whether it mentions everyone.
pub(crate) async fn store_mentions(
    tx: &mut Transaction<'_, Postgres>,
    conv: Uuid,
    message: Uuid,
    body: &str,
) -> sqlx::Result<bool> {
    sqlx::query("DELETE FROM message_mentions WHERE message_id = $1")
        .bind(message)
        .execute(&mut **tx)
        .await?;
    let m = proto::mentions(body);
    if !m.usernames.is_empty() {
        sqlx::query(
            "INSERT INTO message_mentions (message_id, user_id)
             SELECT $1, u.id FROM users u
               JOIN conversation_members cm ON cm.user_id = u.id
              WHERE cm.conversation_id = $2 AND cm.left_at IS NULL
                AND u.username_key = ANY($3)
             ON CONFLICT DO NOTHING",
        )
        .bind(message)
        .bind(conv)
        .bind(&m.usernames)
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("UPDATE messages SET mention_all = $2 WHERE id = $1")
        .bind(message)
        .bind(m.all)
        .execute(&mut **tx)
        .await?;
    Ok(m.all)
}

/// The message again (after writes that its RETURNING did not see yet).
pub(crate) async fn reload(
    tx: &mut Transaction<'_, Postgres>,
    message: Uuid,
) -> sqlx::Result<MsgRow> {
    sqlx::query_as(&format!("SELECT {MSG_COLS} FROM messages WHERE id = $1"))
        .bind(message)
        .fetch_one(&mut **tx)
        .await
}

pub async fn send_message(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    Proto(req): Proto<v1::SendMessageRequest>,
) -> ApiResult<(StatusCode, Proto<v1::ChatMessage>)> {
    let conv = parse_id(&conv)?;
    proto::validate_nonce(&req.client_nonce)?;
    let sticker = !req.sticker.is_empty();
    if sticker && (!proto::valid_sticker(&req.sticker) || !req.body.is_empty()) {
        return Err(ApiError::bad_request(
            "sticker must be [a-z0-9_]{1,32} without text",
        ));
    }
    // Uploads in order: `attachment_id` first (older clients), then the album.
    let mut uploads: Vec<Uuid> = Vec::new();
    for id in std::iter::once(&req.attachment_id).chain(&req.attachment_ids) {
        if id.is_empty() {
            continue;
        }
        let id = parse_id(id).map_err(|_| ApiError::bad_request("malformed attachment id"))?;
        if !uploads.contains(&id) {
            uploads.push(id);
        }
    }
    if uploads.len() > proto::MAX_ALBUM {
        return Err(ApiError::bad_request("at most 10 attachments per message"));
    }
    let forwarding = !req.forward_from_id.is_empty();
    if forwarding
        && (!req.body.is_empty() || sticker || !uploads.is_empty() || !req.reply_to_id.is_empty())
    {
        return Err(ApiError::bad_request(
            "a forward carries nothing but the forwarded message",
        ));
    }
    if req.body.is_empty() && uploads.is_empty() && !sticker && !forwarding {
        return Err(ApiError::bad_request(
            "a message must contain text or one attachment",
        ));
    }
    if !req.body.is_empty() {
        proto::validate_message_body(&req.body)?;
    }
    let reply_to = if req.reply_to_id.is_empty() {
        None
    } else {
        proto::validate_id(&req.reply_to_id)?;
        Some(Uuid::parse_str(&req.reply_to_id).map_err(|_| ApiError::bad_request("malformed id"))?)
    };
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    access(&pool, conv, me.user_id).await?;
    let forward = if forwarding {
        Some(forward_source(&pool, me.user_id, &req.forward_from_id).await?)
    } else {
        None
    };
    // Older clients show the text of a sticker message.
    let (body, sticker_id, files) = match &forward {
        Some(f) if !f.sticker.is_empty() => ("[стикер]".to_owned(), f.sticker.clone(), Vec::new()),
        Some(f) => (f.body.clone(), String::new(), f.attachments.clone()),
        None if sticker => ("[стикер]".to_owned(), req.sticker.clone(), Vec::new()),
        None => (req.body.clone(), String::new(), uploads.clone()),
    };
    let mut tx = pool.begin().await?;
    let (seq, change) = bump(&mut tx, conv, true).await?;
    let acc = access_on(&mut tx, conv, me.user_id).await?;
    // After the lock: a concurrent retry of the same nonce has committed by now.
    let existing: Option<MsgRow> = sqlx::query_as(&format!(
        "SELECT {MSG_COLS} FROM messages WHERE author_id = $1 AND client_nonce = $2"
    ))
    .bind(me.user_id)
    .bind(&req.client_nonce)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(row) = existing {
        tx.rollback().await?;
        if row.conversation_id != conv {
            return Err(ApiError::bad_request("client nonce already used"));
        }
        return Ok((StatusCode::OK, Proto(row.to_proto(me.user_id))));
    }
    if !acc.can_send {
        return Err(ApiError::forbidden(BLOCKED));
    }
    if let Some(r) = reply_to {
        let found: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM messages WHERE id = $1 AND conversation_id = $2")
                .bind(r)
                .bind(conv)
                .fetch_optional(&mut *tx)
                .await?;
        if found.is_none() {
            return Err(ApiError::bad_request(
                "replied message is not in this conversation",
            ));
        }
    }
    for id in &uploads {
        let uploader: Option<Uuid> = sqlx::query_scalar(
            "SELECT uploader_id FROM attachments
             WHERE id = $1 AND conversation_id = $2 AND message_id IS NULL FOR UPDATE",
        )
        .bind(id)
        .bind(conv)
        .fetch_optional(&mut *tx)
        .await?;
        if uploader != Some(me.user_id) {
            return Err(ApiError::bad_request(
                "attachment is not an upload of this member",
            ));
        }
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO messages (id, conversation_id, server_sequence, change_seq, author_id,
                               client_nonce, body, reply_to_id, attachment_id, sticker,
                               forwarded_from_user, forwarded_from_name, search_text)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
    )
    .bind(id)
    .bind(conv)
    .bind(seq)
    .bind(change)
    .bind(me.user_id)
    .bind(&req.client_nonce)
    .bind(&body)
    .bind(reply_to)
    .bind(files.first())
    .bind(&sticker_id)
    .bind(forward.as_ref().map(|f| f.from_user))
    .bind(forward.as_ref().map_or("", |f| f.from_name.as_str()))
    .bind((sticker_id.is_empty() && !body.is_empty()).then(|| body.to_lowercase()))
    .execute(&mut *tx)
    .await?;
    for (position, file) in files.iter().enumerate() {
        sqlx::query(
            "INSERT INTO message_attachments (message_id, position, attachment_id)
             VALUES ($1, $2, $3)",
        )
        .bind(id)
        .bind(position as i16)
        .bind(file)
        .execute(&mut *tx)
        .await?;
    }
    for file in &uploads {
        sqlx::query("UPDATE attachments SET message_id = $1, expires_at = NULL WHERE id = $2")
            .bind(id)
            .bind(file)
            .execute(&mut *tx)
            .await?;
    }
    if sticker_id.is_empty() && !body.is_empty() {
        store_mentions(&mut tx, conv, id, &body).await?;
    }
    // The author has seen their own message on the sending device.
    sqlx::query(
        "UPDATE conversation_members
            SET delivered_sequence = GREATEST(delivered_sequence, $3),
                read_sequence = GREATEST(read_sequence, $3)
          WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv)
    .bind(me.user_id)
    .bind(seq)
    .execute(&mut *tx)
    .await?;
    let row = reload(&mut tx, id).await?;
    tx.commit().await?;
    fan_out(&state, &acc.members, &row, S::MessageCreated);
    Ok((StatusCode::CREATED, Proto(row.to_proto(me.user_id))))
}

/// Shared part of edit and delete: the message, locked, written by `me`.
async fn own_message(
    tx: &mut Transaction<'_, Postgres>,
    conv: Uuid,
    msg: Uuid,
    me: Uuid,
) -> ApiResult<MsgRow> {
    let row: Option<MsgRow> = sqlx::query_as(&format!(
        "SELECT {MSG_COLS} FROM messages WHERE id = $1 AND conversation_id = $2 FOR UPDATE"
    ))
    .bind(msg)
    .bind(conv)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    if row.author_id != me {
        return Err(ApiError::forbidden("only the author can change a message"));
    }
    if row.service_code.is_some() {
        return Err(ApiError::forbidden("service messages cannot be changed"));
    }
    Ok(row)
}

pub async fn edit_message(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path((conv, msg)): Path<(String, String)>,
    Proto(req): Proto<v1::EditMessageRequest>,
) -> ApiResult<Proto<v1::ChatMessage>> {
    let (conv, msg) = (parse_id(&conv)?, parse_id(&msg)?);
    proto::validate_message_body(&req.body)?;
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    access(&pool, conv, me.user_id).await?;
    let mut tx = pool.begin().await?;
    let (_, change) = bump(&mut tx, conv, false).await?;
    let acc = access_on(&mut tx, conv, me.user_id).await?;
    if !acc.can_send {
        return Err(ApiError::forbidden(BLOCKED));
    }
    let row = own_message(&mut tx, conv, msg, me.user_id).await?;
    if row.deleted_at.is_some() {
        return Err(ApiError::not_found());
    }
    if !row.sticker.is_empty() {
        return Err(ApiError::forbidden("a sticker cannot be edited"));
    }
    if row.forwarded_from_user.is_some() {
        return Err(ApiError::forbidden("a forwarded message cannot be edited"));
    }
    sqlx::query(
        "UPDATE messages SET body = $2, search_text = $4, edited_at = now(), change_seq = $3
          WHERE id = $1",
    )
    .bind(msg)
    .bind(&req.body)
    .bind(change)
    .bind(req.body.to_lowercase())
    .execute(&mut *tx)
    .await?;
    store_mentions(&mut tx, conv, msg, &req.body).await?;
    let row = reload(&mut tx, msg).await?;
    tx.commit().await?;
    fan_out(&state, &acc.members, &row, S::MessageEdited);
    Ok(Proto(row.to_proto(me.user_id)))
}

/// Delete for everyone: the body is erased in the database, the tombstone keeps the id
/// (replies) and goes through the change feed to every cache.
pub async fn delete_message(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path((conv, msg)): Path<(String, String)>,
) -> ApiResult<Proto<v1::ChatMessage>> {
    let (conv, msg) = (parse_id(&conv)?, parse_id(&msg)?);
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    access(&pool, conv, me.user_id).await?;
    let mut tx = pool.begin().await?;
    let (_, change) = bump(&mut tx, conv, false).await?;
    let acc = access_on(&mut tx, conv, me.user_id).await?;
    let row = own_message(&mut tx, conv, msg, me.user_id).await?;
    if row.deleted_at.is_some() {
        tx.rollback().await?;
        return Ok(Proto(row.to_proto(me.user_id)));
    }
    sqlx::query(
        "UPDATE messages SET body = NULL, search_text = NULL, deleted_at = now(), change_seq = $2, attachment_id = NULL,
                             pinned_at = NULL, pinned_by = NULL, mention_all = false
          WHERE id = $1",
    )
    .bind(msg)
    .bind(change)
    .execute(&mut *tx)
    .await?;
    for table in ["message_reactions", "message_mentions"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE message_id = $1"))
            .bind(msg)
            .execute(&mut *tx)
            .await?;
    }
    // Files go with the last message that shows them (forwards share them).
    let linked: Vec<Uuid> = sqlx::query_scalar(
        "DELETE FROM message_attachments WHERE message_id = $1 RETURNING attachment_id",
    )
    .bind(msg)
    .fetch_all(&mut *tx)
    .await?;
    let files: Vec<Uuid> = sqlx::query_scalar(
        "DELETE FROM attachments a WHERE a.id = ANY($1)
            AND NOT EXISTS (SELECT 1 FROM message_attachments ma WHERE ma.attachment_id = a.id)
         RETURNING a.id",
    )
    .bind(&linked)
    .fetch_all(&mut *tx)
    .await?;
    let row = reload(&mut tx, msg).await?;
    tx.commit().await?;
    if let Some(store) = &state.attachments {
        for id in files {
            store.remove(id).await;
        }
    }
    fan_out(&state, &acc.members, &row, S::MessageDeleted);
    Ok(Proto(row.to_proto(me.user_id)))
}

pub async fn mark_read(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    Proto(req): Proto<v1::MarkReadRequest>,
) -> ApiResult<Proto<v1::Receipt>> {
    let conv = parse_id(&conv)?;
    access(&pool, conv, me.user_id).await?;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT id FROM conversations WHERE id = $1 FOR UPDATE")
        .bind(conv)
        .execute(&mut *tx)
        .await?;
    let acc = access_on(&mut tx, conv, me.user_id).await?;
    // Clamped to the newest message; values only go up; read implies delivered.
    let row: (i64, i64, bool) = sqlx::query_as(
        "WITH old AS (
             SELECT delivered_sequence AS d, read_sequence AS r FROM conversation_members
              WHERE conversation_id = $1 AND user_id = $2),
         lim AS (SELECT message_seq AS s FROM conversations WHERE id = $1)
         UPDATE conversation_members m
            SET read_sequence = GREATEST(m.read_sequence, LEAST($4, lim.s)),
                delivered_sequence = GREATEST(m.delivered_sequence, LEAST(GREATEST($3, $4), lim.s))
           FROM lim, old
          WHERE m.conversation_id = $1 AND m.user_id = $2
         RETURNING m.delivered_sequence, m.read_sequence,
                   (m.delivered_sequence <> old.d OR m.read_sequence <> old.r)",
    )
    .bind(conv)
    .bind(me.user_id)
    .bind(req.delivered_sequence)
    .bind(req.read_sequence)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let receipt = v1::Receipt {
        conversation_id: conv.to_string(),
        user_id: me.user_id.to_string(),
        delivered_sequence: row.0,
        read_sequence: row.1,
    };
    if row.2 {
        for m in &acc.members {
            state.registry.send(*m, S::ReadUpdated(receipt.clone()));
        }
    }
    Ok(Proto(receipt))
}

/// "Clear history" / "delete chat" for the caller only (see `ClearHistoryRequest`).
pub async fn clear_history(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    Proto(req): Proto<v1::ClearHistoryRequest>,
) -> ApiResult<Proto<v1::Empty>> {
    let conv = parse_id(&conv)?;
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    access(&pool, conv, me.user_id).await?;
    let mut tx = pool.begin().await?;
    // Ordered with message writes: everything committed so far is below the boundary.
    sqlx::query("SELECT id FROM conversations WHERE id = $1 FOR UPDATE")
        .bind(conv)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE conversation_members m
            SET cleared_sequence = c.message_seq, hidden = $3,
                delivered_sequence = GREATEST(m.delivered_sequence, c.message_seq),
                read_sequence = GREATEST(m.read_sequence, c.message_seq)
           FROM conversations c
          WHERE c.id = m.conversation_id AND m.conversation_id = $1 AND m.user_id = $2
            AND m.left_at IS NULL",
    )
    .bind(conv)
    .bind(me.user_id)
    .bind(req.hide)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // The caller's other devices drop their copies; nobody else is affected.
    state.registry.send(
        me.user_id,
        S::ConversationUpdated(v1::ConversationUpdated {
            conversation_id: conv.to_string(),
        }),
    );
    Ok(Proto(v1::Empty {}))
}
