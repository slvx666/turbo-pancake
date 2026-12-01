//! 2.x phases 2, 4 and 5 (docs/FEATURES_PLAN.md, migration 0005) on a real server over
//! TCP against a real PostgreSQL: one test per server function.

mod harness;

use harness::*;
use uuid::Uuid;

// ---- Helpers ----

impl Api {
    async fn group(&self, token: &str, title: &str, usernames: &[&str]) -> v1::Conversation {
        self.call(
            Method::POST,
            "/v1/conversations/group",
            Some(token),
            Some(&v1::CreateGroupRequest {
                title: title.into(),
                usernames: usernames.iter().map(|u| (*u).to_owned()).collect(),
            }),
        )
        .await
        .expect("create group")
    }

    async fn conversation(&self, token: &str, conv: &str) -> v1::Conversation {
        self.conversations(token)
            .await
            .into_iter()
            .find(|c| c.conversation_id == conv)
            .expect("conversation listed")
    }

    async fn react(
        &self,
        token: &str,
        conv: &str,
        msg: &str,
        emoji: &str,
        remove: bool,
    ) -> Result<v1::ChatMessage, Failure> {
        self.call(
            Method::POST,
            &format!("/v1/conversations/{conv}/messages/{msg}/reactions"),
            Some(token),
            Some(&v1::ReactRequest {
                emoji: emoji.into(),
                remove,
            }),
        )
        .await
    }

    async fn pin(
        &self,
        token: &str,
        conv: &str,
        msg: &str,
        pinned: bool,
    ) -> Result<v1::ChatMessage, Failure> {
        self.call(
            Method::POST,
            &format!("/v1/conversations/{conv}/messages/{msg}/pin"),
            Some(token),
            Some(&v1::PinRequest { pinned }),
        )
        .await
    }

    async fn history(&self, token: &str, conv: &str) -> Vec<v1::ChatMessage> {
        texts(
            self.call(
                Method::GET,
                &format!("/v1/conversations/{conv}/messages?limit=100"),
                Some(token),
                None,
            )
            .await
            .expect("history"),
        )
    }

    async fn search(&self, token: &str, query: &str) -> Result<v1::SearchResult, Failure> {
        self.call(
            Method::GET,
            &format!("/v1/search?{query}"),
            Some(token),
            None,
        )
        .await
    }

    async fn upload(
        &self,
        token: &str,
        conv: &str,
        name: &str,
        extra: &[(&str, &str)],
        body: Vec<u8>,
    ) -> (StatusCode, v1::Attachment) {
        let mut url =
            reqwest::Url::parse(&self.url(&format!("/v1/conversations/{conv}/attachments")))
                .unwrap();
        url.query_pairs_mut()
            .append_pair("id", &Uuid::new_v4().to_string())
            .append_pair("name", name);
        for (k, v) in extra {
            url.query_pairs_mut().append_pair(k, v);
        }
        let resp = self
            .http
            .put(url)
            .bearer_auth(token)
            .header("content-type", "application/octet-stream")
            .body(body)
            .send()
            .await
            .unwrap();
        let status = resp.status();
        let bytes = resp.bytes().await.unwrap();
        (status, v1::Attachment::decode(bytes).unwrap_or_default())
    }

    async fn send_with(
        &self,
        token: &str,
        conv: &str,
        req: v1::SendMessageRequest,
    ) -> Result<v1::ChatMessage, Failure> {
        self.call(
            Method::POST,
            &format!("/v1/conversations/{conv}/messages"),
            Some(token),
            Some(&req),
        )
        .await
    }

    async fn get_bytes(&self, token: &str, path: &str) -> (StatusCode, Vec<u8>, String) {
        let resp = self
            .http
            .get(self.url(path))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        let status = resp.status();
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        (status, resp.bytes().await.unwrap().to_vec(), ct)
    }

    async fn put_bytes(&self, token: &str, path: &str, body: Vec<u8>) -> (StatusCode, Vec<u8>) {
        let resp = self
            .http
            .put(self.url(path))
            .bearer_auth(token)
            .header("content-type", "application/octet-stream")
            .body(body)
            .send()
            .await
            .unwrap();
        let status = resp.status();
        (status, resp.bytes().await.unwrap().to_vec())
    }
}

fn uid(a: &v1::AuthResponse) -> String {
    a.user.as_ref().unwrap().user_id.clone()
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 90])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn edited(body: S) -> Option<v1::ChatMessage> {
    match body {
        S::MessageEdited(e) => e.message,
        _ => None,
    }
}

fn bad(e: Failure) -> StatusCode {
    e.0
}

// ---- Phase 2: messaging ----

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reactions_move_change_seq_reach_devices_and_are_limited() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let conv = api.direct(&alice.token, &uid(&bob)).await.conversation_id;
    let msg = api.send(&alice.token, &conv, "n1", "привет").await.unwrap();
    let mut alice_ws = Live::connect(srv.addr, &alice.token).await.unwrap();

    let r = api
        .react(&bob.token, &conv, &msg.message_id, "👍", false)
        .await
        .unwrap();
    assert!(r.change_seq > msg.change_seq, "a reaction moves change_seq");
    assert_eq!(r.reactions.len(), 1);
    assert_eq!(r.reactions[0].emoji, "👍");
    assert_eq!(r.reactions[0].user_ids, vec![uid(&bob)]);
    let seen = alice_ws.expect(edited).await;
    assert_eq!(seen.message_id, msg.message_id);
    assert_eq!(seen.reactions, r.reactions);
    // The change feed carries it to devices that were offline.
    let page = api.changes(&alice.token, &conv, msg.change_seq).await;
    assert!(
        page.messages
            .iter()
            .any(|m| m.message_id == msg.message_id && m.reactions.len() == 1)
    );

    // Repeating is a no-op that does not move change_seq.
    let again = api
        .react(&bob.token, &conv, &msg.message_id, "👍", false)
        .await
        .unwrap();
    assert_eq!(again.change_seq, r.change_seq);
    // Same emoji from another member groups; order of first use is kept.
    let both = api
        .react(&alice.token, &conv, &msg.message_id, "👍", false)
        .await
        .unwrap();
    assert_eq!(both.reactions[0].user_ids.len(), 2);
    let fire = api
        .react(&alice.token, &conv, &msg.message_id, "🔥", false)
        .await
        .unwrap();
    assert_eq!(
        fire.reactions
            .iter()
            .map(|r| r.emoji.as_str())
            .collect::<Vec<_>>(),
        ["👍", "🔥"]
    );
    // At most 3 different emoji per member.
    for e in ["😂", "❤️"] {
        api.react(&bob.token, &conv, &msg.message_id, e, false)
            .await
            .unwrap();
    }
    let e = api
        .react(&bob.token, &conv, &msg.message_id, "😮", false)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    // Taking one back.
    let back = api
        .react(&bob.token, &conv, &msg.message_id, "👍", true)
        .await
        .unwrap();
    assert_eq!(back.reactions[0].user_ids, vec![uid(&alice)]);
    // Not an emoji, not a member, unknown message.
    assert_eq!(
        bad(api
            .react(&bob.token, &conv, &msg.message_id, "ok", false)
            .await
            .unwrap_err()),
        StatusCode::BAD_REQUEST
    );
    assert!(
        api.react(&carol.token, &conv, &msg.message_id, "👍", false)
            .await
            .is_err()
    );
    let unknown = Uuid::new_v4().to_string();
    assert_eq!(
        bad(api
            .react(&bob.token, &conv, &unknown, "👍", false)
            .await
            .unwrap_err()),
        StatusCode::NOT_FOUND
    );
    // A deleted message cannot get reactions.
    let (st, _) = api
        .raw(
            Method::DELETE,
            &format!("/v1/conversations/{conv}/messages/{}", msg.message_id),
            Some(&alice.token),
            None,
        )
        .await;
    assert!(st.is_success());
    assert_eq!(
        bad(api
            .react(&bob.token, &conv, &msg.message_id, "👍", false)
            .await
            .unwrap_err()),
        StatusCode::NOT_FOUND
    );
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn typing_is_an_event_only_rate_limited_per_member() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let conv = api.direct(&alice.token, &uid(&bob)).await.conversation_id;
    let mut bob_ws = Live::connect(srv.addr, &bob.token).await.unwrap();
    let mut alice_ws = Live::connect(srv.addr, &alice.token).await.unwrap();
    let path = format!("/v1/conversations/{conv}/typing");
    let (st, _) = api.raw(Method::POST, &path, Some(&alice.token), None).await;
    assert!(st.is_success());
    let t = bob_ws
        .expect(|b| match b {
            S::Typing(t) => Some(t),
            _ => None,
        })
        .await;
    assert_eq!(t.conversation_id, conv);
    assert_eq!(t.user_id, uid(&alice));
    // A second one within 4 s is swallowed; the author never gets their own.
    let (st, _) = api.raw(Method::POST, &path, Some(&alice.token), None).await;
    assert!(st.is_success());
    bob_ws
        .quiet(Duration::from_millis(800), |b| {
            matches!(b, S::Typing(_)).then_some(())
        })
        .await;
    alice_ws
        .quiet(Duration::from_millis(200), |b| {
            matches!(b, S::Typing(_)).then_some(())
        })
        .await;
    // Non-members are refused; nothing is stored (no change in the feed).
    let (st, _) = api.raw(Method::POST, &path, Some(&carol.token), None).await;
    assert!(!st.is_success());
    assert!(api.changes(&bob.token, &conv, 0).await.messages.is_empty());
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mentions_and_all_are_counted_per_member_until_read() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let dave = api.register("dave").await;
    let conv = api
        .group(&alice.token, "Друзья", &["bob", "carol"])
        .await
        .conversation_id;
    let m1 = api
        .send(&alice.token, &conv, "m1", "@Bob глянь, и @dave тоже")
        .await
        .unwrap();
    assert_eq!(m1.mentions, vec![uid(&bob)], "only members are mentioned");
    assert!(!m1.mention_all);
    let m2 = api
        .send(&alice.token, &conv, "m2", "@все сбор в 8")
        .await
        .unwrap();
    assert!(m2.mention_all);
    api.send(&alice.token, &conv, "m3", "mail@bob.ru не упоминание")
        .await
        .unwrap();
    assert_eq!(api.conversation(&bob.token, &conv).await.unread_mentions, 2);
    assert_eq!(
        api.conversation(&carol.token, &conv).await.unread_mentions,
        1
    );
    assert_eq!(
        api.conversation(&alice.token, &conv).await.unread_mentions,
        0,
        "own messages never count"
    );
    let _ = dave;
    // Reading up to m1 leaves @все.
    let _: v1::Receipt = api
        .call(
            Method::POST,
            &format!("/v1/conversations/{conv}/read"),
            Some(&bob.token),
            Some(&v1::MarkReadRequest {
                delivered_sequence: m1.server_sequence,
                read_sequence: m1.server_sequence,
            }),
        )
        .await
        .unwrap();
    assert_eq!(api.conversation(&bob.token, &conv).await.unread_mentions, 1);
    // Editing away the mention removes it.
    let _: v1::ChatMessage = api
        .call(
            Method::PATCH,
            &format!("/v1/conversations/{conv}/messages/{}", m2.message_id),
            Some(&alice.token),
            Some(&v1::EditMessageRequest {
                body: "сбор в 8".into(),
            }),
        )
        .await
        .unwrap();
    assert_eq!(api.conversation(&bob.token, &conv).await.unread_mentions, 0);
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn any_member_pins_with_a_service_line_and_the_list_follows() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let conv = api
        .group(&alice.token, "Группа", &["bob"])
        .await
        .conversation_id;
    let a = api
        .send(&alice.token, &conv, "a", "первое сообщение\nвторая строка")
        .await
        .unwrap();
    let b = api.send(&alice.token, &conv, "b", "второе").await.unwrap();
    let mut alice_ws = Live::connect(srv.addr, &alice.token).await.unwrap();
    let p = api
        .pin(&bob.token, &conv, &a.message_id, true)
        .await
        .unwrap();
    assert!(p.pinned_at_ms > 0);
    assert_eq!(p.pinned_by, uid(&bob));
    assert!(p.change_seq > a.change_seq);
    let line = alice_ws
        .expect(|body| created(body).filter(|m| m.service.is_some()))
        .await;
    let svc = line.service.unwrap();
    assert_eq!(svc.code, v1::ServiceCode::MessagePinned as i32);
    assert_eq!(svc.message_id, a.message_id);
    assert_eq!(svc.text, "первое сообщение…");
    // Repeating does nothing (no second line).
    let again = api
        .pin(&bob.token, &conv, &a.message_id, true)
        .await
        .unwrap();
    assert_eq!(again.change_seq, p.change_seq);
    api.pin(&alice.token, &conv, &b.message_id, true)
        .await
        .unwrap();
    let pins: v1::MessagePage = api
        .call(
            Method::GET,
            &format!("/v1/conversations/{conv}/pins"),
            Some(&bob.token),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        pins.messages
            .iter()
            .map(|m| m.message_id.as_str())
            .collect::<Vec<_>>(),
        [b.message_id.as_str(), a.message_id.as_str()],
        "newest pin first"
    );
    let un = api
        .pin(&alice.token, &conv, &a.message_id, false)
        .await
        .unwrap();
    assert_eq!(un.pinned_at_ms, 0);
    assert!(un.pinned_by.is_empty());
    let pins: v1::MessagePage = api
        .call(
            Method::GET,
            &format!("/v1/conversations/{conv}/pins"),
            Some(&alice.token),
            None,
        )
        .await
        .unwrap();
    assert_eq!(pins.messages.len(), 1);
    // Service lines cannot be pinned; outsiders cannot pin or list.
    assert_eq!(
        bad(api
            .pin(&alice.token, &conv, &line.message_id, true)
            .await
            .unwrap_err()),
        StatusCode::FORBIDDEN
    );
    assert!(
        api.pin(&carol.token, &conv, &a.message_id, true)
            .await
            .is_err()
    );
    let (st, _) = api
        .raw(
            Method::GET,
            &format!("/v1/conversations/{conv}/pins"),
            Some(&carol.token),
            None,
        )
        .await;
    assert!(!st.is_success());
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forwards_link_the_same_files_and_name_the_author() {
    let db = database().expect("2.x requires PostgreSQL");
    let dir = std::env::temp_dir().join(format!("tp-fwd-{}", Uuid::new_v4()));
    let srv = Server::start(&db, |c| {
        c.attachment_dir = Some(dir.clone());
    })
    .await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let ab = api.direct(&alice.token, &uid(&bob)).await.conversation_id;
    let bc = api.direct(&bob.token, &uid(&carol)).await.conversation_id;
    let (st, file) = api
        .upload(&alice.token, &ab, "notes.txt", &[], b"hello file".to_vec())
        .await;
    assert!(st.is_success(), "{st}");
    let original = api
        .send_with(
            &alice.token,
            &ab,
            v1::SendMessageRequest {
                client_nonce: "o1".into(),
                body: "смотри".into(),
                attachment_id: file.attachment_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let uploads_before = std::fs::read_dir(&dir).unwrap().count();
    let fwd = api
        .send_with(
            &bob.token,
            &bc,
            v1::SendMessageRequest {
                client_nonce: "f1".into(),
                forward_from_id: original.message_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(fwd.body, "смотри");
    assert_eq!(fwd.author_id, uid(&bob));
    let from = fwd.forwarded_from.clone().unwrap();
    assert_eq!(from.user_id, uid(&alice));
    assert_eq!(from.display_name, "alice display");
    assert_eq!(fwd.attachments.len(), 1);
    assert_eq!(
        fwd.attachments[0].attachment_id, file.attachment_id,
        "same file"
    );
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        uploads_before,
        "nothing uploaded again"
    );
    // Carol may download the file through the forward.
    let (st, bytes, _) = api
        .get_bytes(
            &carol.token,
            &format!("/v1/attachments/{}", file.attachment_id),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bytes, b"hello file");
    // Forwarding a forward keeps the original author.
    let ca = api.direct(&carol.token, &uid(&alice)).await.conversation_id;
    let fwd2 = api
        .send_with(
            &carol.token,
            &ca,
            v1::SendMessageRequest {
                client_nonce: "f2".into(),
                forward_from_id: fwd.message_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(fwd2.forwarded_from.unwrap().user_id, uid(&alice));
    // Carol cannot forward what she cannot read; a forward carries nothing else.
    let e = api
        .send_with(
            &carol.token,
            &bc,
            v1::SendMessageRequest {
                client_nonce: "f3".into(),
                forward_from_id: original.message_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::NOT_FOUND);
    let e = api
        .send_with(
            &bob.token,
            &bc,
            v1::SendMessageRequest {
                client_nonce: "f4".into(),
                body: "и текст".into(),
                forward_from_id: original.message_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    srv.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mute_and_pin_of_a_chat_are_per_member_and_reach_other_devices() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let conv = api.direct(&alice.token, &uid(&bob)).await.conversation_id;
    let second = api.login("alice", "correct horse").await.unwrap();
    let mut other_device = Live::connect(srv.addr, &second.token).await.unwrap();
    let path = format!("/v1/conversations/{conv}/settings");
    let c: v1::Conversation = api
        .call(
            Method::PUT,
            &path,
            Some(&alice.token),
            Some(&v1::ConversationSettings {
                muted_until_ms: Some(-1),
                pinned: Some(true),
            }),
        )
        .await
        .unwrap();
    assert_eq!(c.muted_until_ms, -1);
    assert!(c.pinned_at_ms > 0);
    other_device
        .expect(|b| match b {
            S::ConversationUpdated(u) if u.conversation_id == conv => Some(()),
            _ => None,
        })
        .await;
    let seen = api.conversation(&second.token, &conv).await;
    assert_eq!(
        (seen.muted_until_ms, seen.pinned_at_ms),
        (-1, c.pinned_at_ms)
    );
    // Bob's view is his own.
    let b = api.conversation(&bob.token, &conv).await;
    assert_eq!((b.muted_until_ms, b.pinned_at_ms), (0, 0));
    // A time mute; unset fields stay; past times are refused.
    let until = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 3_600_000;
    let c: v1::Conversation = api
        .call(
            Method::PUT,
            &path,
            Some(&alice.token),
            Some(&v1::ConversationSettings {
                muted_until_ms: Some(until),
                pinned: None,
            }),
        )
        .await
        .unwrap();
    assert!(
        (c.muted_until_ms - until).abs() < 1000,
        "{} vs {until}",
        c.muted_until_ms
    );
    assert!(c.pinned_at_ms > 0, "pin unchanged");
    let e = api
        .call::<v1::Conversation>(
            Method::PUT,
            &path,
            Some(&alice.token),
            Some(&v1::ConversationSettings {
                muted_until_ms: Some(1_000),
                pinned: None,
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    let c: v1::Conversation = api
        .call(
            Method::PUT,
            &path,
            Some(&alice.token),
            Some(&v1::ConversationSettings {
                muted_until_ms: Some(0),
                pinned: Some(false),
            }),
        )
        .await
        .unwrap();
    assert_eq!((c.muted_until_ms, c.pinned_at_ms), (0, 0));
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn read_receipts_of_group_members_give_who_read() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    api.register("carol").await;
    let conv = api
        .group(&alice.token, "Читатели", &["bob", "carol"])
        .await
        .conversation_id;
    let m = api
        .send(&alice.token, &conv, "r1", "кто прочтёт?")
        .await
        .unwrap();
    let _: v1::Receipt = api
        .call(
            Method::POST,
            &format!("/v1/conversations/{conv}/read"),
            Some(&bob.token),
            Some(&v1::MarkReadRequest {
                delivered_sequence: m.server_sequence,
                read_sequence: m.server_sequence,
            }),
        )
        .await
        .unwrap();
    let c = api.conversation(&alice.token, &conv).await;
    let readers: Vec<String> = c
        .members
        .iter()
        .filter(|x| x.read_sequence >= m.server_sequence)
        .map(|x| x.user.as_ref().unwrap().username.clone())
        .collect();
    assert!(readers.contains(&"bob".to_owned()));
    assert!(!readers.contains(&"carol".to_owned()));
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delete_for_me_hides_on_my_devices_only() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let conv = api.direct(&alice.token, &uid(&bob)).await.conversation_id;
    let m1 = api.send(&bob.token, &conv, "h1", "секрет").await.unwrap();
    let m2 = api.send(&bob.token, &conv, "h2", "обычное").await.unwrap();
    let second = api.login("alice", "correct horse").await.unwrap();
    let mut other_device = Live::connect(srv.addr, &second.token).await.unwrap();
    let mut bob_ws = Live::connect(srv.addr, &bob.token).await.unwrap();
    let path = format!("/v1/conversations/{conv}/hide");
    let _: v1::Empty = api
        .call(
            Method::POST,
            &path,
            Some(&alice.token),
            Some(&v1::HideMessagesRequest {
                message_ids: vec![m1.message_id.clone()],
            }),
        )
        .await
        .unwrap();
    let ev = other_device.expect(edited).await;
    assert_eq!(ev.message_id, m1.message_id);
    assert!(
        ev.hidden && ev.deleted && ev.body.is_empty(),
        "a tombstone for old clients"
    );
    bob_ws
        .quiet(Duration::from_millis(500), |b| {
            matches!(b, S::MessageEdited(_)).then_some(())
        })
        .await;
    let mine = api.history(&alice.token, &conv).await;
    assert_eq!(
        mine.iter()
            .map(|m| m.message_id.as_str())
            .collect::<Vec<_>>(),
        [m2.message_id.as_str()]
    );
    let page = api.changes(&second.token, &conv, m2.change_seq).await;
    assert!(
        page.messages
            .iter()
            .any(|m| m.message_id == m1.message_id && m.hidden)
    );
    let theirs = api.history(&bob.token, &conv).await;
    assert_eq!(theirs.len(), 2);
    assert!(theirs.iter().all(|m| !m.hidden && !m.deleted));
    // Hidden messages cannot be reacted to by the one who hid them; repeating is harmless.
    assert!(
        api.react(&alice.token, &conv, &m1.message_id, "👍", false)
            .await
            .is_err()
    );
    let _: v1::Empty = api
        .call(
            Method::POST,
            &path,
            Some(&alice.token),
            Some(&v1::HideMessagesRequest {
                message_ids: vec![m1.message_id.clone()],
            }),
        )
        .await
        .unwrap();
    // Limits and validation.
    let too_many = (0..101).map(|_| Uuid::new_v4().to_string()).collect();
    let e = api
        .call::<v1::Empty>(
            Method::POST,
            &path,
            Some(&alice.token),
            Some(&v1::HideMessagesRequest {
                message_ids: too_many,
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    let e = api
        .call::<v1::Empty>(
            Method::POST,
            &path,
            Some(&alice.token),
            Some(&v1::HideMessagesRequest {
                message_ids: vec!["x".into()],
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saved_messages_is_one_conversation_of_one_member() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let a: v1::Conversation = api
        .call(
            Method::POST,
            "/v1/conversations/saved",
            Some(&alice.token),
            None,
        )
        .await
        .unwrap();
    assert!(a.saved);
    assert_eq!(a.members.len(), 1);
    let again: v1::Conversation = api
        .call(
            Method::POST,
            "/v1/conversations/saved",
            Some(&alice.token),
            None,
        )
        .await
        .unwrap();
    assert_eq!(again.conversation_id, a.conversation_id, "created once");
    let b: v1::Conversation = api
        .call(
            Method::POST,
            "/v1/conversations/saved",
            Some(&bob.token),
            None,
        )
        .await
        .unwrap();
    assert_ne!(b.conversation_id, a.conversation_id);
    let m = api
        .send(&alice.token, &a.conversation_id, "s1", "заметка себе")
        .await
        .unwrap();
    assert_eq!(
        api.history(&alice.token, &a.conversation_id).await[0].message_id,
        m.message_id
    );
    assert!(
        api.send(&bob.token, &a.conversation_id, "s2", "чужое")
            .await
            .is_err()
    );
    assert!(
        api.conversations(&bob.token)
            .await
            .iter()
            .all(|c| c.conversation_id != a.conversation_id)
    );
    srv.stop().await;
}

// ---- Phase 4: search and media ----

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn search_finds_russian_words_and_prefixes_only_where_allowed() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let conv = api.direct(&alice.token, &uid(&bob)).await.conversation_id;
    let other = api.direct(&alice.token, &uid(&carol)).await.conversation_id;
    let boots = api
        .send(&alice.token, &conv, "q1", "Купил новые ботинки вчера")
        .await
        .unwrap();
    let hello = api
        .send(&bob.token, &conv, "q2", "Привет! Как дела?")
        .await
        .unwrap();
    let link = api
        .send(&bob.token, &conv, "q3", "смотри https://example.com/page")
        .await
        .unwrap();
    api.send(&alice.token, &other, "q4", "ботинки для Кэрол")
        .await
        .unwrap();

    let ids = |r: v1::SearchResult| {
        r.messages
            .into_iter()
            .map(|m| m.message_id)
            .collect::<Vec<_>>()
    };
    // Russian stemming: another form of the word ("новые" -> "новый").
    let r = api
        .search(&bob.token, &format!("q={}", urlencode("новый")))
        .await
        .unwrap();
    assert_eq!(
        ids(r),
        vec![boots.message_id.clone()],
        "bob sees only his conversation"
    );
    // Prefix while typing.
    let r = api
        .search(&alice.token, &format!("q={}", urlencode("прив")))
        .await
        .unwrap();
    assert_eq!(ids(r), vec![hello.message_id.clone()]);
    // Filters: conversation, author, kind.
    let r = api
        .search(
            &alice.token,
            &format!("q={}&conversation={other}", urlencode("ботинки")),
        )
        .await
        .unwrap();
    assert_eq!(r.messages.len(), 1);
    let r = api
        .search(
            &alice.token,
            &format!("conversation={conv}&from={}", uid(&bob)),
        )
        .await
        .unwrap();
    assert_eq!(r.messages.len(), 2);
    let r = api.search(&alice.token, "kind=link").await.unwrap();
    assert_eq!(ids(r), vec![link.message_id.clone()]);
    // Paging newest first with a cursor.
    let p1 = api
        .search(&alice.token, &format!("conversation={conv}&limit=2"))
        .await
        .unwrap();
    assert_eq!(p1.messages.len(), 2);
    assert_eq!(p1.messages[0].message_id, link.message_id);
    assert!(!p1.next_cursor.is_empty());
    let p2 = api
        .search(
            &alice.token,
            &format!("conversation={conv}&limit=2&cursor={}", p1.next_cursor),
        )
        .await
        .unwrap();
    assert_eq!(ids(p2.clone()), vec![boots.message_id.clone()]);
    assert!(p2.next_cursor.is_empty());
    // Syntax cannot be injected; deleted / hidden messages and outsiders find nothing.
    assert!(
        api.search(&alice.token, "q=%26%7C%21%3A%2A")
            .await
            .unwrap()
            .messages
            .is_empty()
    );
    let (st, _) = api
        .raw(
            Method::DELETE,
            &format!("/v1/conversations/{conv}/messages/{}", hello.message_id),
            Some(&bob.token),
            None,
        )
        .await;
    assert!(st.is_success());
    assert!(
        api.search(&alice.token, &format!("q={}", urlencode("прив")))
            .await
            .unwrap()
            .messages
            .is_empty()
    );
    let e = api
        .search(&carol.token, &format!("conversation={conv}"))
        .await
        .unwrap_err();
    assert!(
        e.0 == StatusCode::NOT_FOUND || e.0 == StatusCode::FORBIDDEN,
        "{:?}",
        e.0
    );
    assert_eq!(
        api.search(&alice.token, "").await.unwrap_err().0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        api.search(&alice.token, "kind=nope").await.unwrap_err().0,
        StatusCode::BAD_REQUEST
    );
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn albums_thumbnails_voice_messages_and_media_lists() {
    let db = database().expect("2.x requires PostgreSQL");
    let dir = std::env::temp_dir().join(format!("tp-media-{}", Uuid::new_v4()));
    let srv = Server::start(&db, |c| {
        c.attachment_dir = Some(dir.clone());
    })
    .await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let conv = api.direct(&alice.token, &uid(&bob)).await.conversation_id;
    let (s1, p1) = api
        .upload(&alice.token, &conv, "a.png", &[], png(800, 400))
        .await;
    let (s2, p2) = api
        .upload(&alice.token, &conv, "b.png", &[], png(40, 30))
        .await;
    assert!(s1.is_success() && s2.is_success());
    assert_eq!((p1.width, p1.height), (800, 400));
    assert!(p1.thumbnail, "a thumbnail is made at upload");
    assert!(!p1.preview.is_empty() && p1.preview.len() <= 2048);
    let album = api
        .send_with(
            &alice.token,
            &conv,
            v1::SendMessageRequest {
                client_nonce: "al".into(),
                body: "отпуск".into(),
                attachment_ids: vec![p1.attachment_id.clone(), p2.attachment_id.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(album.attachments.len(), 2);
    assert_eq!(
        album.attachments[0].attachment_id, p1.attachment_id,
        "order kept"
    );
    assert_eq!(
        album.attachment.as_ref().unwrap().attachment_id,
        p1.attachment_id,
        "old clients see the first"
    );
    // Thumbnail: a JPEG of at most 320 px for the other member.
    let (st, jpg, ct) = api
        .get_bytes(
            &bob.token,
            &format!("/v1/attachments/{}/thumbnail", p1.attachment_id),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ct, "image/jpeg");
    let thumb = image::load_from_memory(&jpg).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (320, 160));
    // A file and a voice message.
    let (_, doc) = api
        .upload(
            &alice.token,
            &conv,
            "plan.pdf",
            &[],
            b"%PDF-1.4 test".to_vec(),
        )
        .await;
    api.send_with(
        &alice.token,
        &conv,
        v1::SendMessageRequest {
            client_nonce: "doc".into(),
            attachment_id: doc.attachment_id.clone(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let mut ogg = b"OggS".to_vec();
    ogg.extend([0u8; 200]);
    let (st, voice) = api
        .upload(
            &bob.token,
            &conv,
            "voice.ogg",
            &[
                ("voice", "1"),
                ("duration_ms", "4200"),
                ("waveform", "00ff7f10"),
            ],
            ogg,
        )
        .await;
    assert!(st.is_success(), "{st}");
    assert!(voice.voice);
    assert_eq!(voice.duration_ms, 4200);
    assert_eq!(voice.waveform, vec![0, 255, 127, 16]);
    assert_eq!(voice.content_type, "audio/ogg");
    let vm = api
        .send_with(
            &bob.token,
            &conv,
            v1::SendMessageRequest {
                client_nonce: "vm".into(),
                attachment_id: voice.attachment_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(vm.attachments[0].waveform, vec![0, 255, 127, 16]);
    api.send(&alice.token, &conv, "ln", "ссылка http://example.org")
        .await
        .unwrap();
    // A voice message must be Ogg with a length; the waveform is bounded.
    let (st, _) = api
        .upload(
            &bob.token,
            &conv,
            "v.ogg",
            &[("voice", "1"), ("duration_ms", "100")],
            b"RIFFxxxx".to_vec(),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = api
        .upload(
            &bob.token,
            &conv,
            "v.ogg",
            &[
                ("voice", "1"),
                ("duration_ms", "100"),
                ("waveform", &"00".repeat(101)),
            ],
            b"OggSxxxx".to_vec(),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // Lists per kind, newest first.
    let list = |kind: &'static str| {
        let api = api.clone();
        let token = alice.token.clone();
        let conv = conv.clone();
        async move {
            api.call::<v1::MessagePage>(
                Method::GET,
                &format!("/v1/conversations/{conv}/media?kind={kind}"),
                Some(&token),
                None,
            )
            .await
            .unwrap()
            .messages
        }
    };
    assert_eq!(
        list("media")
            .await
            .iter()
            .map(|m| m.message_id.clone())
            .collect::<Vec<_>>(),
        vec![album.message_id.clone()]
    );
    assert_eq!(list("file").await.len(), 1);
    assert_eq!(list("voice").await[0].message_id, vm.message_id);
    assert_eq!(list("link").await.len(), 1);
    let page: v1::MessagePage = api
        .call(
            Method::GET,
            &format!(
                "/v1/conversations/{conv}/media?kind=media&before={}",
                album.server_sequence
            ),
            Some(&alice.token),
            None,
        )
        .await
        .unwrap();
    assert!(page.messages.is_empty(), "paging by server_sequence");
    let (st, _) = api
        .raw(
            Method::GET,
            &format!("/v1/conversations/{conv}/media?kind=all"),
            Some(&alice.token),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // At most 10 attachments.
    let mut many = Vec::new();
    for i in 0..11 {
        let (_, a) = api
            .upload(&alice.token, &conv, &format!("{i}.txt"), &[], vec![b'x'; 4])
            .await;
        many.push(a.attachment_id);
    }
    let e = api
        .send_with(
            &alice.token,
            &conv,
            v1::SendMessageRequest {
                client_nonce: "many".into(),
                attachment_ids: many,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    srv.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// One-shot HTTP server on loopback answering every request with `html`.
async fn page_server(
    html: &'static str,
) -> (SocketAddr, std::sync::Arc<std::sync::atomic::AtomicU32>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let counter = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    (addr, hits)
}

const PAGE: &str = r#"<html><head><title>Fallback</title>
<meta property="og:title" content="Заголовок &amp; ещё">
<meta property="og:description" content="Описание страницы">
<meta property="og:site_name" content="Пример"></head><body>x</body></html>"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn link_previews_are_public_only_cached_and_can_be_switched_off() {
    let db = database().expect("2.x requires PostgreSQL");
    let (site, hits) = page_server(PAGE).await;
    // Tests let the server reach loopback; real servers never do.
    let srv = Server::start(&db, |c| c.link_preview_private = true).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let url = format!("http://{site}/article#part");
    let path = format!("/v1/link-preview?url={}", urlencode(&url));
    let p: v1::LinkPreview = api
        .call(Method::GET, &path, Some(&alice.token), None)
        .await
        .unwrap();
    assert_eq!(p.title, "Заголовок & ещё");
    assert_eq!(p.description, "Описание страницы");
    assert_eq!(p.site_name, "Пример");
    assert_eq!(p.url, format!("http://{site}/article"), "fragment dropped");
    let n = hits.load(std::sync::atomic::Ordering::SeqCst);
    let again: v1::LinkPreview = api
        .call(Method::GET, &path, Some(&alice.token), None)
        .await
        .unwrap();
    assert_eq!(again, p);
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        n,
        "served from the cache"
    );
    // Only http(s), no credentials; anonymous callers are refused.
    for bad_url in [
        "ftp://example.com/x",
        "file:///c:/windows",
        "http://user:pw@example.com/",
        "javascript:alert(1)",
    ] {
        let (st, _) = api
            .raw(
                Method::GET,
                &format!("/v1/link-preview?url={}", urlencode(bad_url)),
                Some(&alice.token),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad_url}");
    }
    let (st, _) = api.raw(Method::GET, &path, None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    srv.stop().await;

    // A normal server refuses loopback / private addresses (404, remembered as failed).
    let db2 = database().unwrap();
    let srv = Server::start(&db2, |_| {}).await;
    let api = srv.api();
    let bob = api.register("bob").await;
    let before = hits.load(std::sync::atomic::Ordering::SeqCst);
    for private in [
        format!("http://{site}/x"),
        "http://10.0.0.1/".into(),
        "http://[::1]/".into(),
        "http://169.254.169.254/latest".into(),
    ] {
        let (st, _) = api
            .raw(
                Method::GET,
                &format!("/v1/link-preview?url={}", urlencode(&private)),
                Some(&bob.token),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{private}");
    }
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        before,
        "never connected"
    );
    let v: serde_json::Value = serde_json::from_slice(
        &api.http
            .get(api.url("/v1/version"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(
        v["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "link_previews")
    );
    srv.stop().await;

    // The administrator's switch.
    let db3 = database().unwrap();
    let srv = Server::start(&db3, |c| c.link_previews = false).await;
    let api = srv.api();
    let carol = api.register("carol").await;
    let (st, _) = api.raw(Method::GET, &path, Some(&carol.token), None).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    let v: serde_json::Value = serde_json::from_slice(
        &api.http
            .get(api.url("/v1/version"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(
        !v["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "link_previews")
    );
    srv.stop().await;
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

// ---- Phase 5: profile and friends ----

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn avatars_are_two_sizes_by_hash_for_users_and_groups() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let (st, body) = api
        .put_bytes(&alice.token, "/v1/me/avatar", png(300, 200))
        .await;
    assert_eq!(st, StatusCode::OK);
    let me = v1::User::decode(body.as_slice()).unwrap();
    assert_eq!(me.avatar.len(), 64);
    for (size, side) in [(64, 64), (256, 256)] {
        let (st, jpg, ct) = api
            .get_bytes(
                &bob.token,
                &format!("/v1/avatars/{}?size={size}", me.avatar),
            )
            .await;
        assert_eq!((st, ct.as_str()), (StatusCode::OK, "image/jpeg"));
        let img = image::load_from_memory(&jpg).unwrap();
        assert_eq!((img.width(), img.height()), (side, side));
    }
    // The same picture gives the same hash; others see it on the profile.
    let (_, body) = api
        .put_bytes(&alice.token, "/v1/me/avatar", png(300, 200))
        .await;
    assert_eq!(v1::User::decode(body.as_slice()).unwrap().avatar, me.avatar);
    let seen: v1::User = api
        .call(
            Method::GET,
            "/v1/users/lookup?username=alice",
            Some(&bob.token),
            None,
        )
        .await
        .unwrap();
    assert_eq!(seen.avatar, me.avatar);
    // Not a picture; unknown hash; bad size; anonymous.
    let (st, _) = api
        .put_bytes(&alice.token, "/v1/me/avatar", b"not an image".to_vec())
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _, _) = api
        .get_bytes(&bob.token, &format!("/v1/avatars/{}", "0".repeat(64)))
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _, _) = api
        .get_bytes(&bob.token, &format!("/v1/avatars/{}?size=100", me.avatar))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = api
        .raw(
            Method::GET,
            &format!("/v1/avatars/{}", me.avatar),
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, body) = api
        .raw(Method::DELETE, "/v1/me/avatar", Some(&alice.token), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(v1::User::decode(body.as_slice()).unwrap().avatar.is_empty());

    // Group avatar: any member, with a service line whose text is the new hash.
    let conv = api
        .group(&alice.token, "Аватарки", &["bob"])
        .await
        .conversation_id;
    let (st, body) = api
        .put_bytes(
            &bob.token,
            &format!("/v1/conversations/{conv}/avatar"),
            png(64, 64),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let c = v1::Conversation::decode(body.as_slice()).unwrap();
    assert_eq!(c.avatar.len(), 64);
    let line = api
        .changes(&alice.token, &conv, 0)
        .await
        .messages
        .into_iter()
        .rev()
        .find_map(|m| m.service)
        .unwrap();
    assert_eq!(line.code, v1::ServiceCode::GroupAvatar as i32);
    assert_eq!(line.text, c.avatar);
    let (st, _) = api
        .put_bytes(
            &carol.token,
            &format!("/v1/conversations/{conv}/avatar"),
            png(64, 64),
        )
        .await;
    assert!(!st.is_success());
    let (st, body) = api
        .raw(
            Method::DELETE,
            &format!("/v1/conversations/{conv}/avatar"),
            Some(&alice.token),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        v1::Conversation::decode(body.as_slice())
            .unwrap()
            .avatar
            .is_empty()
    );
    srv.stop().await;
}

fn presence_of(body: S, user: &str) -> Option<v1::PresenceChanged> {
    match body {
        S::PresenceChanged(p) if p.user_id == user => Some(p),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn statuses_invisible_and_last_seen_with_privacy() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let a = uid(&alice);
    api.direct(&alice.token, &uid(&bob)).await;
    let mut bob_ws = Live::connect(srv.addr, &bob.token).await.unwrap();
    let alice_ws = Live::connect(srv.addr, &alice.token).await.unwrap();
    bob_ws
        .expect(|b| presence_of(b, &a).filter(|p| p.online))
        .await;

    // Do not disturb with a text that expires.
    let later = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 3_600_000;
    let me: v1::User = api
        .call(
            Method::PUT,
            "/v1/me/status",
            Some(&alice.token),
            Some(&v1::SetStatusRequest {
                presence: v1::UserPresence::Dnd as i32,
                text: "  в отпуске 🌴 ".into(),
                expires_at_ms: later,
            }),
        )
        .await
        .unwrap();
    assert_eq!(me.status_text, "в отпуске 🌴");
    let p = bob_ws
        .expect(|b| presence_of(b, &a).filter(|p| p.presence == v1::UserPresence::Dnd as i32))
        .await;
    assert!(p.online);
    assert_eq!(p.status_text, "в отпуске 🌴");
    assert!((p.status_expires_at_ms - later).abs() < 1000);
    // Invisible: others see offline, the user sees INVISIBLE.
    let me: v1::User = api
        .call(
            Method::PUT,
            "/v1/me/status",
            Some(&alice.token),
            Some(&v1::SetStatusRequest {
                presence: v1::UserPresence::Invisible as i32,
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    assert_eq!(me.presence, v1::UserPresence::Invisible as i32);
    let p = bob_ws
        .expect(|b| presence_of(b, &a).filter(|p| !p.online))
        .await;
    assert_ne!(
        p.presence,
        v1::UserPresence::Invisible as i32,
        "never revealed"
    );
    assert!(p.last_seen_at_ms > 0, "last seen frozen when disappearing");
    let seen: v1::User = api
        .call(
            Method::GET,
            "/v1/users/lookup?username=alice",
            Some(&bob.token),
            None,
        )
        .await
        .unwrap();
    assert!(!seen.online);
    // Back online, then a real disconnect gives "last seen".
    let _: v1::User = api
        .call(
            Method::PUT,
            "/v1/me/status",
            Some(&alice.token),
            Some(&v1::SetStatusRequest {
                presence: v1::UserPresence::Online as i32,
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    bob_ws
        .expect(|b| presence_of(b, &a).filter(|p| p.online))
        .await;
    drop(alice_ws);
    let p = bob_ws
        .expect(|b| presence_of(b, &a).filter(|p| !p.online))
        .await;
    assert!(p.last_seen_at_ms > 0);
    // Hidden by privacy.
    let s: v1::PrivacySettings = api
        .call(
            Method::PUT,
            "/v1/me/privacy",
            Some(&alice.token),
            Some(&v1::PrivacySettings {
                last_seen_hidden: true,
            }),
        )
        .await
        .unwrap();
    assert!(s.last_seen_hidden);
    let p = bob_ws
        .expect(|b| presence_of(b, &a).filter(|p| p.last_seen_at_ms == 0))
        .await;
    assert!(!p.online);
    let got: v1::PrivacySettings = api
        .call(Method::GET, "/v1/me/privacy", Some(&alice.token), None)
        .await
        .unwrap();
    assert!(got.last_seen_hidden);
    // Validation: text length, control characters, past expiry, unknown presence.
    for req in [
        v1::SetStatusRequest {
            text: "я".repeat(129),
            ..Default::default()
        },
        v1::SetStatusRequest {
            text: "a\nb".into(),
            ..Default::default()
        },
        v1::SetStatusRequest {
            text: "x".into(),
            expires_at_ms: 1000,
            ..Default::default()
        },
        v1::SetStatusRequest {
            presence: 42,
            ..Default::default()
        },
    ] {
        let e = api
            .call::<v1::User>(Method::PUT, "/v1/me/status", Some(&alice.token), Some(&req))
            .await
            .unwrap_err();
        assert_eq!(e.0, StatusCode::BAD_REQUEST, "{req:?}");
    }
    // "About me" through PATCH /v1/me.
    let me: v1::User = api
        .call(
            Method::PATCH,
            "/v1/me",
            Some(&alice.token),
            Some(&v1::UpdateProfileRequest {
                about: Some("люблю\nигры".into()),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    assert_eq!(me.about, "люблю\nигры");
    assert_eq!(
        me.display_name, "alice display",
        "empty display name keeps the old one"
    );
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn friends_are_partners_plus_added_minus_removed_and_blocks() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let dave = api.register("dave").await;
    api.direct(&alice.token, &uid(&bob)).await;
    let names = |list: v1::UserList| {
        list.users
            .into_iter()
            .map(|u| u.username)
            .collect::<Vec<_>>()
    };
    let friends = |token: String| {
        let api = api.clone();
        async move {
            api.call::<v1::UserList>(Method::GET, "/v1/friends", Some(&token), None)
                .await
                .unwrap()
        }
    };
    assert_eq!(names(friends(alice.token.clone()).await), ["bob"]);
    // Added by id (idempotent); a one-sided friend sees only name and avatar.
    for _ in 0..2 {
        let (st, _) = api
            .raw(
                Method::PUT,
                &format!("/v1/friends/{}", uid(&carol)),
                Some(&alice.token),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK);
    }
    let _carol_ws = Live::connect(srv.addr, &carol.token).await.unwrap();
    let list = friends(alice.token.clone()).await;
    assert_eq!(names(list.clone()), ["bob", "carol"]);
    let c = list.users.iter().find(|u| u.username == "carol").unwrap();
    assert!(!c.online, "presence only between people who see each other");
    // Both ways: presence is visible.
    let (st, _) = api
        .raw(
            Method::PUT,
            &format!("/v1/friends/{}", uid(&alice)),
            Some(&carol.token),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let list = friends(alice.token.clone()).await;
    assert!(
        list.users
            .iter()
            .find(|u| u.username == "carol")
            .unwrap()
            .online
    );
    // Removing hides a direct-chat partner too; blocks hide either way.
    let (st, _) = api
        .raw(
            Method::DELETE,
            &format!("/v1/friends/{}", uid(&bob)),
            Some(&alice.token),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(names(friends(alice.token.clone()).await), ["carol"]);
    let (st, _) = api
        .raw(
            Method::PUT,
            &format!("/v1/blocks/{}", uid(&alice)),
            Some(&carol.token),
            None,
        )
        .await;
    assert!(st.is_success());
    assert!(names(friends(alice.token.clone()).await).is_empty());
    assert!(names(friends(carol.token.clone()).await).is_empty());
    // Myself, unknown users, anonymous.
    let (st, _) = api
        .raw(
            Method::PUT,
            &format!("/v1/friends/{}", uid(&dave)),
            Some(&dave.token),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = api
        .raw(
            Method::PUT,
            &format!("/v1/friends/{}", Uuid::new_v4()),
            Some(&dave.token),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = api.raw(Method::GET, "/v1/friends", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    srv.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn version_lists_the_new_features() {
    let db = database().expect("2.x requires PostgreSQL");
    let dir = std::env::temp_dir().join(format!("tp-ver-{}", Uuid::new_v4()));
    let srv = Server::start(&db, |c| c.attachment_dir = Some(dir.clone())).await;
    let api = srv.api();
    let v: serde_json::Value = serde_json::from_slice(
        &api.http
            .get(api.url("/v1/version"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap(),
    )
    .unwrap();
    let features: Vec<&str> = v["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f.as_str())
        .collect();
    for f in [
        "reactions",
        "typing",
        "mentions",
        "pins",
        "forward",
        "chat_settings",
        "hide_messages",
        "saved_messages",
        "search",
        "media_lists",
        "albums",
        "thumbnails",
        "voice_messages",
        "link_previews",
        "avatars",
        "statuses",
        "last_seen",
        "about",
        "friends",
    ] {
        assert!(features.contains(&f), "missing {f}");
    }
    srv.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}
