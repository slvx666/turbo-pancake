//! 2.x phase 4 (docs/FEATURES_PLAN.md 4.1, 4.2): full-text search over the caller's
//! conversations and the media / files / voice / links lists of one conversation.
//!
//! The index is the generated `messages.search` column (Russian stemming + exact words,
//! GIN). A query matches either as Russian words (`websearch_to_tsquery`) or as word
//! prefixes, so "прив" finds "привет" while typing. Only what the caller may read is
//! searched: active membership, after their history boundary, not deleted, not hidden.

use axum::extract::{Path, Query, State};
use turbo_pancake_protocol::{self as proto, v1};
use uuid::Uuid;

use crate::AppState;
use crate::api::{ApiError, ApiResult, AuthUser, Db, Proto, parse_id};
use crate::chat::{MSG_COLS, MsgRow, access, committed_change_seq, page};

/// SQL condition of a kind of message (`kind` from the query string).
fn kind_filter(kind: &str) -> ApiResult<&'static str> {
    Ok(match kind {
        "" => "true",
        "text" => {
            "messages.sticker = '' AND NOT EXISTS (SELECT 1 FROM message_attachments ma              WHERE ma.message_id = messages.id)"
        }
        "media" => {
            "EXISTS (SELECT 1 FROM message_attachments ma JOIN attachments a ON a.id = ma.attachment_id              WHERE ma.message_id = messages.id AND a.image)"
        }
        "file" => {
            "EXISTS (SELECT 1 FROM message_attachments ma JOIN attachments a ON a.id = ma.attachment_id              WHERE ma.message_id = messages.id AND NOT a.image AND NOT a.voice)"
        }
        "voice" => {
            "EXISTS (SELECT 1 FROM message_attachments ma JOIN attachments a ON a.id = ma.attachment_id              WHERE ma.message_id = messages.id AND a.voice)"
        }
        "link" => "messages.has_link",
        _ => {
            return Err(ApiError::bad_request(
                "kind must be text, media, file, voice or link",
            ));
        }
    })
}

/// Lowercase words of a query (letters and digits only), as `word:*` prefixes joined by
/// `&` for `to_tsquery('simple', …)`: nothing else can reach the tsquery syntax.
pub fn prefix_query(q: &str) -> String {
    q.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(8)
        .map(|w| format!("{}:*", w.to_lowercase()))
        .collect::<Vec<_>>()
        .join(" & ")
}

#[derive(serde::Deserialize, Default)]
pub struct SearchQuery {
    #[serde(default)]
    q: String,
    conversation: Option<String>,
    from: Option<String>,
    #[serde(default)]
    kind: String,
    after_ms: Option<i64>,
    before_ms: Option<i64>,
    #[serde(default)]
    cursor: String,
    limit: Option<u32>,
}

/// `cursor` = `<created_at in µs>_<message id>` of the last result.
fn parse_cursor(c: &str) -> ApiResult<Option<(i64, Uuid)>> {
    if c.is_empty() {
        return Ok(None);
    }
    let bad = || ApiError::bad_request("malformed cursor");
    let (us, id) = c.split_once('_').ok_or_else(bad)?;
    Ok(Some((
        us.parse().map_err(|_| bad())?,
        Uuid::parse_str(id).map_err(|_| bad())?,
    )))
}

/// `GET /v1/search`.
pub async fn search(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Proto<v1::SearchResult>> {
    if !state.limiters.search.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    // Lower case here, like `messages.search_text` (independent of the database locale).
    let lowered = query.q.trim().to_lowercase();
    let q = lowered.as_str();
    if q.chars().count() > 200 {
        return Err(ApiError::bad_request("query is too long"));
    }
    let conversation = query.conversation.as_deref().map(parse_id).transpose()?;
    let from = query.from.as_deref().map(parse_id).transpose()?;
    let kind = kind_filter(&query.kind)?;
    let prefixes = prefix_query(q);
    if q.is_empty() && conversation.is_none() && from.is_none() && query.kind.is_empty() {
        return Err(ApiError::bad_request("give a query or a filter"));
    }
    if !q.is_empty() && prefixes.is_empty() {
        return Ok(Proto(v1::SearchResult::default()));
    }
    if let Some(c) = conversation {
        access(&pool, c, me.user_id).await?;
    }
    let limit = query.limit.unwrap_or(20).clamp(1, proto::MAX_SEARCH_PAGE);
    let cursor = parse_cursor(&query.cursor)?;
    let mut rows: Vec<MsgRow> = sqlx::query_as(&format!(
        "SELECT {MSG_COLS} FROM messages
           JOIN conversation_members cm
             ON cm.conversation_id = messages.conversation_id AND cm.user_id = $1
            AND cm.left_at IS NULL
          WHERE messages.server_sequence > cm.cleared_sequence
            AND messages.deleted_at IS NULL AND messages.service_code IS NULL
            AND NOT EXISTS (SELECT 1 FROM message_hidden h
                             WHERE h.user_id = $1 AND h.message_id = messages.id)
            AND ($2::uuid IS NULL OR messages.conversation_id = $2)
            AND ($3::uuid IS NULL OR messages.author_id = $3)
            AND ($4 = '' OR messages.search @@ (websearch_to_tsquery('russian', $4)
                                                || to_tsquery('simple', $5)))
            AND ($6::bigint IS NULL OR messages.created_at >= to_timestamp($6::double precision / 1000))
            AND ($7::bigint IS NULL OR messages.created_at < to_timestamp($7::double precision / 1000))
            AND ($8::bigint IS NULL OR (messages.created_at, messages.id)
                 < (to_timestamp($8::double precision / 1000000), $9::uuid))
            AND {kind}
          ORDER BY messages.created_at DESC, messages.id DESC LIMIT $10"
    ))
    .bind(me.user_id)
    .bind(conversation)
    .bind(from)
    .bind(q)
    .bind(&prefixes)
    .bind(query.after_ms)
    .bind(query.before_ms)
    .bind(cursor.map(|c| c.0))
    .bind(cursor.map(|c| c.1))
    .bind(i64::from(limit) + 1)
    .fetch_all(&pool)
    .await?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let next_cursor = match rows.last() {
        Some(last) if more => format!("{}_{}", last.created_at_us(), last.id),
        _ => String::new(),
    };
    Ok(Proto(v1::SearchResult {
        messages: rows.iter().map(|r| r.to_proto(me.user_id)).collect(),
        next_cursor,
    }))
}

#[derive(serde::Deserialize)]
pub struct MediaQuery {
    kind: String,
    before: Option<i64>,
    limit: Option<u32>,
}

/// `GET /v1/conversations/{id}/media?kind=…`: newest first, by server_sequence.
pub async fn media(
    Db(pool): Db,
    me: AuthUser,
    Path(conv): Path<String>,
    Query(query): Query<MediaQuery>,
) -> ApiResult<Proto<v1::MessagePage>> {
    let conv = parse_id(&conv)?;
    if !matches!(query.kind.as_str(), "media" | "file" | "voice" | "link") {
        return Err(ApiError::bad_request(
            "kind must be media, file, voice or link",
        ));
    }
    let kind = kind_filter(&query.kind)?;
    let cleared = access(&pool, conv, me.user_id).await?.cleared;
    let before = query.before.filter(|b| *b > 0).unwrap_or(i64::MAX);
    let limit = query.limit.unwrap_or(50).clamp(1, proto::MAX_HISTORY_PAGE);
    let upto = committed_change_seq(&pool, conv).await?;
    let mut rows: Vec<MsgRow> = sqlx::query_as(&format!(
        "SELECT {MSG_COLS} FROM messages
          WHERE messages.conversation_id = $1 AND messages.server_sequence < $2
            AND messages.server_sequence > $3 AND messages.change_seq <= $4
            AND messages.deleted_at IS NULL
            AND NOT EXISTS (SELECT 1 FROM message_hidden h
                             WHERE h.user_id = $5 AND h.message_id = messages.id)
            AND {kind}
          ORDER BY messages.server_sequence DESC LIMIT $6"
    ))
    .bind(conv)
    .bind(before)
    .bind(cleared)
    .bind(upto)
    .bind(me.user_id)
    .bind(i64::from(limit) + 1)
    .fetch_all(&pool)
    .await?;
    let has_more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Ok(page(me.user_id, rows, has_more, upto))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_cannot_inject_tsquery_syntax() {
        assert_eq!(prefix_query("Прив, мир!"), "прив:* & мир:*");
        assert_eq!(prefix_query("a & b | !c:*"), "a:* & b:* & c:*");
        assert_eq!(prefix_query("  "), "");
        assert!(kind_filter("media").unwrap().ends_with("a.image)"));
        assert!(kind_filter("drop table").is_err());
    }
}
