//! Two messenger clients (the real `Service`: engine + cache + WebSocket) against a real
//! app-server and PostgreSQL: exchange, receipts, offline sends, server and client
//! restarts, missed events, blocks, revoked sessions (S5 acceptance, headless part).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use tokio::sync::mpsc;
use turbo_pancake_app_server::Config;
use turbo_pancake_app_server::ratelimit::Limits;
use turbo_pancake_messenger_client::{
    Command, ConversationView, IncomingMessage, MessageState, MessageView, PinView, SearchHit,
    SearchQuery, ServerInfo, Service, ServiceConfig, Status, Update,
};
use turbo_pancake_protocol::v1;

// Generous: thirteen servers with two clients each run at once (slow CI runners too).
const WAIT: Duration = Duration::from_secs(30);

struct Server {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

async fn serve(db: &str, addr: Option<SocketAddr>) -> (SocketAddr, Server) {
    serve_config(db, addr, None).await
}

async fn serve_config(
    db: &str,
    addr: Option<SocketAddr>,
    attachments: Option<PathBuf>,
) -> (SocketAddr, Server) {
    let config = Config {
        attachment_dir: attachments,
        database_url: Some(db.to_owned()),
        database_pool: 8,
        limits: Limits::relaxed(),
        media_udp: false,
        ..Default::default()
    };
    let listener = match addr {
        // Restart on the same port (clients reconnect to the address they know).
        Some(a) => loop {
            match tokio::net::TcpListener::bind(a).await {
                Ok(l) => break l,
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        },
        None => tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(),
    };
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let result = turbo_pancake_app_server::serve(listener, config, async {
            let _ = rx.await;
        })
        .await;
        if let Err(e) = &result {
            eprintln!("test server failed: {e}");
        }
        result
    });
    (
        addr,
        Server {
            stop: Some(tx),
            task,
        },
    )
}

impl Server {
    async fn stop(mut self) {
        let _ = self.stop.take().unwrap().send(());
        let _ = tokio::time::timeout(WAIT, self.task).await;
    }
}

/// A client and the latest state its updates described.
struct Client {
    service: Option<Service>,
    rx: mpsc::UnboundedReceiver<Update>,
    status: Status,
    user: Option<v1::User>,
    token: String,
    signed_out: Option<String>,
    conversations: Vec<ConversationView>,
    messages: HashMap<String, Vec<MessageView>>,
    opened: Option<String>,
    closed: Vec<String>,
    calls: Vec<v1::ConversationCall>,
    ready: Option<v1::CallParticipation>,
    echo: Option<v1::CallParticipation>,
    errors: Vec<String>,
    /// Live messages from others (notification cues).
    incoming: Vec<IncomingMessage>,
    files: HashMap<String, PathBuf>,
    history: HashMap<String, bool>,
    server: Option<ServerInfo>,
    // 2.x answers.
    pins: HashMap<String, Vec<PinView>>,
    search: Option<(Vec<SearchHit>, bool)>,
    media: HashMap<String, Vec<v1::ChatMessage>>,
    previews: HashMap<String, Option<v1::LinkPreview>>,
    thumbnails: HashMap<String, PathBuf>,
    avatars: HashMap<String, PathBuf>,
    friends: Option<Vec<v1::User>>,
    privacy: Option<bool>,
    saved_notices: Vec<String>,
    /// `ExportHistory` answers: conversation → message bodies.
    exports: HashMap<String, Vec<String>>,
}

fn cache_dir(name: &str) -> PathBuf {
    // In the build directory (drive with space), unique per test process.
    let exe = std::env::current_exe().unwrap();
    exe.parent()
        .unwrap()
        .join(format!("tp-client-{}", std::process::id()))
        .join(name)
}

impl Client {
    fn start(addr: SocketAddr, cache: &str) -> Self {
        Self::start_with_limit(addr, cache, 500)
    }

    fn start_with_limit(addr: SocketAddr, cache: &str, view_limit: u32) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let service = Service::start(
            ServiceConfig {
                server: format!("http://{addr}"),
                device_name: format!("test {cache}"),
                client_version: "test".into(),
                cache_dir: Some(cache_dir(cache)),
                view_limit,
                tls: None,
            },
            move |u| {
                let _ = tx.send(u);
            },
        );
        Self {
            service: Some(service),
            rx,
            status: Status::SignedOut,
            user: None,
            token: String::new(),
            signed_out: None,
            conversations: Vec::new(),
            messages: HashMap::new(),
            opened: None,
            closed: Vec::new(),
            calls: Vec::new(),
            ready: None,
            echo: None,
            errors: Vec::new(),
            incoming: Vec::new(),
            files: HashMap::new(),
            history: HashMap::new(),
            server: None,
            pins: HashMap::new(),
            search: None,
            media: HashMap::new(),
            previews: HashMap::new(),
            thumbnails: HashMap::new(),
            avatars: HashMap::new(),
            friends: None,
            privacy: None,
            saved_notices: Vec::new(),
            exports: HashMap::new(),
        }
    }

    fn cmd(&self, c: Command) {
        self.service.as_ref().unwrap().send(c);
    }

    fn apply(&mut self, u: Update) {
        match u {
            Update::Calls(c) => self.calls = c,
            Update::CallReady { participation, .. } => self.ready = Some(participation),
            Update::EchoReady { participation, .. } => self.echo = Some(participation),
            Update::CallEvent(_) => {}
            Update::VoiceStateFailed { call_id, .. } => {
                self.errors
                    .push(format!("Failed to update voice state for {call_id}"));
            }
            Update::Status(s) => self.status = s,
            Update::SignedIn { user, token } => {
                self.user = Some(user);
                self.token = token;
                self.signed_out = None;
            }
            Update::SignedOut { reason } => self.signed_out = Some(reason),
            Update::Conversations(c) => self.conversations = c,
            Update::Messages {
                conversation_id,
                messages,
            } => {
                self.messages.insert(conversation_id, messages);
            }
            Update::Opened { conversation_id } => self.opened = Some(conversation_id),
            Update::Closed { conversation_id } => {
                if self.opened.as_deref() == Some(conversation_id.as_str()) {
                    self.opened = None;
                }
                self.messages.remove(&conversation_id);
                self.closed.push(conversation_id);
            }
            Update::Error(e) => self.errors.push(e),
            Update::Incoming(m) => self.incoming.push(m),
            Update::History {
                conversation_id,
                has_more,
            } => {
                self.history.insert(conversation_id, has_more);
            }
            Update::AttachmentReady { id, path } | Update::Downloaded { id, path, .. } => {
                self.files.insert(id, path);
            }
            Update::Server(info) => self.server = Some(info),
            Update::Account { .. } => {}
            Update::Saved(text) => self.saved_notices.push(text),
            Update::Pins {
                conversation_id,
                pins,
            } => {
                self.pins.insert(conversation_id, pins);
            }
            Update::SearchResults { hits, offline, .. } => self.search = Some((hits, offline)),
            Update::Media { kind, messages, .. } => {
                self.media.insert(kind, messages);
            }
            Update::LinkPreview { url, preview } => {
                self.previews.insert(url, preview);
            }
            Update::ThumbnailReady { id, path } => {
                self.thumbnails.insert(id, path);
            }
            Update::AvatarReady { hash, size, path } => {
                self.avatars.insert(format!("{hash}-{size}"), path);
            }
            Update::Friends(list) => self.friends = Some(list),
            Update::Privacy { last_seen_hidden } => self.privacy = Some(last_seen_hidden),
            Update::Export {
                conversation_id,
                messages,
            } => {
                self.exports.insert(
                    conversation_id,
                    messages.into_iter().map(|m| m.body).collect(),
                );
            }
        }
    }

    /// Applies updates until `pred` holds.
    async fn until(&mut self, what: &str, pred: impl Fn(&Client) -> bool) {
        let end = tokio::time::Instant::now() + WAIT;
        while !pred(self) {
            match tokio::time::timeout_at(end, self.rx.recv()).await {
                Ok(Some(u)) => self.apply(u),
                _ => panic!(
                    "timed out waiting for {what}; status {:?}, errors {:?}, history {:?}, message counts {:?}",
                    self.status,
                    self.errors,
                    self.history,
                    self.messages.values().map(Vec::len).collect::<Vec<_>>()
                ),
            }
        }
    }

    async fn sign_up(&mut self, name: &str) {
        self.cmd(Command::Register {
            username: name.into(),
            password: "correct horse".into(),
            display_name: name.to_uppercase(),
        });
        self.until("online", |c| c.status == Status::Online).await;
    }

    fn msgs(&self, conv: &str) -> &[MessageView] {
        self.messages.get(conv).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Texts of the members' own messages (service lines left out).
    fn bodies(&self, conv: &str) -> Vec<String> {
        self.texts(conv).iter().map(|m| m.body.clone()).collect()
    }

    fn texts(&self, conv: &str) -> Vec<&MessageView> {
        self.msgs(conv)
            .iter()
            .filter(|m| m.service.is_none())
            .collect()
    }

    /// Readable texts of the service lines (group events, calls).
    fn lines(&self, conv: &str) -> Vec<String> {
        self.msgs(conv)
            .iter()
            .filter(|m| m.service.is_some())
            .map(|m| m.body.clone())
            .collect()
    }

    fn conv(&self, id: &str) -> Option<&ConversationView> {
        self.conversations.iter().find(|c| c.id == id)
    }

    async fn stop(&mut self) {
        let s = self.service.take();
        tokio::task::spawn_blocking(move || drop(s)).await.unwrap();
    }
}

fn database() -> Option<String> {
    let url = turbo_pancake_pg_test::database_url();
    if url.is_none() {
        eprintln!("skipped: no PostgreSQL");
    }
    url
}

/// alice and bob signed in with a direct conversation open on alice's side.
async fn pair(addr: SocketAddr, tag: &str) -> (Client, Client, String) {
    pair_limited(addr, tag, 500).await
}

async fn pair_limited(addr: SocketAddr, tag: &str, limit: u32) -> (Client, Client, String) {
    let mut alice = Client::start_with_limit(addr, &format!("{tag}-alice"), limit);
    let mut bob = Client::start_with_limit(addr, &format!("{tag}-bob"), limit);
    alice.sign_up("alice").await;
    bob.sign_up("bob").await;
    alice.cmd(Command::StartDirect {
        username: "@Bob".into(),
    });
    alice
        .until("conversation opened", |c| c.opened.is_some())
        .await;
    let conv = alice.opened.clone().unwrap();
    bob.until("conversation appears for bob", |c| c.conv(&conv).is_some())
        .await;
    (alice, bob, conv)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn exchange_receipts_edit_delete_and_presence() {
    let Some(db) = database() else { return };
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair(addr, "exchange").await;
    alice
        .until("titled by the peer", |c| {
            c.conv(&conv).is_some_and(|v| v.title == "BOB")
        })
        .await;
    alice
        .until("bob online", |c| c.conv(&conv).is_some_and(|v| v.online))
        .await;

    // alice → bob; bob has not opened it: unread 1, alice sees "delivered".
    alice.cmd(Command::Send {
        conversation_id: conv.clone(),
        body: "привет 👋".into(),
        reply_to_id: String::new(),
    });
    bob.until("unread 1", |c| {
        c.conv(&conv)
            .is_some_and(|v| v.unread == 1 && v.last_text == "привет 👋")
    })
    .await;
    alice
        .until("delivered", |c| {
            c.msgs(&conv)
                .last()
                .is_some_and(|m| m.state == MessageState::Delivered)
        })
        .await;
    bob.until("live incoming cue", |c| c.incoming.len() == 1)
        .await;
    assert_eq!(bob.incoming[0].conversation_id, conv);
    assert_eq!(bob.incoming[0].author_name, "ALICE");
    assert_eq!(bob.incoming[0].body, "привет 👋");

    // bob opens it: read on both sides; replies.
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    bob.until("unread 0", |c| c.conv(&conv).is_some_and(|v| v.unread == 0))
        .await;
    alice
        .until("read", |c| {
            c.msgs(&conv)
                .last()
                .is_some_and(|m| m.state == MessageState::Read)
        })
        .await;
    bob.until("bob's view", |c| c.msgs(&conv).len() == 1).await;
    let first_id = bob.msgs(&conv)[0].message_id.clone();
    bob.cmd(Command::Send {
        conversation_id: conv.clone(),
        body: "hi!".into(),
        reply_to_id: first_id.clone(),
    });
    alice
        .until("reply arrives", |c| c.msgs(&conv).len() == 2)
        .await;
    let reply = alice.msgs(&conv)[1].reply.clone().unwrap();
    assert_eq!(
        (reply.author_name.as_str(), reply.text.as_str()),
        ("ALICE", "привет 👋")
    );

    // Edit and delete for everyone reach bob's view (and cache).
    alice.cmd(Command::Edit {
        conversation_id: conv.clone(),
        message_id: first_id.clone(),
        body: "привет, Боб".into(),
    });
    bob.until("edit", |c| {
        c.msgs(&conv)
            .first()
            .is_some_and(|m| m.body == "привет, Боб" && m.edited)
    })
    .await;
    alice.cmd(Command::Delete {
        conversation_id: conv.clone(),
        message_id: first_id.clone(),
    });
    bob.until("delete", |c| {
        c.msgs(&conv)
            .first()
            .is_some_and(|m| m.deleted && m.body.is_empty())
    })
    .await;
    bob.until("reply quote shows deleted", |c| {
        c.msgs(&conv)
            .get(1)
            .and_then(|m| m.reply.clone())
            .is_some_and(|r| r.deleted)
    })
    .await;

    // Edits and deletions are no new messages; own messages never are.
    assert_eq!(bob.incoming.len(), 1, "bob: alice's one message");
    alice
        .until("bob's reply cue", |c| c.incoming.len() == 1)
        .await;
    assert_eq!(alice.incoming[0].body, "hi!");

    // bob closes the app: alice sees him offline.
    bob.stop().await;
    alice
        .until("bob offline", |c| c.conv(&conv).is_some_and(|v| !v.online))
        .await;
    alice.stop().await;
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn group_services_sync_members_rights_removal_and_offline_rename() {
    let db = database().expect("S6 requires PostgreSQL");
    let (addr, srv) = serve(&db, None).await;
    let mut alice = Client::start(addr, "groups-alice");
    let mut bob = Client::start(addr, "groups-bob");
    let mut cara = Client::start(addr, "groups-cara");
    alice.sign_up("alice").await;
    bob.sign_up("bob").await;
    cara.sign_up("cara").await;
    alice.cmd(Command::CreateGroup {
        title: "Первое имя".into(),
        usernames: vec!["@BOB".into()],
    });
    alice
        .until("group opened with creator controls", |c| {
            c.opened.as_ref().is_some_and(|id| {
                c.conv(id).is_some_and(|v| {
                    v.kind == v1::ConversationKind::Group && v.can_manage && v.members.len() == 2
                })
            })
        })
        .await;
    let cid = alice.opened.clone().unwrap();
    bob.until("group invitation", |c| {
        c.conv(&cid)
            .is_some_and(|v| !v.can_manage && v.peer_user_id.is_empty())
    })
    .await;
    alice.cmd(Command::AddGroupMember {
        conversation_id: cid.clone(),
        username: " @Cara ".into(),
    });
    cara.until("joined group", |c| {
        c.conv(&cid).is_some_and(|v| v.members.len() == 3)
    })
    .await;
    // Any member renames (a group of friends); removing stays with the creator.
    bob.cmd(Command::RenameGroup {
        conversation_id: cid.clone(),
        title: "Имя от Боба".into(),
    });
    alice
        .until("member rename", |c| {
            c.conv(&cid).is_some_and(|v| v.title == "Имя от Боба")
        })
        .await;
    bob.cmd(Command::Open {
        conversation_id: Some(cid.clone()),
    });
    alice.cmd(Command::Send {
        conversation_id: cid.clone(),
        body: "История 👋".into(),
        reply_to_id: String::new(),
    });
    bob.until("group history", |c| c.bodies(&cid) == ["История 👋"])
        .await;
    bob.cmd(Command::SaveDraft {
        conversation_id: cid.clone(),
        body: "несохранённый ввод".into(),
        reply_to_id: String::new(),
    });
    // A rename refetches the list and exposes the saved draft without changing it.
    alice.cmd(Command::RenameGroup {
        conversation_id: cid.clone(),
        title: "Второе имя".into(),
    });
    bob.until("renamed with draft preserved", |c| {
        c.conv(&cid)
            .is_some_and(|v| v.title == "Второе имя" && v.draft == "несохранённый ввод")
    })
    .await;

    let cara_token = cara.token.clone();
    let cara_user = cara.user.clone().unwrap();
    cara.stop().await;
    alice.cmd(Command::RenameGroup {
        conversation_id: cid.clone(),
        title: "Офлайн изменение".into(),
    });
    alice
        .until("rename committed", |c| {
            c.conv(&cid).is_some_and(|v| v.title == "Офлайн изменение")
        })
        .await;
    alice.cmd(Command::Send {
        conversation_id: cid.clone(),
        body: "пока нет связи".into(),
        reply_to_id: String::new(),
    });
    alice
        .until("second message committed", |c| {
            c.texts(&cid).len() == 2 && c.texts(&cid)[1].server_sequence > 0
        })
        .await;
    let mut cara = Client::start(addr, "groups-cara");
    cara.cmd(Command::Resume {
        token: cara_token,
        user: cara_user,
    });
    cara.until("offline metadata recovered", |c| {
        c.status == Status::Online
            && c.conv(&cid)
                .is_some_and(|v| v.title == "Офлайн изменение" && v.members.len() == 3)
    })
    .await;
    cara.cmd(Command::Open {
        conversation_id: Some(cid.clone()),
    });
    cara.until("offline history recovered exactly", |c| {
        c.bodies(&cid) == ["История 👋", "пока нет связи"]
    })
    .await;

    alice.cmd(Command::RemoveGroupMember {
        conversation_id: cid.clone(),
        user_id: bob.user.as_ref().unwrap().user_id.clone(),
    });
    bob.until("open group closed and removed history cleared", |c| {
        c.conv(&cid).is_none() && c.closed.contains(&cid) && c.msgs(&cid).is_empty()
    })
    .await;
    assert_eq!(
        bob.status,
        Status::Online,
        "removal is not an account logout"
    );
    alice.cmd(Command::AddGroupMember {
        conversation_id: cid.clone(),
        username: "bob".into(),
    });
    bob.until("re-added without draft", |c| {
        c.conv(&cid)
            .is_some_and(|v| v.members.len() == 3 && v.draft.is_empty())
    })
    .await;
    bob.cmd(Command::Open {
        conversation_id: Some(cid.clone()),
    });
    bob.until("same two messages after re-add", |c| {
        c.bodies(&cid) == ["История 👋", "пока нет связи"]
    })
    .await;
    assert!(bob.errors.is_empty());
    assert!(cara.errors.is_empty());
    assert!(alice.errors.is_empty());
    alice.stop().await;
    bob.stop().await;
    cara.stop().await;
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn call_service_invite_join_switch_leave_and_chat_continuity() {
    let db = database().expect("S6 requires PostgreSQL");
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, cid) = pair(addr, "call-service").await;
    alice.cmd(Command::StartCall {
        conversation_id: cid.clone(),
    });
    alice
        .until("direct participation ready", |c| c.ready.is_some())
        .await;
    let first = alice.ready.take().unwrap();
    alice.cmd(Command::SaveDraft {
        conversation_id: cid.clone(),
        body: "retained while in call".into(),
        reply_to_id: String::new(),
    });
    alice.cmd(Command::Open {
        conversation_id: None,
    });
    alice
        .until("saved draft snapshot supersedes earlier open view", |c| {
            c.conv(&cid)
                .is_some_and(|v| v.draft == "retained while in call")
        })
        .await;
    alice.cmd(Command::Open {
        conversation_id: Some(cid.clone()),
    });
    let call_id = first.call.unwrap().call_id;
    bob.until("incoming direct call", |c| {
        c.calls.iter().any(|call| {
            call.call_id == call_id && call.state == v1::ConversationCallState::Inviting as i32
        })
    })
    .await;
    bob.cmd(Command::JoinCall {
        call_id: call_id.clone(),
    });
    bob.until("accept ready", |c| c.ready.is_some()).await;
    let b_part = bob.ready.take().unwrap();
    alice
        .until("both accounts in call", |c| {
            c.calls
                .iter()
                .any(|call| call.call_id == call_id && call.participants.len() == 2)
        })
        .await;
    alice.cmd(Command::Send {
        conversation_id: cid.clone(),
        body: "chat during call".into(),
        reply_to_id: String::new(),
    });
    alice
        .until("chat saved during call", |c| {
            c.texts(&cid).len() == 1 && c.texts(&cid)[0].server_sequence > 0
        })
        .await;
    alice.cmd(Command::CreateGroup {
        title: "switch target".into(),
        usernames: vec!["bob".into()],
    });
    alice
        .until("new group opened", |c| {
            c.opened.as_deref().is_some_and(|id| id != cid)
        })
        .await;
    let group_id = alice.opened.clone().unwrap();
    alice.cmd(Command::StartCall {
        conversation_id: group_id.clone(),
    });
    alice.until("group call ready", |c| c.ready.is_some()).await;
    let second = alice.ready.take().unwrap();
    bob.until("old call kept only for Bob", |c| {
        c.calls
            .iter()
            .any(|call| call.call_id == call_id && call.participants.len() == 1)
    })
    .await;
    bob.cmd(Command::LeaveCall {
        call_id,
        participation_id: b_part.participation_id,
    });
    alice.cmd(Command::LeaveCall {
        call_id: second.call.unwrap().call_id,
        participation_id: second.participation_id,
    });
    alice.until("no active calls", |c| c.calls.is_empty()).await;
    alice.cmd(Command::Open {
        conversation_id: Some(cid.clone()),
    });
    alice
        .until("history unchanged after calls", |c| {
            c.bodies(&cid) == ["chat during call"]
        })
        .await;
    assert!(alice.errors.is_empty());
    assert!(bob.errors.is_empty());
    alice.stop().await;
    bob.stop().await;
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn group_offline_removal_purges_pending_and_stale_events_cannot_restore_access() {
    use turbo_pancake_messenger_client::{Engine, api::Api, cache::Cache};
    use v1::server_envelope::Body as S;

    let db = database().expect("S6 requires PostgreSQL");
    let (addr, srv) = serve(&db, None).await;
    let mut api = Api::new(&format!("http://{addr}"));
    // The server may still be applying migrations after serve returns.
    let alice = tokio::time::timeout(WAIT, async {
        loop {
            if let Ok(a) = api
                .register(&v1::RegisterRequest {
                    username: "alice".into(),
                    password: "correct horse".into(),
                    ..Default::default()
                })
                .await
            {
                break a;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    let bob = api
        .register(&v1::RegisterRequest {
            username: "bob".into(),
            password: "correct horse".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    api.set_token(Some(alice.token));
    let cid = api
        .create_group("Удаление офлайн", &["bob".into()])
        .await
        .unwrap()
        .conversation_id;
    let original = api
        .send_message(
            &cid,
            &v1::SendMessageRequest {
                client_nonce: "existing".into(),
                body: "existing history".into(),
                reply_to_id: String::new(),
                attachment_id: String::new(),
                sticker: String::new(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let mut bob_api = Api::new(&format!("http://{addr}"));
    bob_api.set_token(Some(bob.token));
    let bob_user = bob.user.unwrap();
    let mut engine = Engine::new(bob_api, Cache::in_memory().unwrap(), bob_user.clone());
    engine.sync().await.unwrap();
    engine.open(Some(&cid)).await.unwrap();
    engine.save_draft(&cid, "private draft", "").unwrap();
    engine.queue_send(&cid, "queued while offline", "").unwrap();
    assert_eq!(engine.cache.pending().unwrap().len(), 1);
    // No WebSocket: removal's invalidation is missed by this client.
    api.remove_group_member(&cid, &bob_user.user_id)
        .await
        .unwrap();
    let changes = engine.sync().await.unwrap();
    assert_eq!(changes.closed.as_deref(), Some(cid.as_str()));
    assert_eq!(engine.open_conversation(), None);
    assert!(engine.cache.pending().unwrap().is_empty());
    assert_eq!(
        engine.cache.draft(&cid).unwrap(),
        (String::new(), String::new())
    );
    assert!(engine.cache.messages(&cid, None, 100).unwrap().is_empty());
    assert!(engine.cache.members(&cid).unwrap().is_empty());
    assert!(
        engine
            .cache
            .message(&original.message_id)
            .unwrap()
            .is_none()
    );
    assert!(engine.queue_send(&cid, "forbidden", "").is_err());
    assert!(
        engine
            .save_draft(&cid, "stale composer callback", "")
            .is_err()
    );
    engine
        .on_event(S::MessageCreated(v1::MessageEvent {
            message: Some(original.clone()),
        }))
        .await
        .unwrap();
    assert!(
        engine.cache.conversation(&cid).unwrap().is_none(),
        "stale event cannot recreate a removed group"
    );
    api.add_group_member(&cid, "bob").await.unwrap();
    engine.sync().await.unwrap();
    let page = api.changes(&cid, 0, 100).await.unwrap();
    assert_eq!(
        page.messages.iter().filter(|m| m.service.is_none()).count(),
        1,
        "queued pre-removal send was never retried on re-add"
    );
    let views = engine.message_views(&cid, 100).unwrap();
    let texts: Vec<_> = views.iter().filter(|m| m.service.is_none()).collect();
    assert_eq!(texts[0].message_id, original.message_id);
    assert!(engine.cache.pending().unwrap().is_empty());
    // Remove AND re-add while offline: list membership is present at reconnect,
    // so only its revision exposes the intervening loss of access.
    engine.open(Some(&cid)).await.unwrap();
    engine
        .queue_send(&cid, "must not survive a hidden membership gap", "")
        .unwrap();
    engine
        .save_draft(&cid, "draft across membership gap", "")
        .unwrap();
    let revision = engine
        .cache
        .members(&cid)
        .unwrap()
        .into_iter()
        .find(|m| m.user_id == bob_user.user_id)
        .unwrap()
        .membership_revision;
    api.remove_group_member(&cid, &bob_user.user_id)
        .await
        .unwrap();
    api.add_group_member(&cid, "bob").await.unwrap();
    let ch = engine.sync().await.unwrap();
    assert_eq!(ch.closed.as_deref(), Some(cid.as_str()));
    assert!(engine.cache.pending().unwrap().is_empty());
    assert_eq!(
        engine.cache.draft(&cid).unwrap(),
        (String::new(), String::new())
    );
    assert_eq!(
        engine
            .cache
            .members(&cid)
            .unwrap()
            .into_iter()
            .find(|m| m.user_id == bob_user.user_id)
            .unwrap()
            .membership_revision,
        revision + 1
    );
    let page = api.changes(&cid, 0, 100).await.unwrap();
    assert_eq!(
        page.messages.iter().filter(|m| m.service.is_none()).count(),
        1
    );
    let authored = engine
        .api
        .send_message(
            &cid,
            &v1::SendMessageRequest {
                client_nonce: "removed-author".into(),
                body: "former member message".into(),
                reply_to_id: String::new(),
                attachment_id: String::new(),
                sticker: String::new(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    api.remove_group_member(&cid, &bob_user.user_id)
        .await
        .unwrap();
    let mut fresh_api = Api::new(&format!("http://{addr}"));
    let cara = fresh_api
        .register(&v1::RegisterRequest {
            username: "cara".into(),
            password: "correct horse".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    api.add_group_member(&cid, "cara").await.unwrap();
    fresh_api.set_token(Some(cara.token));
    let mut fresh = Engine::new(fresh_api, Cache::in_memory().unwrap(), cara.user.unwrap());
    fresh.sync().await.unwrap();
    let history = fresh.message_views(&cid, 100).unwrap();
    let former = history
        .iter()
        .find(|m| m.message_id == authored.message_id)
        .unwrap();
    assert_eq!(
        former.author_name, "bob",
        "fresh caches retain removed authors' names"
    );
    assert_eq!(former.body, "former member message");
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offline_sends_server_restart_and_client_restart_without_duplicates() {
    let Some(db) = database() else { return };
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair(addr, "restart").await;
    for i in 0..3 {
        alice.cmd(Command::Send {
            conversation_id: conv.clone(),
            body: format!("before {i}"),
            reply_to_id: String::new(),
        });
    }
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    bob.until("3 messages", |c| c.msgs(&conv).len() == 3).await;

    // Server goes down: both clients notice; alice keeps typing — her messages wait as
    // pending (optimistic UI), the draft-free input keeps working.
    srv.stop().await;
    alice
        .until("reconnecting", |c| {
            matches!(c.status, Status::Reconnecting { .. })
        })
        .await;
    alice.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    for i in 0..2 {
        alice.cmd(Command::Send {
            conversation_id: conv.clone(),
            body: format!("offline {i}"),
            reply_to_id: String::new(),
        });
    }
    alice
        .until("2 pending", |c| {
            c.msgs(&conv)
                .iter()
                .filter(|m| m.state == MessageState::Pending)
                .count()
                == 2
        })
        .await;

    // bob closes his client while the server is down (his token stays stored).
    let (token, user) = (bob.token.clone(), bob.user.clone().unwrap());
    bob.stop().await;

    // Server back on the same address and database.
    let (_, srv) = serve(&db, Some(addr)).await;
    alice
        .until("online again", |c| c.status == Status::Online)
        .await;
    alice
        .until("pending sent", |c| {
            c.msgs(&conv).len() == 5 && c.msgs(&conv).iter().all(|m| m.server_sequence > 0)
        })
        .await;

    // bob restarts from his cache: history at once (from SQLite), then exactly the two
    // new messages, no duplicates, in server order.
    let mut bob = Client::start(addr, "restart-bob");
    bob.cmd(Command::Resume { token, user });
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    bob.until("history from cache and server", |c| {
        c.msgs(&conv).len() == 5
    })
    .await;
    assert_eq!(
        bob.bodies(&conv),
        ["before 0", "before 1", "before 2", "offline 0", "offline 1"]
    );
    let seqs: Vec<i64> = bob.msgs(&conv).iter().map(|m| m.server_sequence).collect();
    assert_eq!(seqs, [1, 2, 3, 4, 5]);
    // Stays exactly 5 after more resyncs (status flips) and a reopen.
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(u) = bob.rx.try_recv() {
        bob.apply(u);
    }
    assert_eq!(bob.msgs(&conv).len(), 5);
    alice.stop().await;
    bob.stop().await;
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn resume_shows_the_cache_offline_and_catches_up() {
    let Some(db) = database() else { return };
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair(addr, "resume").await;
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    alice.cmd(Command::Send {
        conversation_id: conv.clone(),
        body: "one".into(),
        reply_to_id: String::new(),
    });
    bob.until("one", |c| c.msgs(&conv).len() == 1).await;
    let (token, user) = (bob.token.clone(), bob.user.clone().unwrap());
    bob.stop().await;

    // While bob is away, alice sends 30 more (bob misses all their events).
    for i in 0..30 {
        alice.cmd(Command::Send {
            conversation_id: conv.clone(),
            body: format!("m{i}"),
            reply_to_id: String::new(),
        });
    }
    alice
        .until("all sent", |c| {
            c.msgs(&conv).len() == 31 && c.msgs(&conv).iter().all(|m| m.server_sequence > 0)
        })
        .await;

    // Server down, bob starts: his cache shows the conversation without the server.
    srv.stop().await;
    let mut bob = Client::start(addr, "resume-bob");
    bob.cmd(Command::Resume {
        token: token.clone(),
        user: user.clone(),
    });
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    bob.until("cached history offline", |c| c.bodies(&conv) == ["one"])
        .await;
    assert_ne!(bob.status, Status::Online);

    // Server back: bob catches up from the change feed, exactly once.
    let (_, srv) = serve(&db, Some(addr)).await;
    bob.until("caught up", |c| c.msgs(&conv).len() == 31).await;
    let mut seqs: Vec<i64> = bob.msgs(&conv).iter().map(|m| m.server_sequence).collect();
    seqs.dedup();
    assert_eq!(seqs, (1..=31).collect::<Vec<_>>());
    alice
        .until("alice sees bob's read", |c| {
            c.msgs(&conv)
                .last()
                .is_some_and(|m| m.state == MessageState::Read)
        })
        .await;
    alice.stop().await;
    bob.stop().await;
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blocked_send_fails_visibly_and_revoked_session_signs_out() {
    let Some(db) = database() else { return };
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair(addr, "block").await;
    let alice_id = alice.user.clone().unwrap().user_id;
    bob.cmd(Command::Block {
        user_id: alice_id.clone(),
        blocked: true,
    });
    bob.until("blocked flag", |c| {
        c.conv(&conv)
            .is_some_and(|v| v.blocked_by_me && !v.can_send)
    })
    .await;
    alice
        .until("cannot send", |c| {
            c.conv(&conv).is_some_and(|v| !v.can_send)
        })
        .await;
    alice.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    alice.cmd(Command::Send {
        conversation_id: conv.clone(),
        body: "let me talk".into(),
        reply_to_id: String::new(),
    });
    alice
        .until("failed with reason", |c| {
            c.msgs(&conv).last().is_some_and(|m| {
                m.state == MessageState::Failed("you cannot message this user".into())
            })
        })
        .await;
    // Discard removes it; unblock lets a new one through.
    let nonce = alice.msgs(&conv).last().unwrap().key.clone();
    alice.cmd(Command::Discard { nonce });
    alice.until("discarded", |c| c.msgs(&conv).is_empty()).await;
    bob.cmd(Command::Block {
        user_id: alice_id,
        blocked: false,
    });
    alice
        .until("can send again", |c| {
            c.conv(&conv).is_some_and(|v| v.can_send)
        })
        .await;
    alice.cmd(Command::Send {
        conversation_id: conv.clone(),
        body: "thanks".into(),
        reply_to_id: String::new(),
    });
    alice
        .until("sent", |c| {
            c.msgs(&conv).last().is_some_and(|m| m.server_sequence == 1)
        })
        .await;

    // alice's session is ended from another device: her client signs out and the local
    // history file is removed.
    let api = turbo_pancake_messenger_client::api::Api::new(&format!("http://{addr}"));
    let other = api
        .login(&v1::LoginRequest {
            username: "alice".into(),
            password: "correct horse".into(),
            device_name: "other".into(),
        })
        .await
        .unwrap();
    let mut api = api;
    api.set_token(Some(other.token));
    let sessions = api.sessions().await.unwrap();
    let first = sessions.sessions.iter().find(|s| !s.current).unwrap();
    api.revoke_session(&first.session_id).await.unwrap();
    alice.until("signed out", |c| c.signed_out.is_some()).await;
    alice
        .until("status signed out", |c| c.status == Status::SignedOut)
        .await;
    let file = std::fs::read_dir(cache_dir("block-alice"))
        .unwrap()
        .flatten()
        .flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten())
        .filter(|f| f.path().extension().is_some_and(|e| e == "sqlite3"))
        .count();
    assert_eq!(file, 0, "cache wiped after the session ended");
    alice.stop().await;
    bob.stop().await;
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn file_survives_offline_restart_and_download_is_verified() {
    let Some(db) = database() else { return };
    let dir = std::env::temp_dir().join(format!("tp-client-file-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("photo.png");
    let bytes = include_bytes!("../../../assets/icon/turbo-pancake-64.png").to_vec();
    std::fs::write(&source, &bytes).unwrap();
    let (addr, server) = serve_config(&db, None, Some(dir.clone())).await;
    let (mut alice, mut bob, conv) = pair(addr, "file").await;
    alice.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    server.stop().await;
    alice.cmd(Command::SendFile {
        conversation_id: conv.clone(),
        path: source.clone(),
        body: "Фото к звонку".into(),
        reply_to_id: String::new(),
    });
    alice
        .until("file is queued offline", |c| {
            c.msgs(&conv)
                .last()
                .is_some_and(|m| m.state == MessageState::Pending && m.attachment.is_some())
        })
        .await;
    let user = alice.user.clone().unwrap();
    let token = alice.token.clone();
    alice.stop().await;
    let (_, server) = serve_config(&db, Some(addr), Some(dir.clone())).await;
    let mut resumed = Client::start(addr, "file-alice");
    resumed.cmd(Command::Resume { token, user });
    resumed
        .until("resumed online", |c| c.status == Status::Online)
        .await;
    resumed.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    resumed
        .until("queued file sent after restart", |c| {
            c.msgs(&conv).last().is_some_and(|m| {
                matches!(
                    m.state,
                    MessageState::Sent | MessageState::Delivered | MessageState::Read
                ) && m.attachment.as_ref().is_some_and(|a| !a.sha256.is_empty())
            })
        })
        .await;
    let file = resumed
        .msgs(&conv)
        .last()
        .unwrap()
        .attachment
        .clone()
        .unwrap();
    assert!(file.image);
    bob.until("file reaches the other member", |c| {
        c.msgs(&conv).last().is_some_and(|m| {
            m.attachment
                .as_ref()
                .is_some_and(|a| a.attachment_id == file.attachment_id)
        })
    })
    .await;
    bob.cmd(Command::FetchAttachment {
        attachment: file.clone(),
        save_as: None,
    });
    bob.until("image downloaded", |c| {
        c.files.contains_key(&file.attachment_id)
    })
    .await;
    assert_eq!(
        std::fs::read(&bob.files[&file.attachment_id]).unwrap(),
        bytes
    );
    let destination = cache_dir("file-download").join("photo.png");
    let _ = std::fs::remove_file(&destination);
    bob.cmd(Command::FetchAttachment {
        attachment: file.clone(),
        save_as: Some(destination.clone()),
    });
    bob.until("explicit download", |c| {
        c.files.get(&file.attachment_id) == Some(&destination)
    })
    .await;
    assert_eq!(std::fs::read(destination).unwrap(), bytes);
    for client in [&mut bob, &mut resumed] {
        client.stop().await;
    }
    server.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn history_loads_older_pages_exactly_once() {
    let Some(db) = database() else { return };
    let (addr, server) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair_limited(addr, "history", 50).await;
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    for i in 0..120 {
        alice.cmd(Command::Send {
            conversation_id: conv.clone(),
            body: i.to_string(),
            reply_to_id: String::new(),
        });
    }
    bob.until("newest fifty", |c| {
        c.msgs(&conv).len() == 50 && c.msgs(&conv).last().is_some_and(|m| m.body == "119")
    })
    .await;
    let mut api = turbo_pancake_messenger_client::api::Api::new(&format!("http://{addr}"));
    api.set_token(Some(bob.token.clone()));
    let page = api.history(&conv, 0, 100).await.unwrap();
    assert_eq!(page.messages.len(), 100);
    assert!(page.has_more);
    bob.cmd(Command::LoadOlder {
        conversation_id: conv.clone(),
    });
    bob.until("first older page", |c| {
        c.msgs(&conv).len() == 100 && c.history.get(&conv) == Some(&true)
    })
    .await;
    bob.cmd(Command::LoadOlder {
        conversation_id: conv.clone(),
    });
    bob.until("last partial page", |c| {
        c.msgs(&conv).len() == 120 && c.history.get(&conv) == Some(&false)
    })
    .await;
    let messages = bob.msgs(&conv);
    assert_eq!(messages.first().unwrap().body, "0");
    assert_eq!(messages.last().unwrap().body, "119");
    let ids: std::collections::HashSet<_> = messages.iter().map(|m| &m.message_id).collect();
    assert_eq!(ids.len(), 120);
    alice.stop().await;
    bob.stop().await;
    server.stop().await;
}

// FEATURES_PLAN phase 1 through the real service: what the server can do, clearing and
// deleting a chat for oneself, service lines, leaving a group, a missed call.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn phase1_server_features_clear_leave_and_missed_call() {
    let db = database().expect("phase 1 requires PostgreSQL");
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair(addr, "phase1").await;
    alice
        .until("server abilities", |c| c.server.is_some())
        .await;
    let info = alice.server.clone().unwrap();
    assert!(info.has("leave_group") && info.has("clear_history"));
    assert!(!info.has("attachments"), "no file storage configured");

    for text in ["старое 1", "старое 2"] {
        bob.cmd(Command::Send {
            conversation_id: conv.clone(),
            body: text.into(),
            reply_to_id: String::new(),
        });
    }
    alice
        .until("history arrived", |c| c.bodies(&conv).len() == 2)
        .await;
    alice.cmd(Command::ClearHistory {
        conversation_id: conv.clone(),
        hide: false,
    });
    alice
        .until("cleared for alice only", |c| {
            c.msgs(&conv).is_empty() && c.conv(&conv).is_some_and(|v| v.unread == 0)
        })
        .await;
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    bob.until("bob keeps his copy", |c| c.bodies(&conv).len() == 2)
        .await;
    alice.cmd(Command::ClearHistory {
        conversation_id: conv.clone(),
        hide: true,
    });
    alice
        .until("chat deleted from the list", |c| c.conv(&conv).is_none())
        .await;
    bob.cmd(Command::Send {
        conversation_id: conv.clone(),
        body: "новое".into(),
        reply_to_id: String::new(),
    });
    alice
        .until("back with only the new message", |c| {
            c.conv(&conv).is_some_and(|v| v.last_text == "новое")
        })
        .await;
    alice.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    alice
        .until("only the new message", |c| c.bodies(&conv) == ["новое"])
        .await;

    // A call nobody answered: a line for both, a missed-call cue and count for bob.
    bob.cmd(Command::Open {
        conversation_id: None,
    });
    alice.cmd(Command::StartCall {
        conversation_id: conv.clone(),
    });
    alice.until("call ready", |c| c.ready.is_some()).await;
    let p = alice.ready.take().unwrap();
    alice.cmd(Command::LeaveCall {
        call_id: p.call.as_ref().unwrap().call_id.clone(),
        participation_id: p.participation_id.clone(),
    });
    alice
        .until("outgoing unanswered line", |c| {
            c.lines(&conv) == ["Звонок без ответа"]
        })
        .await;
    bob.until("missed call counted", |c| {
        c.conv(&conv)
            .is_some_and(|v| v.missed_calls == 1 && v.last_text == "Пропущенный звонок")
            && c.incoming.iter().any(|m| m.body == "Пропущенный звонок")
    })
    .await;

    // Group lines and leaving.
    alice.cmd(Command::CreateGroup {
        title: "Друзья".into(),
        usernames: vec!["bob".into()],
    });
    alice
        .until("group opened", |c| {
            c.opened.as_ref().is_some_and(|id| *id != conv)
        })
        .await;
    let gid = alice.opened.clone().unwrap();
    bob.until("group listed", |c| c.conv(&gid).is_some()).await;
    bob.cmd(Command::Open {
        conversation_id: Some(gid.clone()),
    });
    bob.until("creation line", |c| {
        c.lines(&gid) == ["ALICE создал(а) группу «Друзья»"]
    })
    .await;
    bob.cmd(Command::LeaveGroup {
        conversation_id: gid.clone(),
    });
    bob.until("left: gone from the list", |c| {
        c.conv(&gid).is_none() && c.msgs(&gid).is_empty()
    })
    .await;
    alice
        .until("goodbye line", |c| {
            c.lines(&gid).last().map(String::as_str) == Some("BOB покинул(а) группу")
                && c.conv(&gid).is_some_and(|v| v.members.len() == 1)
        })
        .await;
    assert!(alice.errors.is_empty(), "{:?}", alice.errors);
    assert!(bob.errors.is_empty(), "{:?}", bob.errors);
    alice.stop().await;
    bob.stop().await;
    srv.stop().await;
}

fn me_id(c: &Client) -> String {
    c.user.as_ref().unwrap().user_id.clone()
}

fn ms_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

// 2.x phase 2 through the real service: mentions, reactions, pins, typing, chat
// settings, who read, delete for me, saved messages, forwarding.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn phase2_messaging_through_the_service() {
    let db = database().expect("2.x requires PostgreSQL");
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair(addr, "phase2").await;
    for c in [&mut alice, &mut bob] {
        c.until("server abilities", |c| c.server.is_some()).await;
        assert!(c.server.as_ref().unwrap().has("reactions"));
    }
    // A mention counts for bob until he reads.
    alice.cmd(Command::Send {
        conversation_id: conv.clone(),
        body: "@bob глянь сюда".into(),
        reply_to_id: String::new(),
    });
    bob.until("unread mention", |c| {
        c.conv(&conv).is_some_and(|v| v.unread_mentions == 1)
    })
    .await;
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    bob.until("mention shown and read", |c| {
        c.texts(&conv).first().is_some_and(|m| m.mentions_me)
            && c.conv(&conv).is_some_and(|v| v.unread_mentions == 0)
    })
    .await;
    let msg = bob.texts(&conv)[0].message_id.clone();
    // Who read: alice sees bob.
    alice
        .until("read by bob", |c| {
            c.texts(&conv).first().is_some_and(|m| m.read_by == ["BOB"])
        })
        .await;

    // Reaction from bob reaches alice.
    bob.cmd(Command::React {
        conversation_id: conv.clone(),
        message_id: msg.clone(),
        emoji: "👍".into(),
        remove: false,
    });
    alice
        .until("reaction chip", |c| {
            c.texts(&conv).first().is_some_and(|m| {
                m.reactions.len() == 1
                    && m.reactions[0].emoji == "👍"
                    && m.reactions[0].count == 1
                    && !m.reactions[0].mine
                    && m.reactions[0].names == ["BOB"]
            })
        })
        .await;
    alice.cmd(Command::React {
        conversation_id: conv.clone(),
        message_id: msg.clone(),
        emoji: "👍".into(),
        remove: false,
    });
    bob.until("two on the chip", |c| {
        c.texts(&conv)
            .first()
            .is_some_and(|m| m.reactions.first().is_some_and(|r| r.count == 2 && r.mine))
    })
    .await;

    // Pin by bob: flag, service line, list.
    bob.cmd(Command::Pin {
        conversation_id: conv.clone(),
        message_id: msg.clone(),
        pinned: true,
    });
    alice
        .until("pinned with a line", |c| {
            c.texts(&conv).first().is_some_and(|m| m.pinned)
                && c.lines(&conv) == ["BOB закрепил(а) «@bob глянь сюда»"]
        })
        .await;
    alice.cmd(Command::LoadPins {
        conversation_id: conv.clone(),
    });
    alice
        .until("pins list", |c| {
            c.pins.get(&conv).is_some_and(|p| {
                p.len() == 1 && p[0].message_id == msg && p[0].author_name == "ALICE"
            })
        })
        .await;

    // Typing shows in alice's list and goes away by itself.
    bob.cmd(Command::Typing {
        conversation_id: conv.clone(),
    });
    alice
        .until("typing shown", |c| {
            c.conv(&conv).is_some_and(|v| v.typing == ["BOB"])
        })
        .await;
    alice
        .until("typing gone after 6 s", |c| {
            c.conv(&conv).is_some_and(|v| v.typing.is_empty())
        })
        .await;

    // Mute and pin of the chat, for alice only.
    alice.cmd(Command::ChatSettings {
        conversation_id: conv.clone(),
        muted_until_ms: Some(-1),
        pinned: Some(true),
    });
    alice
        .until("muted and pinned", |c| {
            c.conv(&conv)
                .is_some_and(|v| v.muted && v.muted_until_ms == -1 && v.pinned_at_ms > 0)
        })
        .await;
    assert!(
        bob.conv(&conv)
            .is_some_and(|v| !v.muted && v.pinned_at_ms == 0)
    );

    // Delete for me: gone for bob, kept for alice.
    let second = {
        alice.cmd(Command::Send {
            conversation_id: conv.clone(),
            body: "второе".into(),
            reply_to_id: String::new(),
        });
        bob.until("second arrived", |c| c.texts(&conv).len() == 2)
            .await;
        bob.texts(&conv)[1].message_id.clone()
    };
    bob.cmd(Command::Hide {
        conversation_id: conv.clone(),
        message_ids: vec![second.clone()],
    });
    bob.until("hidden for bob", |c| {
        c.texts(&conv).len() == 1 && c.texts(&conv).iter().all(|m| m.message_id != second)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(u) = alice.rx.try_recv() {
        alice.apply(u);
    }
    assert_eq!(alice.texts(&conv).len(), 2, "alice keeps it");

    // Saved messages and a forward into it.
    alice.cmd(Command::OpenSaved);
    alice
        .until("saved opened", |c| {
            c.opened
                .as_ref()
                .is_some_and(|id| *id != conv && c.conv(id).is_some_and(|v| v.saved))
        })
        .await;
    let saved = alice.opened.clone().unwrap();
    alice.cmd(Command::Forward {
        message_id: msg.clone(),
        conversation_ids: vec![saved.clone()],
    });
    alice
        .until("forwarded copy", |c| {
            c.texts(&saved).iter().any(|m| {
                m.body == "@bob глянь сюда"
                    && m.forwarded_from
                        .as_ref()
                        .is_some_and(|f| f.display_name == "ALICE")
                    && !m.message_id.is_empty()
            })
        })
        .await;
    // Phase 6: the history export reads the whole cached conversation, oldest first.
    alice.cmd(Command::ExportHistory {
        conversation_id: conv.clone(),
    });
    alice
        .until("history export", |c| {
            c.exports
                .get(&conv)
                .is_some_and(|b| b.iter().any(|t| t == "@bob глянь сюда"))
        })
        .await;
    assert!(alice.errors.is_empty(), "{:?}", alice.errors);
    assert!(bob.errors.is_empty(), "{:?}", bob.errors);
    alice.stop().await;
    bob.stop().await;
    srv.stop().await;
}

// 2.x phase 4 through the real service: albums with thumbnails, voice messages, media
// lists, link previews refused for private addresses, search online and offline.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn phase4_search_media_albums_and_voice_through_the_service() {
    let db = database().expect("2.x requires PostgreSQL");
    let files = cache_dir("phase4-files-store");
    let (addr, srv) = serve_config(&db, None, Some(files.clone())).await;
    let (mut alice, mut bob, conv) = pair(addr, "phase4").await;
    alice
        .until("server abilities", |c| c.server.is_some())
        .await;
    assert!(alice.server.as_ref().unwrap().has("albums"));
    let dir = cache_dir("phase4-sources");
    std::fs::create_dir_all(&dir).unwrap();
    let icon = include_bytes!("../../../assets/icon/turbo-pancake.png").to_vec();
    let (a, b) = (dir.join("one.png"), dir.join("two.png"));
    std::fs::write(&a, &icon).unwrap();
    std::fs::write(
        &b,
        include_bytes!("../../../assets/icon/turbo-pancake-64.png"),
    )
    .unwrap();
    alice.cmd(Command::SendFiles {
        conversation_id: conv.clone(),
        paths: vec![a, b],
        body: "альбом".into(),
        reply_to_id: String::new(),
    });
    bob.cmd(Command::Open {
        conversation_id: Some(conv.clone()),
    });
    bob.until("album of two", |c| {
        c.texts(&conv)
            .iter()
            .any(|m| m.attachments.len() == 2 && m.body == "альбом")
    })
    .await;
    let album = bob
        .texts(&conv)
        .into_iter()
        .find(|m| m.attachments.len() == 2)
        .unwrap()
        .clone();
    let first = album.attachments[0].clone();
    assert!(first.image && first.thumbnail && first.width > 0 && !first.preview.is_empty());
    bob.cmd(Command::FetchThumbnail {
        attachment_id: first.attachment_id.clone(),
    });
    bob.until("thumbnail", |c| {
        c.thumbnails.contains_key(&first.attachment_id)
    })
    .await;
    let jpg = std::fs::read(&bob.thumbnails[&first.attachment_id]).unwrap();
    assert_eq!(&jpg[..2], &[0xFF, 0xD8], "a JPEG");

    // A voice message with its waveform.
    let ogg = dir.join("voice.ogg");
    let mut bytes = b"OggS".to_vec();
    bytes.extend([0u8; 300]);
    std::fs::write(&ogg, bytes).unwrap();
    alice.cmd(Command::SendVoice {
        conversation_id: conv.clone(),
        path: ogg,
        duration_ms: 3_500,
        waveform: vec![10, 200, 90],
    });
    bob.until("voice message", |c| {
        c.texts(&conv).iter().any(|m| {
            m.attachments
                .first()
                .is_some_and(|f| f.voice && f.duration_ms == 3_500 && f.waveform == [10, 200, 90])
        })
    })
    .await;
    assert_eq!(
        bob.conv(&conv).unwrap().last_text,
        "Голосовое сообщение",
        "list preview"
    );

    // Texts to find, a link.
    for text in [
        "Купил новые ботинки",
        "Привет, как дела?",
        "вот https://example.com/x",
    ] {
        alice.cmd(Command::Send {
            conversation_id: conv.clone(),
            body: text.into(),
            reply_to_id: String::new(),
        });
    }
    bob.until("texts arrived", |c| c.texts(&conv).len() == 5)
        .await;

    // Lists per kind.
    for kind in ["media", "voice", "link"] {
        bob.cmd(Command::LoadMedia {
            conversation_id: conv.clone(),
            kind: kind.into(),
            before: 0,
        });
    }
    bob.until("media lists", |c| {
        c.media.get("media").is_some_and(|m| m.len() == 1)
            && c.media.get("voice").is_some_and(|m| m.len() == 1)
            && c.media.get("link").is_some_and(|m| m.len() == 1)
    })
    .await;

    // The server never previews private addresses.
    let local = format!("http://{addr}/v1/version");
    bob.cmd(Command::LinkPreview { url: local.clone() });
    bob.until("no preview", |c| c.previews.get(&local) == Some(&None))
        .await;

    // Search on the server (Russian forms) …
    bob.cmd(Command::Search {
        query: SearchQuery {
            text: "новый".into(),
            ..Default::default()
        },
    });
    bob.until("online hit", |c| {
        c.search.as_ref().is_some_and(|(h, offline)| {
            !offline && h.len() == 1 && h[0].text == "Купил новые ботинки"
        })
    })
    .await;
    // … and in the cache when the server is gone (word prefixes).
    srv.stop().await;
    bob.until("offline", |c| c.status != Status::Online).await;
    bob.search = None;
    bob.cmd(Command::Search {
        query: SearchQuery {
            text: "ботин".into(),
            conversation_id: conv.clone(),
            ..Default::default()
        },
    });
    bob.until("offline hit", |c| {
        c.search
            .as_ref()
            .is_some_and(|(h, offline)| *offline && h.len() == 1 && h[0].author_name == "ALICE")
    })
    .await;
    bob.search = None;
    bob.cmd(Command::Search {
        query: SearchQuery {
            text: "ПРИВ".into(),
            ..Default::default()
        },
    });
    bob.until("offline, case-insensitive Cyrillic", |c| {
        c.search
            .as_ref()
            .is_some_and(|(h, offline)| *offline && h.len() == 1)
    })
    .await;
    alice.stop().await;
    bob.stop().await;
}

// 2.x phase 5 through the real service: avatar with the cache by hash, status, last
// seen and its privacy, friends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn phase5_profile_and_friends_through_the_service() {
    let db = database().expect("2.x requires PostgreSQL");
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair(addr, "phase5").await;
    alice
        .until("server abilities", |c| c.server.is_some())
        .await;
    alice
        .until("privacy known", |c| c.privacy == Some(false))
        .await;
    let dir = cache_dir("phase5-sources");
    std::fs::create_dir_all(&dir).unwrap();
    let pic = dir.join("me.png");
    std::fs::write(
        &pic,
        include_bytes!("../../../assets/icon/turbo-pancake.png"),
    )
    .unwrap();
    alice.cmd(Command::SetAvatar { path: Some(pic) });
    alice
        .until("own avatar", |c| {
            c.user.as_ref().is_some_and(|u| u.avatar.len() == 64)
        })
        .await;
    let hash = alice.user.as_ref().unwrap().avatar.clone();
    bob.until("peer avatar in the list", |c| {
        c.conv(&conv).is_some_and(|v| v.avatar == hash)
    })
    .await;
    bob.cmd(Command::FetchAvatar {
        hash: hash.clone(),
        size: 64,
    });
    bob.until("avatar file", |c| {
        c.avatars.contains_key(&format!("{hash}-64"))
    })
    .await;
    let path = bob.avatars[&format!("{hash}-64")].clone();
    assert!(path.is_file());
    // Served from the disk cache the second time (same file, no new download).
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    bob.avatars.clear();
    bob.cmd(Command::FetchAvatar {
        hash: hash.clone(),
        size: 64,
    });
    bob.until("cached avatar", |c| {
        c.avatars.contains_key(&format!("{hash}-64"))
    })
    .await;
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );

    // Status with a text and an expiry.
    alice.cmd(Command::SetStatus {
        presence: v1::UserPresence::Dnd,
        text: "в отпуске".into(),
        expires_at_ms: ms_now() + 3_600_000,
    });
    bob.until("peer status", |c| {
        c.conv(&conv).is_some_and(|v| {
            v.peer_presence == v1::UserPresence::Dnd as i32 && v.peer_status_text == "в отпуске"
        })
    })
    .await;
    alice.cmd(Command::SetAbout {
        about: "люблю игры".into(),
    });
    alice
        .until("about saved", |c| {
            c.user.as_ref().is_some_and(|u| u.about == "люблю игры")
        })
        .await;

    // Friends: the direct-chat partner, removed, added back by username.
    alice.cmd(Command::LoadFriends);
    alice
        .until("bob is a friend", |c| {
            c.friends
                .as_ref()
                .is_some_and(|f| f.len() == 1 && f[0].username == "bob")
        })
        .await;
    alice.cmd(Command::RemoveFriend {
        user_id: me_id(&bob),
    });
    alice
        .until("no friends", |c| {
            c.friends.as_ref().is_some_and(Vec::is_empty)
        })
        .await;
    alice.cmd(Command::AddFriend {
        username: "@bob".into(),
    });
    alice
        .until("bob back", |c| {
            c.friends.as_ref().is_some_and(|f| f.len() == 1)
        })
        .await;

    // Last seen of bob after he leaves; alice hides her own.
    bob.stop().await;
    alice
        .until("bob last seen", |c| {
            c.conv(&conv)
                .is_some_and(|v| !v.online && v.peer_last_seen_ms > 0)
        })
        .await;
    alice.cmd(Command::SetLastSeenHidden { hidden: true });
    alice.until("hidden", |c| c.privacy == Some(true)).await;
    assert!(alice.errors.is_empty(), "{:?}", alice.errors);
    alice.stop().await;
    srv.stop().await;
}

/// 2.x phase 3 through the service: the voice state reaches the other side without a
/// refetch, the connection test is private, "now playing" reaches a friend.
#[tokio::test]
async fn phase3_voice_state_echo_and_now_playing_through_the_service() {
    let db = database().expect("2.x requires PostgreSQL");
    let (addr, srv) = serve(&db, None).await;
    let (mut alice, mut bob, conv) = pair(addr, "phase3").await;
    alice
        .until("server abilities", |c| {
            c.server.as_ref().is_some_and(|s| s.has("voice_state"))
        })
        .await;

    // Voice state in a call.
    alice.cmd(Command::StartCall {
        conversation_id: conv.clone(),
    });
    alice.until("call ready", |c| c.ready.is_some()).await;
    let p = alice.ready.clone().unwrap();
    let call_id = p.call.as_ref().unwrap().call_id.clone();
    bob.until("call listed", |c| {
        c.calls.iter().any(|x| x.call_id == call_id)
    })
    .await;
    alice.cmd(Command::SetVoiceState {
        call_id: call_id.clone(),
        participation_id: p.participation_id.clone(),
        muted: true,
        deafened: false,
        sharing: true,
        camera: true,
    });
    bob.until("alice muted and sharing", |c| {
        c.calls.iter().any(|x| {
            x.call_id == call_id
                && x.participants
                    .iter()
                    .any(|p| p.muted && p.sharing && p.camera)
        })
    })
    .await;
    alice.cmd(Command::LeaveCall {
        call_id: call_id.clone(),
        participation_id: p.participation_id.clone(),
    });
    bob.until("call gone", |c| c.calls.is_empty()).await;

    // The connection test: ready for alice, nothing for bob.
    alice.cmd(Command::StartEchoTest);
    alice.until("echo ready", |c| c.echo.is_some()).await;
    let echo = alice.echo.clone().unwrap();
    assert!(echo.call.as_ref().unwrap().echo);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    alice
        .until("echo not in the calls", |c| c.calls.is_empty())
        .await;
    bob.until("bob sees no call", |c| c.calls.is_empty()).await;

    // "Now playing" reaches the friend (a direct-chat partner).
    bob.cmd(Command::LoadFriends);
    bob.until("alice is a friend", |c| {
        c.friends.as_ref().is_some_and(|f| f.len() == 1)
    })
    .await;
    alice.cmd(Command::SetActivity {
        text: "Dota 2".into(),
    });
    bob.until("alice plays", |c| {
        c.friends
            .as_ref()
            .is_some_and(|f| f.iter().any(|u| u.activity == "Dota 2"))
    })
    .await;
    assert!(alice.errors.is_empty(), "{:?}", alice.errors);
    alice.stop().await;
    bob.stop().await;
    srv.stop().await;
}
