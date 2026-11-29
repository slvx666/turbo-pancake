//! Harness of the messenger tests: a real server over TCP, HTTP + WebSocket, against a
//! real PostgreSQL (crates/pg-test). Shared by `messenger.rs` and `features_2x.rs`.
#![allow(dead_code, unused_imports)]

pub use std::net::SocketAddr;
pub use std::time::Duration;

pub use futures_util::{SinkExt, StreamExt};
pub use prost::Message as _;
pub use reqwest::{Method, StatusCode};
pub use tokio::net::TcpStream;
pub use tokio_tungstenite::tungstenite::Message;
pub use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
pub use turbo_pancake_app_server::Config;
pub use turbo_pancake_app_server::ratelimit::{Limits, Rate};
pub use turbo_pancake_protocol::v1::{
    self, ApiErrorCode, ErrorCode, client_envelope::Body as C, server_envelope::Body as S,
};
pub use turbo_pancake_protocol::{API_CONTENT_TYPE, client, decode_server, encode};

pub const STEP: Duration = Duration::from_secs(10);

pub struct Server {
    pub addr: SocketAddr,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Server {
    pub async fn start(db: &str, tweak: impl FnOnce(&mut Config)) -> Self {
        let _ = tracing_subscriber::fmt()
            .with_test_writer()
            .with_env_filter("warn")
            .try_init();
        let mut config = Config {
            database_url: Some(db.to_owned()),
            database_pool: 8,
            limits: Limits::relaxed(),
            media_udp: false,
            ..Default::default()
        };
        tweak(&mut config);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(turbo_pancake_app_server::serve(listener, config, async {
            let _ = rx.await;
        }));
        // Ready once the version endpoint answers (migrations ran before listening).
        let api = Api::new(addr);
        for _ in 0..200 {
            if api.http.get(api.url("/v1/version")).send().await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        Self {
            addr,
            stop: Some(tx),
            task,
        }
    }

    pub async fn stop(mut self) {
        let _ = self.stop.take().unwrap().send(());
        let _ = tokio::time::timeout(STEP, self.task).await;
    }

    pub fn api(&self) -> Api {
        Api::new(self.addr)
    }
}

pub fn database() -> Option<String> {
    let url = turbo_pancake_pg_test::database_url();
    if url.is_none() {
        eprintln!("skipped: no PostgreSQL");
    }
    url
}

#[derive(Clone)]
pub struct Api {
    pub http: reqwest::Client,
    pub base: String,
}

pub type Failure = (StatusCode, v1::ApiError);

impl Api {
    pub fn new(addr: SocketAddr) -> Self {
        Self {
            // reqwest is built without a default crypto provider (ADR 0014): give it the
            // same rustls config the clients use.
            http: reqwest::Client::builder()
                .use_preconfigured_tls((*turbo_pancake_tls::client_config(None).unwrap()).clone())
                .build()
                .unwrap(),
            base: format!("http://{addr}"),
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    pub async fn raw(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Vec<u8>>,
    ) -> (StatusCode, Vec<u8>) {
        let mut req = self.http.request(method, self.url(path));
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        if let Some(b) = body {
            req = req.header("content-type", API_CONTENT_TYPE).body(b);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status();
        (status, resp.bytes().await.unwrap().to_vec())
    }

    pub async fn call<R: prost::Message + Default>(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&(dyn ErasedMessage + Sync)>,
    ) -> Result<R, Failure> {
        let (status, bytes) = self
            .raw(method, path, token, body.map(ErasedMessage::bytes))
            .await;
        if status.is_success() {
            Ok(R::decode(bytes.as_slice()).expect("response body"))
        } else {
            Err((
                status,
                v1::ApiError::decode(bytes.as_slice()).expect("ApiError body"),
            ))
        }
    }

    pub async fn register(&self, name: &str) -> v1::AuthResponse {
        self.call(
            Method::POST,
            "/v1/auth/register",
            None,
            Some(&v1::RegisterRequest {
                username: name.into(),
                password: "correct horse".into(),
                display_name: format!("{name} display"),
                device_name: "test".into(),
            }),
        )
        .await
        .expect("register")
    }

    pub async fn login(&self, name: &str, password: &str) -> Result<v1::AuthResponse, Failure> {
        self.call(
            Method::POST,
            "/v1/auth/login",
            None,
            Some(&v1::LoginRequest {
                username: name.into(),
                password: password.into(),
                device_name: "test 2".into(),
            }),
        )
        .await
    }

    pub async fn direct(&self, token: &str, user_id: &str) -> v1::Conversation {
        self.call(
            Method::POST,
            "/v1/conversations/direct",
            Some(token),
            Some(&v1::CreateDirectRequest {
                user_id: user_id.into(),
            }),
        )
        .await
        .expect("create direct")
    }

    pub async fn send(
        &self,
        token: &str,
        conv: &str,
        nonce: &str,
        body: &str,
    ) -> Result<v1::ChatMessage, Failure> {
        self.call(
            Method::POST,
            &format!("/v1/conversations/{conv}/messages"),
            Some(token),
            Some(&v1::SendMessageRequest {
                client_nonce: nonce.into(),
                body: body.into(),
                reply_to_id: String::new(),
                attachment_id: String::new(),
                sticker: String::new(),
                ..Default::default()
            }),
        )
        .await
    }

    pub async fn changes(&self, token: &str, conv: &str, after: i64) -> v1::MessagePage {
        self.call(
            Method::GET,
            &format!("/v1/conversations/{conv}/changes?after={after}"),
            Some(token),
            None,
        )
        .await
        .expect("changes")
    }

    pub async fn conversations(&self, token: &str) -> Vec<v1::Conversation> {
        self.call::<v1::ConversationList>(Method::GET, "/v1/conversations", Some(token), None)
            .await
            .expect("conversations")
            .conversations
    }
}

/// `&dyn` over prost messages for the helper above.
pub trait ErasedMessage {
    fn bytes(&self) -> Vec<u8>;
}
impl<M: prost::Message> ErasedMessage for M {
    fn bytes(&self) -> Vec<u8> {
        self.encode_to_vec()
    }
}

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Live {
    pub ws: Ws,
    pub welcome: v1::Welcome,
}

impl Live {
    pub async fn attach_call(&mut self, call: &v1::CallParticipation) -> bool {
        let req = client(
            900,
            C::JoinCallMedia(v1::JoinCallMedia {
                call_id: call.call.as_ref().unwrap().call_id.clone(),
                participation_id: call.participation_id.clone(),
            }),
        );
        self.ws
            .send(Message::Binary(encode(&req).into()))
            .await
            .unwrap();
        self.expect(|body| match body {
            S::RoomJoined(_) => Some(true),
            S::Error(_) => Some(false),
            _ => None,
        })
        .await
    }
    pub async fn connect(addr: SocketAddr, token: &str) -> Result<Self, v1::Error> {
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/signal"))
            .await
            .unwrap();
        let hello = client(
            1,
            C::Hello(v1::Hello {
                client_version: "test".into(),
                display_name: if token.is_empty() {
                    "anon".into()
                } else {
                    String::new()
                },
                auth_token: token.into(),
            }),
        );
        ws.send(Message::Binary(encode(&hello).into()))
            .await
            .unwrap();
        let mut live = Self {
            ws,
            welcome: Default::default(),
        };
        match live.next().await {
            Some(S::Welcome(w)) => {
                live.welcome = w;
                Ok(live)
            }
            Some(S::Error(e)) => Err(e),
            other => panic!("expected Welcome, got {other:?}"),
        }
    }

    /// Next server frame body before `deadline`: `Err(())` on timeout, `Ok(None)` when
    /// the server closed the connection. Pings while waiting, like a real client.
    pub async fn next_until(&mut self, deadline: tokio::time::Instant) -> Result<Option<S>, ()> {
        loop {
            let tick = tokio::time::sleep(Duration::from_millis(200));
            tokio::select! {
                msg = self.ws.next() => match msg {
                    Some(Ok(Message::Binary(b))) => {
                        let body = decode_server(&b).unwrap().body.unwrap();
                        if !matches!(body, S::Pong(_)) {
                            return Ok(Some(body));
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Ok(None),
                    Some(Ok(_)) => {}
                },
                _ = tokio::time::sleep_until(deadline) => return Err(()),
                _ = tick => {
                    let ping = client(0, C::Ping(v1::Ping { client_time_us: 1 }));
                    let _ = self.ws.send(Message::Binary(encode(&ping).into())).await;
                }
            }
        }
    }

    pub async fn next(&mut self) -> Option<S> {
        self.next_until(tokio::time::Instant::now() + STEP)
            .await
            .expect("timed out waiting for a frame")
    }

    /// Next frame matching `pick`, skipping others (presence, conversation updates).
    pub async fn expect<T>(&mut self, mut pick: impl FnMut(S) -> Option<T>) -> T {
        loop {
            let body = self.next().await.expect("connection closed");
            if let Some(t) = pick(body) {
                return t;
            }
        }
    }

    /// Asserts that nothing matching `pick` arrives within `wait`.
    pub async fn quiet<T>(&mut self, wait: Duration, mut pick: impl FnMut(&S) -> Option<T>) {
        let end = tokio::time::Instant::now() + wait;
        while let Ok(Some(body)) = self.next_until(end).await {
            assert!(pick(&body).is_none(), "unexpected event {body:?}");
        }
    }
}

/// The members' own messages of a page (service lines left out).
pub fn texts(page: v1::MessagePage) -> Vec<v1::ChatMessage> {
    page.messages
        .into_iter()
        .filter(|m| m.service.is_none())
        .collect()
}

pub fn created(body: S) -> Option<v1::ChatMessage> {
    match body {
        S::MessageCreated(e) => e.message,
        _ => None,
    }
}
