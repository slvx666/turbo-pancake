//! Group membership is serialized with message writes on the conversation row.
//! Snapshots are authoritative; events invalidate them, reconnect reloads the list.

use std::collections::HashSet;

use axum::extract::{Path, State};
use sqlx::{Postgres, Transaction};
use turbo_pancake_protocol::{self as proto, v1};
use uuid::Uuid;

use crate::AppState;
use crate::api::{ApiError, ApiResult, AuthUser, Db, Proto, parse_id};
use crate::chat::Service;

async fn resolve(tx: &mut Transaction<'_, Postgres>, username: &str) -> ApiResult<Uuid> {
    proto::validate_username(username)?;
    sqlx::query_scalar("SELECT id FROM users WHERE username_key = $1 AND status = 'active'")
        .bind(proto::username_key(username))
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// Who may change a group: adding and renaming is open to every member (a group of
/// friends, FEATURES_PLAN 1.14), removing someone stays with the creator.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Right {
    Member,
    Creator,
}

/// Acquired before checking rights/capacity, and held until mutation commits.
async fn manage(
    tx: &mut Transaction<'_, Postgres>,
    conv: Uuid,
    me: Uuid,
    right: Right,
) -> ApiResult<()> {
    let row: Option<(String, Uuid)> =
        sqlx::query_as("SELECT kind, created_by FROM conversations WHERE id = $1 FOR UPDATE")
            .bind(conv)
            .fetch_optional(&mut **tx)
            .await?;
    let Some((kind, owner)) = row else {
        return Err(ApiError::not_found());
    };
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM conversation_members
         WHERE conversation_id = $1 AND user_id = $2 AND left_at IS NULL)",
    )
    .bind(conv)
    .bind(me)
    .fetch_one(&mut **tx)
    .await?;
    if !member {
        return Err(ApiError::not_found());
    }
    if kind != "group" {
        return Err(ApiError::forbidden("only groups can be managed"));
    }
    if right == Right::Creator && owner != me {
        return Err(ApiError::forbidden("only the group creator can manage it"));
    }
    Ok(())
}

async fn display_name(tx: &mut Transaction<'_, Postgres>, user: Uuid) -> sqlx::Result<String> {
    sqlx::query_scalar("SELECT display_name FROM users WHERE id = $1")
        .bind(user)
        .fetch_one(&mut **tx)
        .await
}

async fn members(tx: &mut Transaction<'_, Postgres>, conv: Uuid) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar(
        "SELECT user_id FROM conversation_members WHERE conversation_id = $1 AND left_at IS NULL",
    )
    .bind(conv)
    .fetch_all(&mut **tx)
    .await
}

/// After the commit: the service message to the current members, then the
/// invalidation to `recipients` (current and just removed members).
async fn finish(
    state: &AppState,
    pool: &sqlx::PgPool,
    me: Uuid,
    conv: Uuid,
    recipients: &[Uuid],
    service: Option<(crate::chat::MsgRow, Vec<Uuid>)>,
) -> ApiResult<Proto<v1::Conversation>> {
    if let Some((row, members)) = &service {
        crate::chat::fan_out_created(state, members, row);
    }
    for user in recipients {
        state.registry.send(
            *user,
            v1::server_envelope::Body::ConversationUpdated(v1::ConversationUpdated {
                conversation_id: conv.to_string(),
            }),
        );
    }
    let snapshot = crate::chat::conversations_for(state, pool, me, Some(conv))
        .await?
        .pop()
        .ok_or_else(ApiError::not_found)?;
    Ok(Proto(snapshot))
}

fn rate_limit(state: &AppState, user: Uuid) -> ApiResult<()> {
    if state.limiters.create_conversation.check(&user) {
        Ok(())
    } else {
        Err(ApiError::rate_limited())
    }
}

pub async fn create(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Proto(req): Proto<v1::CreateGroupRequest>,
) -> ApiResult<Proto<v1::Conversation>> {
    proto::validate_group_title(&req.title)?;
    if req.usernames.is_empty() || req.usernames.len() >= proto::MAX_GROUP_MEMBERS {
        return Err(ApiError::bad_request("provide 1..99 other group members"));
    }
    rate_limit(&state, me.user_id)?;
    let mut tx = pool.begin().await?;
    let mut ids = HashSet::from([me.user_id]);
    for username in &req.usernames {
        if !ids.insert(resolve(&mut tx, username).await?) {
            return Err(ApiError::bad_request(
                "group members must be distinct, excluding creator",
            ));
        }
    }
    let conv = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO conversations (id, kind, title, created_by) VALUES ($1, 'group', $2, $3)",
    )
    .bind(conv)
    .bind(req.title.trim())
    .bind(me.user_id)
    .execute(&mut *tx)
    .await?;
    for id in &ids {
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id, user_id, role) VALUES ($1, $2, $3)",
        )
        .bind(conv)
        .bind(id)
        .bind(if *id == me.user_id {
            "creator"
        } else {
            "member"
        })
        .execute(&mut *tx)
        .await?;
    }
    let row = crate::chat::insert_service(
        &mut tx,
        conv,
        me.user_id,
        &Service::GroupCreated {
            title: req.title.trim().into(),
        },
    )
    .await?;
    tx.commit().await?;
    let ids: Vec<Uuid> = ids.into_iter().collect();
    finish(
        &state,
        &pool,
        me.user_id,
        conv,
        &ids,
        Some((row, ids.clone())),
    )
    .await
}

pub async fn rename(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
    Proto(req): Proto<v1::RenameGroupRequest>,
) -> ApiResult<Proto<v1::Conversation>> {
    let conv = parse_id(&id)?;
    proto::validate_group_title(&req.title)?;
    rate_limit(&state, me.user_id)?;
    let mut tx = pool.begin().await?;
    manage(&mut tx, conv, me.user_id, Right::Member).await?;
    let old: String = sqlx::query_scalar("SELECT title FROM conversations WHERE id = $1")
        .bind(conv)
        .fetch_one(&mut *tx)
        .await?;
    let title = req.title.trim();
    let recipients = members(&mut tx, conv).await?;
    if old == title {
        tx.rollback().await?;
        return finish(&state, &pool, me.user_id, conv, &[], None).await;
    }
    sqlx::query("UPDATE conversations SET title = $2 WHERE id = $1")
        .bind(conv)
        .bind(title)
        .execute(&mut *tx)
        .await?;
    let row = crate::chat::insert_service(
        &mut tx,
        conv,
        me.user_id,
        &Service::GroupRenamed {
            title: title.into(),
        },
    )
    .await?;
    tx.commit().await?;
    let service = Some((row, recipients.clone()));
    finish(&state, &pool, me.user_id, conv, &recipients, service).await
}

pub async fn add_member(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
    Proto(req): Proto<v1::AddGroupMemberRequest>,
) -> ApiResult<Proto<v1::Conversation>> {
    let conv = parse_id(&id)?;
    rate_limit(&state, me.user_id)?;
    let mut calls = state.calls.lock().await;
    let mut tx = pool.begin().await?;
    manage(&mut tx, conv, me.user_id, Right::Member).await?;
    let user = resolve(&mut tx, &req.username).await?;
    let mut recipients = members(&mut tx, conv).await?;
    let mut service = None;
    if !recipients.contains(&user) {
        if recipients.len() >= proto::MAX_GROUP_MEMBERS {
            return Err(ApiError::new(
                v1::ApiErrorCode::Conflict,
                "group is full (100 members)",
            ));
        }
        // Keep original receipt cursors on re-add; all existing history is accessible.
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id, user_id, role)
             VALUES ($1, $2, 'member') ON CONFLICT (conversation_id, user_id)
             DO UPDATE SET left_at = NULL, joined_at = now(),
                 membership_revision = conversation_members.membership_revision + 1",
        )
        .bind(conv)
        .bind(user)
        .execute(&mut *tx)
        .await?;
        recipients.push(user);
        let name = display_name(&mut tx, user).await?;
        let row = crate::chat::insert_service(
            &mut tx,
            conv,
            me.user_id,
            &Service::MemberAdded { user, name },
        )
        .await?;
        service = Some((row, recipients.clone()));
    }
    tx.commit().await?;
    calls.add_member(&state, conv, user);
    drop(calls);
    finish(&state, &pool, me.user_id, conv, &recipients, service).await
}

pub async fn remove_member(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path((id, user)): Path<(String, String)>,
) -> ApiResult<Proto<v1::Conversation>> {
    let (conv, user) = (parse_id(&id)?, parse_id(&user)?);
    rate_limit(&state, me.user_id)?;
    let mut calls = state.calls.lock().await;
    let mut tx = pool.begin().await?;
    manage(&mut tx, conv, me.user_id, Right::Creator).await?;
    if user == me.user_id {
        return Err(ApiError::forbidden("cannot remove the group creator"));
    }
    let known: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM conversation_members WHERE conversation_id = $1 AND user_id = $2)",
    )
    .bind(conv)
    .bind(user)
    .fetch_one(&mut *tx)
    .await?;
    if !known {
        return Err(ApiError::not_found());
    }
    let mut recipients = members(&mut tx, conv).await?;
    let removed = sqlx::query(
        "UPDATE conversation_members SET left_at = now()
         WHERE conversation_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(conv)
    .bind(user)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    let mut service = None;
    if removed {
        let name = display_name(&mut tx, user).await?;
        let row = crate::chat::insert_service(
            &mut tx,
            conv,
            me.user_id,
            &Service::MemberRemoved { user, name },
        )
        .await?;
        let stay: Vec<Uuid> = recipients.iter().copied().filter(|u| *u != user).collect();
        service = Some((row, stay));
    }
    // Include a previously removed user too: a retry repairs a missed invalidation.
    if !recipients.contains(&user) {
        recipients.push(user);
    }
    tx.commit().await?;
    calls.remove_member(&state, conv, user);
    drop(calls);
    finish(&state, &pool, me.user_id, conv, &recipients, service).await
}

/// The caller leaves a group (see `POST /v1/conversations/{id}/leave`).
pub async fn leave(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Proto<v1::Empty>> {
    let conv = parse_id(&id)?;
    rate_limit(&state, me.user_id)?;
    let mut calls = state.calls.lock().await;
    let mut tx = pool.begin().await?;
    manage(&mut tx, conv, me.user_id, Right::Member).await?;
    let recipients = members(&mut tx, conv).await?;
    // The goodbye is written while the leaver is still a member (they see their own
    // line until their client drops the conversation).
    let row = crate::chat::insert_service(&mut tx, conv, me.user_id, &Service::MemberLeft).await?;
    sqlx::query(
        "UPDATE conversation_members SET left_at = now(), role = 'member'
         WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv)
    .bind(me.user_id)
    .execute(&mut *tx)
    .await?;
    // A creator who leaves hands the group to the member who has been in it longest.
    let heir: Option<Uuid> = sqlx::query_scalar(
        "SELECT m.user_id FROM conversation_members m JOIN conversations c ON c.id = m.conversation_id
          WHERE m.conversation_id = $1 AND m.left_at IS NULL AND c.created_by = $2
          ORDER BY m.joined_at, m.user_id LIMIT 1",
    )
    .bind(conv)
    .bind(me.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(heir) = heir {
        sqlx::query("UPDATE conversations SET created_by = $2 WHERE id = $1")
            .bind(conv)
            .bind(heir)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE conversation_members SET role = 'creator'
              WHERE conversation_id = $1 AND user_id = $2",
        )
        .bind(conv)
        .bind(heir)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    calls.remove_member(&state, conv, me.user_id);
    drop(calls);
    crate::chat::fan_out_created(&state, &recipients, &row);
    for user in &recipients {
        state.registry.send(
            *user,
            v1::server_envelope::Body::ConversationUpdated(v1::ConversationUpdated {
                conversation_id: conv.to_string(),
            }),
        );
    }
    Ok(Proto(v1::Empty {}))
}
