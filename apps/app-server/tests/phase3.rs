//! 2.x phase 3 (docs/FEATURES_PLAN.md, migration 0006) on a real server over TCP against
//! a real PostgreSQL: one test per server function — group voice chats, voice state,
//! call waiting, the connection test, "now playing" and the call log across a restart.

mod harness;

use harness::*;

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

    async fn start_call(&self, token: &str, conv: &str) -> Result<v1::CallParticipation, Failure> {
        self.call(
            Method::POST,
            "/v1/calls",
            Some(token),
            Some(&v1::CreateCallRequest {
                conversation_id: conv.into(),
            }),
        )
        .await
    }

    async fn join_call(&self, token: &str, call: &str) -> Result<v1::CallParticipation, Failure> {
        self.call::<v1::CallParticipation>(
            Method::POST,
            &format!("/v1/calls/{call}/join"),
            Some(token),
            Some(&v1::Empty {}),
        )
        .await
    }

    async fn leave_call(&self, token: &str, p: &v1::CallParticipation) {
        let call = &p.call.as_ref().unwrap().call_id;
        let _: v1::Empty = self
            .call(
                Method::POST,
                &format!("/v1/calls/{call}/leave"),
                Some(token),
                Some(&v1::LeaveCallRequest {
                    participation_id: p.participation_id.clone(),
                }),
            )
            .await
            .expect("leave");
    }

    async fn voice(
        &self,
        token: &str,
        p: &v1::CallParticipation,
        muted: bool,
        sharing: bool,
    ) -> Result<v1::Empty, Failure> {
        let call = &p.call.as_ref().unwrap().call_id;
        self.call(
            Method::PUT,
            &format!("/v1/calls/{call}/state"),
            Some(token),
            Some(&v1::CallVoiceState {
                participation_id: p.participation_id.clone(),
                muted,
                deafened: false,
                sharing,
                // 2.x phase 3.5: the camera flag travels with the rest.
                camera: sharing,
            }),
        )
        .await
    }

    async fn calls(&self, token: &str) -> Vec<v1::ConversationCall> {
        self.call::<v1::CallList>(Method::GET, "/v1/calls", Some(token), None)
            .await
            .expect("calls")
            .calls
    }

    async fn lines(&self, token: &str, conv: &str) -> Vec<v1::ServiceEvent> {
        let page = self
            .call::<v1::MessagePage>(
                Method::GET,
                &format!("/v1/conversations/{conv}/messages?limit=100"),
                Some(token),
                None,
            )
            .await
            .expect("history")
            .messages;
        // Oldest first, whatever order the page has.
        let mut page = page;
        page.sort_by_key(|m| m.server_sequence);
        page.into_iter().filter_map(|m| m.service).collect()
    }

    async fn activity(&self, token: &str, text: &str) -> Result<v1::Empty, Failure> {
        self.call(
            Method::PUT,
            "/v1/me/activity",
            Some(token),
            Some(&v1::ActivityRequest {
                activity: text.into(),
            }),
        )
        .await
    }

    async fn snapshot(&self, token: &str, conv: &str) -> v1::Conversation {
        self.conversations(token)
            .await
            .into_iter()
            .find(|c| c.conversation_id == conv)
            .expect("conversation listed")
    }
}

fn codes(lines: &[v1::ServiceEvent]) -> Vec<v1::ServiceCode> {
    lines
        .iter()
        .map(|l| v1::ServiceCode::try_from(l.code).unwrap())
        .collect()
}

async fn wait_lines(api: &Api, token: &str, conv: &str, n: usize) -> Vec<v1::ServiceEvent> {
    for _ in 0..100 {
        let lines = api.lines(token, conv).await;
        if lines.len() >= n {
            return lines;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    api.lines(token, conv).await
}

// ---- Tests ----

#[tokio::test]
async fn a_group_call_is_a_silent_voice_chat_with_history_lines() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    api.register("carol").await;
    let conv = api
        .group(&alice.token, "Команда", &["bob", "carol"])
        .await
        .conversation_id;
    let created = wait_lines(&api, &alice.token, &conv, 1).await.len();
    let mut bob_ws = Live::connect(srv.addr, &bob.token).await.unwrap();

    let p = api.start_call(&alice.token, &conv).await.unwrap();
    let call = p.call.clone().unwrap();
    assert!(call.voice_channel && !call.echo);
    assert_eq!(
        call.state,
        v1::ConversationCallState::Active as i32,
        "nobody is rung: no inviting state"
    );
    assert!(call.started_at_ms > 0);
    assert!(call.participants[0].joined_at_ms > 0);
    // Members learn it from the event and from the conversation snapshot.
    let started = bob_ws
        .expect(|b| match b {
            S::CallStarted(c) => Some(c),
            _ => None,
        })
        .await;
    assert!(started.voice_channel);
    let voice = api.snapshot(&bob.token, &conv).await.voice.expect("voice");
    assert_eq!(voice.call_id, call.call_id);
    assert_eq!(voice.participants.len(), 1);
    assert_eq!(
        voice.participants[0].user_id,
        alice.user.as_ref().unwrap().user_id
    );
    // "Alice started the voice chat" in the history.
    let lines = wait_lines(&api, &bob.token, &conv, created + 1).await;
    assert_eq!(codes(&lines).last(), Some(&v1::ServiceCode::VoiceStarted));

    // Bob joins silently, then both leave: the chat ends with its length, never "missed".
    let bp = api.join_call(&bob.token, &call.call_id).await.unwrap();
    api.leave_call(&bob.token, &bp).await;
    api.leave_call(&alice.token, &p).await;
    let lines = wait_lines(&api, &bob.token, &conv, created + 2).await;
    assert_eq!(codes(&lines).last(), Some(&v1::ServiceCode::CallEnded));
    assert!(!codes(&lines).contains(&v1::ServiceCode::CallMissed));
    assert!(api.snapshot(&bob.token, &conv).await.voice.is_none());

    // Alone and nobody came: still a voice chat line, not a missed call.
    let p = api.start_call(&alice.token, &conv).await.unwrap();
    api.leave_call(&alice.token, &p).await;
    let lines = wait_lines(&api, &bob.token, &conv, created + 4).await;
    assert!(!codes(&lines).contains(&v1::ServiceCode::CallMissed));
    srv.stop().await;
}

#[tokio::test]
async fn voice_state_is_announced_only_on_change_and_only_by_the_owner() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let conv = api.group(&alice.token, "Г", &["bob"]).await.conversation_id;
    let p = api.start_call(&alice.token, &conv).await.unwrap();
    let mut bob_ws = Live::connect(srv.addr, &bob.token).await.unwrap();

    api.voice(&alice.token, &p, true, true).await.unwrap();
    let c = bob_ws
        .expect(|b| match b {
            S::CallParticipantUpdated(c) => Some(c),
            _ => None,
        })
        .await;
    let me = &c.participants[0];
    assert!(me.muted && me.sharing && !me.deafened && me.camera);
    // The same state again: nothing goes out.
    api.voice(&alice.token, &p, true, true).await.unwrap();
    bob_ws
        .quiet(Duration::from_millis(500), |b| {
            matches!(b, S::CallParticipantUpdated(_)).then_some(())
        })
        .await;
    // The snapshot carries it too.
    let voice = api.snapshot(&bob.token, &conv).await.voice.unwrap();
    assert!(voice.participants[0].muted);
    // A stale lease and someone outside the call are refused.
    let mut stale = p.clone();
    stale.participation_id = uuid::Uuid::new_v4().to_string();
    let e = api
        .voice(&alice.token, &stale, false, false)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::FORBIDDEN);
    let mut foreign = p.clone();
    foreign.participation_id = p.participation_id.clone();
    let e = api
        .voice(&bob.token, &foreign, false, false)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::FORBIDDEN);
    srv.stop().await;
}

#[tokio::test]
async fn a_direct_call_rings_someone_busy_in_another_call() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let carol = api.register("carol").await;
    let group = api.group(&carol.token, "Г", &["bob"]).await.conversation_id;
    let cp = api.start_call(&carol.token, &group).await.unwrap();
    let group_call = cp.call.as_ref().unwrap().call_id.clone();
    api.join_call(&bob.token, &group_call).await.unwrap();

    // Bob is busy: Alice's call rings him anyway (call waiting).
    let direct = api
        .direct(&alice.token, &bob.user.as_ref().unwrap().user_id)
        .await
        .conversation_id;
    let ap = api.start_call(&alice.token, &direct).await.unwrap();
    let call = ap.call.as_ref().unwrap();
    assert_eq!(call.state, v1::ConversationCallState::Inviting as i32);
    assert!(!call.voice_channel);
    // Bob answers: he leaves the group's voice chat (one call per user).
    api.join_call(&bob.token, &call.call_id).await.unwrap();
    let calls = api.calls(&carol.token).await;
    let g = calls.iter().find(|c| c.call_id == group_call).unwrap();
    assert_eq!(g.participants.len(), 1, "Bob switched calls");
    srv.stop().await;
}

#[tokio::test]
async fn the_connection_test_is_private_and_refused_during_a_call() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let mut bob_ws = Live::connect(srv.addr, &bob.token).await.unwrap();
    let mut alice_ws = Live::connect(srv.addr, &alice.token).await.unwrap();

    let p: v1::CallParticipation = api
        .call(
            Method::POST,
            "/v1/calls/echo",
            Some(&alice.token),
            Some(&v1::Empty {}),
        )
        .await
        .unwrap();
    let call = p.call.clone().unwrap();
    assert!(call.echo && call.conversation_id.is_empty() && !call.voice_channel);
    // Media attaches like a call; the room is a connection-test room.
    assert!(alice_ws.attach_call(&p).await);
    // Nobody else sees it; it is not a conversation call.
    assert!(api.calls(&alice.token).await.is_empty());
    bob_ws
        .quiet(Duration::from_millis(300), |b| {
            matches!(b, S::CallStarted(_) | S::CallParticipantJoined(_)).then_some(())
        })
        .await;
    let e = api.join_call(&bob.token, &call.call_id).await.unwrap_err();
    assert_eq!(e.0, StatusCode::NOT_FOUND);
    // A new test replaces the old one; leaving ends it.
    let p2: v1::CallParticipation = api
        .call(
            Method::POST,
            "/v1/calls/echo",
            Some(&alice.token),
            Some(&v1::Empty {}),
        )
        .await
        .unwrap();
    assert_ne!(p2.call.as_ref().unwrap().call_id, call.call_id);
    api.leave_call(&alice.token, &p2).await;

    // During a real call the test is refused (it would end the call).
    let conv = api.group(&alice.token, "Г", &["bob"]).await.conversation_id;
    api.start_call(&alice.token, &conv).await.unwrap();
    let e = api
        .call::<v1::CallParticipation>(
            Method::POST,
            "/v1/calls/echo",
            Some(&alice.token),
            Some(&v1::Empty {}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::CONFLICT);
    srv.stop().await;
}

#[tokio::test]
async fn now_playing_reaches_contacts_and_ends_with_the_connection() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    let bob = api.register("bob").await;
    let alice_id = alice.user.as_ref().unwrap().user_id.clone();
    let conv = api.direct(&bob.token, &alice_id).await.conversation_id;
    let alice_ws = Live::connect(srv.addr, &alice.token).await.unwrap();
    let mut bob_ws = Live::connect(srv.addr, &bob.token).await.unwrap();

    api.activity(&alice.token, "Dota 2").await.unwrap();
    let p = bob_ws
        .expect(|b| match b {
            S::PresenceChanged(p) if p.activity == "Dota 2" => Some(p),
            _ => None,
        })
        .await;
    assert_eq!(p.user_id, alice_id);
    let snap = api.snapshot(&bob.token, &conv).await;
    let member = snap
        .members
        .iter()
        .find(|m| m.user.as_ref().unwrap().user_id == alice_id)
        .unwrap();
    assert_eq!(member.user.as_ref().unwrap().activity, "Dota 2");
    // Limits.
    let e = api
        .activity(&alice.token, &"x".repeat(65))
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    // Cleared by hand...
    api.activity(&alice.token, "").await.unwrap();
    bob_ws
        .expect(|b| match b {
            S::PresenceChanged(p) if p.user_id == alice_id && p.activity.is_empty() => Some(()),
            _ => None,
        })
        .await;
    // ...and by going offline.
    api.activity(&alice.token, "Dota 2").await.unwrap();
    drop(alice_ws);
    bob_ws
        .expect(|b| match b {
            S::PresenceChanged(p) if p.user_id == alice_id && !p.online => Some(()),
            _ => None,
        })
        .await;
    let _again = Live::connect(srv.addr, &alice.token).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let snap = api.snapshot(&bob.token, &conv).await;
    let member = snap
        .members
        .iter()
        .find(|m| m.user.as_ref().unwrap().user_id == alice_id)
        .unwrap();
    assert!(member.user.as_ref().unwrap().activity.is_empty());
    srv.stop().await;
}

#[tokio::test]
async fn calls_cut_by_a_restart_still_get_their_history_line() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.register("alice").await;
    api.register("bob").await;
    let conv = api.group(&alice.token, "Г", &["bob"]).await.conversation_id;
    let before = wait_lines(&api, &alice.token, &conv, 1).await.len();
    api.start_call(&alice.token, &conv).await.unwrap();
    let lines = wait_lines(&api, &alice.token, &conv, before + 1).await;
    assert_eq!(codes(&lines).last(), Some(&v1::ServiceCode::VoiceStarted));
    // The log has the call before the server goes away mid-call.
    tokio::time::sleep(Duration::from_millis(300)).await;
    srv.stop().await;

    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api
        .login("alice", "correct horse")
        .await
        .expect("login after restart");
    let lines = wait_lines(&api, &alice.token, &conv, before + 2).await;
    assert_eq!(codes(&lines).last(), Some(&v1::ServiceCode::CallEnded));
    // Recorded once: a second restart adds nothing.
    srv.stop().await;
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let alice = api.login("alice", "correct horse").await.expect("login");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(api.lines(&alice.token, &conv).await.len(), before + 2);
    srv.stop().await;
}

#[tokio::test]
async fn phase_3_features_are_listed() {
    let db = database().expect("2.x requires PostgreSQL");
    let srv = Server::start(&db, |_| {}).await;
    let api = srv.api();
    let v: serde_json::Value = api
        .http
        .get(api.url("/v1/version"))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .map(|b| serde_json::from_slice(&b).unwrap())
        .unwrap();
    let f: Vec<&str> = v["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    for want in [
        "voice_channels",
        "voice_state",
        "call_waiting",
        "activity",
        "echo_test",
    ] {
        assert!(f.contains(&want), "{want} missing in {f:?}");
    }
    srv.stop().await;
}
