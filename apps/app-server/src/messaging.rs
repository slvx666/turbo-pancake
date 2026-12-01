//! 2.x phase 2 (docs/FEATURES_PLAN.md): reactions, pins, "delete for me", typing,
//! per-member chat settings and "Saved messages".
//!
//! Every change of a message moves its `change_seq` under the conversation row lock
//! (like edits), so it reaches every device through the change feed and its event is a
//! `message_edited`. Typing is never stored: it is an event with a per-member rate limit.

use axum::extract::{Path, State};
use sqlx::PgPool;
use turbo_pancake_protocol::{self as proto, v1};
use uuid::Uuid;
use v1::server_envelope::Body as S;

use crate::AppState;
use crate::api::{ApiError, ApiResult, AuthUser, Db, Proto, parse_id};
use crate::chat::{
    MSG_COLS, MsgRow, Service, access, access_on, bump, committed_change_seq, conversations_for,
    fan_out, insert_service, page, reload,
};

/// A message of `conv` locked for a change, with the next change_seq; not a service
/// line, not deleted.
async fn changeable(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    conv: Uuid,
    msg: Uuid,
    me: Uuid,
) -> ApiResult<(MsgRow, i64, Vec<Uuid>)> {
    let (_, change) = bump(tx, conv, false).await?;
    let acc = access_on(tx, conv, me).await?;
    let row: Option<MsgRow> = sqlx::query_as(&format!(
        "SELECT {MSG_COLS} FROM messages WHERE id = $1 AND conversation_id = $2 FOR UPDATE"
    ))
    .bind(msg)
    .bind(conv)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    if row.server_sequence <= acc.cleared || row.deleted_at.is_some() || row.to_proto(me).hidden {
        return Err(ApiError::not_found());
    }
    if row.service_code.is_some() {
        return Err(ApiError::forbidden("service messages cannot be changed"));
    }
    Ok((row, change, acc.members))
}

/// `POST /v1/conversations/{id}/messages/{message_id}/reactions`.
pub async fn react(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path((conv, msg)): Path<(String, String)>,
    Proto(req): Proto<v1::ReactRequest>,
) -> ApiResult<Proto<v1::ChatMessage>> {
    let (conv, msg) = (parse_id(&conv)?, parse_id(&msg)?);
    proto::validate_reaction(&req.emoji)?;
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    access(&pool, conv, me.user_id).await?;
    let mut tx = pool.begin().await?;
    let (_, change, members) = changeable(&mut tx, conv, msg, me.user_id).await?;
    let changed = if req.remove {
        sqlx::query(
            "DELETE FROM message_reactions WHERE message_id = $1 AND user_id = $2 AND emoji = $3",
        )
        .bind(msg)
        .bind(me.user_id)
        .bind(&req.emoji)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            > 0
    } else {
        let (mine, distinct, has): (i64, i64, bool) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE user_id = $2),
                    count(DISTINCT emoji),
                    bool_or(user_id = $2 AND emoji = $3) IS TRUE
               FROM message_reactions WHERE message_id = $1",
        )
        .bind(msg)
        .bind(me.user_id)
        .bind(&req.emoji)
        .fetch_one(&mut *tx)
        .await?;
        let new_emoji: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (SELECT 1 FROM message_reactions WHERE message_id = $1 AND emoji = $2)",
        )
        .bind(msg)
        .bind(&req.emoji)
        .fetch_one(&mut *tx)
        .await?;
        if has {
            false
        } else if mine >= proto::MAX_REACTIONS_PER_MEMBER as i64 {
            return Err(ApiError::bad_request("at most 3 reactions per message"));
        } else if new_emoji && distinct >= proto::MAX_REACTIONS_PER_MESSAGE as i64 {
            return Err(ApiError::bad_request("this message has too many reactions"));
        } else {
            sqlx::query(
                "INSERT INTO message_reactions (message_id, user_id, emoji) VALUES ($1, $2, $3)",
            )
            .bind(msg)
            .bind(me.user_id)
            .bind(&req.emoji)
            .execute(&mut *tx)
            .await?;
            true
        }
    };
    if !changed {
        // Nothing to do (repeated request): the counters stay as they were.
        let row = reload(&mut tx, msg).await?;
        tx.rollback().await?;
        return Ok(Proto(row.to_proto(me.user_id)));
    }
    sqlx::query("UPDATE messages SET change_seq = $2 WHERE id = $1")
        .bind(msg)
        .bind(change)
        .execute(&mut *tx)
        .await?;
    let row = reload(&mut tx, msg).await?;
    tx.commit().await?;
    fan_out(&state, &members, &row, S::MessageEdited);
    Ok(Proto(row.to_proto(me.user_id)))
}

/// Start of a message's text for the "pinned" line (one line, ≤ 50 characters).
fn excerpt(row: &MsgRow) -> String {
    if !row.sticker.is_empty() {
        return "Стикер".into();
    }
    let body = row.body.as_deref().unwrap_or("");
    let line = body.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        return if row.attachment_id.is_some() {
            "Файл".into()
        } else {
            String::new()
        };
    }
    let mut out: String = line.chars().take(50).collect();
    if line.chars().count() > 50 || body.lines().nth(1).is_some() {
        out.push('…');
    }
    out
}

/// `POST /v1/conversations/{id}/messages/{message_id}/pin`.
pub async fn pin(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path((conv, msg)): Path<(String, String)>,
    Proto(req): Proto<v1::PinRequest>,
) -> ApiResult<Proto<v1::ChatMessage>> {
    let (conv, msg) = (parse_id(&conv)?, parse_id(&msg)?);
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    access(&pool, conv, me.user_id).await?;
    let mut tx = pool.begin().await?;
    let (row, change, members) = changeable(&mut tx, conv, msg, me.user_id).await?;
    if (row.to_proto(me.user_id).pinned_at_ms > 0) == req.pinned {
        tx.rollback().await?;
        return Ok(Proto(row.to_proto(me.user_id)));
    }
    sqlx::query(
        "UPDATE messages SET change_seq = $2,
                pinned_at = CASE WHEN $3 THEN now() END, pinned_by = CASE WHEN $3 THEN $4::uuid END
          WHERE id = $1",
    )
    .bind(msg)
    .bind(change)
    .bind(req.pinned)
    .bind(me.user_id)
    .execute(&mut *tx)
    .await?;
    let line = if req.pinned {
        Some(
            insert_service(
                &mut tx,
                conv,
                me.user_id,
                &Service::MessagePinned {
                    message: msg,
                    text: excerpt(&row),
                },
            )
            .await?,
        )
    } else {
        None
    };
    let row = reload(&mut tx, msg).await?;
    tx.commit().await?;
    fan_out(&state, &members, &row, S::MessageEdited);
    if let Some(line) = line {
        fan_out(&state, &members, &line, S::MessageCreated);
    }
    Ok(Proto(row.to_proto(me.user_id)))
}

/// `GET /v1/conversations/{id}/pins`: pinned messages, newest pin first (at most 100).
pub async fn pins(
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
) -> ApiResult<Proto<v1::MessagePage>> {
    let conv = parse_id(&conv)?;
    let cleared = access(&pool, conv, me.user_id).await?.cleared;
    let upto = committed_change_seq(&pool, conv).await?;
    let rows: Vec<MsgRow> = sqlx::query_as(&format!(
        "SELECT {MSG_COLS} FROM messages
          WHERE conversation_id = $1 AND pinned_at IS NOT NULL AND deleted_at IS NULL
            AND server_sequence > $2 AND change_seq <= $3
            AND NOT EXISTS (SELECT 1 FROM message_hidden h
                             WHERE h.user_id = $4 AND h.message_id = messages.id)
          ORDER BY pinned_at DESC LIMIT 100"
    ))
    .bind(conv)
    .bind(cleared)
    .bind(upto)
    .bind(me.user_id)
    .fetch_all(&pool)
    .await?;
    Ok(page(me.user_id, rows, false, upto))
}

/// `POST /v1/conversations/{id}/hide`: "delete for me". Each message's change_seq moves
/// so the caller's other devices drop it; others get the same message unchanged.
pub async fn hide(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    Proto(req): Proto<v1::HideMessagesRequest>,
) -> ApiResult<Proto<v1::Empty>> {
    let conv = parse_id(&conv)?;
    if req.message_ids.is_empty() || req.message_ids.len() > proto::MAX_HIDE_BATCH {
        return Err(ApiError::bad_request("hide 1..=100 messages at once"));
    }
    let ids = req
        .message_ids
        .iter()
        .map(|id| parse_id(id).map_err(|_| ApiError::bad_request("malformed message id")))
        .collect::<ApiResult<Vec<Uuid>>>()?;
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    access(&pool, conv, me.user_id).await?;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT id FROM conversations WHERE id = $1 FOR UPDATE")
        .bind(conv)
        .execute(&mut *tx)
        .await?;
    access_on(&mut tx, conv, me.user_id).await?;
    let new: Vec<Uuid> = sqlx::query_scalar(
        "INSERT INTO message_hidden (user_id, message_id)
         SELECT $1, m.id FROM messages m WHERE m.conversation_id = $2 AND m.id = ANY($3)
         ON CONFLICT DO NOTHING RETURNING message_id",
    )
    .bind(me.user_id)
    .bind(conv)
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    let mut rows = Vec::new();
    for id in new {
        let (_, change) = bump(&mut tx, conv, false).await?;
        sqlx::query("UPDATE messages SET change_seq = $2 WHERE id = $1")
            .bind(id)
            .bind(change)
            .execute(&mut *tx)
            .await?;
        rows.push(reload(&mut tx, id).await?);
    }
    tx.commit().await?;
    // Only the caller's devices: for the others nothing changed (the feed may serve their
    // unchanged copy again, harmlessly) and they must not learn of the hiding.
    for row in &rows {
        fan_out(&state, &[me.user_id], row, S::MessageEdited);
    }
    Ok(Proto(v1::Empty {}))
}

/// `POST /v1/conversations/{id}/typing`: tells the other members, nothing is stored.
pub async fn typing(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
) -> ApiResult<Proto<v1::Empty>> {
    let conv = parse_id(&conv)?;
    if !state.registry.typing_allowed(me.user_id, conv) {
        return Ok(Proto(v1::Empty {}));
    }
    let acc = access(&pool, conv, me.user_id).await?;
    if !acc.can_send {
        return Err(ApiError::forbidden("you cannot message this user"));
    }
    let body = S::Typing(v1::TypingChanged {
        conversation_id: conv.to_string(),
        user_id: me.user_id.to_string(),
    });
    for m in acc.members.iter().filter(|m| **m != me.user_id) {
        state.registry.send(*m, body.clone());
    }
    Ok(Proto(v1::Empty {}))
}

/// `PUT /v1/conversations/{id}/settings`: mute and pin for the caller's devices.
pub async fn settings(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    Proto(req): Proto<v1::ConversationSettings>,
) -> ApiResult<Proto<v1::Conversation>> {
    let conv = parse_id(&conv)?;
    access(&pool, conv, me.user_id).await?;
    if let Some(until) = req.muted_until_ms {
        let now = crate::api::ms(time::OffsetDateTime::now_utc());
        if until != 0 && until != proto::MUTED_FOREVER && until <= now {
            return Err(ApiError::bad_request(
                "muted_until_ms must be in the future",
            ));
        }
        sqlx::query(
            "UPDATE conversation_members SET muted_until = CASE
                    WHEN $3 = 0 THEN NULL
                    WHEN $3 = -1 THEN 'infinity'::timestamptz
                    ELSE to_timestamp($3::double precision / 1000) END
              WHERE conversation_id = $1 AND user_id = $2",
        )
        .bind(conv)
        .bind(me.user_id)
        .bind(until)
        .execute(&pool)
        .await?;
    }
    if let Some(pinned) = req.pinned {
        sqlx::query(
            "UPDATE conversation_members
                SET pinned_at = CASE WHEN $3 THEN COALESCE(pinned_at, now()) END
              WHERE conversation_id = $1 AND user_id = $2",
        )
        .bind(conv)
        .bind(me.user_id)
        .bind(pinned)
        .execute(&pool)
        .await?;
    }
    state.registry.send(
        me.user_id,
        S::ConversationUpdated(v1::ConversationUpdated {
            conversation_id: conv.to_string(),
        }),
    );
    let c = conversations_for(&state, &pool, me.user_id, Some(conv))
        .await?
        .pop()
        .ok_or_else(ApiError::not_found)?;
    Ok(Proto(c))
}

/// `POST /v1/conversations/saved`: the caller's "Saved messages" (created once).
pub async fn saved(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
) -> ApiResult<Proto<v1::Conversation>> {
    let id = saved_id(&pool, me.user_id).await?;
    state.registry.send(
        me.user_id,
        S::ConversationUpdated(v1::ConversationUpdated {
            conversation_id: id.to_string(),
        }),
    );
    let c = conversations_for(&state, &pool, me.user_id, Some(id))
        .await?
        .pop()
        .ok_or_else(ApiError::internal)?;
    Ok(Proto(c))
}

async fn saved_id(pool: &PgPool, me: Uuid) -> ApiResult<Uuid> {
    let mut tx = pool.begin().await?;
    let created: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO conversations (id, kind, title, created_by) VALUES ($1, 'saved', 'Избранное', $2)
         ON CONFLICT (created_by) WHERE kind = 'saved' DO NOTHING RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(me)
    .fetch_optional(&mut *tx)
    .await?;
    let id = match created {
        Some(id) => {
            sqlx::query(
                "INSERT INTO conversation_members (conversation_id, user_id, role)
                 VALUES ($1, $2, 'creator')",
            )
            .bind(id)
            .bind(me)
            .execute(&mut *tx)
            .await?;
            id
        }
        None => {
            let id: Uuid = sqlx::query_scalar(
                "SELECT id FROM conversations WHERE kind = 'saved' AND created_by = $1",
            )
            .bind(me)
            .fetch_one(&mut *tx)
            .await?;
            // A cleared and hidden "Saved messages" comes back when opened.
            sqlx::query(
                "UPDATE conversation_members SET hidden = false
                  WHERE conversation_id = $1 AND user_id = $2",
            )
            .bind(id)
            .bind(me)
            .execute(&mut *tx)
            .await?;
            id
        }
    };
    tx.commit().await?;
    Ok(id)
}
