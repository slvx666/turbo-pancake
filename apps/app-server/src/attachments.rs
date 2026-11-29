//! Authenticated, size-bounded file storage. Bodies stream to random server-side names;
//! original filenames are display metadata and are never used as paths.

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use turbo_pancake_protocol::v1;
use uuid::Uuid;

use crate::api::{ApiError, ApiResult, AuthUser, Code, Db, Proto};
use crate::{AppState, chat};
use turbo_pancake_protocol as proto;

const MAX_IMAGE_PIXELS: u64 = 40_000_000;

struct PartialFile {
    path: PathBuf,
    keep: bool,
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub struct Store {
    pub root: PathBuf,
    pub max_bytes: u64,
    pub quota_bytes: u64,
    write_lock: tokio::sync::Mutex<()>,
    pending_delete: tokio::sync::Mutex<std::collections::HashSet<Uuid>>,
}

impl Store {
    pub fn new(root: PathBuf, max_bytes: u64, quota_bytes: u64) -> Self {
        Self {
            root,
            max_bytes,
            quota_bytes,
            write_lock: tokio::sync::Mutex::new(()),
            pending_delete: tokio::sync::Mutex::new(std::collections::HashSet::new()),
        }
    }

    pub fn prepare(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        for entry in std::fs::read_dir(&self.root)? {
            let path = entry?.path();
            let stale = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| {
                    name.strip_suffix(".part")
                        .is_some_and(|id| Uuid::parse_str(id).is_ok())
                });
            if stale {
                std::fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.root.join(id.to_string())
    }

    /// The JPEG thumbnail of a picture (2.x phase 4).
    fn thumbnail_path(&self, id: Uuid) -> PathBuf {
        self.root.join(format!("{id}.thumb"))
    }

    pub async fn remove(&self, id: Uuid) {
        let _ = tokio::fs::remove_file(self.thumbnail_path(id)).await;
        let mut pending = self.pending_delete.lock().await;
        match tokio::fs::remove_file(self.path(id)).await {
            Ok(()) => {
                pending.remove(&id);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                pending.remove(&id);
            }
            Err(e) => {
                pending.insert(id);
                tracing::warn!(%id, error = %e, "attachment file could not be removed");
            }
        }
    }
}

fn storage(e: std::io::Error) -> ApiError {
    tracing::warn!(error = %e, "attachment storage failure");
    ApiError::new(
        Code::Unavailable,
        "attachment storage is temporarily unavailable",
    )
}

#[derive(serde::Deserialize)]
pub struct UploadQuery {
    name: String,
    id: String,
    /// 2.x phase 4: a voice message (`1`), its length and waveform (hex bytes).
    #[serde(default)]
    voice: Option<String>,
    #[serde(default)]
    duration_ms: Option<u32>,
    #[serde(default)]
    waveform: Option<String>,
}

/// Longest voice message.
const MAX_VOICE_MS: u32 = 60 * 60 * 1000;
/// Thumbnail and placeholder sides (2.x phase 4).
const THUMBNAIL_SIDE: u32 = 320;
const PREVIEW_SIDE: u32 = 24;

/// Pictures are decoded one at a time (a 40 MP photo needs ≈ 160 MiB while decoding).
pub(crate) static DECODE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// Size, thumbnail (JPEG ≤ 320 px) and a tiny blurred-preview JPEG of a picture.
pub(crate) struct Picture {
    width: u32,
    height: u32,
    thumbnail: Option<Vec<u8>>,
    preview: Option<Vec<u8>>,
}

fn jpeg(img: &image::DynamicImage, quality: u8) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let rgb = img.to_rgb8();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&rgb)
        .ok()?;
    Some(out)
}

/// Decodes the picture (first frame) and makes the small versions. A picture that does
/// not decode is still a file: only its header was checked before.
pub(crate) fn picture(path: &Path) -> Option<Picture> {
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let thumbnail = jpeg(&img.thumbnail(THUMBNAIL_SIDE, THUMBNAIL_SIDE), 80);
    let preview = jpeg(&img.thumbnail(PREVIEW_SIDE, PREVIEW_SIDE), 40).filter(|p| p.len() <= 2048);
    Some(Picture {
        width: img.width(),
        height: img.height(),
        thumbnail,
        preview,
    })
}

fn file_name(name: &str) -> ApiResult<String> {
    let name = name.trim().rsplit(['/', '\\']).next().unwrap_or("");
    if name.is_empty() || matches!(name, "." | "..") || name.chars().any(char::is_control) {
        return Err(ApiError::bad_request("invalid file name"));
    }
    let name: String = name.chars().take(180).collect();
    if name.len() > 512 {
        return Err(ApiError::bad_request("file name is too long"));
    }
    Ok(name)
}

pub(crate) fn image_format(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

fn check_image(path: &Path, _format: &str) -> ApiResult<()> {
    let reader = image::ImageReader::open(path)
        .map_err(storage)?
        .with_guessed_format()
        .map_err(storage)?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|_| ApiError::bad_request("the image header is damaged"))?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
        return Err(ApiError::bad_request("the image dimensions are too large"));
    }
    Ok(())
}

pub async fn upload(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    UrlPath(conv): UrlPath<String>,
    Query(query): Query<UploadQuery>,
    request: axum::extract::Request,
) -> ApiResult<Proto<v1::Attachment>> {
    use turbo_pancake_protocol::v1;
    let conv = crate::api::parse_id(&conv)?;
    let id = crate::api::parse_id(&query.id)?;
    let name = file_name(&query.name)?;
    let access = chat::access(&pool, conv, me.user_id).await?;
    if !access.can_send {
        return Err(ApiError::forbidden("you cannot message this user"));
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
    let store = state
        .attachments
        .as_ref()
        .ok_or_else(|| ApiError::new(Code::Unavailable, "attachment storage is not configured"))?;
    if let Some(old) = existing(&pool, id, conv, me.user_id, &name).await? {
        return Ok(Proto(old));
    }
    tokio::fs::create_dir_all(&store.root)
        .await
        .map_err(storage)?;
    let temporary = store.root.join(format!("{id}.part"));
    let mut file = tokio::fs::File::create_new(&temporary)
        .await
        .map_err(storage)?;
    let mut partial = PartialFile {
        path: temporary.clone(),
        keep: false,
    };
    let mut hasher = Sha256::new();
    let mut size = 0_u64;
    let mut signature = Vec::new();
    let mut body = request.into_body().into_data_stream();
    let result: ApiResult<()> = async {
        while let Some(chunk) = body.next().await {
            let chunk =
                chunk.map_err(|_| ApiError::new(Code::Unavailable, "upload interrupted"))?;
            size = size
                .checked_add(chunk.len() as u64)
                .ok_or_else(|| ApiError::new(Code::PayloadTooLarge, "attachment is too large"))?;
            if size > store.max_bytes {
                return Err(ApiError::new(
                    Code::PayloadTooLarge,
                    "attachment exceeds the size limit",
                ));
            }
            if signature.len() < 32 {
                signature.extend_from_slice(&chunk[..chunk.len().min(32 - signature.len())]);
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await.map_err(storage)?;
        }
        file.flush().await.map_err(storage)?;
        Ok(())
    }
    .await;
    drop(file);
    if let Err(e) = result {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(e);
    }
    let voice = query.voice.as_deref() == Some("1");
    let format = if voice {
        None
    } else {
        image_format(&signature)
    };
    if let Some(format) = format
        && let Err(e) = check_image(&temporary, format)
    {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(e);
    }
    let waveform = match query.waveform.as_deref().map(hex::decode) {
        None => Vec::new(),
        Some(Ok(w)) if w.len() <= proto::MAX_WAVEFORM_BARS => w,
        Some(_) => {
            let _ = tokio::fs::remove_file(&temporary).await;
            return Err(ApiError::bad_request(
                "waveform must be at most 100 hex bytes",
            ));
        }
    };
    let duration_ms = query.duration_ms.unwrap_or(0);
    if voice && (!signature.starts_with(b"OggS") || duration_ms == 0 || duration_ms > MAX_VOICE_MS)
    {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(ApiError::bad_request(
            "a voice message must be Ogg audio of up to one hour",
        ));
    }
    let pic = if format.is_some() {
        let _permit = DECODE.acquire().await.map_err(|_| ApiError::internal())?;
        let source = temporary.clone();
        tokio::task::spawn_blocking(move || picture(&source))
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let thumbnail_written = match pic.as_ref().and_then(|p| p.thumbnail.as_ref()) {
        Some(bytes) => tokio::fs::write(store.thumbnail_path(id), bytes)
            .await
            .is_ok(),
        None => false,
    };
    let attachment = v1::Attachment {
        attachment_id: id.to_string(),
        file_name: name,
        content_type: if voice {
            "audio/ogg".into()
        } else {
            format.unwrap_or("application/octet-stream").into()
        },
        size_bytes: size,
        sha256: hex::encode(hasher.finalize()),
        image: format.is_some(),
        width: pic.as_ref().map_or(0, |p| p.width),
        height: pic.as_ref().map_or(0, |p| p.height),
        thumbnail: thumbnail_written,
        preview: pic.and_then(|p| p.preview).unwrap_or_default(),
        voice,
        duration_ms: if voice { duration_ms } else { 0 },
        waveform: if voice { waveform } else { Vec::new() },
    };
    let _guard = store.write_lock.lock().await;
    let used: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(size_bytes), 0)::bigint FROM attachments")
            .fetch_one(&pool)
            .await?;
    if used.max(0) as u64 + size > store.quota_bytes {
        let _ = tokio::fs::remove_file(&temporary).await;
        let _ = tokio::fs::remove_file(store.thumbnail_path(id)).await;
        return Err(ApiError::new(
            Code::PayloadTooLarge,
            "attachment storage quota is full",
        ));
    }
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO attachments (id, conversation_id, uploader_id, file_name, content_type,
                                 size_bytes, sha256, image, width, height, thumbnail, preview,
                                 voice, duration_ms, waveform)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)",
    )
    .bind(id)
    .bind(conv)
    .bind(me.user_id)
    .bind(&attachment.file_name)
    .bind(&attachment.content_type)
    .bind(size as i64)
    .bind(&attachment.sha256)
    .bind(attachment.image)
    .bind(attachment.width as i32)
    .bind(attachment.height as i32)
    .bind(attachment.thumbnail)
    .bind((!attachment.preview.is_empty()).then_some(attachment.preview.as_slice()))
    .bind(attachment.voice)
    .bind(attachment.duration_ms as i32)
    .bind((!attachment.waveform.is_empty()).then_some(attachment.waveform.as_slice()))
    .execute(&mut *tx)
    .await?;
    if let Err(e) = tokio::fs::rename(&temporary, store.path(id)).await {
        let _ = tx.rollback().await;
        return Err(storage(e));
    }
    if let Err(e) = tx.commit().await {
        store.remove(id).await;
        return Err(e.into());
    }
    partial.keep = true;
    Ok(Proto(attachment))
}

async fn existing(
    pool: &sqlx::PgPool,
    id: Uuid,
    conv: Uuid,
    user: Uuid,
    name: &str,
) -> ApiResult<Option<v1::Attachment>> {
    let row: Option<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT conversation_id, uploader_id, file_name FROM attachments WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((c, u, file_name)) = row else {
        return Ok(None);
    };
    if c != conv || u != user || file_name != name {
        return Err(ApiError::new(
            Code::Conflict,
            "attachment id is already used",
        ));
    }
    Ok(one(pool, id).await?)
}

/// One attachment as the API describes it.
pub(crate) async fn one(pool: &sqlx::PgPool, id: Uuid) -> sqlx::Result<Option<v1::Attachment>> {
    let json: Option<String> = sqlx::query_scalar(
        "SELECT json_build_array(json_build_object('id', a.id, 'name', a.file_name,
                    'type', a.content_type, 'size', a.size_bytes, 'sha', a.sha256,
                    'image', a.image, 'w', a.width, 'h', a.height, 'thumb', a.thumbnail,
                    'preview', encode(a.preview, 'hex'), 'voice', a.voice,
                    'ms', a.duration_ms, 'wave', encode(a.waveform, 'hex')))::text
           FROM attachments a WHERE a.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(chat::attachments_of(json.as_deref()).pop())
}

pub async fn download(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Response> {
    let id = crate::api::parse_id(&id)?;
    let (content_type, size, _) = readable(&pool, id, me.user_id).await?;
    let store = state
        .attachments
        .as_ref()
        .ok_or_else(|| ApiError::new(Code::Unavailable, "attachment storage is not configured"))?;
    let file = tokio::fs::File::open(store.path(id)).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ApiError::not_found()
        } else {
            storage(e)
        }
    })?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, size.max(0).to_string())
        .header(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"attachment\"",
        )
        .header(header::CACHE_CONTROL, "private, no-store")
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", "default-src 'none'; sandbox")
        .body(axum::body::Body::from_stream(
            tokio_util::io::ReaderStream::new(file),
        ))
        .map_err(|_| ApiError::internal())
}

/// `(content type, size, has thumbnail)` of an attachment `me` may read: shown in a
/// message of a conversation of `me` (a forward counts), or an unsent upload of `me`.
async fn readable(pool: &sqlx::PgPool, id: Uuid, me: Uuid) -> ApiResult<(String, i64, bool)> {
    let row: Option<(Uuid, bool, String, i64, bool)> = sqlx::query_as(
        "SELECT a.uploader_id,
                EXISTS (SELECT 1 FROM message_attachments ma
                          JOIN messages m ON m.id = ma.message_id
                          JOIN conversation_members cm ON cm.conversation_id = m.conversation_id
                         WHERE ma.attachment_id = a.id AND m.deleted_at IS NULL
                           AND cm.user_id = $2 AND cm.left_at IS NULL
                           AND m.server_sequence > cm.cleared_sequence),
                a.content_type, a.size_bytes, a.thumbnail
           FROM attachments a WHERE a.id = $1",
    )
    .bind(id)
    .bind(me)
    .fetch_optional(pool)
    .await?;
    let Some((uploader, shown, content_type, size, thumbnail)) = row else {
        return Err(ApiError::not_found());
    };
    let unsent = !shown
        && uploader == me
        && sqlx::query_scalar::<_, bool>(
            "SELECT NOT EXISTS (SELECT 1 FROM message_attachments WHERE attachment_id = $1)",
        )
        .bind(id)
        .fetch_one(pool)
        .await?;
    if shown || unsent {
        Ok((content_type, size, thumbnail))
    } else {
        Err(ApiError::not_found())
    }
}

/// `GET /v1/attachments/{id}/thumbnail` (2.x phase 4): JPEG of at most 320 px.
pub async fn thumbnail(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Response> {
    let id = crate::api::parse_id(&id)?;
    let (_, _, has) = readable(&pool, id, me.user_id).await?;
    let store = state
        .attachments
        .as_ref()
        .ok_or_else(|| ApiError::new(Code::Unavailable, "attachment storage is not configured"))?;
    if !has {
        return Err(ApiError::not_found());
    }
    let bytes = tokio::fs::read(store.thumbnail_path(id))
        .await
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::not_found()
            } else {
                storage(e)
            }
        })?;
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

pub async fn collect_expired(state: &AppState) {
    let (Some(pool), Some(store)) = (&state.db, &state.attachments) else {
        return;
    };
    let retry: Vec<Uuid> = store.pending_delete.lock().await.iter().copied().collect();
    for id in retry {
        store.remove(id).await;
    }
    let ids: Result<Vec<Uuid>, _> = sqlx::query_scalar(
        "DELETE FROM attachments WHERE message_id IS NULL AND expires_at < now() RETURNING id",
    )
    .fetch_all(pool)
    .await;
    match ids {
        Ok(ids) => {
            for id in ids {
                store.remove(id).await;
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "attachment cleanup failed");
            return;
        }
    }
    let mut entries = match tokio::fs::read_dir(&store.root).await {
        Ok(entries) => entries,
        Err(e) => {
            tracing::warn!(error = %e, "attachment directory could not be checked");
            return;
        }
    };
    loop {
        let entry = match entries.next_entry().await {
            Ok(Some(entry)) => entry,
            Ok(None) => break,
            Err(e) => {
                tracing::warn!(error = %e, "attachment directory could not be checked");
                return;
            }
        };
        let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|name| Uuid::parse_str(name.strip_suffix(".thumb").unwrap_or(name)).ok())
        else {
            continue;
        };
        if !entry.file_type().await.is_ok_and(|t| t.is_file()) {
            continue;
        }
        match sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM attachments WHERE id = $1)",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        {
            Ok(true) => {}
            Ok(false) => store.remove(id).await,
            Err(e) => {
                tracing::warn!(error = %e, "attachment cleanup could not check a file");
                return;
            }
        }
    }
}

pub fn cleanup(state: AppState) {
    tokio::spawn(async move {
        collect_expired(&state).await;
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        interval.tick().await;
        let mut stop = state.shutdown.clone();
        loop {
            tokio::select! {
                _ = interval.tick() => collect_expired(&state).await,
                _ = stop.changed() => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_are_only_display_metadata() {
        assert_eq!(file_name("../../a.txt").unwrap(), "a.txt");
        assert_eq!(file_name("..\\b.txt").unwrap(), "b.txt");
        assert!(file_name("..").is_err());
        assert!(file_name("a\nb").is_err());
    }

    #[test]
    fn only_known_image_signatures_become_images() {
        assert_eq!(image_format(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(image_format(b"GIF89a"), Some("image/gif"));
        assert_eq!(image_format(b"<html>"), None);
    }
}
