//! turbo-pancake application server.
//!
//! S0 provides health/readiness/version endpoints and a development signaling
//! relay (`/v1/signal`); S1 adds the media SFU (`turbo-pancake-media-sfu`): room members
//! send audio to the server over UDP (same port number as the WebSocket listener) or
//! tunneled through their signaling connection. S5 adds the messenger (ADR 0013):
//! accounts and sessions (`auth`), direct conversations and messages (`chat`) in
//! PostgreSQL, events and presence over the same WebSocket (`events`).

pub mod api;
pub mod attachments;
pub mod auth;
pub mod calls;
pub mod chat;
pub mod events;
pub mod groups;
pub mod hashing;
pub mod http;
pub mod integrity;
pub mod limits;
pub mod messaging;
pub mod previews;
pub mod profile;
pub mod ratelimit;
pub mod search;
pub mod signaling;
pub mod tls;
pub mod update;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{delete, get, post, put};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use turbo_pancake_media_sfu::{MediaSfu, RemoteSfu, Sfu, SfuConfig};

pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug)]
pub struct Config {
    /// A connection that sends no frame for this long is dropped.
    pub heartbeat_timeout: Duration,
    /// Interval advertised to clients in `Welcome` (must be < heartbeat_timeout).
    pub heartbeat_interval: Duration,
    /// Maximum peers in one room (group chat limit from the spec).
    pub max_room_peers: usize,
    /// Bounded per-connection outbound queue; a consumer that falls this far
    /// behind is disconnected instead of growing memory without bound.
    pub outbound_queue: usize,
    /// Maximum simultaneous WebSocket connections.
    pub max_connections: usize,
    /// UDP media socket. `false` = media only through the WebSocket tunnel.
    pub media_udp: bool,
    /// UDP media port; `None` = the WebSocket listener's port number.
    pub media_udp_port: Option<u16>,
    /// Extra addresses announced as UDP candidates (e.g. the public IP behind a port
    /// forward when clients dial a host name). The address a client dialed and the
    /// default-route address are always announced.
    pub public_ips: Vec<IpAddr>,
    /// High-layer screen share budget to viewers, kbit/s (`None` = unlimited).
    pub max_high_egress_kbps: Option<u32>,
    /// Run the SFU in a worker process (spec §3: isolated media service): this command
    /// line, started with its standard input and output as pipes, must run
    /// `media_sfu::remote::run_worker` (the server binary's `sfu-worker` subcommand).
    /// The worker's own options are appended. `None`: the SFU is a thread of the server.
    pub media_worker: Option<Vec<String>>,
    /// PostgreSQL URL of the messenger; `None` = calls only, messenger API answers 503.
    pub database_url: Option<String>,
    /// File storage; `None` disables uploads without affecting text and calls.
    pub attachment_dir: Option<std::path::PathBuf>,
    pub attachment_max_bytes: u64,
    pub attachment_quota_bytes: u64,
    /// Database connections in the pool.
    pub database_pool: u32,
    /// `Hello` without a token may join rooms (development: loopback servers, S1–S4
    /// tests). Off for servers reachable from the network.
    pub anonymous_calls: bool,
    pub limits: ratelimit::Limits,
    /// HTTPS + WSS on the listening port (ADR 0014); `None` = plain HTTP.
    pub tls: Option<Arc<turbo_pancake_tls::rustls::ServerConfig>>,
    /// Signed releases to serve (ADR 0016): `manifest.json` and `files/`.
    pub update_dir: Option<std::path::PathBuf>,
    /// Argon2id hashes at once (19 MiB each) and how many more may wait (S8 step 4).
    pub hash_concurrency: usize,
    pub hash_queue: usize,
    /// Longest wait for a pool connection; then `503` (S8 step 4).
    pub database_acquire_timeout: Duration,
    /// Longest time a request handler may take; then `503` (WebSocket sessions excluded:
    /// the upgrade answers at once).
    pub request_timeout: Duration,
    /// Accepted TCP (or TLS) connections at once; further clients wait in the OS backlog.
    pub max_tcp_connections: usize,
    /// After a shutdown request, in-flight requests get this long to finish.
    pub shutdown_grace: Duration,
    /// A connection whose request headers are not complete in this time is closed
    /// (slow or silent clients; TLS handshakes have their own timeout).
    pub header_read_timeout: Duration,
    /// At start, how long to keep retrying an unreachable database (after a reboot the
    /// server may start before PostgreSQL accepts connections).
    pub database_startup_wait: Duration,
    /// The server fetches link previews for its clients (2.x phase 4); the administrator
    /// may switch it off (`--no-link-previews`).
    pub link_previews: bool,
    /// Tests only: previews may be fetched from loopback / private addresses.
    pub link_preview_private: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            heartbeat_timeout: Duration::from_secs(30),
            heartbeat_interval: Duration::from_secs(10),
            max_room_peers: 100,
            outbound_queue: 256,
            max_connections: 2048,
            media_udp: true,
            media_udp_port: None,
            public_ips: Vec::new(),
            max_high_egress_kbps: None,
            media_worker: None,
            database_url: None,
            attachment_dir: None,
            attachment_max_bytes: 25 * 1024 * 1024,
            attachment_quota_bytes: 10 * 1024 * 1024 * 1024,
            database_pool: 16,
            anonymous_calls: true,
            limits: ratelimit::Limits::default(),
            tls: None,
            update_dir: None,
            hash_concurrency: hashing::default_concurrency(),
            hash_queue: 64,
            database_acquire_timeout: Duration::from_secs(3),
            request_timeout: Duration::from_secs(30),
            max_tcp_connections: 4096,
            shutdown_grace: Duration::from_secs(10),
            header_read_timeout: Duration::from_secs(10),
            database_startup_wait: Duration::from_secs(120),
            link_previews: true,
            link_preview_private: false,
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub hub: Arc<signaling::Hub>,
    pub connections: Arc<Semaphore>,
    /// Media forwarding; `None` only if it failed to start.
    pub sfu: Option<Arc<MediaSfu>>,
    /// Default-route address of this machine, announced as a UDP candidate.
    pub lan_ip: Option<IpAddr>,
    /// Messenger database (`None` = messenger disabled).
    pub db: Option<sqlx::PgPool>,
    pub attachments: Option<Arc<attachments::Store>>,
    pub registry: Arc<events::Registry>,
    pub limiters: Arc<ratelimit::Limiters>,
    pub calls: Arc<tokio::sync::Mutex<calls::Book>>,
    pub updates: Option<Arc<update::Updates>>,
    pub hasher: Arc<hashing::Hasher>,
    /// Becomes `true` when the server shuts down: WebSocket connections end.
    pub shutdown: tokio::sync::watch::Receiver<bool>,
    shutdown_tx: Arc<tokio::sync::watch::Sender<bool>>,
}

impl AppState {
    pub fn new(config: Config) -> Self {
        let connections = Arc::new(Semaphore::new(config.max_connections));
        let limiters = Arc::new(ratelimit::Limiters::new(&config.limits));
        let (shutdown_tx, shutdown) = tokio::sync::watch::channel(false);
        let updates = config
            .update_dir
            .clone()
            .map(|d| Arc::new(update::Updates::new(d)));
        let hasher = Arc::new(hashing::Hasher::new(
            config.hash_concurrency,
            config.hash_queue,
            Duration::from_secs(10),
        ));
        let attachments = config.attachment_dir.clone().map(|root| {
            Arc::new(attachments::Store::new(
                root,
                config.attachment_max_bytes,
                config.attachment_quota_bytes,
            ))
        });
        Self {
            updates,
            hasher,
            shutdown,
            shutdown_tx: Arc::new(shutdown_tx),
            config: Arc::new(config),
            hub: Arc::new(signaling::Hub::default()),
            connections,
            sfu: None,
            lan_ip: None,
            db: None,
            attachments,
            registry: Arc::new(events::Registry::default()),
            limiters,
            calls: Arc::new(tokio::sync::Mutex::new(calls::Book::default())),
        }
    }

    /// Connects to the messenger database and applies pending migrations.
    pub async fn with_database(mut self) -> Result<Self, sqlx::Error> {
        if let Some(url) = &self.config.database_url {
            let deadline = std::time::Instant::now() + self.config.database_startup_wait;
            let mut delay = Duration::from_millis(250);
            let pool = loop {
                let tried = sqlx::postgres::PgPoolOptions::new()
                    .max_connections(self.config.database_pool)
                    .acquire_timeout(self.config.database_acquire_timeout)
                    .connect(url)
                    .await;
                match tried {
                    Ok(pool) => break pool,
                    Err(e)
                        if crate::api::db_unavailable(&e).is_some()
                            && std::time::Instant::now() + delay < deadline =>
                    {
                        tracing::warn!(error = %e, retry_in = ?delay, "database not reachable yet");
                        tokio::time::sleep(delay).await;
                        delay = (delay * 2).min(Duration::from_secs(5));
                    }
                    Err(e) => return Err(e),
                }
            };
            MIGRATOR.run(&pool).await?;
            tracing::info!("messenger database ready");
            self.db = Some(pool);
        }
        Ok(self)
    }

    /// Starts the SFU: UDP on `port` when enabled; a UDP bind failure leaves the tunnel.
    pub fn with_media(mut self, ip: IpAddr, port: u16) -> Self {
        let udp_port = self.config.media_udp_port.unwrap_or(port);
        let udp_ip = if ip.is_ipv4() {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        } else {
            IpAddr::V6(Ipv6Addr::UNSPECIFIED)
        };
        let mut cfg = SfuConfig {
            udp_bind: self
                .config
                .media_udp
                .then_some(SocketAddr::new(udp_ip, udp_port)),
            max_high_egress_kbps: self.config.max_high_egress_kbps,
        };
        let worker = self.config.media_worker.clone();
        let start = move |cfg: &SfuConfig| -> std::io::Result<MediaSfu> {
            match &worker {
                None => Sfu::start(cfg.clone()).map(MediaSfu::Local),
                Some(command) => start_media_worker(command, cfg).map(MediaSfu::Remote),
            }
        };
        let sfu = start(&cfg).or_else(|e| {
            tracing::warn!(port = udp_port, error = %e, "UDP media unavailable, tunnel only");
            cfg.udp_bind = None;
            start(&cfg)
        });
        match sfu {
            Ok(sfu) => {
                tracing::info!(
                    udp_port = ?sfu.udp_port(),
                    own_process = sfu.worker_starts().is_some(),
                    "media SFU started"
                );
                if let Some((recv, send)) = sfu.udp_buffers()
                    && recv.min(send) < turbo_pancake_media_transport::MEDIA_SOCKET_BUFFER
                {
                    // Linux caps at net.core.rmem_max / wmem_max: bursts are then dropped
                    // by the kernel (docs/ADMIN.md, "UDP buffers").
                    tracing::warn!(
                        recv_buffer = recv,
                        send_buffer = send,
                        wanted = turbo_pancake_media_transport::MEDIA_SOCKET_BUFFER,
                        "UDP media buffers capped by the OS"
                    );
                }
                self.sfu = Some(Arc::new(sfu));
            }
            Err(e) => tracing::error!(error = %e, "media SFU failed to start"),
        }
        self.lan_ip = turbo_pancake_media_transport::default_route_ip(ip.is_ipv6()).ok();
        self
    }
}

/// Starts the SFU as a worker process: `command` plus the worker's options, with pipes
/// for its standard input and output. Its standard error is this process's (worker
/// messages end up in the same log).
fn start_media_worker(command: &[String], cfg: &SfuConfig) -> std::io::Result<RemoteSfu> {
    let Some((program, args)) = command.split_first() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty media worker command",
        ));
    };
    let mut args: Vec<String> = args.to_vec();
    if let Some(addr) = cfg.udp_bind {
        args.extend(["--udp-bind".into(), addr.to_string()]);
    }
    if let Some(kbps) = cfg.max_high_egress_kbps {
        args.extend(["--max-high-egress-kbps".into(), kbps.to_string()]);
    }
    let program = program.clone();
    RemoteSfu::start(move || {
        std::process::Command::new(&program)
            .args(&args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .spawn()
    })
}

/// Schema migrations (`migrations/`), embedded in the binary without the SQLx macro's SQLite graph.
pub static MIGRATOR: std::sync::LazyLock<sqlx::migrate::Migrator> =
    std::sync::LazyLock::new(|| {
        use sqlx::migrate::{Migration, MigrationType, Migrator};
        use std::borrow::Cow;
        let migration = |version, description, sql: &'static str| {
            Migration::new(
                version,
                Cow::Borrowed(description),
                MigrationType::Simple,
                Cow::Borrowed(sql),
                false,
            )
        };
        Migrator {
            migrations: Cow::Owned(vec![
                migration(
                    1,
                    "accounts and messages",
                    include_str!("../../../migrations/0001_accounts_and_messages.sql"),
                ),
                migration(
                    2,
                    "membership revision",
                    include_str!("../../../migrations/0002_membership_revision.sql"),
                ),
                migration(
                    3,
                    "attachments",
                    include_str!("../../../migrations/0003_attachments.sql"),
                ),
                migration(
                    4,
                    "service messages and clear",
                    include_str!("../../../migrations/0004_service_messages_and_clear.sql"),
                ),
                migration(
                    5,
                    "messaging search media profile",
                    include_str!("../../../migrations/0005_messaging_search_media_profile.sql"),
                ),
                migration(
                    6,
                    "voice channels and call log",
                    include_str!("../../../migrations/0006_voice_channels_and_call_log.sql"),
                ),
            ]),
            ..Migrator::DEFAULT
        }
    });

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/readyz", get(readyz))
        .route("/v1/version", get(version))
        .route("/v1/update/manifest", get(update::manifest))
        .route("/v1/update/files/{version}/{*path}", get(update::file))
        .route("/v1/media-stats", get(media_stats))
        .route("/v1/server-stats", get(server_stats))
        .route("/v1/signal", get(signaling::ws_handler))
        // Messenger API (ADR 0013, docs/API.md).
        .route("/v1/auth/register", post(auth::register))
        .route("/v1/auth/login", post(auth::login))
        .route("/v1/auth/refresh", post(auth::refresh))
        .route("/v1/auth/logout", post(auth::logout))
        .route("/v1/me", get(auth::me).patch(auth::update_me))
        // 2.x phase 5: profile and friends.
        .route(
            "/v1/me/avatar",
            put(profile::set_my_avatar).delete(profile::remove_my_avatar),
        )
        .route("/v1/me/status", put(profile::set_status))
        .route("/v1/me/activity", put(profile::set_activity))
        .route(
            "/v1/me/privacy",
            get(profile::privacy).put(profile::set_privacy),
        )
        .route("/v1/avatars/{hash}", get(profile::avatar))
        .route("/v1/friends", get(profile::friends))
        .route(
            "/v1/friends/{id}",
            put(profile::add_friend).delete(profile::remove_friend),
        )
        // 2.x phase 4: search and link previews.
        .route("/v1/search", get(search::search))
        .route("/v1/link-preview", get(previews::link_preview))
        .route("/v1/me/password", post(auth::change_password))
        .route("/v1/sessions", get(auth::list_sessions))
        .route("/v1/sessions/{id}", delete(auth::revoke_session))
        .route("/v1/users/lookup", get(chat::lookup))
        .route("/v1/blocks", get(chat::list_blocks))
        .route("/v1/blocks/{id}", put(chat::block).delete(chat::unblock))
        .route("/v1/conversations", get(chat::list_conversations))
        .route("/v1/conversations/direct", post(chat::create_direct))
        .route("/v1/conversations/saved", post(messaging::saved))
        .route("/v1/calls", get(calls::list).post(calls::create))
        .route("/v1/calls/echo", post(calls::echo))
        .route("/v1/calls/{id}/state", put(calls::voice_state))
        .route("/v1/calls/{id}/join", post(calls::join))
        .route("/v1/calls/{id}/leave", post(calls::leave))
        .route("/v1/calls/{id}/decline", post(calls::decline))
        .route("/v1/conversations/group", post(groups::create))
        .route(
            "/v1/conversations/{id}",
            axum::routing::patch(groups::rename),
        )
        .route("/v1/conversations/{id}/members", post(groups::add_member))
        .route("/v1/conversations/{id}/leave", post(groups::leave))
        .route("/v1/conversations/{id}/clear", post(chat::clear_history))
        // 2.x phase 2: messaging.
        .route("/v1/conversations/{id}/settings", put(messaging::settings))
        .route("/v1/conversations/{id}/typing", post(messaging::typing))
        .route("/v1/conversations/{id}/hide", post(messaging::hide))
        .route("/v1/conversations/{id}/pins", get(messaging::pins))
        .route("/v1/conversations/{id}/media", get(search::media))
        .route(
            "/v1/conversations/{id}/avatar",
            put(profile::set_group_avatar).delete(profile::remove_group_avatar),
        )
        .route(
            "/v1/conversations/{id}/messages/{message_id}/reactions",
            post(messaging::react),
        )
        .route(
            "/v1/conversations/{id}/messages/{message_id}/pin",
            post(messaging::pin),
        )
        .route(
            "/v1/conversations/{id}/members/{user_id}",
            delete(groups::remove_member),
        )
        .route(
            "/v1/conversations/{id}/messages",
            get(chat::history).post(chat::send_message),
        )
        .route("/v1/conversations/{id}/changes", get(chat::changes))
        .route(
            "/v1/conversations/{id}/messages/{message_id}",
            axum::routing::patch(chat::edit_message).delete(chat::delete_message),
        )
        .route("/v1/conversations/{id}/read", post(chat::mark_read))
        .route(
            "/v1/conversations/{id}/attachments",
            put(attachments::upload),
        )
        .route("/v1/attachments/{id}", get(attachments::download))
        .route(
            "/v1/attachments/{id}/thumbnail",
            get(attachments::thumbnail),
        )
        .layer(axum::middleware::from_fn_with_state(
            state.config.request_timeout,
            limits::request_timeout,
        ))
        .with_state(state)
}

async fn readyz(State(state): State<AppState>) -> impl IntoResponse {
    if state.connections.available_permits() == 0 {
        return (StatusCode::SERVICE_UNAVAILABLE, "connection limit reached");
    }
    if let Some(pool) = &state.db {
        let ping = async {
            let mut c = pool.acquire().await?;
            sqlx::query("SELECT 1").execute(&mut *c).await
        };
        match tokio::time::timeout(Duration::from_secs(2), ping).await {
            Ok(Ok(_)) => {}
            _ => return (StatusCode::SERVICE_UNAVAILABLE, "database unavailable"),
        }
    }
    (StatusCode::OK, "ready")
}

/// SFU counters (numbers only, no member data) for diagnostics and load tests.
async fn media_stats(State(state): State<AppState>) -> impl IntoResponse {
    let Some(sfu) = &state.sfu else {
        return (StatusCode::SERVICE_UNAVAILABLE, "media unavailable").into_response();
    };
    let s = sfu.stats();
    axum::Json(serde_json::json!({
        "peers": s.peers,
        "tunnel_peers": s.tunnel_peers,
        "connected_peers": s.connected_peers,
        "rtp_in": s.rtp_in,
        "rtp_out": s.rtp_out,
        "streams_out": s.streams_out,
        "udp_in": s.udp_in,
        "udp_out": s.udp_out,
        "udp_send_errors": s.udp_send_errors,
        "tunnel_in": s.tunnel_in,
        "tunnel_out": s.tunnel_out,
        "dropped_commands": s.dropped_commands,
        // Media worker processes started so far (null: the SFU runs inside the server);
        // above 1 the media service was restarted after a failure.
        "worker_starts": sfu.worker_starts(),
    }))
    .into_response()
}

/// Operator metrics (spec §12): aggregate counts only, no account data or secrets.
async fn server_stats(State(state): State<AppState>) -> impl IntoResponse {
    let db = state.db.as_ref().map(|pool| {
        let (size, idle) = (pool.size(), pool.num_idle());
        serde_json::json!({
            "max": state.config.database_pool,
            "size": size,
            "idle": idle,
            "in_use": (size as usize).saturating_sub(idle),
        })
    });
    let h = state.hasher.stats();
    axum::Json(serde_json::json!({
        "connections": state.config.max_connections - state.connections.available_permits(),
        "max_connections": state.config.max_connections,
        "db_pool": db,
        "password_hashing": {
            "concurrency": h.concurrency, "queue": h.queue, "running": h.running,
            "waiting": h.waiting, "peak_running": h.peak_running, "refused": h.refused,
            "done": h.done,
        },
    }))
}

/// Optional abilities this server offers (`/v1/version` → `features`), so a client can
/// hide or explain what an older server cannot do. Servers before 2.x send no list.
pub fn features(state: &AppState) -> Vec<&'static str> {
    let mut f = Vec::new();
    if state.db.is_some() {
        f.extend([
            "leave_group",
            "clear_history",
            "service_messages",
            "call_history",
            "member_manage",
            "stickers",
            // 2.x phase 2 (migration 0005).
            "reactions",
            "typing",
            "mentions",
            "pins",
            "forward",
            "chat_settings",
            "hide_messages",
            "saved_messages",
            // 2.x phase 4.
            "search",
            "media_lists",
            // 2.x phase 5.
            "avatars",
            "statuses",
            "last_seen",
            "about",
            "friends",
            // 2.x phase 3 (migration 0006).
            "voice_channels",
            "voice_state",
            "call_waiting",
            "activity",
        ]);
        if state.sfu.is_some() {
            // 2.x phase 3.5: the SFU routes webcams (third and fourth video m-line).
            f.extend(["echo_test", "camera"]);
        }
        if state.attachments.is_some() {
            f.extend(["attachments", "albums", "thumbnails", "voice_messages"]);
        }
        if state.config.link_previews {
            f.push("link_previews");
        }
    }
    f
}

async fn version(State(state): State<AppState>) -> impl IntoResponse {
    axum::Json(serde_json::json!({
        "server_version": SERVER_VERSION,
        "protocol_version": turbo_pancake_protocol::PROTOCOL_VERSION,
        "messenger": state.db.is_some(),
        "features": features(&state),
    }))
}

/// Hourly housekeeping of 2.x caches: old link previews, avatars nobody uses.
fn maintenance(state: AppState) {
    let Some(pool) = state.db.clone() else {
        return;
    };
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        let mut stop = state.shutdown.clone();
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    if let Err(e) = previews::prune(&pool).await {
                        tracing::warn!(error = %e, "link preview cleanup failed");
                    }
                    if let Err(e) = profile::prune_avatars(&pool).await {
                        tracing::warn!(error = %e, "avatar cleanup failed");
                    }
                }
                _ = stop.changed() => break,
            }
        }
    });
}

/// Serves until `shutdown` resolves; returns after in-flight connections end.
pub async fn serve(
    listener: TcpListener,
    config: Config,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let local = listener.local_addr()?;
    let tls = config.tls.clone();
    let state = AppState::new(config)
        .with_database()
        .await
        .map_err(|e| std::io::Error::other(format!("messenger database: {e}")))?
        .with_media(local.ip(), local.port());
    if let Some(store) = &state.attachments {
        store.prepare()?;
    }
    attachments::cleanup(state.clone());
    maintenance(state.clone());
    // Calls cut by the last stop get their history lines before anyone can call again.
    match calls::recover(&state).await {
        Ok(0) => {}
        Ok(n) => tracing::info!(calls = n, "calls ended by the restart recorded"),
        Err(e) => tracing::warn!(error = %e, "calls cut by the restart not recorded"),
    }
    calls::start_log(&state).await;
    let sfu = state.sfu.clone();
    calls::supervise(state.clone());
    let stop_connections = state.shutdown_tx.clone();
    let mut stopped = state.shutdown.clone();
    let grace = state.config.shutdown_grace;
    let max_tcp = state.config.max_tcp_connections;
    let pool = state.db.clone();
    let header_timeout = state.config.header_read_timeout;
    let app = router(state);
    let stop = async move {
        shutdown.await;
        // Long-lived WebSocket connections would hold the graceful shutdown forever.
        let _ = stop_connections.send(true);
    };
    // In-flight requests finish within `grace`; a client that keeps a request open longer
    // does not keep the process alive (systemd's stop timeout is larger).
    let deadline = async move {
        let _ = stopped.wait_for(|s| *s).await;
        tokio::time::sleep(grace).await;
        tracing::warn!(?grace, "shutdown grace over, closing remaining connections");
    };
    let served = async move {
        match tls {
            Some(cfg) => {
                let listener = tls::TlsListener::new(listener, cfg)?;
                let listener = limits::Limited::new(listener, max_tcp);
                http::serve(listener, app, stop, header_timeout).await;
            }
            None => {
                let listener = limits::Limited::new(listener, max_tcp);
                http::serve(listener, app, stop, header_timeout).await;
            }
        }
        std::io::Result::Ok(())
    };
    tokio::select! {
        r = served => r?,
        () = deadline => {}
    }
    if let Some(pool) = pool {
        pool.close().await;
    }
    if let Some(sfu) = sfu {
        sfu.stop();
    }
    Ok(())
}

#[cfg(test)]
mod migration_tests {
    #[tokio::test]
    async fn embedded_migrations_match_the_sql_files() {
        let disk = sqlx::migrate::Migrator::new(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../migrations"
        )))
        .await
        .expect("migration directory");
        assert_eq!(disk.migrations.len(), super::MIGRATOR.migrations.len());
        for (actual, expected) in disk
            .migrations
            .iter()
            .zip(super::MIGRATOR.migrations.iter())
        {
            assert_eq!(actual.version, expected.version);
            assert_eq!(actual.description, expected.description);
            assert_eq!(actual.sql, expected.sql);
            assert_eq!(actual.checksum, expected.checksum);
            assert_eq!(actual.no_tx, expected.no_tx);
        }
    }
}
