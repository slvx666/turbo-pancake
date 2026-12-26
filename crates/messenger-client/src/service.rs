//! The messenger worker thread: owns the sync engine, its own signed-in WebSocket for
//! events, reconnects with backoff, and turns UI commands into API calls. The UI never
//! waits on it: commands go in through a channel, views come back through a callback.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use turbo_pancake_protocol::{self as proto, v1};
use v1::client_envelope::Body as C;
use v1::server_envelope::Body as S;

use crate::api::SearchQuery;
use crate::api::{Api, ApiError};
use crate::cache::Cache;
use crate::engine::{Changes, ConversationView, Engine, Error, MessageView, PinView, SearchHit};

#[derive(Clone, Debug)]
pub struct ServiceConfig {
    /// `http://host:port` of the app-server.
    pub server: String,
    pub device_name: String,
    pub client_version: String,
    /// Directory for the SQLite caches (`None` = in memory only).
    pub cache_dir: Option<PathBuf>,
    /// Messages per conversation sent to the UI.
    pub view_limit: u32,
    /// Certificate trust for `https://` servers (`None` = the public web PKI).
    pub tls: Option<crate::api::TlsConfig>,
}

impl ServiceConfig {
    fn tls(&self) -> crate::api::TlsConfig {
        self.tls.clone().unwrap_or_else(crate::api::web_pki)
    }

    fn api(&self) -> Api {
        Api::with_tls(&self.server, self.tls())
    }
}

#[derive(Debug, Clone)]
pub enum Command {
    Register {
        username: String,
        password: String,
        display_name: String,
    },
    Login {
        username: String,
        password: String,
    },
    /// Continue a stored session; works offline from the cache until the server answers.
    Resume {
        token: String,
        user: v1::User,
    },
    Logout,
    StartCall {
        conversation_id: String,
    },
    JoinCall {
        call_id: String,
    },
    LeaveCall {
        call_id: String,
        participation_id: String,
    },
    DeclineCall {
        call_id: String,
    },
    /// 2.x phase 3: our voice state in the call (muted, deafened, sharing), feature
    /// "voice_state". Fire and forget: the next change sends the whole state again.
    SetVoiceState {
        call_id: String,
        participation_id: String,
        muted: bool,
        deafened: bool,
        sharing: bool,
        /// 2.x phase 3.5 (feature "camera").
        camera: bool,
    },
    /// A private connection test (feature "echo_test"); answered by `Update::EchoReady`.
    StartEchoTest,
    /// "Now playing" ("" clears it), feature "activity". Fire and forget.
    SetActivity {
        text: String,
    },
    /// Find a user by exact username and open the direct conversation with them.
    StartDirect {
        username: String,
    },
    CreateGroup {
        title: String,
        usernames: Vec<String>,
    },
    RenameGroup {
        conversation_id: String,
        title: String,
    },
    AddGroupMember {
        conversation_id: String,
        username: String,
    },
    RemoveGroupMember {
        conversation_id: String,
        user_id: String,
    },
    LeaveGroup {
        conversation_id: String,
    },
    /// Clears the history for this user; `hide` also removes the chat from the list
    /// until something new arrives ("delete chat").
    ClearHistory {
        conversation_id: String,
        hide: bool,
    },
    /// The conversation on screen (`None` = none): its messages are marked read.
    Open {
        conversation_id: Option<String>,
    },
    Send {
        conversation_id: String,
        body: String,
        reply_to_id: String,
    },
    /// A sticker from the app's pack, by id.
    SendSticker {
        conversation_id: String,
        sticker: String,
        reply_to_id: String,
    },
    SendFile {
        conversation_id: String,
        path: PathBuf,
        body: String,
        reply_to_id: String,
    },
    LoadOlder {
        conversation_id: String,
    },
    FetchAttachment {
        attachment: v1::Attachment,
        save_as: Option<PathBuf>,
    },
    Edit {
        conversation_id: String,
        message_id: String,
        body: String,
    },
    Delete {
        conversation_id: String,
        message_id: String,
    },
    Retry {
        nonce: String,
    },
    Discard {
        nonce: String,
    },
    SaveDraft {
        conversation_id: String,
        body: String,
        reply_to_id: String,
    },
    Block {
        user_id: String,
        blocked: bool,
    },
    // ---- Account settings (FEATURES_PLAN 1.5) ----
    /// Load the account page: sessions and blocked users (answered by `Account`).
    LoadAccount,
    SetDisplayName {
        display_name: String,
    },
    /// Other devices are signed out by the server; this one gets a new token
    /// (`SignedIn` again, so it is stored).
    ChangePassword {
        old_password: String,
        new_password: String,
    },
    RevokeSession {
        session_id: String,
    },
    RevokeOtherSessions,
    // ---- 2.x phase 2: messaging ----
    React {
        conversation_id: String,
        message_id: String,
        emoji: String,
        remove: bool,
    },
    Pin {
        conversation_id: String,
        message_id: String,
        pinned: bool,
    },
    /// Answered by `Pins`.
    LoadPins {
        conversation_id: String,
    },
    /// "Delete for me".
    Hide {
        conversation_id: String,
        message_ids: Vec<String>,
    },
    /// The user is typing in this conversation (sent at most every 4 s).
    Typing {
        conversation_id: String,
    },
    /// `muted_until_ms`: `Some(0)` unmutes, `Some(-1)` for ever; `None` = unchanged.
    ChatSettings {
        conversation_id: String,
        muted_until_ms: Option<i64>,
        pinned: Option<bool>,
    },
    /// Opens "Saved messages" (answered by `Opened`).
    OpenSaved,
    /// Forwards one message to each of these conversations (files are not uploaded
    /// again).
    Forward {
        message_id: String,
        conversation_ids: Vec<String>,
    },
    /// Forwards one message to "Saved messages" (created on first use).
    ForwardToSaved {
        message_id: String,
    },
    // ---- 2.x phase 4: search and media ----
    /// Up to 10 files as one message (album).
    SendFiles {
        conversation_id: String,
        paths: Vec<PathBuf>,
        body: String,
        reply_to_id: String,
    },
    /// A recorded voice message (Ogg Opus) with its waveform (0..=255, ≤ 100 bars).
    SendVoice {
        conversation_id: String,
        path: PathBuf,
        duration_ms: u32,
        waveform: Vec<u8>,
    },
    /// Answered by `SearchResults`.
    Search {
        query: SearchQuery,
    },
    /// kind: media | file | voice | link; `before` = server_sequence (0 = newest).
    /// Answered by `Media`.
    LoadMedia {
        conversation_id: String,
        kind: String,
        before: i64,
    },
    /// Answered by `LinkPreview`.
    LinkPreview {
        url: String,
    },
    /// Answered by `ThumbnailReady`.
    FetchThumbnail {
        attachment_id: String,
    },
    // ---- 2.x phase 5: profile and friends ----
    /// Answered by `AvatarReady` (from the disk cache when it has this hash).
    FetchAvatar {
        hash: String,
        size: u32,
    },
    /// A picture file as this user's avatar (`None` removes it).
    SetAvatar {
        path: Option<PathBuf>,
    },
    SetGroupAvatar {
        conversation_id: String,
        path: Option<PathBuf>,
    },
    SetStatus {
        presence: v1::UserPresence,
        text: String,
        expires_at_ms: i64,
    },
    SetAbout {
        about: String,
    },
    SetLastSeenHidden {
        hidden: bool,
    },
    /// Answered by `Friends`.
    LoadFriends,
    AddFriend {
        username: String,
    },
    RemoveFriend {
        user_id: String,
    },
    // ---- 2.x phase 6 ----
    /// Every cached message of a conversation, for the history export (answered by
    /// `Export`; works offline).
    ExportHistory {
        conversation_id: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    SignedOut,
    /// Signed in, connecting (first connect or after a drop); data comes from the cache.
    Connecting,
    Online,
    /// Lost the server; next attempt in this many milliseconds.
    Reconnecting {
        retry_in_ms: u64,
    },
}

#[derive(Debug, Clone)]
pub enum Update {
    Calls(Vec<v1::ConversationCall>),
    CallEvent(v1::ConversationCall),
    /// The media Session consumes the token directly; never pass it to UI models/logs.
    CallReady {
        participation: v1::CallParticipation,
        token: String,
    },
    /// The connection test may start its media (same rules for the token).
    EchoReady {
        participation: v1::CallParticipation,
        token: String,
    },
    Status(Status),
    /// Store the token (Credential Manager) and the user for `Resume`.
    SignedIn {
        user: v1::User,
        token: String,
    },
    /// Forget the stored token.
    SignedOut {
        reason: String,
    },
    Conversations(Vec<ConversationView>),
    Messages {
        conversation_id: String,
        messages: Vec<MessageView>,
    },
    /// `StartDirect` found the user: show this conversation.
    Opened {
        conversation_id: String,
    },
    /// Membership was removed: clear the open chat, including its composer.
    Closed {
        conversation_id: String,
    },
    /// A command failed (shown to the user; never contains secrets).
    Error(String),
    History {
        conversation_id: String,
        has_more: bool,
    },
    AttachmentReady {
        id: String,
        path: PathBuf,
    },
    Downloaded {
        id: String,
        path: PathBuf,
        image: bool,
    },
    /// What the server can do (after every connect).
    Server(crate::api::ServerInfo),
    /// The account page: active sessions (this one marked) and blocked users.
    Account {
        sessions: Vec<v1::SessionInfo>,
        blocked: Vec<v1::User>,
    },
    /// An account setting was saved (shown as a short confirmation).
    Saved(String),
    /// A live new message from someone else (not from this account, not an edit or a
    /// deletion, not loaded by a resync): the cue for notifications and sounds. Sent
    /// after the views it changed.
    Incoming(IncomingMessage),
    // ---- 2.x ----
    Pins {
        conversation_id: String,
        pins: Vec<PinView>,
    },
    SearchResults {
        query: SearchQuery,
        hits: Vec<SearchHit>,
        next_cursor: String,
        /// Found in the local cache (the server could not be asked).
        offline: bool,
    },
    Media {
        conversation_id: String,
        kind: String,
        messages: Vec<v1::ChatMessage>,
        has_more: bool,
    },
    LinkPreview {
        url: String,
        preview: Option<v1::LinkPreview>,
    },
    ThumbnailReady {
        id: String,
        path: PathBuf,
    },
    AvatarReady {
        hash: String,
        size: u32,
        path: PathBuf,
    },
    Friends(Vec<v1::User>),
    /// "Last seen" privacy of this user (after `SetLastSeenHidden` and every connect).
    Privacy {
        last_seen_hidden: bool,
    },
    /// The cached history of a conversation, oldest first (`ExportHistory`).
    Export {
        conversation_id: String,
        messages: Vec<MessageView>,
    },
    /// Transient failure of `SetVoiceState`: the UI clears its optimistic cache and retries.
    VoiceStateFailed {
        call_id: String,
        muted: bool,
        deafened: bool,
        sharing: bool,
        camera: bool,
    },
}

/// See [`Update::Incoming`].
#[derive(Clone, Debug, PartialEq)]
pub struct IncomingMessage {
    pub conversation_id: String,
    pub message_id: String,
    pub author_name: String,
    pub body: String,
}

pub struct Service {
    tx: mpsc::UnboundedSender<Command>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Service {
    pub fn start(cfg: ServiceConfig, on_update: impl Fn(Update) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("messenger".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("messenger runtime");
                rt.block_on(Worker::new(cfg, Box::new(on_update)).run(rx, stop_rx));
            })
            .expect("messenger thread");
        Self {
            tx,
            stop: Some(stop_tx),
            thread: Some(thread),
        }
    }

    /// Never blocks.
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

const MIN_BACKOFF: Duration = Duration::from_millis(500);
const MAX_BACKOFF: Duration = Duration::from_secs(5);

struct Worker {
    cfg: ServiceConfig,
    out: Box<dyn Fn(Update) + Send>,
    engine: Option<Engine>,
    ws: Option<Ws>,
    heartbeat: Duration,
    next_ping: Instant,
    next_connect: Instant,
    backoff: Duration,
    history_limits: HashMap<String, u32>,
    fetching: HashSet<String>,
}

impl Worker {
    fn new(cfg: ServiceConfig, out: Box<dyn Fn(Update) + Send>) -> Self {
        Self {
            cfg,
            out,
            engine: None,
            ws: None,
            heartbeat: Duration::from_secs(10),
            next_ping: Instant::now(),
            next_connect: Instant::now(),
            backoff: MIN_BACKOFF,
            history_limits: HashMap::new(),
            fetching: HashSet::new(),
        }
    }

    async fn run(
        mut self,
        mut rx: mpsc::UnboundedReceiver<Command>,
        mut stop: tokio::sync::oneshot::Receiver<()>,
    ) {
        (self.out)(Update::Status(Status::SignedOut));
        loop {
            if self.engine.is_some() && self.ws.is_none() && Instant::now() >= self.next_connect {
                self.connect().await;
            }
            let mut wake = if self.ws.is_some() {
                self.next_ping
            } else if self.engine.is_some() {
                self.next_connect
            } else {
                Instant::now() + Duration::from_secs(3600)
            };
            // "Typing…" goes away on time even when nothing else happens.
            if let Some(t) = self.engine.as_ref().and_then(Engine::next_typing_expiry) {
                wake = wake.min(Instant::from_std(t));
            }
            let ws = &mut self.ws;
            let frame = async {
                match ws {
                    Some(ws) => ws.next().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = &mut stop => break,
                cmd = rx.recv() => match cmd {
                    Some(c) => self.command(c).await,
                    None => break,
                },
                f = frame => self.frame(f).await,
                _ = tokio::time::sleep_until(wake) => {
                    if let Some(e) = self.engine.as_mut() {
                        let ch = e.expire_typing();
                        if !ch.is_empty() {
                            self.push(&ch);
                        }
                    }
                    if self.ws.is_some() && Instant::now() >= self.next_ping {
                        self.ping().await;
                    }
                }
            }
        }
        if let Some(mut ws) = self.ws.take() {
            let _ = ws.close(None).await;
        }
    }

    fn emit(&self, u: Update) {
        (self.out)(u);
    }

    fn error(&self, e: &Error) {
        self.emit(Update::Error(e.to_string()));
    }

    /// Sends the views that `ch` touched.
    fn push(&self, ch: &Changes) {
        let Some(engine) = &self.engine else { return };
        if ch.calls {
            self.emit(Update::Calls(engine.calls.clone()));
        }
        if ch.friends {
            match engine.friends() {
                Ok(f) => self.emit(Update::Friends(f)),
                Err(e) => self.error(&e),
            }
        }
        if let Some(id) = &ch.closed {
            self.emit(Update::Closed {
                conversation_id: id.clone(),
            });
        }
        // Also invalidate previously displayed histories for removed conversations.
        for id in &ch.conversations {
            if matches!(engine.cache.conversation(id), Ok(None)) {
                self.emit(Update::Messages {
                    conversation_id: id.clone(),
                    messages: Vec::new(),
                });
            }
        }
        if ch.list {
            match engine.conversation_views() {
                Ok(v) => self.emit(Update::Conversations(v)),
                Err(e) => self.error(&e),
            }
        }
        if let Some(open) = engine.open_conversation()
            && (ch.conversations.contains(open) || ch.list)
        {
            self.push_messages(open);
        }
    }

    fn push_messages(&self, conv: &str) {
        let Some(engine) = &self.engine else { return };
        let limit = self
            .history_limits
            .get(conv)
            .copied()
            .unwrap_or(self.cfg.view_limit);
        match engine.message_views(conv, limit) {
            Ok(messages) => self.emit(Update::Messages {
                conversation_id: conv.to_owned(),
                messages,
            }),
            Err(e) => self.error(&e),
        }
    }

    /// Handles the outcome of engine work: pushes views, or signs out on a dead session.
    fn settle(&mut self, r: Result<Changes, Error>) -> bool {
        match r {
            Ok(ch) if ch.signed_out => {
                self.sign_out("this session was ended on another device", true);
                false
            }
            Ok(ch) => {
                self.push(&ch);
                true
            }
            Err(e) if e.is_unauthenticated() => {
                self.sign_out("session ended, sign in again", true);
                false
            }
            // Offline: the operation stays queued; the status line says why.
            Err(Error::Api(ApiError::Network(_))) => true,
            Err(e) => {
                self.error(&e);
                true
            }
        }
    }

    async fn load_older(&mut self, conv: &str) -> Result<(Changes, bool), Error> {
        let engine = self
            .engine
            .as_mut()
            .ok_or_else(|| Error::Invalid("sign in first".into()))?;
        let limit = self
            .history_limits
            .get(conv)
            .copied()
            .unwrap_or(self.cfg.view_limit);
        let before = engine
            .cache
            .messages(conv, None, limit)?
            .first()
            .map(|m| m.server_sequence);
        let Some(before) = before else {
            return Ok((Changes::default(), false));
        };
        let page = engine.api.history(conv, before, 50).await?;
        let loaded = page.messages.len() as u32;
        for m in &page.messages {
            engine.cache.apply_message(m)?;
        }
        *self
            .history_limits
            .entry(conv.into())
            .or_insert(self.cfg.view_limit) += loaded;
        let mut changes = Changes::default();
        if loaded > 0 {
            changes.list = true;
            changes.conversations.insert(conv.into());
        }
        Ok((changes, page.has_more))
    }

    fn attachment_dir(&self, user_id: &str) -> PathBuf {
        self.cfg
            .cache_dir
            .as_ref()
            .map(|p| p.join(server_key(&self.cfg.server)).join(user_id))
            .unwrap_or_else(|| std::env::temp_dir().join("turbo-pancake-files"))
            .join("attachments")
    }

    async fn fetch_attachment(&mut self, attachment: v1::Attachment, save_as: Option<PathBuf>) {
        if !self.fetching.insert(attachment.attachment_id.clone()) {
            return;
        }
        let result = match self.engine.as_ref() {
            Some(engine) => {
                let path = save_as.clone().unwrap_or_else(|| {
                    self.attachment_dir(&engine.me.user_id)
                        .join(&attachment.attachment_id)
                });
                engine.api.download_attachment(&attachment, &path).await
            }
            None => Err(ApiError::Invalid("sign in first".into())),
        };
        match result {
            Ok(path) if save_as.is_some() => self.emit(Update::Downloaded {
                id: attachment.attachment_id.clone(),
                path,
                image: attachment.image,
            }),
            Ok(path) => self.emit(Update::AttachmentReady {
                id: attachment.attachment_id.clone(),
                path,
            }),
            Err(e) => self.emit(Update::Error(format!("file transfer failed: {e}"))),
        }
        self.fetching.remove(&attachment.attachment_id);
    }

    fn open_cache(&self, user_id: &str) -> Cache {
        let Some(dir) = &self.cfg.cache_dir else {
            return Cache::in_memory().expect("in-memory cache");
        };
        let path = dir
            .join(server_key(&self.cfg.server))
            .join(format!("{user_id}.sqlite3"));
        match Cache::open(&path) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(error = %e, "cache unavailable, using memory");
                self.emit(Update::Error(format!("local cache unavailable: {e}")));
                Cache::in_memory().expect("in-memory cache")
            }
        }
    }

    fn signed_in(&mut self, auth: v1::AuthResponse) {
        let user = auth.user.clone().unwrap_or_default();
        let mut api = self.cfg.api();
        api.set_token(Some(auth.token.clone()));
        let cache = self.open_cache(&user.user_id);
        self.engine = Some(Engine::new(api, cache, user.clone()));
        self.emit(Update::SignedIn {
            user,
            token: auth.token,
        });
        self.push(&Changes {
            list: true,
            ..Default::default()
        });
        self.next_connect = Instant::now();
        self.backoff = MIN_BACKOFF;
        self.emit(Update::Status(Status::Connecting));
    }

    /// Ends the signed-in state. `wipe` deletes the local cache (logout, revoked session:
    /// the history must not stay readable on this computer).
    fn sign_out(&mut self, reason: &str, wipe: bool) {
        self.ws = None;
        self.history_limits.clear();
        self.fetching.clear();
        if let Some(engine) = self.engine.take() {
            let files = self.attachment_dir(&engine.me.user_id);
            let path = engine.cache.path().map(|p| p.to_owned());
            drop(engine);
            if wipe {
                let _ = std::fs::remove_dir_all(files);
            }
            if let (true, Some(p)) = (wipe, path) {
                for ext in ["sqlite3", "sqlite3-wal", "sqlite3-shm"] {
                    let _ = std::fs::remove_file(p.with_extension(ext));
                }
            }
        }
        self.emit(Update::SignedOut {
            reason: reason.to_owned(),
        });
        self.emit(Update::Status(Status::SignedOut));
    }

    async fn command(&mut self, cmd: Command) {
        let device = self.cfg.device_name.clone();
        match cmd {
            Command::Register {
                username,
                password,
                display_name,
            } => {
                let api = self.cfg.api();
                let r = api
                    .register(&v1::RegisterRequest {
                        username,
                        password,
                        display_name,
                        device_name: device,
                    })
                    .await;
                match r {
                    Ok(auth) => self.signed_in(auth),
                    Err(e) => self.emit(Update::Error(e.to_string())),
                }
            }
            Command::Login { username, password } => {
                let api = self.cfg.api();
                let r = api
                    .login(&v1::LoginRequest {
                        username,
                        password,
                        device_name: device,
                    })
                    .await;
                match r {
                    Ok(auth) => self.signed_in(auth),
                    Err(e) => self.emit(Update::Error(e.to_string())),
                }
            }
            Command::Resume { token, user } => {
                let mut api = self.cfg.api();
                api.set_token(Some(token.clone()));
                match api.me().await {
                    Ok(me) => self.signed_in(v1::AuthResponse {
                        token,
                        user: Some(me),
                        ..Default::default()
                    }),
                    Err(e) if e.is_unauthenticated() => {
                        self.emit(Update::SignedOut {
                            reason: "session ended, sign in again".into(),
                        });
                    }
                    // Offline start: show the cache, keep trying to connect.
                    Err(_) => self.signed_in(v1::AuthResponse {
                        token,
                        user: Some(user),
                        ..Default::default()
                    }),
                }
            }
            Command::Logout => {
                if let Some(engine) = &self.engine {
                    let _ = engine.api.logout().await;
                }
                self.sign_out("signed out", true);
            }
            Command::SetVoiceState {
                call_id,
                participation_id,
                muted,
                deafened,
                sharing,
                camera,
            } => match &self.engine {
                Some(engine) => {
                    if let Err(e) = engine
                        .api
                        .set_voice_state(
                            &call_id,
                            &participation_id,
                            muted,
                            deafened,
                            sharing,
                            camera,
                        )
                        .await
                        && e.is_transient()
                    {
                        self.emit(Update::VoiceStateFailed {
                            call_id,
                            muted,
                            deafened,
                            sharing,
                            camera,
                        });
                    }
                }
                None => {
                    self.emit(Update::VoiceStateFailed {
                        call_id,
                        muted,
                        deafened,
                        sharing,
                        camera,
                    });
                }
            },
            Command::SetActivity { text } => {
                if let Some(engine) = &self.engine {
                    let _ = engine.api.set_activity(&text).await;
                }
            }
            Command::StartEchoTest => {
                let Some(engine) = self.engine.as_ref() else {
                    self.emit(Update::Error("sign in first".into()));
                    return;
                };
                let token = engine.api.token().unwrap_or_default().to_owned();
                match engine.api.echo_test().await {
                    Ok(participation) => self.emit(Update::EchoReady {
                        participation,
                        token,
                    }),
                    Err(e) => self.emit(Update::Error(e.to_string())),
                }
            }
            cmd @ (Command::StartCall { .. }
            | Command::JoinCall { .. }
            | Command::LeaveCall { .. }
            | Command::DeclineCall { .. }) => {
                let Some(engine) = self.engine.as_mut() else {
                    self.emit(Update::Error("sign in first".into()));
                    return;
                };
                let ready = match cmd {
                    Command::StartCall { conversation_id } => {
                        engine.api.create_call(&conversation_id).await.map(Some)
                    }
                    Command::JoinCall { call_id } => engine.api.join_call(&call_id).await.map(Some),
                    Command::LeaveCall {
                        call_id,
                        participation_id,
                    } => engine
                        .api
                        .leave_call(&call_id, &participation_id)
                        .await
                        .map(|_| None),
                    Command::DeclineCall { call_id } => {
                        engine.api.decline_call(&call_id).await.map(|_| None)
                    }
                    _ => unreachable!(),
                };
                let token = engine.api.token().unwrap_or_default().to_owned();
                match ready {
                    Ok(Some(participation)) => self.emit(Update::CallReady {
                        participation,
                        token,
                    }),
                    Ok(None) => {}
                    Err(e) => {
                        self.settle(Err(e.into()));
                        return;
                    }
                }
                let r = self.engine.as_mut().unwrap().refresh_calls().await;
                self.settle(r);
            }
            Command::LoadOlder { conversation_id } => {
                match self.load_older(&conversation_id).await {
                    Ok((changes, has_more)) => {
                        self.emit(Update::History {
                            conversation_id,
                            has_more,
                        });
                        self.settle(Ok(changes));
                    }
                    Err(e) => {
                        self.settle(Err(e));
                    }
                }
            }
            Command::FetchAttachment {
                attachment,
                save_as,
            } => {
                self.fetch_attachment(attachment, save_as).await;
            }
            cmd @ (Command::LoadAccount
            | Command::SetDisplayName { .. }
            | Command::ChangePassword { .. }
            | Command::RevokeSession { .. }
            | Command::RevokeOtherSessions) => self.account(cmd).await,
            cmd @ (Command::LoadPins { .. }
            | Command::Search { .. }
            | Command::LoadMedia { .. }
            | Command::LinkPreview { .. }
            | Command::FetchThumbnail { .. }
            | Command::FetchAvatar { .. }
            | Command::SetAvatar { .. }
            | Command::SetStatus { .. }
            | Command::SetAbout { .. }
            | Command::SetLastSeenHidden { .. }
            | Command::ExportHistory { .. }
            | Command::Typing { .. }) => self.queries(cmd).await,
            other => {
                let flush = self.ws.is_some();
                let Some(engine) = self.engine.as_mut() else {
                    self.emit(Update::Error("sign in first".into()));
                    return;
                };
                let r = Self::engine_command(engine, other, flush).await;
                if let Ok((Some(conv), _)) = &r {
                    self.emit(Update::Opened {
                        conversation_id: conv.clone(),
                    });
                }
                self.settle(r.map(|(_, ch)| ch));
            }
        }
    }

    /// Commands of a signed-in user; returns a conversation to show, if any.
    async fn engine_command(
        engine: &mut Engine,
        cmd: Command,
        flush: bool,
    ) -> Result<(Option<String>, Changes), Error> {
        let mut ch = Changes::default();
        let conv_changed = |id: &str| Changes {
            list: true,
            conversations: [id.to_owned()].into(),
            ..Default::default()
        };
        match cmd {
            Command::StartDirect { username } => {
                let (id, c) = engine
                    .start_direct(username.trim().trim_start_matches('@'))
                    .await?;
                ch.merge(c);
                ch.merge(engine.open(Some(&id)).await?);
                ch.merge(conv_changed(&id));
                return Ok((Some(id), ch));
            }
            Command::CreateGroup { title, usernames } => {
                let usernames: Vec<_> = usernames
                    .iter()
                    .map(|u| u.trim().trim_start_matches('@').to_owned())
                    .collect();
                let (id, c) = engine.create_group(&title, &usernames).await?;
                ch.merge(c);
                ch.merge(engine.open(Some(&id)).await?);
                ch.merge(conv_changed(&id));
                return Ok((Some(id), ch));
            }
            Command::RenameGroup {
                conversation_id,
                title,
            } => {
                ch.merge(engine.rename_group(&conversation_id, &title).await?);
            }
            Command::AddGroupMember {
                conversation_id,
                username,
            } => {
                ch.merge(
                    engine
                        .add_group_member(&conversation_id, username.trim().trim_start_matches('@'))
                        .await?,
                );
            }
            Command::RemoveGroupMember {
                conversation_id,
                user_id,
            } => {
                ch.merge(
                    engine
                        .remove_group_member(&conversation_id, &user_id)
                        .await?,
                );
            }
            Command::LeaveGroup { conversation_id } => {
                ch.merge(engine.leave_group(&conversation_id).await?);
            }
            Command::ClearHistory {
                conversation_id,
                hide,
            } => {
                ch.merge(engine.clear_history(&conversation_id, hide).await?);
            }
            Command::Open { conversation_id } => {
                ch.merge(
                    engine
                        .open(conversation_id.as_deref())
                        .await
                        .unwrap_or_default(),
                );
                if let Some(id) = conversation_id {
                    ch.merge(conv_changed(&id));
                }
            }
            Command::Send {
                conversation_id,
                body,
                reply_to_id,
            } => {
                engine.queue_send(&conversation_id, &body, &reply_to_id)?;
                ch.merge(conv_changed(&conversation_id));
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::SendSticker {
                conversation_id,
                sticker,
                reply_to_id,
            } => {
                engine.queue_sticker(&conversation_id, &sticker, &reply_to_id)?;
                ch.merge(conv_changed(&conversation_id));
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::SendFile {
                conversation_id,
                path,
                body,
                reply_to_id,
            } => {
                engine.queue_file(&conversation_id, &body, &reply_to_id, &path)?;
                ch.merge(conv_changed(&conversation_id));
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::Edit {
                conversation_id,
                message_id,
                body,
            } => {
                engine.queue_edit(&conversation_id, &message_id, &body)?;
                ch.merge(conv_changed(&conversation_id));
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::Delete {
                conversation_id,
                message_id,
            } => {
                engine.queue_delete(&conversation_id, &message_id)?;
                ch.merge(conv_changed(&conversation_id));
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::Retry { nonce } => {
                engine.retry(&nonce)?;
                ch.list = true;
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::Discard { nonce } => {
                engine.discard(&nonce)?;
                ch.list = true;
            }
            Command::SaveDraft {
                conversation_id,
                body,
                reply_to_id,
            } => {
                engine.save_draft(&conversation_id, &body, &reply_to_id)?;
                // A prior Open/receipt snapshot may still be queued for the UI.
                // Publish the saved value after it so returning from a call cannot
                // restore the old composer text.
                ch.list = true;
            }
            Command::Block { user_id, blocked } => {
                ch.merge(engine.set_blocked(&user_id, blocked).await?);
            }
            Command::React {
                conversation_id,
                message_id,
                emoji,
                remove,
            } => {
                ch.merge(
                    engine
                        .react(&conversation_id, &message_id, &emoji, remove)
                        .await?,
                );
            }
            Command::Pin {
                conversation_id,
                message_id,
                pinned,
            } => {
                ch.merge(engine.pin(&conversation_id, &message_id, pinned).await?);
            }
            Command::Hide {
                conversation_id,
                message_ids,
            } => {
                ch.merge(engine.hide(&conversation_id, &message_ids).await?);
            }
            Command::ChatSettings {
                conversation_id,
                muted_until_ms,
                pinned,
            } => {
                ch.merge(
                    engine
                        .chat_settings(&conversation_id, muted_until_ms, pinned)
                        .await?,
                );
            }
            Command::OpenSaved => {
                let (id, c) = engine.open_saved().await?;
                ch.merge(c);
                ch.merge(engine.open(Some(&id)).await?);
                ch.merge(conv_changed(&id));
                return Ok((Some(id), ch));
            }
            Command::Forward {
                message_id,
                conversation_ids,
            } => {
                for conv in &conversation_ids {
                    engine.queue_forward(conv, &message_id)?;
                    ch.merge(conv_changed(conv));
                }
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::ForwardToSaved { message_id } => {
                let (saved, c) = engine.open_saved().await?;
                ch.merge(c);
                engine.queue_forward(&saved, &message_id)?;
                ch.merge(conv_changed(&saved));
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::SendFiles {
                conversation_id,
                paths,
                body,
                reply_to_id,
            } => {
                engine.queue_files(&conversation_id, &body, &reply_to_id, &paths, None)?;
                ch.merge(conv_changed(&conversation_id));
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::SendVoice {
                conversation_id,
                path,
                duration_ms,
                waveform,
            } => {
                engine.queue_files(
                    &conversation_id,
                    "",
                    "",
                    &[path],
                    Some((duration_ms, waveform)),
                )?;
                ch.merge(conv_changed(&conversation_id));
                if flush {
                    ch.merge(engine.flush_pending().await?);
                }
            }
            Command::SetGroupAvatar {
                conversation_id,
                path,
            } => {
                ch.merge(
                    engine
                        .set_group_avatar(&conversation_id, path.as_deref())
                        .await?,
                );
            }
            Command::LoadFriends => {
                ch.merge(engine.refresh_friends().await?);
            }
            Command::AddFriend { username } => {
                ch.merge(
                    engine
                        .add_friend(username.trim().trim_start_matches('@'))
                        .await?,
                );
            }
            Command::RemoveFriend { user_id } => {
                ch.merge(engine.remove_friend(&user_id).await?);
            }
            Command::Register { .. }
            | Command::Login { .. }
            | Command::Resume { .. }
            | Command::Logout => {}
            Command::StartCall { .. }
            | Command::JoinCall { .. }
            | Command::LeaveCall { .. }
            | Command::DeclineCall { .. }
            | Command::SetVoiceState { .. }
            | Command::StartEchoTest
            | Command::SetActivity { .. }
            | Command::LoadOlder { .. }
            | Command::FetchAttachment { .. }
            | Command::LoadAccount
            | Command::SetDisplayName { .. }
            | Command::ChangePassword { .. }
            | Command::RevokeSession { .. }
            | Command::RevokeOtherSessions
            | Command::LoadPins { .. }
            | Command::Search { .. }
            | Command::LoadMedia { .. }
            | Command::LinkPreview { .. }
            | Command::FetchThumbnail { .. }
            | Command::FetchAvatar { .. }
            | Command::SetAvatar { .. }
            | Command::SetStatus { .. }
            | Command::SetAbout { .. }
            | Command::SetLastSeenHidden { .. }
            | Command::ExportHistory { .. }
            | Command::Typing { .. } => unreachable!("handled by worker"),
        }
        Ok((None, ch))
    }

    /// Directory of the files kept for this user (attachments, thumbnails, avatars).
    fn files_dir(&self, user_id: &str, what: &str) -> PathBuf {
        self.attachment_dir(user_id)
            .parent()
            .map(|p| p.join(what))
            .unwrap_or_else(|| std::env::temp_dir().join("turbo-pancake-files").join(what))
    }

    /// 2.x commands answered with data (or changing this user's profile).
    async fn queries(&mut self, cmd: Command) {
        let Some(engine) = self.engine.as_mut() else {
            self.emit(Update::Error("sign in first".into()));
            return;
        };
        let me_id = engine.me.user_id.clone();
        let result: Result<Option<Update>, Error> = match cmd {
            Command::LoadPins { conversation_id } => {
                engine.pins(&conversation_id).await.map(|pins| {
                    Some(Update::Pins {
                        conversation_id,
                        pins,
                    })
                })
            }
            Command::Search { query } => {
                engine
                    .search(&query)
                    .await
                    .map(|(hits, next_cursor, offline)| {
                        Some(Update::SearchResults {
                            query,
                            hits,
                            next_cursor,
                            offline,
                        })
                    })
            }
            Command::LoadMedia {
                conversation_id,
                kind,
                before,
            } => engine
                .media(&conversation_id, &kind, before)
                .await
                .map(|(messages, has_more)| {
                    Some(Update::Media {
                        conversation_id,
                        kind,
                        messages,
                        has_more,
                    })
                }),
            Command::LinkPreview { url } => engine
                .link_preview(&url)
                .await
                .map(|preview| Some(Update::LinkPreview { url, preview })),
            Command::Typing { conversation_id } => {
                engine.typing(&conversation_id).await.map(|_| None)
            }
            Command::ExportHistory { conversation_id } => engine
                .message_views(&conversation_id, 1_000_000)
                .map(|messages| {
                    Some(Update::Export {
                        conversation_id,
                        messages,
                    })
                }),
            Command::FetchThumbnail { attachment_id } => {
                let path = self
                    .files_dir(&me_id, "thumbnails")
                    .join(format!("{attachment_id}.jpg"));
                let engine = self.engine.as_ref().unwrap();
                if path.is_file() {
                    Ok(Some(Update::ThumbnailReady {
                        id: attachment_id,
                        path,
                    }))
                } else {
                    engine
                        .api
                        .download_thumbnail(&attachment_id, &path)
                        .await
                        .map(|path| {
                            Some(Update::ThumbnailReady {
                                id: attachment_id,
                                path,
                            })
                        })
                        .map_err(Error::from)
                }
            }
            Command::FetchAvatar { hash, size } => {
                let size = if size <= proto::AVATAR_SMALL {
                    proto::AVATAR_SMALL
                } else {
                    proto::AVATAR_LARGE
                };
                // Avatars are immutable by hash: a cached file is always right.
                let path = self
                    .files_dir(&me_id, "avatars")
                    .join(format!("{hash}-{size}.jpg"));
                let engine = self.engine.as_ref().unwrap();
                if !crate::api::valid_hash(&hash) {
                    Err(Error::Invalid("malformed avatar hash".into()))
                } else if path.is_file() {
                    Ok(Some(Update::AvatarReady { hash, size, path }))
                } else {
                    engine
                        .api
                        .download_avatar(&hash, size, &path)
                        .await
                        .map(|path| Some(Update::AvatarReady { hash, size, path }))
                        .map_err(Error::from)
                }
            }
            Command::SetAvatar { path } => {
                let r = match &path {
                    Some(p) => engine.api.set_avatar(p).await,
                    None => engine.api.remove_avatar().await,
                };
                r.map(|user| self.profile_saved(user, "Фото профиля сохранено"))
                    .map_err(Error::from)
            }
            Command::SetStatus {
                presence,
                text,
                expires_at_ms,
            } => engine
                .api
                .set_status(presence, text.trim(), expires_at_ms)
                .await
                .map(|user| self.profile_saved(user, "Статус сохранён"))
                .map_err(Error::from),
            Command::SetAbout { about } => engine
                .api
                .set_about(about.trim())
                .await
                .map(|user| self.profile_saved(user, "«О себе» сохранено"))
                .map_err(Error::from),
            Command::SetLastSeenHidden { hidden } => engine
                .api
                .set_privacy(hidden)
                .await
                .map(|p| {
                    Some(Update::Privacy {
                        last_seen_hidden: p.last_seen_hidden,
                    })
                })
                .map_err(Error::from),
            _ => Ok(None),
        };
        match result {
            Ok(Some(u)) => self.emit(u),
            Ok(None) => {}
            Err(e) => {
                self.settle(Err(e));
            }
        }
    }

    /// This user's profile changed: remember it, tell the UI (as `SignedIn`, which
    /// carries the user) and confirm.
    fn profile_saved(&mut self, user: v1::User, text: &str) -> Option<Update> {
        if let Some(engine) = self.engine.as_mut() {
            engine.me = user.clone();
            let token = engine.api.token().unwrap_or_default().to_owned();
            self.emit(Update::SignedIn { user, token });
        }
        Some(Update::Saved(text.into()))
    }

    /// Account settings: each change is followed by a fresh account page.
    async fn account(&mut self, cmd: Command) {
        let Some(engine) = self.engine.as_mut() else {
            self.emit(Update::Error("sign in first".into()));
            return;
        };
        let done: Result<Option<&str>, ApiError> = match cmd {
            Command::LoadAccount => Ok(None),
            Command::SetDisplayName { display_name } => {
                let name = display_name.trim().to_owned();
                match engine.api.update_profile(&name).await {
                    Ok(user) => {
                        engine.me = user.clone();
                        let token = engine.api.token().unwrap_or_default().to_owned();
                        self.emit(Update::SignedIn { user, token });
                        Ok(Some("Имя сохранено"))
                    }
                    Err(e) => Err(e),
                }
            }
            Command::ChangePassword {
                old_password,
                new_password,
            } => {
                let req = v1::ChangePasswordRequest {
                    old_password,
                    new_password,
                };
                match engine.api.change_password(&req).await {
                    Ok(auth) => {
                        engine.api.set_token(Some(auth.token.clone()));
                        let user = auth.user.clone().unwrap_or_else(|| engine.me.clone());
                        self.emit(Update::SignedIn {
                            user,
                            token: auth.token,
                        });
                        Ok(Some("Пароль изменён, другие устройства вышли из аккаунта"))
                    }
                    Err(e) => Err(e),
                }
            }
            Command::RevokeSession { session_id } => engine
                .api
                .revoke_session(&session_id)
                .await
                .map(|_| Some("Сеанс завершён")),
            Command::RevokeOtherSessions => match engine.api.sessions().await {
                Ok(list) => {
                    let mut r = Ok(Some("Остальные сеансы завершены"));
                    for s in list.sessions.iter().filter(|s| !s.current) {
                        if let Err(e) = engine.api.revoke_session(&s.session_id).await {
                            r = Err(e);
                            break;
                        }
                    }
                    r
                }
                Err(e) => Err(e),
            },
            _ => Ok(None),
        };
        match done {
            Ok(Some(text)) => self.emit(Update::Saved(text.into())),
            Ok(None) => {}
            Err(e) if e.is_unauthenticated() => {
                self.sign_out("session ended, sign in again", true);
                return;
            }
            Err(e) => {
                self.emit(Update::Error(e.to_string()));
            }
        }
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let (sessions, blocked) = (engine.api.sessions().await, engine.api.blocked().await);
        if let (Ok(s), Ok(b)) = (sessions, blocked) {
            self.emit(Update::Account {
                sessions: s.sessions,
                blocked: b.users,
            });
        }
    }

    async fn connect(&mut self) {
        let Some(engine) = &self.engine else { return };
        let token = engine.api.token().unwrap_or_default().to_owned();
        let url = format!(
            "{}/v1/signal",
            self.cfg
                .server
                .replacen("http://", "ws://", 1)
                .replacen("https://", "wss://", 1)
        );
        let attempt = async {
            let connector = tokio_tungstenite::Connector::Rustls(self.cfg.tls());
            let (mut ws, _) = tokio_tungstenite::connect_async_tls_with_config(
                url.as_str(),
                None,
                false,
                Some(connector),
            )
            .await
            .map_err(|e| crate::api::describe(&e))?;
            let hello = proto::client(
                1,
                C::Hello(v1::Hello {
                    client_version: self.cfg.client_version.clone(),
                    display_name: String::new(),
                    auth_token: token,
                }),
            );
            ws.send(Message::Binary(proto::encode(&hello).into()))
                .await
                .map_err(|_| "connection lost".to_owned())?;
            loop {
                match ws.next().await {
                    Some(Ok(Message::Binary(b))) => {
                        match proto::decode_server(&b).map(|e| e.body) {
                            Ok(Some(S::Welcome(w))) => return Ok((ws, w)),
                            Ok(Some(S::Error(e)))
                                if e.code == v1::ErrorCode::Unauthenticated as i32 =>
                            {
                                return Err("unauthenticated".to_owned());
                            }
                            Ok(Some(S::Error(e))) => return Err(e.message),
                            _ => {}
                        }
                    }
                    Some(Ok(_)) => {}
                    _ => return Err("connection lost".to_owned()),
                }
            }
        };
        match tokio::time::timeout(Duration::from_secs(10), attempt).await {
            Ok(Ok((ws, welcome))) => {
                self.heartbeat =
                    Duration::from_millis(u64::from(welcome.heartbeat_interval_ms.max(1000)));
                self.next_ping = Instant::now() + self.heartbeat;
                self.ws = Some(ws);
                self.backoff = MIN_BACKOFF;
                self.emit(Update::Status(Status::Online));
                if let Some(e) = self.engine.as_mut()
                    && let Ok(info) = e.api.server_info().await
                {
                    e.server = info.clone();
                    let privacy = if info.has("last_seen") {
                        e.api.privacy().await.ok()
                    } else {
                        None
                    };
                    self.emit(Update::Server(info));
                    if let Some(p) = privacy {
                        self.emit(Update::Privacy {
                            last_seen_hidden: p.last_seen_hidden,
                        });
                    }
                }
                // Resync after every connect: whatever happened while away.
                let r = match self.engine.as_mut() {
                    Some(e) => e.sync().await,
                    None => return,
                };
                // A dead session signs out inside `settle`.
                self.settle(r);
            }
            Ok(Err(e)) if e == "unauthenticated" => {
                self.sign_out("session ended, sign in again", true);
            }
            Ok(Err(e)) if e == crate::api::UNTRUSTED_CERTIFICATE => {
                // Never connects until the trust is fixed: say so, keep retrying slowly.
                self.emit(Update::Error(e));
                self.disconnected();
            }
            _ => self.disconnected(),
        }
    }

    fn disconnected(&mut self) {
        self.ws = None;
        self.next_connect = Instant::now() + self.backoff;
        self.emit(Update::Status(Status::Reconnecting {
            retry_in_ms: self.backoff.as_millis() as u64,
        }));
        self.backoff = (self.backoff * 2).min(MAX_BACKOFF);
    }

    async fn frame(&mut self, f: Option<Result<Message, tokio_tungstenite::tungstenite::Error>>) {
        match f {
            Some(Ok(Message::Binary(b))) => {
                let Ok(env) = proto::decode_server(&b) else {
                    return;
                };
                let Some(body) = env.body else { return };
                if matches!(body, S::Pong(_)) {
                    return;
                }
                if let S::CallStarted(c)
                | S::CallParticipantJoined(c)
                | S::CallParticipantLeft(c)
                | S::CallParticipantUpdated(c)
                | S::CallEnded(c) = &body
                {
                    self.emit(Update::CallEvent(c.clone()));
                }
                let incoming = self.engine.as_ref().and_then(|e| incoming(e, &body));
                let r = match self.engine.as_mut() {
                    Some(e) => e.on_event(body).await,
                    None => return,
                };
                if self.settle(r)
                    && let Some(m) = incoming
                {
                    self.emit(Update::Incoming(m));
                }
            }
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => self.disconnected(),
            Some(Ok(_)) => {}
        }
    }

    async fn ping(&mut self) {
        self.next_ping = Instant::now() + self.heartbeat;
        let Some(ws) = &mut self.ws else { return };
        let ping = proto::client(0, C::Ping(v1::Ping { client_time_us: 0 }));
        if ws
            .send(Message::Binary(proto::encode(&ping).into()))
            .await
            .is_err()
        {
            self.disconnected();
        }
    }
}

/// A `message.created` event that is new to this device and written by someone else.
fn incoming(engine: &Engine, body: &S) -> Option<IncomingMessage> {
    let S::MessageCreated(e) = body else {
        return None;
    };
    let m = e.message.as_ref()?;
    if m.author_id == engine.me.user_id || m.deleted {
        return None;
    }
    if let Some(e) = &m.service
        && !crate::lines::is_missed_call(e, false)
    {
        return None;
    }
    // At or below the applied cursor: a duplicate or already fetched by a resync.
    let known = engine
        .cache
        .conversation(&m.conversation_id)
        .ok()
        .flatten()
        .is_some_and(|c| m.change_seq <= c.applied_change_seq);
    (!known).then(|| IncomingMessage {
        conversation_id: m.conversation_id.clone(),
        message_id: m.message_id.clone(),
        author_name: m.author_display_name.clone(),
        body: if m.service.is_some() {
            "Пропущенный звонок".into()
        } else if !m.sticker.is_empty() {
            "Стикер".into()
        } else if m.body.is_empty() {
            m.attachment.as_ref().map_or("Файл".into(), |a| {
                if a.image {
                    "Фото".into()
                } else {
                    "Файл".into()
                }
            })
        } else {
            m.body.clone()
        },
    })
}

/// Directory name for one server's caches (no address in clear: it may be a private IP).
fn server_key(server: &str) -> String {
    // FNV-1a 64: stable across builds, no extra dependency.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in server.trim_end_matches('/').bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("server-{h:016x}")
}
