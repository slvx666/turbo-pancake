use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use prost::Message;
use reqwest::{Method, StatusCode};
use turbo_pancake_app_server::Config;
use turbo_pancake_protocol::v1;

struct Server {
    addr: SocketAddr,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Server {
    async fn start(dir: PathBuf, quota: u64, max_bytes: u64) -> Option<Self> {
        let _ = tracing_subscriber::fmt()
            .with_test_writer()
            .with_env_filter("warn")
            .try_init();
        let db = turbo_pancake_pg_test::database_url()?;
        let config = Config {
            database_url: Some(db),
            attachment_dir: Some(dir),
            attachment_quota_bytes: quota,
            attachment_max_bytes: max_bytes,
            media_udp: false,
            ..Default::default()
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(turbo_pancake_app_server::serve(listener, config, async {
            let _ = rx.await;
        }));
        let http = http();
        for _ in 0..200 {
            if http
                .get(format!("http://{addr}/v1/version"))
                .send()
                .await
                .is_ok()
            {
                return Some(Self {
                    addr,
                    stop: Some(stop),
                    task,
                });
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("server did not become ready");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.task.abort();
    }
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .use_preconfigured_tls((*turbo_pancake_tls::client_config(None).unwrap()).clone())
        .build()
        .unwrap()
}

async fn raw_get(
    addr: SocketAddr,
    id: uuid::Uuid,
    token: &str,
) -> (StatusCode, Vec<u8>, reqwest::header::HeaderMap) {
    let response = http()
        .get(format!("http://{addr}/v1/attachments/{id}"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    (status, response.bytes().await.unwrap().to_vec(), headers)
}

async fn call<T: Message + Default>(
    method: Method,
    url: String,
    token: Option<&str>,
    body: Option<Vec<u8>>,
) -> (StatusCode, T) {
    let mut req = http().request(method, url);
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    if let Some(body) = body {
        req = req
            .header("content-type", turbo_pancake_protocol::API_CONTENT_TYPE)
            .body(body);
    }
    let response = req.send().await.unwrap();
    let status = response.status();
    let bytes = response.bytes().await.unwrap();
    (
        status,
        if status.is_success() {
            T::decode(bytes).unwrap()
        } else {
            T::default()
        },
    )
}

async fn register(addr: SocketAddr, name: &str) -> v1::AuthResponse {
    let (status, response) = call(
        Method::POST,
        format!("http://{addr}/v1/auth/register"),
        None,
        Some(
            v1::RegisterRequest {
                username: name.into(),
                password: "correct horse".into(),
                device_name: "test".into(),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    response
}

async fn direct(addr: SocketAddr, token: &str, user: &str) -> String {
    let (status, response): (_, v1::Conversation) = call(
        Method::POST,
        format!("http://{addr}/v1/conversations/direct"),
        Some(token),
        Some(
            v1::CreateDirectRequest {
                user_id: user.into(),
            }
            .encode_to_vec(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    response.conversation_id
}

async fn upload(
    addr: SocketAddr,
    token: &str,
    conv: &str,
    id: uuid::Uuid,
    name: &str,
    body: Vec<u8>,
) -> (StatusCode, v1::Attachment) {
    let mut url = reqwest::Url::parse(&format!(
        "http://{addr}/v1/conversations/{conv}/attachments"
    ))
    .unwrap();
    url.query_pairs_mut()
        .append_pair("id", &id.to_string())
        .append_pair("name", name);
    let response = http()
        .put(url)
        .bearer_auth(token)
        .header("content-type", "application/octet-stream")
        .body(body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    (
        status,
        v1::Attachment::decode(response.bytes().await.unwrap()).unwrap_or_default(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attachments_are_authorized_idempotent_verified_and_removed() {
    let dir = std::env::temp_dir().join(format!("tp-attachment-{}", uuid::Uuid::new_v4()));
    let Some(server) = Server::start(dir.clone(), 10 * 1024 * 1024, 25 * 1024 * 1024).await else {
        return;
    };
    let alice = register(server.addr, "attach_alice").await;
    let bob = register(server.addr, "attach_bob").await;
    let eve = register(server.addr, "attach_eve").await;
    let bob_user = bob.user.clone().unwrap();
    let conv = direct(server.addr, &alice.token, &bob_user.user_id).await;
    let id = uuid::Uuid::new_v4();
    let picture = include_bytes!("../../../assets/icon/turbo-pancake-64.png").to_vec();
    let (status, file) = upload(
        server.addr,
        &alice.token,
        &conv,
        id,
        "../фото.png",
        picture.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(file.file_name, "фото.png");
    assert_eq!(file.content_type, "image/png");
    assert_eq!(file.sha256.len(), 64);
    assert_eq!(file.size_bytes as usize, picture.len());
    let (status, repeated) = upload(
        server.addr,
        &alice.token,
        &conv,
        id,
        "фото.png",
        picture.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(repeated, file);
    let (status, _, _) = raw_get(server.addr, id, &eve.token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, message): (_, v1::ChatMessage) = call(
        Method::POST,
        format!("http://{}/v1/conversations/{conv}/messages", server.addr),
        Some(&alice.token),
        Some(
            v1::SendMessageRequest {
                client_nonce: "file-1".into(),
                body: String::new(),
                reply_to_id: String::new(),
                attachment_id: file.attachment_id.clone(),
                sticker: String::new(),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(message.attachment, Some(file.clone()));
    let (status, received, headers) = raw_get(server.addr, id, &bob.token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(received, picture);
    assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
    assert!(
        headers
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("attachment")
    );
    let (status, empty): (_, v1::ChatMessage) = call(
        Method::POST,
        format!("http://{}/v1/conversations/{conv}/messages", server.addr),
        Some(&alice.token),
        Some(
            v1::SendMessageRequest {
                client_nonce: "empty".into(),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(empty.body.is_empty());
    let (status, _): (_, v1::ChatMessage) = call(
        Method::DELETE,
        format!(
            "http://{}/v1/conversations/{conv}/messages/{}",
            server.addr, message.message_id
        ),
        Some(&alice.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!dir.join(id.to_string()).exists());
    let (status, _, _) = raw_get(server.addr, id, &bob.token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploads_enforce_limits_quota_and_safe_content_type() {
    let dir = std::env::temp_dir().join(format!("tp-attachment-limits-{}", uuid::Uuid::new_v4()));
    let Some(server) = Server::start(dir.clone(), 16, 16).await else {
        return;
    };
    let alice = register(server.addr, "attach_limit").await;
    let bob = register(server.addr, "attach_limit_peer").await;
    let conv = direct(server.addr, &alice.token, &bob.user.unwrap().user_id).await;
    let (status, file) = upload(
        server.addr,
        &alice.token,
        &conv,
        uuid::Uuid::new_v4(),
        "too-big.bin",
        vec![0; 17],
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(!file.image);
    let id = uuid::Uuid::new_v4();
    let (status, file) = upload(
        server.addr,
        &alice.token,
        &conv,
        id,
        "page.html",
        b"<html>".into(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(file.content_type, "application/octet-stream");
    assert!(!file.image);
    let (status, _) = upload(
        server.addr,
        &alice.token,
        &conv,
        uuid::Uuid::new_v4(),
        "another.txt",
        vec![1; 12],
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(!dir.join(format!("{id}.part")).exists());
}
