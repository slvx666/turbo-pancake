//! Typed client of the messenger HTTP API (`proto/turbo_pancake/v1/api.proto`).

use std::time::Duration;

use prost::Message;
use reqwest::{Method, StatusCode};
use turbo_pancake_protocol::{API_CONTENT_TYPE, v1};

#[derive(Debug, Clone, thiserror::Error)]
pub enum ApiError {
    /// The server answered with an error.
    #[error("{message}")]
    Server {
        status: u16,
        code: v1::ApiErrorCode,
        message: String,
    },
    /// No answer (server down, network, timeout): the operation may be retried.
    #[error("server unreachable: {0}")]
    Network(String),
    /// A local file or the request is invalid; retrying unchanged will not help.
    #[error("{0}")]
    Invalid(String),
}

impl ApiError {
    pub fn code(&self) -> Option<v1::ApiErrorCode> {
        match self {
            ApiError::Server { code, .. } => Some(*code),
            ApiError::Network(_) | ApiError::Invalid(_) => None,
        }
    }

    /// The session is gone (logout elsewhere, revoked, expired).
    pub fn is_unauthenticated(&self) -> bool {
        self.code() == Some(v1::ApiErrorCode::Unauthenticated)
    }

    /// Worth retrying later without user action.
    pub fn is_transient(&self) -> bool {
        match self {
            ApiError::Invalid(_) => false,
            ApiError::Network(_) => true,
            ApiError::Server { code, .. } => matches!(
                code,
                v1::ApiErrorCode::RateLimited
                    | v1::ApiErrorCode::Unavailable
                    | v1::ApiErrorCode::Internal
            ),
        }
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    /// `http://host:port` (no trailing slash).
    base: String,
    token: Option<String>,
}

/// Trust for `https://` servers: always verified (ADR 0014).
pub type TlsConfig = std::sync::Arc<turbo_pancake_tls::rustls::ClientConfig>;

/// The public web PKI (Mozilla roots): a server with a publicly trusted certificate.
pub fn web_pki() -> TlsConfig {
    turbo_pancake_tls::client_config(None).expect("built-in roots")
}

impl Api {
    /// `https://` servers are checked against the public web PKI.
    pub fn new(base: &str) -> Self {
        Self::with_tls(base, web_pki())
    }

    /// `https://` servers are checked against `tls` (e.g. only the server's private CA).
    pub fn with_tls(base: &str, tls: TlsConfig) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            // Below the server's keep-alive header timeout (10 s): an idle connection is
            // dropped here before the server closes it under a new request.
            .pool_idle_timeout(Duration::from_secs(5))
            .use_preconfigured_tls((*tls).clone())
            .build()
            .expect("HTTP client");
        Self {
            http,
            base: base.trim_end_matches('/').to_owned(),
            token: None,
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn set_token(&mut self, token: Option<String>) {
        self.token = token;
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    async fn call<R: Message + Default>(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> ApiResult<(StatusCode, R)> {
        // An idle pooled connection may have been closed by the server just as it is
        // reused; an idempotent request is sent once more on a fresh one.
        let idempotent = matches!(
            method,
            Method::GET | Method::PUT | Method::PATCH | Method::DELETE
        );
        let mut attempt = 0;
        let resp = loop {
            let mut req = self
                .http
                .request(method.clone(), format!("{}{path}", self.base));
            if let Some(t) = &self.token {
                req = req.header("authorization", format!("Bearer {t}"));
            }
            if let Some(b) = &body {
                req = req.header("content-type", API_CONTENT_TYPE).body(b.clone());
            }
            match req.send().await {
                Ok(resp) => break resp,
                Err(e) if idempotent && attempt == 0 && !e.is_timeout() => attempt += 1,
                Err(e) => return Err(ApiError::Network(without_url(e))),
            }
        };
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        if status.is_success() {
            R::decode(bytes)
                .map(|r| (status, r))
                .map_err(|_| ApiError::Network("malformed server answer".into()))
        } else {
            let e = v1::ApiError::decode(bytes).unwrap_or_default();
            Err(ApiError::Server {
                status: status.as_u16(),
                code: v1::ApiErrorCode::try_from(e.code).unwrap_or(v1::ApiErrorCode::Unspecified),
                message: if e.message.is_empty() {
                    format!("server error {status}")
                } else {
                    e.message
                },
            })
        }
    }

    async fn get<R: Message + Default>(&self, path: &str) -> ApiResult<R> {
        self.call(Method::GET, path, None).await.map(|r| r.1)
    }

    async fn send<R: Message + Default>(
        &self,
        method: Method,
        path: &str,
        body: &impl Message,
    ) -> ApiResult<R> {
        self.call(method, path, Some(body.encode_to_vec()))
            .await
            .map(|r| r.1)
    }

    async fn bare<R: Message + Default>(&self, method: Method, path: &str) -> ApiResult<R> {
        self.call(method, path, None).await.map(|r| r.1)
    }

    pub async fn register(&self, req: &v1::RegisterRequest) -> ApiResult<v1::AuthResponse> {
        self.send(Method::POST, "/v1/auth/register", req).await
    }

    pub async fn login(&self, req: &v1::LoginRequest) -> ApiResult<v1::AuthResponse> {
        self.send(Method::POST, "/v1/auth/login", req).await
    }

    pub async fn logout(&self) -> ApiResult<v1::Empty> {
        self.bare(Method::POST, "/v1/auth/logout").await
    }

    pub async fn me(&self) -> ApiResult<v1::User> {
        self.get("/v1/me").await
    }

    pub async fn change_password(
        &self,
        req: &v1::ChangePasswordRequest,
    ) -> ApiResult<v1::AuthResponse> {
        self.send(Method::POST, "/v1/me/password", req).await
    }

    /// `PATCH /v1/me`: the display name shown to others.
    pub async fn update_profile(&self, display_name: &str) -> ApiResult<v1::User> {
        self.send(
            Method::PATCH,
            "/v1/me",
            &v1::UpdateProfileRequest {
                display_name: display_name.into(),
                about: None,
            },
        )
        .await
    }

    /// `GET /v1/blocks`: users this account blocked.
    pub async fn blocked(&self) -> ApiResult<v1::UserList> {
        self.get("/v1/blocks").await
    }

    pub async fn sessions(&self) -> ApiResult<v1::SessionList> {
        self.get("/v1/sessions").await
    }

    pub async fn revoke_session(&self, id: &str) -> ApiResult<v1::Empty> {
        self.bare(Method::DELETE, &format!("/v1/sessions/{id}"))
            .await
    }

    /// `username` must already be valid (`[A-Za-z0-9_]`), so it needs no escaping.
    pub async fn lookup(&self, username: &str) -> ApiResult<v1::User> {
        self.get(&format!("/v1/users/lookup?username={username}"))
            .await
    }

    pub async fn block(&self, user_id: &str) -> ApiResult<v1::Empty> {
        self.bare(Method::PUT, &format!("/v1/blocks/{user_id}"))
            .await
    }

    pub async fn unblock(&self, user_id: &str) -> ApiResult<v1::Empty> {
        self.bare(Method::DELETE, &format!("/v1/blocks/{user_id}"))
            .await
    }

    pub async fn conversations(&self) -> ApiResult<v1::ConversationList> {
        self.get("/v1/conversations").await
    }

    pub async fn calls(&self) -> ApiResult<v1::CallList> {
        self.get("/v1/calls").await
    }
    pub async fn create_call(&self, conversation: &str) -> ApiResult<v1::CallParticipation> {
        self.send(
            Method::POST,
            "/v1/calls",
            &v1::CreateCallRequest {
                conversation_id: conversation.into(),
            },
        )
        .await
    }
    pub async fn join_call(&self, call: &str) -> ApiResult<v1::CallParticipation> {
        self.bare(Method::POST, &format!("/v1/calls/{call}/join"))
            .await
    }
    pub async fn leave_call(&self, call: &str, participation: &str) -> ApiResult<v1::Empty> {
        self.send(
            Method::POST,
            &format!("/v1/calls/{call}/leave"),
            &v1::LeaveCallRequest {
                participation_id: participation.into(),
            },
        )
        .await
    }
    pub async fn decline_call(&self, call: &str) -> ApiResult<v1::Empty> {
        self.bare(Method::POST, &format!("/v1/calls/{call}/decline"))
            .await
    }

    // ---- 2.x phase 3 ----

    /// The caller's voice state in the call (feature "voice_state").
    pub async fn set_voice_state(
        &self,
        call: &str,
        participation: &str,
        muted: bool,
        deafened: bool,
        sharing: bool,
        camera: bool,
    ) -> ApiResult<v1::Empty> {
        self.send(
            Method::PUT,
            &format!("/v1/calls/{call}/state"),
            &v1::CallVoiceState {
                participation_id: participation.into(),
                muted,
                deafened,
                sharing,
                camera,
            },
        )
        .await
    }

    /// A private connection test (feature "echo_test"): join its media like a call.
    pub async fn echo_test(&self) -> ApiResult<v1::CallParticipation> {
        self.bare(Method::POST, "/v1/calls/echo").await
    }

    /// "Now playing" ("" clears it), feature "activity".
    pub async fn set_activity(&self, activity: &str) -> ApiResult<v1::Empty> {
        self.send(
            Method::PUT,
            "/v1/me/activity",
            &v1::ActivityRequest {
                activity: activity.into(),
            },
        )
        .await
    }

    pub async fn create_direct(&self, user_id: &str) -> ApiResult<v1::Conversation> {
        self.send(
            Method::POST,
            "/v1/conversations/direct",
            &v1::CreateDirectRequest {
                user_id: user_id.into(),
            },
        )
        .await
    }

    pub async fn create_group(
        &self,
        title: &str,
        usernames: &[String],
    ) -> ApiResult<v1::Conversation> {
        self.send(
            Method::POST,
            "/v1/conversations/group",
            &v1::CreateGroupRequest {
                title: title.into(),
                usernames: usernames.to_vec(),
            },
        )
        .await
    }

    pub async fn rename_group(&self, conv: &str, title: &str) -> ApiResult<v1::Conversation> {
        self.send(
            Method::PATCH,
            &format!("/v1/conversations/{conv}"),
            &v1::RenameGroupRequest {
                title: title.into(),
            },
        )
        .await
    }

    pub async fn add_group_member(
        &self,
        conv: &str,
        username: &str,
    ) -> ApiResult<v1::Conversation> {
        self.send(
            Method::POST,
            &format!("/v1/conversations/{conv}/members"),
            &v1::AddGroupMemberRequest {
                username: username.into(),
            },
        )
        .await
    }

    /// `POST /v1/conversations/{id}/leave` (servers with feature `leave_group`).
    pub async fn leave_group(&self, conv: &str) -> ApiResult<v1::Empty> {
        self.send(
            Method::POST,
            &format!("/v1/conversations/{conv}/leave"),
            &v1::Empty {},
        )
        .await
    }

    /// `POST /v1/conversations/{id}/clear` (servers with feature `clear_history`).
    pub async fn clear_history(&self, conv: &str, hide: bool) -> ApiResult<v1::Empty> {
        self.send(
            Method::POST,
            &format!("/v1/conversations/{conv}/clear"),
            &v1::ClearHistoryRequest { hide },
        )
        .await
    }

    /// `GET /v1/version` (JSON): the server's version and optional abilities.
    pub async fn server_info(&self) -> ApiResult<ServerInfo> {
        let resp = self
            .http
            .get(format!("{}/v1/version", self.base))
            .send()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        let text = resp
            .text()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        serde_json::from_str::<serde_json::Value>(&text)
            .map(|v| ServerInfo::from_json(&v))
            .map_err(|_| ApiError::Network("malformed server answer".into()))
    }

    pub async fn remove_group_member(&self, conv: &str, user: &str) -> ApiResult<v1::Conversation> {
        self.bare(
            Method::DELETE,
            &format!("/v1/conversations/{conv}/members/{user}"),
        )
        .await
    }

    pub async fn changes(&self, conv: &str, after: i64, limit: u32) -> ApiResult<v1::MessagePage> {
        self.get(&format!(
            "/v1/conversations/{conv}/changes?after={after}&limit={limit}"
        ))
        .await
    }

    pub async fn history(&self, conv: &str, before: i64, limit: u32) -> ApiResult<v1::MessagePage> {
        self.get(&format!(
            "/v1/conversations/{conv}/messages?before={before}&limit={limit}"
        ))
        .await
    }

    pub async fn upload_attachment(
        &self,
        conv: &str,
        id: &str,
        path: &std::path::Path,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> ApiResult<v1::Attachment> {
        self.upload_attachment_with(conv, id, path, cancel, &[])
            .await
    }

    /// [`Self::upload_attachment`] with extra query pairs (2.x voice messages:
    /// `voice=1`, `duration_ms`, `waveform`).
    pub async fn upload_attachment_with(
        &self,
        conv: &str,
        id: &str,
        path: &std::path::Path,
        cancel: Option<&std::sync::atomic::AtomicBool>,
        extra: &[(&str, String)],
    ) -> ApiResult<v1::Attachment> {
        use std::sync::atomic::Ordering;
        turbo_pancake_protocol::validate_id(id).map_err(|e| ApiError::Invalid(e.to_string()))?;
        let meta = tokio::fs::metadata(path)
            .await
            .map_err(|e| ApiError::Invalid(format!("cannot read the file: {e}")))?;
        if !meta.is_file() {
            return Err(ApiError::Invalid("not a regular file".into()));
        }
        if meta.len() > turbo_pancake_protocol::MAX_ATTACHMENT_BYTES as u64 {
            return Err(ApiError::Invalid("file exceeds the 25 MiB limit".into()));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .ok_or_else(|| ApiError::Invalid("invalid file name".into()))?;
        let mut url = reqwest::Url::parse(&format!(
            "{}/v1/conversations/{conv}/attachments",
            self.base
        ))
        .map_err(|_| ApiError::Invalid("invalid server address".into()))?;
        url.query_pairs_mut()
            .append_pair("id", id)
            .append_pair("name", name);
        for (k, v) in extra {
            url.query_pairs_mut().append_pair(k, v);
        }
        let file = tokio::fs::File::open(path)
            .await
            .map_err(|e| ApiError::Invalid(format!("cannot open the file: {e}")))?;
        let mut req = self
            .http
            .put(url)
            .header("content-type", "application/octet-stream")
            .header("content-length", meta.len())
            .timeout(Duration::from_secs(120))
            .body(reqwest::Body::wrap_stream(
                tokio_util::io::ReaderStream::new(file),
            ));
        if let Some(token) = &self.token {
            req = req.bearer_auth(token);
        }
        let upload = req.send();
        tokio::pin!(upload);
        let response = loop {
            tokio::select! {
                result = &mut upload => break result.map_err(|e| ApiError::Network(without_url(e)))?,
                _ = tokio::time::sleep(Duration::from_millis(50)), if cancel.is_some() => {
                    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                        return Err(ApiError::Invalid("upload cancelled".into()));
                    }
                }
            }
        };
        let status = response.status();
        if !status.is_success() {
            let bytes = response
                .bytes()
                .await
                .map_err(|e| ApiError::Network(without_url(e)))?;
            let e = v1::ApiError::decode(bytes).unwrap_or_default();
            return Err(ApiError::Server {
                status: status.as_u16(),
                code: v1::ApiErrorCode::try_from(e.code).unwrap_or(v1::ApiErrorCode::Unspecified),
                message: if e.message.is_empty() {
                    format!("server error {status}")
                } else {
                    e.message
                },
            });
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        v1::Attachment::decode(bytes)
            .map_err(|_| ApiError::Network("malformed attachment answer".into()))
    }

    pub async fn download_attachment(
        &self,
        attachment: &v1::Attachment,
        destination: &std::path::Path,
    ) -> ApiResult<std::path::PathBuf> {
        turbo_pancake_protocol::validate_id(&attachment.attachment_id)
            .map_err(|e| ApiError::Invalid(e.to_string()))?;
        if attachment.size_bytes > turbo_pancake_protocol::MAX_ATTACHMENT_BYTES as u64 {
            return Err(ApiError::Invalid(
                "attachment exceeds the 25 MiB limit".into(),
            ));
        }
        use sha2::{Digest, Sha256};
        if std::fs::metadata(destination).is_ok_and(|m| m.len() == attachment.size_bytes) {
            return Ok(destination.to_path_buf());
        }
        let mut request = self.http.get(format!(
            "{}/v1/attachments/{}",
            self.base, attachment.attachment_id
        ));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let mut response = request
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        let status = response.status();
        if !status.is_success() {
            let bytes = response
                .bytes()
                .await
                .map_err(|e| ApiError::Network(without_url(e)))?;
            let e = v1::ApiError::decode(bytes).unwrap_or_default();
            return Err(ApiError::Server {
                status: status.as_u16(),
                code: v1::ApiErrorCode::try_from(e.code).unwrap_or(v1::ApiErrorCode::Unspecified),
                message: if e.message.is_empty() {
                    format!("server error {status}")
                } else {
                    e.message
                },
            });
        }
        if let Some(parent) = destination.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(|e| {
                ApiError::Invalid(format!("cannot create the download directory: {e}"))
            })?;
        }
        let temporary = destination.with_extension(format!("part-{}", uuid::Uuid::new_v4()));
        let mut file = tokio::fs::File::create_new(&temporary)
            .await
            .map_err(|e| ApiError::Invalid(format!("cannot create the downloaded file: {e}")))?;
        let mut hasher = Sha256::new();
        let mut written = 0_u64;
        let result: ApiResult<()> = async {
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|e| ApiError::Network(without_url(e)))?
            {
                written += chunk.len() as u64;
                if written > attachment.size_bytes {
                    return Err(ApiError::Network(
                        "attachment exceeds its declared size".into(),
                    ));
                }
                hasher.update(&chunk);
                tokio::io::AsyncWriteExt::write_all(&mut file, &chunk)
                    .await
                    .map_err(|e| {
                        ApiError::Invalid(format!("cannot write the downloaded file: {e}"))
                    })?;
            }
            Ok(())
        }
        .await;
        drop(file);
        if let Err(e) = result {
            let _ = tokio::fs::remove_file(&temporary).await;
            return Err(e);
        }
        let valid = written == attachment.size_bytes
            && (attachment.sha256.is_empty()
                || hex::encode(hasher.finalize()) == attachment.sha256);
        if !valid {
            let _ = tokio::fs::remove_file(&temporary).await;
            return Err(ApiError::Network(
                "attachment content failed verification".into(),
            ));
        }
        tokio::fs::rename(&temporary, destination)
            .await
            .map_err(|e| ApiError::Invalid(format!("cannot save the downloaded file: {e}")))?;
        Ok(destination.to_path_buf())
    }

    pub async fn send_message(
        &self,
        conv: &str,
        req: &v1::SendMessageRequest,
    ) -> ApiResult<v1::ChatMessage> {
        self.send(
            Method::POST,
            &format!("/v1/conversations/{conv}/messages"),
            req,
        )
        .await
    }

    pub async fn edit_message(
        &self,
        conv: &str,
        msg: &str,
        body: &str,
    ) -> ApiResult<v1::ChatMessage> {
        self.send(
            Method::PATCH,
            &format!("/v1/conversations/{conv}/messages/{msg}"),
            &v1::EditMessageRequest { body: body.into() },
        )
        .await
    }

    pub async fn delete_message(&self, conv: &str, msg: &str) -> ApiResult<v1::ChatMessage> {
        self.bare(
            Method::DELETE,
            &format!("/v1/conversations/{conv}/messages/{msg}"),
        )
        .await
    }

    pub async fn mark_read(&self, conv: &str, delivered: i64, read: i64) -> ApiResult<v1::Receipt> {
        self.send(
            Method::POST,
            &format!("/v1/conversations/{conv}/read"),
            &v1::MarkReadRequest {
                delivered_sequence: delivered,
                read_sequence: read,
            },
        )
        .await
    }
}

/// `GET /v1/search` parameters (feature "search"). Empty fields are not sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub conversation_id: String,
    pub from_user_id: String,
    /// "" | text | media | file | voice | link.
    pub kind: String,
    pub after_ms: i64,
    pub before_ms: i64,
    pub cursor: String,
    pub limit: u32,
}

/// Decodes an error answer of the server.
fn server_error(status: StatusCode, bytes: &[u8]) -> ApiError {
    let e = v1::ApiError::decode(bytes).unwrap_or_default();
    ApiError::Server {
        status: status.as_u16(),
        code: v1::ApiErrorCode::try_from(e.code).unwrap_or(v1::ApiErrorCode::Unspecified),
        message: if e.message.is_empty() {
            format!("server error {status}")
        } else {
            e.message
        },
    }
}

/// 2.x phases 2, 4 and 5 (docs/FEATURES_PLAN.md).
impl Api {
    // ---- Phase 2: messaging ----

    pub async fn react(
        &self,
        conv: &str,
        msg: &str,
        emoji: &str,
        remove: bool,
    ) -> ApiResult<v1::ChatMessage> {
        self.send(
            Method::POST,
            &format!("/v1/conversations/{conv}/messages/{msg}/reactions"),
            &v1::ReactRequest {
                emoji: emoji.into(),
                remove,
            },
        )
        .await
    }

    pub async fn pin(&self, conv: &str, msg: &str, pinned: bool) -> ApiResult<v1::ChatMessage> {
        self.send(
            Method::POST,
            &format!("/v1/conversations/{conv}/messages/{msg}/pin"),
            &v1::PinRequest { pinned },
        )
        .await
    }

    pub async fn pins(&self, conv: &str) -> ApiResult<v1::MessagePage> {
        self.get(&format!("/v1/conversations/{conv}/pins")).await
    }

    pub async fn hide(&self, conv: &str, ids: &[String]) -> ApiResult<v1::Empty> {
        self.send(
            Method::POST,
            &format!("/v1/conversations/{conv}/hide"),
            &v1::HideMessagesRequest {
                message_ids: ids.to_vec(),
            },
        )
        .await
    }

    pub async fn typing(&self, conv: &str) -> ApiResult<v1::Empty> {
        self.bare(Method::POST, &format!("/v1/conversations/{conv}/typing"))
            .await
    }

    pub async fn conversation_settings(
        &self,
        conv: &str,
        muted_until_ms: Option<i64>,
        pinned: Option<bool>,
    ) -> ApiResult<v1::Conversation> {
        self.send(
            Method::PUT,
            &format!("/v1/conversations/{conv}/settings"),
            &v1::ConversationSettings {
                muted_until_ms,
                pinned,
            },
        )
        .await
    }

    pub async fn saved(&self) -> ApiResult<v1::Conversation> {
        self.bare(Method::POST, "/v1/conversations/saved").await
    }

    // ---- Phase 4: search and media ----

    pub async fn search(&self, q: &SearchQuery) -> ApiResult<v1::SearchResult> {
        let mut url = reqwest::Url::parse(&format!("{}/v1/search", self.base))
            .map_err(|_| ApiError::Invalid("invalid server address".into()))?;
        {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in [
                ("q", q.text.as_str()),
                ("conversation", q.conversation_id.as_str()),
                ("from", q.from_user_id.as_str()),
                ("kind", q.kind.as_str()),
                ("cursor", q.cursor.as_str()),
            ] {
                if !v.is_empty() {
                    pairs.append_pair(k, v);
                }
            }
            for (k, v) in [("after_ms", q.after_ms), ("before_ms", q.before_ms)] {
                if v > 0 {
                    pairs.append_pair(k, &v.to_string());
                }
            }
            if q.limit > 0 {
                pairs.append_pair("limit", &q.limit.to_string());
            }
        }
        let path = format!("/v1/search?{}", url.query().unwrap_or(""));
        self.get(&path).await
    }

    /// `kind`: media | file | voice | link; `before` = server_sequence (0 = newest).
    pub async fn media(
        &self,
        conv: &str,
        kind: &str,
        before: i64,
        limit: u32,
    ) -> ApiResult<v1::MessagePage> {
        if !matches!(kind, "media" | "file" | "voice" | "link") {
            return Err(ApiError::Invalid("unknown media kind".into()));
        }
        self.get(&format!(
            "/v1/conversations/{conv}/media?kind={kind}&before={before}&limit={limit}"
        ))
        .await
    }

    pub async fn link_preview(&self, link: &str) -> ApiResult<v1::LinkPreview> {
        let mut url = reqwest::Url::parse(&format!("{}/v1/link-preview", self.base))
            .map_err(|_| ApiError::Invalid("invalid server address".into()))?;
        url.query_pairs_mut().append_pair("url", link);
        self.get(&format!("/v1/link-preview?{}", url.query().unwrap_or("")))
            .await
    }

    /// A small authenticated download (thumbnail, avatar) of at most `max` bytes, saved
    /// atomically to `destination`.
    async fn download_small(
        &self,
        path: &str,
        destination: &std::path::Path,
        max: usize,
    ) -> ApiResult<std::path::PathBuf> {
        let mut request = self.http.get(format!("{}{path}", self.base));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        if !status.is_success() {
            return Err(server_error(status, &bytes));
        }
        if bytes.len() > max {
            return Err(ApiError::Network("download exceeds its limit".into()));
        }
        if let Some(parent) = destination.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(|e| {
                ApiError::Invalid(format!("cannot create the download directory: {e}"))
            })?;
        }
        let temporary = destination.with_extension(format!("part-{}", uuid::Uuid::new_v4()));
        tokio::fs::write(&temporary, &bytes)
            .await
            .map_err(|e| ApiError::Invalid(format!("cannot write the downloaded file: {e}")))?;
        if let Err(e) = tokio::fs::rename(&temporary, destination).await {
            let _ = tokio::fs::remove_file(&temporary).await;
            // Another download of the same immutable file won the race.
            if !destination.is_file() {
                return Err(ApiError::Invalid(format!("cannot save the file: {e}")));
            }
        }
        Ok(destination.to_path_buf())
    }

    /// `GET /v1/attachments/{id}/thumbnail` (feature "thumbnails").
    pub async fn download_thumbnail(
        &self,
        attachment_id: &str,
        destination: &std::path::Path,
    ) -> ApiResult<std::path::PathBuf> {
        turbo_pancake_protocol::validate_id(attachment_id)
            .map_err(|e| ApiError::Invalid(e.to_string()))?;
        self.download_small(
            &format!("/v1/attachments/{attachment_id}/thumbnail"),
            destination,
            2 * 1024 * 1024,
        )
        .await
    }

    // ---- Phase 5: profile and friends ----

    /// `GET /v1/avatars/{hash}?size=` (feature "avatars"); `size` is 64 or 256.
    pub async fn download_avatar(
        &self,
        hash: &str,
        size: u32,
        destination: &std::path::Path,
    ) -> ApiResult<std::path::PathBuf> {
        if !valid_hash(hash) {
            return Err(ApiError::Invalid("malformed avatar hash".into()));
        }
        self.download_small(
            &format!("/v1/avatars/{hash}?size={size}"),
            destination,
            1024 * 1024,
        )
        .await
    }

    /// PUTs a picture file as the body of `path` (avatars).
    async fn put_picture<R: Message + Default>(
        &self,
        path: &str,
        file: &std::path::Path,
    ) -> ApiResult<R> {
        let bytes = tokio::fs::read(file)
            .await
            .map_err(|e| ApiError::Invalid(format!("cannot read the file: {e}")))?;
        if bytes.len() > turbo_pancake_protocol::MAX_AVATAR_BYTES {
            return Err(ApiError::Invalid("picture exceeds 10 MiB".into()));
        }
        let mut req = self
            .http
            .put(format!("{}{path}", self.base))
            .header("content-type", "application/octet-stream")
            .timeout(Duration::from_secs(60))
            .body(bytes);
        if let Some(token) = &self.token {
            req = req.bearer_auth(token);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ApiError::Network(without_url(e)))?;
        if !status.is_success() {
            return Err(server_error(status, &bytes));
        }
        R::decode(bytes).map_err(|_| ApiError::Network("malformed server answer".into()))
    }

    pub async fn set_avatar(&self, file: &std::path::Path) -> ApiResult<v1::User> {
        self.put_picture("/v1/me/avatar", file).await
    }

    pub async fn remove_avatar(&self) -> ApiResult<v1::User> {
        self.bare(Method::DELETE, "/v1/me/avatar").await
    }

    pub async fn set_group_avatar(
        &self,
        conv: &str,
        file: &std::path::Path,
    ) -> ApiResult<v1::Conversation> {
        self.put_picture(&format!("/v1/conversations/{conv}/avatar"), file)
            .await
    }

    pub async fn remove_group_avatar(&self, conv: &str) -> ApiResult<v1::Conversation> {
        self.bare(Method::DELETE, &format!("/v1/conversations/{conv}/avatar"))
            .await
    }

    pub async fn set_status(
        &self,
        presence: v1::UserPresence,
        text: &str,
        expires_at_ms: i64,
    ) -> ApiResult<v1::User> {
        self.send(
            Method::PUT,
            "/v1/me/status",
            &v1::SetStatusRequest {
                presence: presence as i32,
                text: text.into(),
                expires_at_ms,
            },
        )
        .await
    }

    pub async fn set_about(&self, about: &str) -> ApiResult<v1::User> {
        self.send(
            Method::PATCH,
            "/v1/me",
            &v1::UpdateProfileRequest {
                display_name: String::new(),
                about: Some(about.into()),
            },
        )
        .await
    }

    pub async fn privacy(&self) -> ApiResult<v1::PrivacySettings> {
        self.get("/v1/me/privacy").await
    }

    pub async fn set_privacy(&self, last_seen_hidden: bool) -> ApiResult<v1::PrivacySettings> {
        self.send(
            Method::PUT,
            "/v1/me/privacy",
            &v1::PrivacySettings { last_seen_hidden },
        )
        .await
    }

    pub async fn friends(&self) -> ApiResult<v1::UserList> {
        self.get("/v1/friends").await
    }

    pub async fn add_friend(&self, user_id: &str) -> ApiResult<v1::Empty> {
        self.bare(Method::PUT, &format!("/v1/friends/{user_id}"))
            .await
    }

    pub async fn remove_friend(&self, user_id: &str) -> ApiResult<v1::Empty> {
        self.bare(Method::DELETE, &format!("/v1/friends/{user_id}"))
            .await
    }
}

/// Lowercase hex SHA-256 (avatar addresses).
pub fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Shown when the server's certificate is not trusted (wrong or missing `--server-ca`,
/// expired certificate, address not in the certificate). Never silently ignored.
pub const UNTRUSTED_CERTIFICATE: &str = "server certificate is not trusted";

/// Short reason of a connection error; a certificate problem anywhere in the chain of
/// causes becomes [`UNTRUSTED_CERTIFICATE`].
pub fn describe(e: &(dyn std::error::Error + 'static)) -> String {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = cur {
        let text = err.to_string().to_ascii_lowercase();
        if text.contains("certificate") || text.contains("unknownissuer") {
            return UNTRUSTED_CERTIFICATE.into();
        }
        cur = err.source();
    }
    "cannot connect".into()
}

/// reqwest errors print the URL; keep logs and UI free of query strings.
fn without_url(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        describe(&e)
    } else {
        e.without_url().to_string()
    }
}

/// What `/v1/version` says about the server (FEATURES_PLAN 1.10).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerInfo {
    pub version: String,
    pub features: Vec<String>,
}

impl ServerInfo {
    /// Servers before 2.x send no `features`: 1.x has files, 0.1.x nothing optional.
    pub fn from_json(v: &serde_json::Value) -> Self {
        let version = v["server_version"].as_str().unwrap_or("").to_owned();
        let features = match v["features"].as_array() {
            Some(list) => list
                .iter()
                .filter_map(|f| f.as_str().map(str::to_owned))
                .collect(),
            None if version
                .split('.')
                .next()
                .and_then(|m| m.parse::<u32>().ok())
                >= Some(1) =>
            {
                vec!["attachments".into()]
            }
            None => Vec::new(),
        };
        Self { version, features }
    }

    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

#[cfg(test)]
mod server_info_tests {
    use super::ServerInfo;

    #[test]
    fn features_of_old_and_new_servers() {
        let info = |j: &str| ServerInfo::from_json(&serde_json::from_str(j).unwrap());
        let old = info(r#"{"server_version":"0.1.4","messenger":true}"#);
        assert!(old.features.is_empty());
        let v1 = info(r#"{"server_version":"1.0.0","messenger":true}"#);
        assert!(v1.has("attachments") && !v1.has("leave_group"));
        let new = info(r#"{"server_version":"2.0.0","features":["leave_group"]}"#);
        assert!(new.has("leave_group") && !new.has("attachments"));
    }
}
