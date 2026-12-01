//! 2.x phase 5 (docs/FEATURES_PLAN.md 5.1–5.4): avatars, statuses, "last seen" privacy
//! and the friends list.
//!
//! Avatars are cropped to the centre square and stored as 64 and 256 px JPEG in the
//! database (no file storage needed), addressed by the SHA-256 of the large picture:
//! clients cache them by that hash for ever.

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use turbo_pancake_protocol::{self as proto, v1};
use uuid::Uuid;
use v1::server_envelope::Body as S;

use crate::AppState;
use crate::api::{ApiError, ApiResult, AuthUser, Code, Db, Proto, parse_id};
use crate::auth::{UserRow, user_by_id, user_cols};
use crate::chat::{Service, conversations_for, insert_service};

/// Small and large JPEG of a square avatar made from any supported picture.
pub fn avatar_pictures(bytes: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let side = img.width().min(img.height());
    if side == 0 {
        return None;
    }
    let square = img.crop_imm(
        (img.width() - side) / 2,
        (img.height() - side) / 2,
        side,
        side,
    );
    let encode = |px: u32| {
        let resized = square.resize_exact(px, px, image::imageops::FilterType::Triangle);
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
            .encode_image(&resized.to_rgb8())
            .ok()?;
        Some(out)
    };
    Some((encode(proto::AVATAR_SMALL)?, encode(proto::AVATAR_LARGE)?))
}

/// Reads an avatar upload, stores both sizes, returns the hash.
async fn store_avatar(
    state: &AppState,
    pool: &PgPool,
    me: Uuid,
    request: axum::extract::Request,
) -> ApiResult<String> {
    if !state.limiters.avatars.check(&me) {
        return Err(ApiError::rate_limited());
    }
    if request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/octet-stream")
    {
        return Err(ApiError::bad_request(
            "content type must be application/octet-stream",
        ));
    }
    let bytes = axum::body::to_bytes(request.into_body(), proto::MAX_AVATAR_BYTES)
        .await
        .map_err(|_| ApiError::new(Code::PayloadTooLarge, "an avatar must be at most 10 MiB"))?;
    if crate::attachments::image_format(&bytes).is_none() {
        return Err(ApiError::bad_request(
            "an avatar must be a PNG, JPEG, GIF or WebP picture",
        ));
    }
    let (small, large) = {
        let _permit = crate::attachments::DECODE
            .acquire()
            .await
            .map_err(|_| ApiError::internal())?;
        tokio::task::spawn_blocking(move || avatar_pictures(&bytes))
            .await
            .map_err(|_| ApiError::internal())?
            .ok_or_else(|| ApiError::bad_request("the picture cannot be read"))?
    };
    let hash = hex::encode(Sha256::digest(&large));
    sqlx::query(
        "INSERT INTO avatars (hash, small, large) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(&hash)
    .bind(&small)
    .bind(&large)
    .execute(pool)
    .await?;
    Ok(hash)
}

async fn me_row(pool: &PgPool, me: Uuid) -> ApiResult<UserRow> {
    user_by_id(pool, me)
        .await?
        .ok_or_else(ApiError::unauthenticated)
}

/// `PUT /v1/me/avatar`.
pub async fn set_my_avatar(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    request: axum::extract::Request,
) -> ApiResult<Proto<v1::User>> {
    let hash = store_avatar(&state, &pool, me.user_id, request).await?;
    set_user_avatar(&state, &pool, me.user_id, Some(&hash)).await
}

/// `DELETE /v1/me/avatar`.
pub async fn remove_my_avatar(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
) -> ApiResult<Proto<v1::User>> {
    set_user_avatar(&state, &pool, me.user_id, None).await
}

async fn set_user_avatar(
    state: &AppState,
    pool: &PgPool,
    me: Uuid,
    hash: Option<&str>,
) -> ApiResult<Proto<v1::User>> {
    sqlx::query("UPDATE users SET avatar = $2 WHERE id = $1")
        .bind(me)
        .bind(hash)
        .execute(pool)
        .await?;
    crate::chat::notify_contacts_changed(pool, state, me).await?;
    Ok(Proto(me_row(pool, me).await?.to_self()))
}

/// `PUT /v1/conversations/{id}/avatar`: any group member (a service line records it).
pub async fn set_group_avatar(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    request: axum::extract::Request,
) -> ApiResult<Proto<v1::Conversation>> {
    let conv = parse_id(&conv)?;
    group_member(&pool, conv, me.user_id).await?;
    let hash = store_avatar(&state, &pool, me.user_id, request).await?;
    group_avatar(&state, &pool, me.user_id, conv, hash).await
}

/// `DELETE /v1/conversations/{id}/avatar`.
pub async fn remove_group_avatar(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
) -> ApiResult<Proto<v1::Conversation>> {
    let conv = parse_id(&conv)?;
    group_member(&pool, conv, me.user_id).await?;
    group_avatar(&state, &pool, me.user_id, conv, String::new()).await
}

async fn group_member(pool: &PgPool, conv: Uuid, me: Uuid) -> ApiResult<()> {
    let kind: Option<String> = sqlx::query_scalar(
        "SELECT c.kind FROM conversations c JOIN conversation_members m ON m.conversation_id = c.id
          WHERE c.id = $1 AND m.user_id = $2 AND m.left_at IS NULL",
    )
    .bind(conv)
    .bind(me)
    .fetch_optional(pool)
    .await?;
    match kind.as_deref() {
        None => Err(ApiError::not_found()),
        Some("group") => Ok(()),
        Some(_) => Err(ApiError::forbidden("only groups have their own avatar")),
    }
}

async fn group_avatar(
    state: &AppState,
    pool: &PgPool,
    me: Uuid,
    conv: Uuid,
    hash: String,
) -> ApiResult<Proto<v1::Conversation>> {
    let mut tx = pool.begin().await?;
    let old: Option<String> =
        sqlx::query_scalar("SELECT avatar FROM conversations WHERE id = $1 FOR UPDATE")
            .bind(conv)
            .fetch_one(&mut *tx)
            .await?;
    let new = (!hash.is_empty()).then_some(hash.clone());
    if old == new {
        tx.rollback().await?;
    } else {
        sqlx::query("UPDATE conversations SET avatar = $2 WHERE id = $1")
            .bind(conv)
            .bind(&new)
            .execute(&mut *tx)
            .await?;
        let line = insert_service(&mut tx, conv, me, &Service::GroupAvatar { hash }).await?;
        let members: Vec<Uuid> = sqlx::query_scalar(
            "SELECT user_id FROM conversation_members WHERE conversation_id = $1 AND left_at IS NULL",
        )
        .bind(conv)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        crate::chat::fan_out_created(state, &members, &line);
        for m in &members {
            state.registry.send(
                *m,
                S::ConversationUpdated(v1::ConversationUpdated {
                    conversation_id: conv.to_string(),
                }),
            );
        }
    }
    let c = conversations_for(state, pool, me, Some(conv))
        .await?
        .pop()
        .ok_or_else(ApiError::not_found)?;
    Ok(Proto(c))
}

#[derive(serde::Deserialize)]
pub struct AvatarQuery {
    size: Option<u32>,
}

/// `GET /v1/avatars/{hash}?size=64|256`.
pub async fn avatar(
    Db(pool): Db,
    _me: AuthUser,
    Path(hash): Path<String>,
    Query(q): Query<AvatarQuery>,
) -> ApiResult<Response> {
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(ApiError::not_found());
    }
    let column = match q.size.unwrap_or(proto::AVATAR_LARGE) {
        s if s == proto::AVATAR_SMALL => "small",
        s if s == proto::AVATAR_LARGE => "large",
        _ => return Err(ApiError::bad_request("size must be 64 or 256")),
    };
    let bytes: Option<Vec<u8>> =
        sqlx::query_scalar(&format!("SELECT {column} FROM avatars WHERE hash = $1"))
            .bind(&hash)
            .fetch_optional(&pool)
            .await?;
    let bytes = bytes.ok_or_else(ApiError::not_found)?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/jpeg")
        .header(
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        )
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", "default-src 'none'; sandbox")
        .body(axum::body::Body::from(bytes))
        .map_err(|_| ApiError::internal())
}

/// Forgets avatars nobody uses any more (hourly maintenance; a day of grace for clients
/// that are about to set one they just uploaded).
pub async fn prune_avatars(pool: &PgPool) -> sqlx::Result<u64> {
    Ok(sqlx::query(
        "DELETE FROM avatars a WHERE a.created_at < now() - interval '1 day'
            AND NOT EXISTS (SELECT 1 FROM users u WHERE u.avatar = a.hash)
            AND NOT EXISTS (SELECT 1 FROM conversations c WHERE c.avatar = a.hash)",
    )
    .execute(pool)
    .await?
    .rows_affected())
}

// ---- Status and privacy ----

/// `PUT /v1/me/status`.
pub async fn set_status(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Proto(req): Proto<v1::SetStatusRequest>,
) -> ApiResult<Proto<v1::User>> {
    let presence = match v1::UserPresence::try_from(req.presence) {
        Ok(v1::UserPresence::Unspecified | v1::UserPresence::Online) => "online",
        Ok(v1::UserPresence::Dnd) => "dnd",
        Ok(v1::UserPresence::Invisible) => "invisible",
        Err(_) => return Err(ApiError::bad_request("unknown presence")),
    };
    let text = req.text.trim();
    proto::validate_status_text(text)?;
    let now = crate::api::ms(time::OffsetDateTime::now_utc());
    if req.expires_at_ms != 0 && req.expires_at_ms <= now {
        return Err(ApiError::bad_request("expires_at_ms must be in the future"));
    }
    sqlx::query(
        "UPDATE users SET presence = $2, status_text = $3,
                status_expires_at = CASE WHEN $4 = 0 THEN NULL
                                         ELSE to_timestamp($4::double precision / 1000) END
          WHERE id = $1",
    )
    .bind(me.user_id)
    .bind(presence)
    .bind(text)
    .bind(req.expires_at_ms)
    .execute(&pool)
    .await?;
    let was_invisible = state.registry.is_invisible(me.user_id);
    if was_invisible && presence != "invisible" {
        state.registry.set_invisible(me.user_id, false);
    } else if !was_invisible && presence == "invisible" {
        // "Last seen" freezes at the moment the user disappears.
        crate::events::touch_last_seen(&pool, &state.registry, me.user_id).await;
        state.registry.set_invisible(me.user_id, true);
    }
    crate::events::announce_presence(pool.clone(), state.registry.clone(), me.user_id);
    Ok(Proto(me_row(&pool, me.user_id).await?.to_self()))
}

/// `PUT /v1/me/activity` (2.x phase 3): "now playing", memory only.
pub async fn set_activity(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Proto(req): Proto<v1::ActivityRequest>,
) -> ApiResult<Proto<v1::Empty>> {
    let text = req.activity.trim();
    proto::validate_activity(text)?;
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    if state.registry.set_activity(me.user_id, text) {
        crate::events::announce_presence(pool, state.registry.clone(), me.user_id);
    }
    Ok(Proto(v1::Empty {}))
}

/// `GET /v1/me/privacy`.
pub async fn privacy(Db(pool): Db, me: AuthUser) -> ApiResult<Proto<v1::PrivacySettings>> {
    let row = me_row(&pool, me.user_id).await?;
    Ok(Proto(v1::PrivacySettings {
        last_seen_hidden: row.last_seen_hidden,
    }))
}

/// `PUT /v1/me/privacy`.
pub async fn set_privacy(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Proto(req): Proto<v1::PrivacySettings>,
) -> ApiResult<Proto<v1::PrivacySettings>> {
    sqlx::query("UPDATE users SET last_seen_hidden = $2 WHERE id = $1")
        .bind(me.user_id)
        .bind(req.last_seen_hidden)
        .execute(&pool)
        .await?;
    crate::events::announce_presence(pool.clone(), state.registry.clone(), me.user_id);
    Ok(Proto(req))
}

// ---- Friends ----

/// `GET /v1/friends`: direct-chat partners and added people, without blocks either way.
/// Presence and status only for people who see each other (shared conversation or
/// friends both ways); others show their name and avatar only.
pub async fn friends(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
) -> ApiResult<Proto<v1::UserList>> {
    let rows: Vec<UserRow> = sqlx::query_as(&format!(
        "WITH candidates AS (
             SELECT CASE WHEN c.direct_low = $1 THEN c.direct_high ELSE c.direct_low END AS other
               FROM conversations c
               JOIN conversation_members m ON m.conversation_id = c.id
              WHERE c.kind = 'direct' AND m.user_id = $1 AND m.left_at IS NULL
             UNION
             SELECT friend_id FROM friends WHERE user_id = $1 AND friend)
         SELECT {} FROM candidates x JOIN users u ON u.id = x.other
          WHERE u.status = 'active'
            AND NOT EXISTS (SELECT 1 FROM friends f
                             WHERE f.user_id = $1 AND f.friend_id = x.other AND NOT f.friend)
            AND NOT EXISTS (SELECT 1 FROM blocks b
                             WHERE (b.blocker_user_id = $1 AND b.blocked_user_id = x.other)
                                OR (b.blocker_user_id = x.other AND b.blocked_user_id = $1))
          ORDER BY lower(u.display_name), u.id",
        user_cols("u.")
    ))
    .bind(me.user_id)
    .fetch_all(&pool)
    .await?;
    let contacts: std::collections::HashSet<Uuid> = crate::events::contacts(&pool, me.user_id)
        .await?
        .into_iter()
        .collect();
    let users = rows
        .iter()
        .map(|r| {
            if contacts.contains(&r.id) {
                state
                    .registry
                    .with_activity(r.to_proto(state.registry.is_online(r.id)))
            } else {
                v1::User {
                    avatar: r.avatar.clone().unwrap_or_default(),
                    about: r.about.clone(),
                    ..r.to_blocked_proto()
                }
            }
        })
        .collect();
    Ok(Proto(v1::UserList { users }))
}

async fn set_friend(
    state: &AppState,
    pool: &PgPool,
    me: Uuid,
    id: &str,
    friend: bool,
) -> ApiResult<Proto<v1::Empty>> {
    let other = parse_id(id)?;
    if other == me {
        return Err(ApiError::bad_request("you cannot be your own friend"));
    }
    user_by_id(pool, other)
        .await?
        .ok_or_else(ApiError::not_found)?;
    sqlx::query(
        "INSERT INTO friends (user_id, friend_id, friend) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, friend_id) DO UPDATE SET friend = excluded.friend",
    )
    .bind(me)
    .bind(other)
    .bind(friend)
    .execute(pool)
    .await?;
    // Friends both ways see each other's presence from now on (or no longer).
    crate::events::announce_presence(pool.clone(), state.registry.clone(), me);
    crate::events::announce_presence(pool.clone(), state.registry.clone(), other);
    Ok(Proto(v1::Empty {}))
}

/// `PUT /v1/friends/{user_id}`.
pub async fn add_friend(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Proto<v1::Empty>> {
    set_friend(&state, &pool, me.user_id, &id, true).await
}

/// `DELETE /v1/friends/{user_id}`.
pub async fn remove_friend(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Proto<v1::Empty>> {
    set_friend(&state, &pool, me.user_id, &id, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatars_are_square_jpegs_of_both_sizes() {
        let img = image::RgbImage::from_fn(300, 120, |x, _| image::Rgb([(x % 256) as u8, 0, 0]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (small, large) = avatar_pictures(&png).unwrap();
        for (bytes, side) in [(small, 64), (large, 256)] {
            let d = image::load_from_memory(&bytes).unwrap();
            assert_eq!((d.width(), d.height()), (side, side));
        }
        assert!(avatar_pictures(b"not a picture").is_none());
    }
}
