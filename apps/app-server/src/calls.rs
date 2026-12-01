//! Account/conversation call control (ADR 0015). The control lock always precedes
//! membership/block writes. Media attachment and eviction use that same lock.
//!
//! 2.x phase 3: a group's call is its voice chat (joined silently, nobody is rung, a
//! history line when it starts); participants report their voice state (muted,
//! deafened, sharing); a direct call rings someone who is busy in another call (call
//! waiting); a private connection test ("echo") plays the caller's voice back through
//! the SFU. Calls stay in memory; a log in PostgreSQL (migration 0006) keeps which calls
//! were open, so a restart still writes their history lines.

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{Path, State};
use turbo_pancake_protocol::v1::{self, server_envelope::Body as S};
use uuid::Uuid;

use crate::AppState;
use crate::api::{ApiError, ApiResult, AuthUser, Db, Proto, parse_id};
use crate::signaling::PeerHandle;

struct Participant {
    session: Uuid,
    lease: Uuid,
    peer: Option<(String, PeerHandle)>,
    deadline: Option<Instant>,
    voice: Voice,
    joined_ms: i64,
}

/// A participant's voice state as their client reported it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Voice {
    muted: bool,
    deafened: bool,
    sharing: bool,
    camera: bool,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// What the durable call log records (written in order by one task).
#[derive(Debug)]
enum LogEvent {
    Started {
        id: Uuid,
        conversation: Uuid,
        by: Uuid,
        voice_channel: bool,
    },
    Joined(Uuid, Uuid),
    Left(Uuid, Uuid),
    Answered(Uuid),
    Ended(Uuid, String),
}

struct Call {
    id: Uuid,
    /// `Uuid::nil()` for a connection test (no conversation).
    conversation: Uuid,
    /// Media room name (`call_<id>`, or the echo prefix for a connection test).
    room: String,
    direct: bool,
    /// A group's voice chat (2.x phase 3).
    voice_channel: bool,
    /// A connection test: the caller alone, nothing announced or recorded.
    echo: bool,
    /// Wall-clock start for the snapshot.
    started_ms: i64,
    /// A connection test ends at this time.
    expires: Option<Instant>,
    started_by: Uuid,
    revision: u64,
    recipients: Vec<Uuid>,
    participants: HashMap<Uuid, Participant>,
    invitation_deadline: Option<Instant>,
    started_at: Instant,
    /// A second member joined (the call was answered).
    answered_at: Option<Instant>,
}

impl Call {
    fn snapshot(&self, reason: &str) -> v1::ConversationCall {
        let mut participants: Vec<_> = self
            .participants
            .iter()
            .map(|(user, p)| v1::CallParticipant {
                user_id: user.to_string(),
                peer_id: p
                    .peer
                    .as_ref()
                    .map(|(id, _)| id.clone())
                    .unwrap_or_default(),
                muted: p.voice.muted,
                deafened: p.voice.deafened,
                sharing: p.voice.sharing,
                camera: p.voice.camera,
                joined_at_ms: p.joined_ms,
            })
            .collect();
        participants.sort_by(|a, b| a.user_id.cmp(&b.user_id));
        v1::ConversationCall {
            call_id: self.id.to_string(),
            conversation_id: if self.echo {
                String::new()
            } else {
                self.conversation.to_string()
            },
            revision: self.revision,
            state: if !reason.is_empty() {
                v1::ConversationCallState::Ended
            } else if self.invitation_deadline.is_some() {
                v1::ConversationCallState::Inviting
            } else {
                v1::ConversationCallState::Active
            } as i32,
            participants,
            started_by: self.started_by.to_string(),
            end_reason: reason.into(),
            voice_channel: self.voice_channel,
            started_at_ms: self.started_ms,
            echo: self.echo,
        }
    }

    /// What the conversation's history keeps about this call once it ended.
    fn outcome(&self, reason: &str, now: Instant) -> Option<crate::chat::Service> {
        use crate::chat::Service;
        if reason == "blocked" || self.echo {
            return None;
        }
        // A voice chat is never "missed": it simply was there for a while.
        if self.voice_channel {
            return Some(Service::CallEnded {
                duration_ms: now.duration_since(self.started_at).as_millis() as i64,
            });
        }
        Some(match self.answered_at {
            Some(answered) => Service::CallEnded {
                duration_ms: now
                    .duration_since(if self.direct {
                        answered
                    } else {
                        self.started_at
                    })
                    .as_millis() as i64,
            },
            None if reason == "declined" => Service::CallDeclined,
            None => Service::CallMissed,
        })
    }

    /// Writes the call into the conversation (in the background: the control lock is
    /// held here and the history line must not delay the call's end).
    fn record(&self, state: &AppState, reason: &str) {
        let (Some(pool), Some(service)) = (state.db.clone(), self.outcome(reason, Instant::now()))
        else {
            return;
        };
        let (state, conv, author) = (state.clone(), self.conversation, self.started_by);
        tokio::spawn(async move {
            if let Err(e) = crate::chat::post_service(&state, &pool, conv, author, service).await {
                tracing::warn!(error = %e, "call history not written");
            }
        });
    }

    fn announce(&self, state: &AppState, kind: fn(v1::ConversationCall) -> S, reason: &str) {
        let body = kind(self.snapshot(reason));
        for user in &self.recipients {
            state.registry.send(*user, body.clone());
        }
        // A connection test is only the caller's business (their other devices too).
        if self.echo {
            state.registry.send(self.started_by, body);
        }
    }
}

#[derive(Default)]
pub struct Book {
    calls: HashMap<Uuid, Call>,
    /// The durable log (set when the server starts with a database).
    log: Option<tokio::sync::mpsc::UnboundedSender<LogEvent>>,
}

fn room(id: Uuid) -> String {
    format!("call_{id}")
}

fn echo_room(id: Uuid) -> String {
    format!(
        "{}{}",
        turbo_pancake_protocol::ECHO_ROOM_PREFIX,
        id.simple()
    )
}

impl Book {
    fn log(&self, call: &Call, event: LogEvent) {
        if call.echo {
            return;
        }
        if let Some(tx) = &self.log {
            let _ = tx.send(event);
        }
    }

    /// The conversation's current call, for the conversation snapshot.
    pub(crate) fn of_conversation(&self, conversation: Uuid) -> Option<v1::ConversationCall> {
        self.calls
            .values()
            .find(|c| c.conversation == conversation && !c.echo)
            .map(|c| c.snapshot(""))
    }

    pub(crate) fn add_member(&mut self, state: &AppState, conversation: Uuid, user: Uuid) {
        for call in self
            .calls
            .values_mut()
            .filter(|c| c.conversation == conversation)
        {
            if !call.recipients.contains(&user) {
                call.recipients.push(user);
                state.registry.send(user, S::CallStarted(call.snapshot("")));
            }
        }
    }
    fn evict(state: &AppState, room: &str, p: &Participant) {
        if let Some((peer, handle)) = &p.peer {
            state.hub.evict(room, peer, v1::LeaveReason::Switched);
            if let Some(sfu) = &state.sfu {
                sfu.leave(peer);
            }
            handle.send(
                0,
                S::RoomLeft(v1::RoomLeft {
                    room_id: room.to_owned(),
                }),
            );
        }
    }

    fn remove(&mut self, state: &AppState, call_id: Uuid, user: Uuid, reason: &str) {
        let Some(call) = self.calls.get_mut(&call_id) else {
            return;
        };
        let Some(p) = call.participants.remove(&user) else {
            return;
        };
        Self::evict(state, &call.room, &p);
        call.revision += 1;
        let ended = call.participants.is_empty();
        if ended {
            call.announce(state, S::CallEnded, reason);
            call.record(state, reason);
        } else {
            call.announce(state, S::CallParticipantLeft, "");
        }
        let call = &self.calls[&call_id];
        self.log(call, LogEvent::Left(call_id, user));
        if ended {
            self.log(call, LogEvent::Ended(call_id, reason.into()));
            self.calls.remove(&call_id);
        }
    }

    pub(crate) fn remove_member(&mut self, state: &AppState, conversation: Uuid, user: Uuid) {
        let ids: Vec<_> = self
            .calls
            .values_mut()
            .filter(|c| c.conversation == conversation)
            .map(|c| {
                c.recipients.retain(|u| *u != user);
                c.id
            })
            .collect();
        for id in ids {
            self.remove(state, id, user, "removed");
        }
    }

    pub(crate) fn end_conversation(&mut self, state: &AppState, conversation: Uuid, reason: &str) {
        let id = self
            .calls
            .values()
            .find(|c| c.conversation == conversation)
            .map(|c| c.id);
        if let Some(id) = id {
            self.end(state, id, reason);
        }
    }

    fn end(&mut self, state: &AppState, id: Uuid, reason: &str) {
        if let Some(mut call) = self.calls.remove(&id) {
            for p in call.participants.values() {
                Self::evict(state, &call.room, p);
            }
            let users: Vec<Uuid> = call.participants.keys().copied().collect();
            call.participants.clear();
            call.revision += 1;
            call.announce(state, S::CallEnded, reason);
            call.record(state, reason);
            for user in users {
                self.log(&call, LogEvent::Left(id, user));
            }
            self.log(&call, LogEvent::Ended(id, reason.into()));
        }
    }

    pub(crate) fn authorized(&self, user: Uuid, session: Uuid, peer: &str, room_id: &str) -> bool {
        self.calls.values().any(|c| {
            c.room == room_id
                && c.participants.get(&user).is_some_and(|p| {
                    p.session == session && p.peer.as_ref().is_some_and(|(id, _)| id == peer)
                })
        })
    }

    pub(crate) async fn attach(
        &mut self,
        state: &AppState,
        me: &AuthUser,
        peer: &str,
        handle: PeerHandle,
        req: &v1::JoinCallMedia,
    ) -> ApiResult<String> {
        let id = parse_id(&req.call_id)?;
        let lease = parse_id(&req.participation_id)?;
        let (conversation, echo) = self
            .calls
            .get(&id)
            .map(|c| (c.conversation, c.echo))
            .ok_or_else(ApiError::not_found)?;
        let pool = state.db.as_ref().ok_or_else(ApiError::unauthenticated)?;
        if echo {
            valid_session(pool, me).await?;
        } else {
            access(pool, me, conversation).await?;
        }
        let call = self.calls.get_mut(&id).ok_or_else(ApiError::not_found)?;
        let p = call
            .participants
            .get_mut(&me.user_id)
            .filter(|p| p.session == me.session_id && p.lease == lease)
            .ok_or_else(|| ApiError::forbidden("call participation ended"))?;
        if p.deadline.is_some_and(|d| d <= Instant::now()) {
            return Err(ApiError::forbidden("call participation expired"));
        }
        if p.peer.as_ref().is_some_and(|(old, _)| old == peer) {
            return Ok(call.room.clone());
        }
        Self::evict(state, &call.room, p);
        p.peer = Some((peer.into(), handle));
        p.deadline = None;
        call.revision += 1;
        call.announce(state, S::CallParticipantJoined, "");
        Ok(call.room.clone())
    }

    /// The participant's voice state; announced only when it changed.
    fn set_voice(
        &mut self,
        state: &AppState,
        me: &AuthUser,
        id: Uuid,
        lease: Uuid,
        voice: Voice,
    ) -> ApiResult<()> {
        let call = self.calls.get_mut(&id).ok_or_else(ApiError::not_found)?;
        let p = call
            .participants
            .get_mut(&me.user_id)
            .filter(|p| p.session == me.session_id && p.lease == lease)
            .ok_or_else(|| ApiError::forbidden("call participation ended"))?;
        if p.voice != voice {
            p.voice = voice;
            call.revision += 1;
            call.announce(state, S::CallParticipantUpdated, "");
        }
        Ok(())
    }

    pub(crate) fn disconnect(&mut self, state: &AppState, user: Uuid, peer: &str, leaving: bool) {
        let id = self
            .calls
            .values()
            .find(|c| {
                c.participants
                    .get(&user)
                    .is_some_and(|p| p.peer.as_ref().is_some_and(|(id, _)| id == peer))
            })
            .map(|c| c.id);
        let Some(id) = id else { return };
        if leaving {
            self.remove(state, id, user, "left");
            return;
        }
        let call = self.calls.get_mut(&id).unwrap();
        let p = call.participants.get_mut(&user).unwrap();
        p.peer = None;
        p.deadline = Some(Instant::now() + Duration::from_secs(10));
        call.revision += 1;
        call.announce(state, S::CallParticipantLeft, "");
    }

    fn join(
        &mut self,
        state: &AppState,
        me: &AuthUser,
        id: Uuid,
    ) -> ApiResult<Proto<v1::CallParticipation>> {
        // Retry on the owning session preserves its lease and media connection.
        if let Some(p) = self
            .calls
            .get(&id)
            .and_then(|c| c.participants.get(&me.user_id))
            && p.session == me.session_id
        {
            return Ok(Proto(v1::CallParticipation {
                call: Some(self.calls[&id].snapshot("")),
                participation_id: p.lease.to_string(),
            }));
        }
        let total: usize = self.calls.values().map(|c| c.participants.len()).sum();
        let old = self
            .calls
            .values()
            .find(|c| c.participants.contains_key(&me.user_id))
            .map(|c| c.id);
        if total >= state.config.max_connections && old.is_none() {
            return Err(ApiError::new(
                v1::ApiErrorCode::Unavailable,
                "call capacity reached",
            ));
        }
        if let Some(old) = old {
            // Keep the target call alive if the same account moves devices.
            if old == id {
                let call = self.calls.get_mut(&id).unwrap();
                let p = call.participants.remove(&me.user_id).unwrap();
                Self::evict(state, &call.room, &p);
                call.revision += 1;
                call.announce(state, S::CallParticipantLeft, "");
                let call = &self.calls[&id];
                self.log(call, LogEvent::Left(id, me.user_id));
            } else {
                self.remove(state, old, me.user_id, "switched");
            }
        }
        let call = self.calls.get_mut(&id).ok_or_else(ApiError::not_found)?;
        let fresh = call.revision == 1 && call.participants.is_empty();
        let lease = Uuid::new_v4();
        call.participants.insert(
            me.user_id,
            Participant {
                session: me.session_id,
                lease,
                peer: None,
                deadline: Some(Instant::now() + Duration::from_secs(30)),
                voice: Voice::default(),
                joined_ms: now_ms(),
            },
        );
        let mut answered = false;
        if call.participants.len() > 1 {
            call.invitation_deadline = None;
            answered = call.answered_at.is_none();
            call.answered_at.get_or_insert_with(Instant::now);
        }
        call.revision += 1;
        call.announce(
            state,
            if fresh {
                S::CallStarted
            } else {
                S::CallParticipantJoined
            },
            "",
        );
        let out = Proto(v1::CallParticipation {
            call: Some(call.snapshot("")),
            participation_id: lease.to_string(),
        });
        let call = &self.calls[&id];
        self.log(call, LogEvent::Joined(id, me.user_id));
        if answered {
            self.log(call, LogEvent::Answered(id));
        }
        Ok(out)
    }

    /// Inserts a new call (logged as started).
    fn insert(&mut self, call: Call) {
        let event = LogEvent::Started {
            id: call.id,
            conversation: call.conversation,
            by: call.started_by,
            voice_channel: call.voice_channel,
        };
        self.log(&call, event);
        self.calls.insert(call.id, call);
    }
}

async fn valid_session(pool: &sqlx::PgPool, me: &AuthUser) -> ApiResult<()> {
    let valid: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sessions s JOIN users u ON u.id = s.user_id
        WHERE s.id = $1 AND s.user_id = $2 AND s.revoked_at IS NULL AND s.expires_at > now() AND u.status = 'active')")
        .bind(me.session_id).bind(me.user_id).fetch_one(pool).await?;
    if valid {
        Ok(())
    } else {
        Err(ApiError::unauthenticated())
    }
}

// Called under the control lock. Group removal/block writes acquire it first too.
async fn access(pool: &sqlx::PgPool, me: &AuthUser, conv: Uuid) -> ApiResult<(bool, Vec<Uuid>)> {
    valid_session(pool, me).await?;
    let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT m.user_id, c.kind FROM conversations c
        JOIN conversation_members m ON m.conversation_id = c.id WHERE c.id = $1 AND m.left_at IS NULL")
        .bind(conv).fetch_all(pool).await?;
    if !rows.iter().any(|(u, _)| *u == me.user_id) {
        return Err(ApiError::not_found());
    }
    if rows[0].1 == "saved" {
        return Err(ApiError::forbidden(
            "there is nobody to call in saved messages",
        ));
    }
    let direct = rows[0].1 == "direct";
    let members: Vec<_> = rows.into_iter().map(|(u, _)| u).collect();
    if direct {
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM blocks
            WHERE blocker_user_id = ANY($1) AND blocked_user_id = ANY($1))",
        )
        .bind(&members)
        .fetch_one(pool)
        .await?;
        if blocked {
            return Err(ApiError::forbidden("you cannot call this user"));
        }
    }
    Ok((direct, members))
}

pub async fn create(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Proto(req): Proto<v1::CreateCallRequest>,
) -> ApiResult<Proto<v1::CallParticipation>> {
    let conv = parse_id(&req.conversation_id)?;
    if !state.limiters.create_conversation.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    let mut book = state.calls.lock().await;
    let (direct, members) = access(&pool, &me, conv).await?;
    if let Some(id) = book
        .calls
        .values()
        .find(|c| c.conversation == conv)
        .map(|c| c.id)
    {
        return book.join(&state, &me, id);
    }
    // Call waiting (2.x phase 3): someone busy in another call is rung anyway; their
    // card offers to end the current call and answer.
    if book.calls.len() >= state.config.max_connections {
        return Err(ApiError::new(
            v1::ApiErrorCode::Unavailable,
            "call capacity reached",
        ));
    }
    let id = Uuid::new_v4();
    book.insert(Call {
        id,
        conversation: conv,
        room: room(id),
        direct,
        voice_channel: !direct,
        echo: false,
        started_ms: now_ms(),
        expires: None,
        started_by: me.user_id,
        revision: 1,
        recipients: members,
        participants: HashMap::new(),
        invitation_deadline: direct.then(|| Instant::now() + Duration::from_secs(30)),
        started_at: Instant::now(),
        answered_at: None,
    });
    let result = book.join(&state, &me, id);
    if result.is_err() {
        if let Some(call) = book.calls.remove(&id) {
            book.log(&call, LogEvent::Ended(id, "failed".into()));
        }
    } else if !direct {
        // The voice chat's history line: nobody is rung, the members see it in the list.
        if let Some(pool) = state.db.clone() {
            let (state, author) = (state.clone(), me.user_id);
            tokio::spawn(async move {
                let line = crate::chat::Service::VoiceStarted;
                if let Err(e) = crate::chat::post_service(&state, &pool, conv, author, line).await {
                    tracing::warn!(error = %e, "voice chat line not written");
                }
            });
        }
    }
    result
}

/// `POST /v1/calls/echo`: a private connection test (2.x phase 3).
pub async fn echo(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
) -> ApiResult<Proto<v1::CallParticipation>> {
    if state.sfu.is_none() {
        return Err(ApiError::new(
            v1::ApiErrorCode::Unavailable,
            "media is not available",
        ));
    }
    if !state.limiters.create_conversation.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    let mut book = state.calls.lock().await;
    valid_session(&pool, &me).await?;
    if book
        .calls
        .values()
        .any(|c| !c.echo && c.participants.contains_key(&me.user_id))
    {
        return Err(ApiError::new(
            v1::ApiErrorCode::Conflict,
            "leave the call before testing the connection",
        ));
    }
    let old: Vec<Uuid> = book
        .calls
        .values()
        .filter(|c| c.echo && c.started_by == me.user_id)
        .map(|c| c.id)
        .collect();
    for id in old {
        book.end(&state, id, "switched");
    }
    let id = Uuid::new_v4();
    book.insert(Call {
        id,
        conversation: Uuid::nil(),
        room: echo_room(id),
        direct: false,
        voice_channel: false,
        echo: true,
        started_ms: now_ms(),
        expires: Some(Instant::now() + Duration::from_millis(turbo_pancake_protocol::ECHO_MAX_MS)),
        started_by: me.user_id,
        revision: 1,
        recipients: Vec::new(),
        participants: HashMap::new(),
        invitation_deadline: None,
        started_at: Instant::now(),
        answered_at: None,
    });
    let result = book.join(&state, &me, id);
    if result.is_err() {
        book.calls.remove(&id);
    }
    result
}

/// `PUT /v1/calls/{id}/state`: the caller's voice state (2.x phase 3).
pub async fn voice_state(
    State(state): State<AppState>,
    Db(_pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
    Proto(req): Proto<v1::CallVoiceState>,
) -> ApiResult<Proto<v1::Empty>> {
    let (id, lease) = (parse_id(&id)?, parse_id(&req.participation_id)?);
    if !state.limiters.message_writes.check(&me.user_id) {
        return Err(ApiError::rate_limited());
    }
    let voice = Voice {
        muted: req.muted,
        deafened: req.deafened,
        sharing: req.sharing,
        camera: req.camera,
    };
    state
        .calls
        .lock()
        .await
        .set_voice(&state, &me, id, lease, voice)?;
    Ok(Proto(v1::Empty {}))
}

pub async fn join(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Proto<v1::CallParticipation>> {
    let id = parse_id(&id)?;
    let mut book = state.calls.lock().await;
    let conv = book
        .calls
        .get(&id)
        .ok_or_else(ApiError::not_found)?
        .conversation;
    let (_, members) = access(&pool, &me, conv).await?;
    book.calls.get_mut(&id).unwrap().recipients = members;
    book.join(&state, &me, id)
}

pub async fn leave(
    State(state): State<AppState>,
    Db(_pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
    Proto(req): Proto<v1::LeaveCallRequest>,
) -> ApiResult<Proto<v1::Empty>> {
    let (id, lease) = (parse_id(&id)?, parse_id(&req.participation_id)?);
    let mut book = state.calls.lock().await;
    if book
        .calls
        .get(&id)
        .and_then(|c| c.participants.get(&me.user_id))
        .is_some_and(|p| p.session == me.session_id && p.lease == lease)
    {
        book.remove(&state, id, me.user_id, "left");
    }
    Ok(Proto(v1::Empty {}))
}

pub async fn decline(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Proto<v1::Empty>> {
    let id = parse_id(&id)?;
    let mut book = state.calls.lock().await;
    if let Some(call) = book.calls.get(&id) {
        access(&pool, &me, call.conversation).await?;
        if !call.direct || call.started_by == me.user_id || call.invitation_deadline.is_none() {
            return Err(ApiError::forbidden(
                "only an invited direct-call recipient can decline",
            ));
        }
        book.end(&state, id, "declined");
    }
    Ok(Proto(v1::Empty {}))
}

pub async fn list(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
) -> ApiResult<Proto<v1::CallList>> {
    let book = state.calls.lock().await;
    let conversations: Vec<Uuid> = sqlx::query_scalar(
        "SELECT conversation_id FROM conversation_members WHERE user_id = $1 AND left_at IS NULL",
    )
    .bind(me.user_id)
    .fetch_all(&pool)
    .await?;
    Ok(Proto(v1::CallList {
        calls: book
            .calls
            .values()
            .filter(|c| conversations.contains(&c.conversation))
            .map(|c| c.snapshot(""))
            .collect(),
    }))
}

/// Starts the durable call log (one task writes the events in order). Call once, before
/// the server accepts requests and after [`recover`].
pub async fn start_log(state: &AppState) {
    let Some(pool) = state.db.clone() else {
        return;
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<LogEvent>();
    state.calls.lock().await.log = Some(tx);
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if let Err(e) = write_log(&pool, &event).await {
                tracing::warn!(error = %e, "call log not written");
            }
        }
    });
}

async fn write_log(pool: &sqlx::PgPool, event: &LogEvent) -> sqlx::Result<()> {
    match event {
        LogEvent::Started {
            id,
            conversation,
            by,
            voice_channel,
        } => {
            sqlx::query(
                "INSERT INTO calls (id, conversation_id, started_by, voice_channel, alive_at)
                 VALUES ($1, $2, $3, $4, now()) ON CONFLICT (id) DO NOTHING",
            )
            .bind(id)
            .bind(conversation)
            .bind(by)
            .bind(voice_channel)
            .execute(pool)
            .await?;
        }
        LogEvent::Joined(call, user) => {
            sqlx::query(
                "INSERT INTO call_participants (call_id, user_id)
                 SELECT $1, $2 WHERE EXISTS (SELECT 1 FROM calls WHERE id = $1)",
            )
            .bind(call)
            .bind(user)
            .execute(pool)
            .await?;
        }
        LogEvent::Left(call, user) => {
            sqlx::query(
                "UPDATE call_participants SET left_at = now()
                  WHERE call_id = $1 AND user_id = $2 AND left_at IS NULL",
            )
            .bind(call)
            .bind(user)
            .execute(pool)
            .await?;
        }
        LogEvent::Answered(call) => {
            sqlx::query(
                "UPDATE calls SET answered_at = now() WHERE id = $1 AND answered_at IS NULL",
            )
            .bind(call)
            .execute(pool)
            .await?;
        }
        LogEvent::Ended(call, reason) => {
            let reason: String = reason.chars().take(32).collect();
            sqlx::query(
                "UPDATE calls SET ended_at = now(), alive_at = now(), end_reason = $2
                  WHERE id = $1 AND ended_at IS NULL",
            )
            .bind(call)
            .bind(reason)
            .execute(pool)
            .await?;
            sqlx::query(
                "UPDATE call_participants SET left_at = now() WHERE call_id = $1 AND left_at IS NULL",
            )
            .bind(call)
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

/// After a restart: calls the log still has open were cut by it. They end where they
/// were last known alive, and get their history line like any other call.
pub async fn recover(state: &AppState) -> sqlx::Result<usize> {
    use crate::chat::Service;
    let Some(pool) = state.db.clone() else {
        return Ok(0);
    };
    type Row = (
        Uuid,
        Uuid,
        Uuid,
        bool,
        time::OffsetDateTime,
        Option<time::OffsetDateTime>,
        Option<time::OffsetDateTime>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "UPDATE calls SET ended_at = coalesce(alive_at, started_at), end_reason = 'restart'
          WHERE ended_at IS NULL
          RETURNING id, conversation_id, started_by, voice_channel, started_at, answered_at,
                    alive_at",
    )
    .fetch_all(&pool)
    .await?;
    for (id, conversation, author, voice_channel, started, answered, alive) in &rows {
        sqlx::query(
            "UPDATE call_participants SET left_at = coalesce($2, joined_at)
              WHERE call_id = $1 AND left_at IS NULL",
        )
        .bind(id)
        .bind(alive)
        .execute(&pool)
        .await?;
        let end = alive.unwrap_or(*started);
        let line = match (voice_channel, answered) {
            (true, _) => Service::CallEnded {
                duration_ms: (end - *started).whole_milliseconds().max(0) as i64,
            },
            (false, Some(answered)) => Service::CallEnded {
                duration_ms: (end - *answered).whole_milliseconds().max(0) as i64,
            },
            (false, None) => Service::CallMissed,
        };
        crate::chat::post_service(state, &pool, *conversation, *author, line).await?;
    }
    Ok(rows.len())
}

pub fn supervise(state: AppState) {
    tokio::spawn(async move {
        let mut stop = state.shutdown.clone();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut last_alive = Instant::now();
        loop {
            tokio::select! { _ = stop.wait_for(|v| *v) => break, _ = tick.tick() => {} }
            // The log learns about once a minute that open calls are still alive.
            if last_alive.elapsed() >= Duration::from_secs(60) {
                last_alive = Instant::now();
                if let Some(pool) = &state.db {
                    let _ = sqlx::query("UPDATE calls SET alive_at = now() WHERE ended_at IS NULL")
                        .execute(pool)
                        .await;
                }
            }
            let mut book = state.calls.lock().await;
            let sessions: Vec<_> = book
                .calls
                .values()
                .flat_map(|c| c.participants.values().map(|p| p.session))
                .collect();
            let valid: Vec<Uuid> = if let Some(pool) = &state.db {
                match sqlx::query_scalar("SELECT s.id FROM sessions s JOIN users u ON u.id = s.user_id
                    WHERE s.id = ANY($1) AND s.revoked_at IS NULL AND s.expires_at > now() AND u.status = 'active'")
                    .bind(&sessions).fetch_all(pool).await { Ok(v) => v, Err(_) => continue }
            } else {
                Vec::new()
            };
            let now = Instant::now();
            let expired: Vec<_> = book
                .calls
                .values()
                .filter(|c| {
                    c.invitation_deadline.is_some_and(|d| d <= now)
                        || c.expires.is_some_and(|d| d <= now)
                })
                .map(|c| c.id)
                .collect();
            for id in expired {
                book.end(&state, id, "timeout");
            }
            let expired: Vec<_> = book
                .calls
                .values()
                .flat_map(|c| {
                    c.participants.iter().filter_map(|(u, p)| {
                        if !valid.contains(&p.session) {
                            Some((c.id, *u, "revoked"))
                        } else if p.deadline.is_some_and(|d| d <= now) {
                            Some((c.id, *u, "timeout"))
                        } else {
                            None
                        }
                    })
                })
                .collect();
            for (id, user, why) in expired {
                book.remove(&state, id, user, why);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Service;

    #[test]
    fn echo_rooms_match_the_sfu() {
        let room = echo_room(Uuid::new_v4());
        assert!(room.starts_with(turbo_pancake_media_sfu::ECHO_ROOM_PREFIX));
        assert!(room.starts_with("call_"), "authorized like a call room");
        turbo_pancake_protocol::validate_room_id(&room).unwrap();
        assert_eq!(
            turbo_pancake_media_sfu::ECHO_DELAY.as_millis() as u64,
            turbo_pancake_protocol::ECHO_DELAY_MS
        );
    }

    fn call(direct: bool, answered: Option<Duration>) -> (Call, Instant) {
        let start = Instant::now();
        let id = Uuid::new_v4();
        let call = Call {
            id,
            conversation: Uuid::new_v4(),
            room: room(id),
            direct,
            voice_channel: false,
            echo: false,
            started_ms: 0,
            expires: None,
            started_by: Uuid::new_v4(),
            revision: 1,
            recipients: Vec::new(),
            participants: HashMap::new(),
            invitation_deadline: None,
            started_at: start,
            answered_at: answered.map(|d| start + d),
        };
        (call, start)
    }

    #[test]
    fn call_outcomes_for_history() {
        let (c, t0) = call(true, None);
        assert_eq!(c.outcome("timeout", t0), Some(Service::CallMissed));
        assert_eq!(c.outcome("left", t0), Some(Service::CallMissed));
        assert_eq!(c.outcome("declined", t0), Some(Service::CallDeclined));
        assert_eq!(c.outcome("blocked", t0), None);
        // Direct: counted from the answer; group: from the start.
        let (c, t0) = call(true, Some(Duration::from_secs(5)));
        assert_eq!(
            c.outcome("left", t0 + Duration::from_secs(65)),
            Some(Service::CallEnded {
                duration_ms: 60_000
            })
        );
        let (c, t0) = call(false, Some(Duration::from_secs(5)));
        assert_eq!(
            c.outcome("left", t0 + Duration::from_secs(65)),
            Some(Service::CallEnded {
                duration_ms: 65_000
            })
        );
        // A group's voice chat is never missed: it lasted from its start.
        let (mut c, t0) = call(false, None);
        c.voice_channel = true;
        assert_eq!(
            c.outcome("left", t0 + Duration::from_secs(42)),
            Some(Service::CallEnded {
                duration_ms: 42_000
            })
        );
        // A connection test leaves nothing behind.
        let (mut c, t0) = call(false, None);
        c.echo = true;
        assert_eq!(c.outcome("timeout", t0), None);
        assert_eq!(crate::chat::call_duration(4_352_000), "1:12:32");
        assert_eq!(crate::chat::call_duration(42_400), "0:42");
    }
}
