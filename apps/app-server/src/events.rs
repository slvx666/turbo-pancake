//! Signed-in connections per user: event fan-out, presence and session revocation
//! (spec §8 presence by live sessions with heartbeat, §11 events; ADR 0013 §8).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use sqlx::PgPool;
use turbo_pancake_protocol::v1;
use uuid::Uuid;
use v1::server_envelope::Body as S;

use crate::signaling::PeerHandle;

struct Conn {
    id: u64,
    session_id: Uuid,
    handle: PeerHandle,
}

#[derive(Default)]
pub struct Registry {
    users: Mutex<HashMap<Uuid, Vec<Conn>>>,
    /// Users who appear offline (2.x phase 5), kept here so presence needs no query.
    invisible: Mutex<std::collections::HashSet<Uuid>>,
    /// Last "typing" event per (user, conversation): at most one per 4 s goes out.
    typing: Mutex<HashMap<(Uuid, Uuid), std::time::Instant>>,
    /// "Now playing" (2.x phase 3): memory only, gone with the user's last connection.
    activity: Mutex<HashMap<Uuid, String>>,
    next: AtomicU64,
}

impl Registry {
    /// Adds a signed-in connection; returns its id and whether the user just came online.
    pub(crate) fn register(&self, user: Uuid, session_id: Uuid, handle: PeerHandle) -> (u64, bool) {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let mut users = self.users.lock().expect("registry lock");
        let conns = users.entry(user).or_default();
        let first = conns.is_empty();
        conns.push(Conn {
            id,
            session_id,
            handle,
        });
        (id, first)
    }

    /// Removes a connection; returns whether the user went offline.
    pub fn unregister(&self, user: Uuid, conn_id: u64) -> bool {
        let mut users = self.users.lock().expect("registry lock");
        let Some(conns) = users.get_mut(&user) else {
            return false;
        };
        conns.retain(|c| c.id != conn_id);
        if conns.is_empty() {
            users.remove(&user);
            self.activity.lock().expect("registry lock").remove(&user);
            true
        } else {
            false
        }
    }

    /// Presence others may see: connected and not invisible.
    pub fn is_online(&self, user: Uuid) -> bool {
        self.is_connected(user)
            && !self
                .invisible
                .lock()
                .expect("registry lock")
                .contains(&user)
    }

    /// Has a live connection (also while invisible).
    pub fn is_connected(&self, user: Uuid) -> bool {
        self.users
            .lock()
            .expect("registry lock")
            .contains_key(&user)
    }

    pub fn set_invisible(&self, user: Uuid, invisible: bool) {
        let mut set = self.invisible.lock().expect("registry lock");
        if invisible {
            set.insert(user);
        } else {
            set.remove(&user);
        }
    }

    pub fn is_invisible(&self, user: Uuid) -> bool {
        self.invisible
            .lock()
            .expect("registry lock")
            .contains(&user)
    }

    /// Sets "now playing" ("" clears it); returns whether it changed.
    pub fn set_activity(&self, user: Uuid, text: &str) -> bool {
        let mut map = self.activity.lock().expect("registry lock");
        if text.is_empty() {
            map.remove(&user).is_some()
        } else if map.get(&user).map(String::as_str) == Some(text) {
            false
        } else {
            map.insert(user, text.to_owned());
            true
        }
    }

    /// "Now playing" as others may see it: only while the user is visibly online.
    pub fn activity(&self, user: Uuid) -> String {
        if !self.is_online(user) {
            return String::new();
        }
        self.activity
            .lock()
            .expect("registry lock")
            .get(&user)
            .cloned()
            .unwrap_or_default()
    }

    /// `u` with its "now playing" filled in (when `u` is shown online).
    pub fn with_activity(&self, mut u: v1::User) -> v1::User {
        if u.online
            && let Ok(id) = Uuid::parse_str(&u.user_id)
        {
            u.activity = self.activity(id);
        }
        u
    }

    /// `true` when a typing event of `user` in `conv` may go out now (rate limit).
    pub fn typing_allowed(&self, user: Uuid, conv: Uuid) -> bool {
        let now = std::time::Instant::now();
        let gap = std::time::Duration::from_millis(turbo_pancake_protocol::TYPING_INTERVAL_MS);
        let mut map = self.typing.lock().expect("registry lock");
        if map.len() > 10_000 {
            map.retain(|_, at| now.duration_since(*at) < gap);
        }
        match map.get(&(user, conv)) {
            Some(at) if now.duration_since(*at) < gap => false,
            _ => {
                map.insert((user, conv), now);
                true
            }
        }
    }

    /// Number of users with at least one live connection.
    pub fn online_users(&self) -> usize {
        self.users.lock().expect("registry lock").len()
    }

    /// Sends an event to every connection of `user` (a slow connection is dropped).
    pub fn send(&self, user: Uuid, body: S) {
        let users = self.users.lock().expect("registry lock");
        for c in users.get(&user).into_iter().flatten() {
            c.handle.send(0, body.clone());
        }
    }

    /// Tells the session's connections it ended and closes them.
    pub fn revoke_session(&self, session_id: Uuid) {
        let users = self.users.lock().expect("registry lock");
        for c in users
            .values()
            .flatten()
            .filter(|c| c.session_id == session_id)
        {
            c.handle.send(
                0,
                S::SessionRevoked(v1::SessionRevoked {
                    session_id: session_id.to_string(),
                }),
            );
            c.handle.close();
        }
    }

    /// Revokes every connection of `user` except those of `keep`.
    pub fn revoke_user(&self, user: Uuid, keep: Option<Uuid>) {
        let sessions: Vec<Uuid> = {
            let users = self.users.lock().expect("registry lock");
            users
                .get(&user)
                .into_iter()
                .flatten()
                .map(|c| c.session_id)
                .filter(|s| Some(*s) != keep)
                .collect()
        };
        for s in sessions {
            self.revoke_session(s);
        }
    }
}

/// Users who see `user`'s presence: they share a conversation or have added each other
/// as friends (2.x phase 5), and are not in a block with them.
pub async fn contacts(pool: &PgPool, user: Uuid) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar(
        "SELECT DISTINCT other FROM (
             SELECT m2.user_id AS other
               FROM conversation_members m1
               JOIN conversation_members m2 ON m2.conversation_id = m1.conversation_id
              WHERE m1.user_id = $1 AND m2.user_id <> $1
                AND m1.left_at IS NULL AND m2.left_at IS NULL
             UNION
             SELECT f1.friend_id FROM friends f1
               JOIN friends f2 ON f2.user_id = f1.friend_id AND f2.friend_id = $1 AND f2.friend
              WHERE f1.user_id = $1 AND f1.friend) c
          WHERE NOT EXISTS (SELECT 1 FROM blocks b
                             WHERE (b.blocker_user_id = $1 AND b.blocked_user_id = c.other)
                                OR (b.blocker_user_id = c.other AND b.blocked_user_id = $1))",
    )
    .bind(user)
    .fetch_all(pool)
    .await
}

/// `user`'s presence as others see it now (status and "last seen" included).
pub async fn presence_event(
    pool: &PgPool,
    registry: &Registry,
    user: Uuid,
) -> sqlx::Result<Option<v1::PresenceChanged>> {
    let Some(row) = crate::auth::user_by_id(pool, user).await? else {
        return Ok(None);
    };
    Ok(Some(presence_of(
        registry.with_activity(row.to_proto(registry.is_online(user))),
    )))
}

/// The presence event carrying the presence fields of `u` as a viewer sees them.
pub fn presence_of(u: v1::User) -> v1::PresenceChanged {
    v1::PresenceChanged {
        user_id: u.user_id,
        online: u.online,
        presence: u.presence,
        status_text: u.status_text,
        status_expires_at_ms: u.status_expires_at_ms,
        last_seen_at_ms: u.last_seen_at_ms,
        activity: u.activity,
    }
}

/// Announces `user`'s presence to its contacts (and the user's own other devices, which
/// show their own status). Sends the state at the time of sending, so quick
/// online/offline flips that race each other still end in the right state.
pub fn announce_presence(pool: PgPool, registry: std::sync::Arc<Registry>, user: Uuid) {
    tokio::spawn(async move {
        let sent = async {
            let list: Vec<Uuid> = contacts(&pool, user).await?;
            if let Some(event) = presence_event(&pool, &registry, user).await? {
                let body = S::PresenceChanged(event);
                for c in list {
                    registry.send(c, body.clone());
                }
                registry.send(user, body);
            }
            Ok::<(), sqlx::Error>(())
        };
        if let Err(e) = sent.await {
            tracing::warn!(error = %e, "presence fan-out failed");
        }
    });
}

/// Records "last seen" when a visible user connects or goes offline (2.x phase 5).
pub async fn touch_last_seen(pool: &PgPool, registry: &Registry, user: Uuid) {
    if registry.is_invisible(user) {
        return;
    }
    if let Err(e) = sqlx::query("UPDATE users SET last_seen_at = now() WHERE id = $1")
        .bind(user)
        .execute(pool)
        .await
    {
        tracing::warn!(error = %e, "last seen not recorded");
    }
}
