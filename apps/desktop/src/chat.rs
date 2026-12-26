//! Messenger view helpers (UI-free, tested headless): rows for the Slint lists, times in
//! local time, the HTTP base of the server, the compose state of the input line.

use turbo_pancake_messenger_client::{ConversationView, MessageState, MessageView};

/// `ws://host:port/v1/signal` (the `--server` form) → `http://host:port`.
pub fn http_base(server: &str) -> String {
    let s = server.trim().trim_end_matches('/');
    let s = s.strip_suffix("/v1/signal").unwrap_or(s);
    if let Some(rest) = s.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = s.strip_prefix("ws://") {
        format!("http://{rest}")
    } else if s.starts_with("http://") || s.starts_with("https://") {
        s.to_owned()
    } else {
        format!("http://{s}")
    }
}

/// Normalizes a user-entered server address into a WebSocket signaling URL.
/// Accepts `wss://host:port/v1/signal`, `https://host:port`, `ws://...`, `http://...`,
/// `host:port`, or bare `host` (defaults to `wss://...:7878/v1/signal`).
pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Введите адрес сервера".into());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("В адресе сервера не должно быть пробелов".into());
    }
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("wss://") {
        ("wss://", r)
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        ("wss://", r)
    } else if let Some(r) = trimmed.strip_prefix("ws://") {
        ("ws://", r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        ("ws://", r)
    } else if trimmed.contains("://") {
        return Err("Поддерживаются адреса wss://, https://, ws:// или ip:порт".into());
    } else {
        let host = if trimmed.starts_with('[') || trimmed.contains(':') || trimmed.contains('/') {
            trimmed.to_owned()
        } else {
            format!("{trimmed}:7878")
        };
        return Ok(format!(
            "wss://{}/v1/signal",
            host.strip_suffix("/v1/signal").unwrap_or(&host)
        ));
    };
    if rest.is_empty() {
        return Err("Введите адрес сервера".into());
    }
    let base = rest.strip_suffix("/v1/signal").unwrap_or(rest);
    if base.is_empty() {
        return Err("Введите адрес сервера".into());
    }
    Ok(format!("{scheme}{base}/v1/signal"))
}

/// Host and port only (shown on the sign-in screen).
pub fn server_label(http: &str) -> String {
    http.split("://").nth(1).unwrap_or(http).to_owned()
}

/// Number of avatar colours in the UI palette (`Theme.avatar-colors` in theme.slint).
pub const AVATAR_COLORS: u32 = 8;

/// Up to two letters for an avatar: the first letters of the first two words
/// ("Алиса Петрова" → "АП"), else the first letter ("борис" → "Б"); digits count,
/// punctuation such as '@' or '·' does not. "?" when nothing is left.
pub fn initials(name: &str) -> String {
    let words = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let letters: String = words
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    if letters.is_empty() {
        "?".to_owned()
    } else {
        letters
    }
}

/// A stable avatar colour (index into the UI palette) for a user or conversation id:
/// FNV-1a over the id's bytes, so the same person keeps their colour everywhere.
pub fn avatar_index(id: &str) -> i32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in id.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    (h % AVATAR_COLORS) as i32
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConversationRowData {
    pub id: String,
    pub title: String,
    pub username: String,
    pub peer_id: String,
    pub online: bool,
    pub unread: i32,
    pub last_text: String,
    pub can_send: bool,
    pub blocked_by_me: bool,
    pub has_draft: bool,
    pub group: bool,
    pub initials: String,
    pub avatar: i32,
    /// When the last message came: "14:05", "вчера", "12.11" ("" without messages).
    pub last_time: String,
    /// The unsent draft (first line), shown as "Черновик: …".
    pub draft: String,
    /// Unanswered calls to this user since the last read.
    pub missed: i32,
    /// 2.x: "печатает…" ("" = nobody), muted, unread mentions, pinned by this user.
    pub typing: String,
    pub muted: bool,
    pub mentions: i32,
    pub pinned: bool,
}

/// Does the conversation match the sidebar search ("" matches everything)? Case- and
/// "ё"-insensitive, by title and @username.
pub fn matches_search(row: &ConversationRowData, query: &str) -> bool {
    let norm = |s: &str| s.to_lowercase().replace('ё', "е");
    let q = norm(query.trim().trim_start_matches('@'));
    q.is_empty() || norm(&row.title).contains(&q) || norm(&row.username).contains(&q)
}

pub fn conversation_rows(
    list: &[ConversationView],
    utc_offset_s: i32,
    now_ms: i64,
) -> Vec<ConversationRowData> {
    list.iter()
        .map(|c| {
            let group = c.kind == turbo_pancake_protocol::v1::ConversationKind::Group;
            ConversationRowData {
                id: c.id.clone(),
                title: c.title.clone(),
                username: c.peer_username.clone(),
                peer_id: c.peer_user_id.clone(),
                online: c.online,
                unread: c.unread.min(i64::from(i32::MAX)) as i32,
                last_text: c.last_text.clone(),
                can_send: c.can_send,
                blocked_by_me: c.blocked_by_me,
                has_draft: !c.draft.is_empty(),
                group,
                initials: initials(&c.title),
                // A direct conversation takes the peer's colour (the same as in the feed).
                avatar: avatar_index(if group || c.peer_user_id.is_empty() {
                    &c.id
                } else {
                    &c.peer_user_id
                }),
                last_time: if c.last_at_ms > 0 {
                    short_when(c.last_at_ms, utc_offset_s, now_ms)
                } else {
                    String::new()
                },
                draft: c
                    .draft
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .collect(),
                missed: c.missed_calls.min(i64::from(i32::MAX)) as i32,
                typing: typing_text(&c.typing, group),
                muted: c.muted,
                mentions: c.unread_mentions.min(i64::from(i32::MAX)) as i32,
                pinned: c.pinned_at_ms > 0,
            }
        })
        .collect()
}

/// "печатает…" in a direct chat; in a group "Вера печатает…", "Вера и Борис печатают…",
/// "3 человека печатают…". "" when nobody types.
pub fn typing_text(names: &[String], group: bool) -> String {
    match names {
        [] => String::new(),
        [_] if !group => "печатает…".into(),
        [a] => format!("{a} печатает…"),
        [a, b] => format!("{a} и {b} печатают…"),
        more => format!("{} человека печатают…", more.len()),
    }
}

/// "был(а) в сети только что / 5 мин назад / сегодня в 14:05 / вчера в 21:30 /
/// 12 ноября 2026 в 09:00" (the gender is unknown, like the service lines).
pub fn last_seen_text(ms: i64, utc_offset_s: i32, now_ms: i64) -> String {
    let ago = now_ms - ms;
    if ago < 60_000 {
        return "был(а) в сети только что".into();
    }
    if ago < 3_600_000 {
        return format!("был(а) в сети {} мин назад", ago / 60_000);
    }
    format!(
        "был(а) в сети {} в {}",
        day_label(ms, utc_offset_s, now_ms).to_lowercase(),
        clock(ms, utc_offset_s)
    )
}

/// The header line under the name of a direct chat (2.x): "@bob · в сети · в отпуске" /
/// "@bob · не беспокоить" / "@bob · был(а) в сети …". "" keeps the default line (group
/// member count). Typing is shown in the list and above the composer, as in the mockup.
pub fn status_line(c: &ConversationView, online: bool, utc_offset_s: i32, now_ms: i64) -> String {
    let group = c.kind == turbo_pancake_protocol::v1::ConversationKind::Group;
    if group || c.peer_username.is_empty() {
        return String::new();
    }
    let presence = if online {
        if c.peer_presence == turbo_pancake_protocol::v1::UserPresence::Dnd as i32 {
            "не беспокоить".to_owned()
        } else {
            "в сети".to_owned()
        }
    } else if c.peer_last_seen_ms > 0 {
        last_seen_text(c.peer_last_seen_ms, utc_offset_s, now_ms)
    } else {
        "не в сети".to_owned()
    };
    let mut line = format!("@{} · {presence}", c.peer_username);
    if !c.peer_status_text.is_empty() {
        line.push_str(" · ");
        line.push_str(&c.peer_status_text);
    }
    line
}

/// "Борис печатает…" above the composer ("" when nobody types).
pub fn typing_line(c: &ConversationView) -> String {
    match c.typing.as_slice() {
        [] => String::new(),
        names => typing_text(names, true),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MessageRowData {
    pub key: String,
    pub author: String,
    pub time: String,
    pub body: String,
    pub mine: bool,
    pub grouped: bool,
    pub has_reply: bool,
    /// Id of the replied message (the jump target), "" when none.
    pub reply_key: String,
    pub reply_author: String,
    pub reply_text: String,
    pub edited: bool,
    pub deleted: bool,
    pub state: String,
    pub failed: bool,
    pub error: String,
    pub initials: String,
    pub avatar: i32,
    /// "14:05": shown on hover next to grouped lines.
    pub clock: String,
    /// A date separator above this message ("Сегодня", "Вчера", "12 ноября 2026") when it
    /// is the first one of its local day, else "".
    pub day: String,
    pub attachment: Option<turbo_pancake_protocol::v1::Attachment>,
    // ---- Bubble feed (FEATURES_PLAN 2.3) ----
    /// A line written by the server (group event, call): centred, no bubble.
    pub service: bool,
    /// A call line (handset icon; a click calls back).
    pub call_line: bool,
    /// A call to this user nobody answered (shown in the danger colour).
    pub missed: bool,
    /// The next message continues this series (no tail, no avatar under this one).
    pub series_last: bool,
    /// 0 none, 1 sending (clock), 2 sent ✓, 3 delivered ✓✓, 4 read ✓✓ accent, 5 failed.
    pub ticks: i32,
    /// The first message that was unread when the chat was opened ("НОВОЕ" above it).
    pub new_divider: bool,
    /// Only one to three emoji: shown large without a bubble.
    pub emoji_only: bool,
    /// The first http(s) link in the text ("" when none), opened on click.
    pub link: String,
    /// A sticker id from the app's pack ("" = none): drawn as a picture, no bubble.
    pub sticker: String,
    // ---- 2.x ----
    /// (emoji, count, mine, "Борис, Вера").
    pub reactions: Vec<(String, i32, bool, String)>,
    /// "Переслано от Веры" ("" = not a forward).
    pub forwarded: String,
    pub pinned: bool,
    /// Mentions this user (accent edge on the bubble).
    pub mention: bool,
    /// Own messages: "Прочитали: Борис, Вера" ("" = nobody yet or not own).
    pub read_by: String,
    /// Further files of an album (the first is shown).
    pub more_files: i32,
}

/// Messages from one author within this window are shown without a new header.
const GROUP_MS: i64 = 7 * 60 * 1000;

pub fn message_rows(list: &[MessageView], utc_offset_s: i32, now_ms: i64) -> Vec<MessageRowData> {
    message_rows_since(list, utc_offset_s, now_ms, None)
}

/// Two messages belong to one series (one header, one tail).
fn same_series(p: &MessageView, m: &MessageView, utc_offset_s: i32) -> bool {
    m.reply.is_none()
        && p.service.is_none()
        && m.service.is_none()
        && local_day(p.created_at_ms, utc_offset_s) == local_day(m.created_at_ms, utc_offset_s)
        && p.author_id == m.author_id
        && (m.created_at_ms - p.created_at_ms).abs() < GROUP_MS
}

/// Like [`message_rows`]; `read_before`: the user's read position when the chat was
/// opened, so the first newer message from someone else gets the "НОВОЕ" line.
pub fn message_rows_since(
    list: &[MessageView],
    utc_offset_s: i32,
    now_ms: i64,
    read_before: Option<i64>,
) -> Vec<MessageRowData> {
    let mut out: Vec<MessageRowData> = Vec::with_capacity(list.len());
    let first_new = read_before.and_then(|read| {
        list.iter()
            .position(|m| !m.mine && m.server_sequence > read && m.server_sequence > 0)
    });
    for (i, m) in list.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| &list[p]);
        let next = list.get(i + 1);
        let new_day = prev.is_none_or(|p| {
            local_day(p.created_at_ms, utc_offset_s) != local_day(m.created_at_ms, utc_offset_s)
        });
        let new_divider = first_new == Some(i);
        let grouped = !new_divider && prev.is_some_and(|p| same_series(p, m, utc_offset_s));
        let series_last =
            !next.is_some_and(|n| first_new != Some(i + 1) && same_series(m, n, utc_offset_s));
        let ticks = match &m.state {
            _ if m.service.is_some() => 0,
            MessageState::Received => 0,
            MessageState::Pending => 1,
            MessageState::Sent => 2,
            MessageState::Delivered => 3,
            MessageState::Read => 4,
            MessageState::Failed(_) => 5,
        };
        let (service, call_line, missed) = match &m.service {
            Some(e) => (
                true,
                turbo_pancake_messenger_client::lines::is_call(e),
                turbo_pancake_messenger_client::lines::is_missed_call(e, m.mine),
            ),
            None => (false, false, false),
        };
        let (state, failed, error) = match &m.state {
            MessageState::Received => (String::new(), false, String::new()),
            MessageState::Pending => ("отправляется…".to_owned(), false, String::new()),
            MessageState::Failed(e) => (String::new(), true, e.clone()),
            MessageState::Sent => ("отправлено".to_owned(), false, String::new()),
            MessageState::Delivered => ("доставлено".to_owned(), false, String::new()),
            MessageState::Read => ("прочитано".to_owned(), false, String::new()),
        };
        // Only the newest own message carries its delivery state (like a read marker);
        // pending and failed ones always show theirs.
        let state = if matches!(
            m.state,
            MessageState::Sent | MessageState::Delivered | MessageState::Read
        ) && list[i + 1..]
            .iter()
            .any(|n| n.mine && n.server_sequence > 0)
        {
            String::new()
        } else {
            state
        };
        let (has_reply, reply_author, reply_text) = match &m.reply {
            Some(r) => (
                true,
                if r.author_name.is_empty() {
                    "…".to_owned()
                } else {
                    r.author_name.clone()
                },
                if r.deleted {
                    "сообщение удалено".to_owned()
                } else if r.text.is_empty() {
                    "сообщение недоступно".to_owned()
                } else {
                    r.text.clone()
                },
            ),
            None => (false, String::new(), String::new()),
        };
        out.push(MessageRowData {
            key: m.key.clone(),
            reply_key: m
                .reply
                .as_ref()
                .map(|r| r.message_id.clone())
                .unwrap_or_default(),
            author: m.author_name.clone(),
            time: format_time(m.created_at_ms, utc_offset_s, now_ms),
            body: m.body.clone(),
            mine: m.mine,
            grouped,
            has_reply,
            reply_author,
            reply_text,
            edited: m.edited,
            deleted: m.deleted,
            state: if m.state == MessageState::Pending {
                "отправляется".to_owned()
            } else {
                state
            },
            failed,
            error,
            initials: initials(&m.author_name),
            avatar: avatar_index(&m.author_id),
            clock: clock(m.created_at_ms, utc_offset_s),
            day: if new_day {
                day_label(m.created_at_ms, utc_offset_s, now_ms)
            } else {
                String::new()
            },
            attachment: m.attachment.clone(),
            service,
            call_line,
            missed,
            series_last,
            ticks,
            new_divider,
            emoji_only: !service
                && !m.deleted
                && m.sticker.is_empty()
                && m.attachment.is_none()
                && emoji_only(&m.body),
            sticker: if m.deleted {
                String::new()
            } else {
                m.sticker.clone()
            },
            link: if service || m.deleted || !m.sticker.is_empty() {
                String::new()
            } else {
                first_link(&m.body)
            },
            reactions: m
                .reactions
                .iter()
                .map(|r| {
                    (
                        r.emoji.clone(),
                        r.count.min(i32::MAX as usize) as i32,
                        r.mine,
                        r.names.join(", "),
                    )
                })
                .collect(),
            forwarded: m
                .forwarded_from
                .as_ref()
                .map(|f| format!("Переслано от: {}", f.display_name))
                .unwrap_or_default(),
            pinned: m.pinned,
            mention: m.mentions_me,
            read_by: if m.read_by.is_empty() {
                String::new()
            } else {
                format!("Прочитали: {}", m.read_by.join(", "))
            },
            more_files: m.attachments.len().saturating_sub(1).min(9) as i32,
        });
    }
    out
}

/// One to three emoji and nothing else (whitespace allowed between them).
/// A member of the right panel's list (FEATURES_PLAN 2.1).
#[derive(Clone, Debug, PartialEq)]
pub struct PanelMember {
    pub user_id: String,
    pub name: String,
    pub online: bool,
    pub in_voice: bool,
}

/// The right panel's order: in voice, then online, then the rest, each by name; the
/// first member of each block carries its title ("В ГОЛОСЕ — 2"), the others "".
pub fn panel_members(mut list: Vec<PanelMember>) -> Vec<(PanelMember, String)> {
    let rank = |m: &PanelMember| {
        if m.in_voice {
            0
        } else if m.online {
            1
        } else {
            2
        }
    };
    list.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let count = |r| list.iter().filter(|m| rank(m) == r).count();
    let counts = [count(0), count(1), count(2)];
    let mut last = None;
    list.iter()
        .map(|m| {
            let r = rank(m);
            let header = if last == Some(r) {
                String::new()
            } else {
                let title = ["В ГОЛОСЕ", "В СЕТИ", "НЕ В СЕТИ"][r];
                format!("{title} — {}", counts[r])
            };
            last = Some(r);
            (m.clone(), header)
        })
        .collect()
}

/// The default name of a new group from its members' names, like Discord:
/// "Борис, Вера, Глеб" (more than three: "Борис, Вера, Глеб и ещё 2").
pub fn default_group_title(names: &[String]) -> String {
    let names: Vec<&str> = names
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .collect();
    match names.len() {
        0 => "Новая группа".to_owned(),
        1..=3 => names.join(", "),
        n => format!("{} и ещё {}", names[..3].join(", "), n - 3),
    }
}

/// The conversation `delta` steps away from `current` in a list of `len` (wraps around;
/// none open: the first or the last one).
pub fn step_index(len: usize, current: Option<usize>, delta: i32) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let len = len as i64;
    let next = match current {
        Some(i) => (i as i64 + i64::from(delta)).rem_euclid(len),
        None if delta >= 0 => 0,
        None => len - 1,
    };
    Some(next as usize)
}

pub fn emoji_only(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let mut count = 0;
    let mut joined = false;
    for c in t.chars() {
        let u = c as u32;
        match u {
            // Zero-width joiner: the next pictograph is part of the same emoji.
            0x200D => joined = true,
            // Variation selector, skin tones, keycap, tags: modifiers of the previous one.
            0xFE0F | 0x1F3FB..=0x1F3FF | 0x20E3 | 0xE0020..=0xE007F => {}
            _ if c.is_whitespace() => {}
            0x1F000..=0x1FAFF
            | 0x2600..=0x27BF
            | 0x2B00..=0x2BFF
            | 0x2300..=0x23FF
            | 0x3030
            | 0x303D
            | 0x2190..=0x21FF
            | 0x00A9
            | 0x00AE
            | 0x2122
            | 0x2934
            | 0x2935 => {
                if !std::mem::take(&mut joined) {
                    count += 1;
                }
            }
            _ => return false,
        }
    }
    (1..=3).contains(&count)
}

/// The first `http://` or `https://` link in `text`, without trailing punctuation.
pub fn first_link(text: &str) -> String {
    let Some(start) = text.find("https://").or_else(|| text.find("http://")) else {
        return String::new();
    };
    let rest = &text[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '«' | '»'))
        .unwrap_or(rest.len());
    let link = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'']);
    if link.len() > "https://".len() && link.len() <= 2048 {
        link.to_owned()
    } else {
        String::new()
    }
}

fn local_day(ms: i64, utc_offset_s: i32) -> i64 {
    (ms.div_euclid(1000) + i64::from(utc_offset_s)).div_euclid(86_400)
}

/// "14:05" in local time.
pub fn clock(ms: i64, utc_offset_s: i32) -> String {
    let tod = (ms.div_euclid(1000) + i64::from(utc_offset_s)).rem_euclid(86_400);
    format!("{:02}:{:02}", tod / 3600, (tod % 3600) / 60)
}

const MONTHS_GENITIVE: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

/// A date separator: "Сегодня", "Вчера" or "12 ноября 2026" (local days).
pub fn day_label(ms: i64, utc_offset_s: i32, now_ms: i64) -> String {
    let (day, today) = (local_day(ms, utc_offset_s), local_day(now_ms, utc_offset_s));
    match today - day {
        0 => "Сегодня".to_owned(),
        1 => "Вчера".to_owned(),
        _ => {
            let (y, m, d) = civil_from_days(day);
            format!("{d} {} {y}", MONTHS_GENITIVE[(m - 1) as usize])
        }
    }
}

/// Last activity in the conversation list: "14:05" today, "вчера", else "12.11"
/// ("12.11.25" in another year).
pub fn short_when(ms: i64, utc_offset_s: i32, now_ms: i64) -> String {
    let (day, today) = (local_day(ms, utc_offset_s), local_day(now_ms, utc_offset_s));
    match today - day {
        0 => clock(ms, utc_offset_s),
        1 => "вчера".to_owned(),
        _ => {
            let (y, m, d) = civil_from_days(day);
            let (ny, _, _) = civil_from_days(today);
            if y == ny {
                format!("{d:02}.{m:02}")
            } else {
                format!("{d:02}.{m:02}.{:02}", y.rem_euclid(100))
            }
        }
    }
}

/// "сегодня в 14:05", "вчера в 09:30" or "03.11.2026 22:17" in local time.
pub fn format_time(ms: i64, utc_offset_s: i32, now_ms: i64) -> String {
    let local = |t: i64| t.div_euclid(1000) + i64::from(utc_offset_s);
    let (secs, now) = (local(ms), local(now_ms));
    let (day, today) = (secs.div_euclid(86_400), now.div_euclid(86_400));
    let tod = secs.rem_euclid(86_400);
    let hm = format!("{:02}:{:02}", tod / 3600, (tod % 3600) / 60);
    match today - day {
        0 => format!("сегодня в {hm}"),
        1 => format!("вчера в {hm}"),
        _ => {
            let (y, m, d) = civil_from_days(day);
            format!("{d:02}.{m:02}.{y} {hm}")
        }
    }
}

/// Days since 1970-01-01 → (year, month, day) (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// What the input line does on Enter.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Compose {
    #[default]
    New,
    Reply {
        message_id: String,
        label: String,
    },
    Edit {
        message_id: String,
    },
}

impl Compose {
    pub fn mode(&self) -> &'static str {
        match self {
            Compose::New => "",
            Compose::Reply { .. } => "reply",
            Compose::Edit { .. } => "edit",
        }
    }

    pub fn label(&self) -> String {
        match self {
            Compose::New => String::new(),
            Compose::Reply { label, .. } => label.clone(),
            Compose::Edit { .. } => "Изменение сообщения (Enter — сохранить)".to_owned(),
        }
    }

    pub fn reply_to(&self) -> &str {
        match self {
            Compose::Reply { message_id, .. } => message_id,
            _ => "",
        }
    }
}

/// What the server can do, in words (Settings → About).
pub fn features_text(features: &[String]) -> String {
    let has = |f: &str| features.iter().any(|x| x == f);
    let mut can = Vec::new();
    if has("attachments") {
        can.push("файлы и фото");
    }
    if has("call_history") {
        can.push("история звонков");
    }
    if has("leave_group") {
        can.push("выход из групп");
    }
    if has("clear_history") {
        can.push("очистка истории");
    }
    if has("reactions") {
        can.push("реакции и закрепы");
    }
    if has("search") {
        can.push("поиск");
    }
    if has("albums") {
        can.push("альбомы и голосовые");
    }
    if has("avatars") {
        can.push("аватарки и статусы");
    }
    if has("friends") {
        can.push("друзья");
    }
    if can.is_empty() {
        "Старый сервер: новые возможности появятся после его обновления.".to_owned()
    } else {
        format!("Поддерживает: {}.", can.join(", "))
    }
}

/// Russian text for client errors coming from the server or the network.
pub fn error_text(e: &str) -> String {
    match e {
        "wrong username or password" => "Неверное имя пользователя или пароль".into(),
        "username is taken" => "Это имя пользователя уже занято".into(),
        "not found" | "no such user" => "Пользователь не найден".into(),
        "you cannot message this user" => "Вы не можете писать этому пользователю".into(),
        "you cannot call this user" => "Вы не можете позвонить этому пользователю".into(),
        "user is busy" => "Собеседник занят другим звонком".into(),
        "only the group creator can manage it" => "Только создатель может изменять группу".into(),
        "only groups can be managed" => "Это действие доступно только в группе".into(),
        "service messages cannot be changed" => "Служебные сообщения нельзя изменить".into(),
        "current password is wrong" => "Текущий пароль неверный".into(),
        "group is full (100 members)" => "В группе уже 100 участников".into(),
        "cannot remove the group creator" => "Создателя группы удалить нельзя".into(),
        e if e.starts_with("group title must be") => {
            "Название группы: 1–100 печатных символов".into()
        }
        "too many requests, try again later" => "Слишком много попыток, подождите".into(),
        "session ended, sign in again" => "Сессия завершена, войдите снова".into(),
        "this session was ended on another device" => {
            "Сессия завершена на другом устройстве".into()
        }
        "messenger is not enabled" => "На сервере не включены переписки".into(),
        e if e.contains("server certificate is not trusted") => {
            "Сертификат сервера не доверенный: проверьте файл --server-ca".into()
        }
        e if e.starts_with("server unreachable") => "Сервер недоступен".into(),
        e if e.starts_with("username must be") => {
            "Имя: 3–32 символа, латиница, цифры и _, начинается с буквы".into()
        }
        e if e.starts_with("password must be") => "Пароль: от 8 до 128 символов".into(),
        e if e.starts_with("message must be") => {
            "Сообщение пустое или длиннее 4000 символов".into()
        }
        e if e.starts_with("display name") => "Отображаемое имя: 1–64 символа".into(),
        e if e.starts_with("file transfer failed:") => {
            "Не удалось передать файл. Проверьте соединение и попробуйте снова.".into()
        }
        "attachment storage is not configured" => "На сервере не включены файлы".into(),
        "attachment storage quota is full" => "На сервере закончилось место для файлов".into(),
        "attachment exceeds the size limit" | "file exceeds the 25 MiB limit" => {
            "Файл больше 25 МиБ".into()
        }
        "upload cancelled" => "Отправка файла отменена".into(),
        e => e.to_owned(),
    }
}

/// Russian text for client errors with extra context about the configured server.
pub fn error_text_for_server(e: &str, http: &str) -> String {
    if e.starts_with("server unreachable") {
        let label = server_label(http);
        if http.contains("127.0.0.1") || http.contains("localhost") {
            return format!(
                "Сервер недоступен ({label}). В публичной сборке с GitHub адрес сервера не встроен — нажмите «Настроить сервер» ниже и укажите адрес сервера и файл ca.pem."
            );
        }
        return format!("Сервер недоступен ({label}). Проверьте адрес, порт 7878 и интернет.");
    }
    if e.contains("server certificate is not trusted") {
        return "Сертификат сервера не доверенный. Нажмите «Настроить сервер» ниже и выберите файл ca.pem от владельца сервера.".into();
    }
    error_text(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_panel_members_are_grouped_and_titled() {
        let m = |name: &str, online, in_voice| PanelMember {
            user_id: name.to_lowercase(),
            name: name.into(),
            online,
            in_voice,
        };
        let rows = panel_members(vec![
            m("Вера", true, false),
            m("Глеб", false, false),
            m("борис", true, true),
            m("Алиса", true, true),
            m("Дина", false, false),
        ]);
        let names: Vec<(&str, &str)> = rows
            .iter()
            .map(|(m, h)| (m.name.as_str(), h.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("Алиса", "В ГОЛОСЕ — 2"),
                ("борис", ""),
                ("Вера", "В СЕТИ — 1"),
                ("Глеб", "НЕ В СЕТИ — 2"),
                ("Дина", ""),
            ]
        );
        assert!(panel_members(Vec::new()).is_empty());
    }

    #[test]
    fn group_titles_and_conversation_steps() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(default_group_title(&n(&["Борис", "Вера"])), "Борис, Вера");
        assert_eq!(
            default_group_title(&n(&["Борис", "Вера", "Глеб", "Дина", "Ева"])),
            "Борис, Вера, Глеб и ещё 2"
        );
        assert_eq!(default_group_title(&n(&[" "])), "Новая группа");
        assert_eq!(step_index(3, Some(2), 1), Some(0));
        assert_eq!(step_index(3, Some(0), -1), Some(2));
        assert_eq!(step_index(3, None, 1), Some(0));
        assert_eq!(step_index(3, None, -1), Some(2));
        assert_eq!(step_index(0, None, 1), None);
    }
    use turbo_pancake_messenger_client::ReplyView;

    #[test]
    fn server_urls() {
        assert_eq!(
            http_base("ws://127.0.0.1:7878/v1/signal"),
            "http://127.0.0.1:7878"
        );
        assert_eq!(
            http_base("wss://example.test/v1/signal/"),
            "https://example.test"
        );
        assert_eq!(http_base("127.0.0.1:7878"), "http://127.0.0.1:7878");
        assert_eq!(server_label("http://127.0.0.1:7878"), "127.0.0.1:7878");
    }

    #[test]
    fn local_times() {
        // 2026-11-04 12:00:00 UTC, Moscow (+3).
        let now = 1_793_793_600_000;
        assert_eq!(format_time(now, 3 * 3600, now), "сегодня в 15:00");
        assert_eq!(
            format_time(now - 86_400_000, 3 * 3600, now),
            "вчера в 15:00"
        );
        assert_eq!(
            format_time(now - 3 * 86_400_000, 0, now),
            "01.11.2026 12:00"
        );
    }

    #[test]
    fn avatars() {
        assert_eq!(initials("Алиса Петрова"), "АП");
        assert_eq!(initials("борис"), "Б");
        assert_eq!(initials("  @ivan_k "), "IK");
        assert_eq!(initials("Команда проекта · 2026"), "КП");
        assert_eq!(initials("…"), "?");
        assert_eq!(initials(""), "?");
        let a = avatar_index("user-1");
        assert_eq!(a, avatar_index("user-1"), "stable");
        assert!((0..AVATAR_COLORS as i32).contains(&a));
        let spread: std::collections::HashSet<i32> =
            (0..64).map(|i| avatar_index(&format!("u{i}"))).collect();
        assert!(spread.len() > 4, "ids spread over the palette");
    }

    #[test]
    fn day_labels() {
        // 2026-11-04 12:00:00 UTC.
        let now = 1_793_793_600_000;
        assert_eq!(day_label(now, 3 * 3600, now), "Сегодня");
        assert_eq!(day_label(now - 86_400_000, 0, now), "Вчера");
        assert_eq!(day_label(now - 3 * 86_400_000, 0, now), "1 ноября 2026");
        assert_eq!(clock(now, 3 * 3600), "15:00");
        assert_eq!(short_when(now, 0, now), "12:00");
        assert_eq!(short_when(now - 86_400_000, 0, now), "вчера");
        assert_eq!(short_when(now - 3 * 86_400_000, 0, now), "01.11");
        assert_eq!(short_when(now - 400 * 86_400_000, 0, now), "30.09.25");
    }

    #[test]
    fn day_separators_break_groups() {
        // 23:58 and 00:01 local (UTC here): same author, 3 minutes apart.
        let midnight = 1_793_750_400_000; // 2026-11-04 00:00 UTC
        let list = vec![
            msg("a", "bob", midnight - 120_000, MessageState::Received),
            msg("b", "bob", midnight + 60_000, MessageState::Received),
            msg("c", "bob", midnight + 120_000, MessageState::Received),
        ];
        let rows = message_rows(&list, 0, midnight + 3_600_000);
        assert_eq!(rows[0].day, "Вчера");
        assert_eq!(rows[1].day, "Сегодня");
        assert!(!rows[1].grouped, "a new day starts a new header");
        assert_eq!(rows[2].day, "");
        assert!(rows[2].grouped);
        assert_eq!(rows[2].clock, "00:02");
        assert_eq!(rows[0].initials, "B");
        assert_eq!(rows[0].avatar, avatar_index("bob"));
    }

    fn msg(key: &str, author: &str, at: i64, state: MessageState) -> MessageView {
        MessageView {
            key: key.into(),
            message_id: key.into(),
            author_id: author.into(),
            author_name: author.to_uppercase(),
            mine: author == "me",
            body: key.into(),
            reply: None,
            created_at_ms: at,
            edited: false,
            deleted: false,
            state,
            server_sequence: 1,
            pending_nonce: String::new(),
            attachment: None,
            service: None,
            sticker: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn bubble_series_ticks_new_line_and_service_rows() {
        let mut list = vec![
            msg("a", "bob", 0, MessageState::Received),
            msg("b", "bob", 60_000, MessageState::Received),
            msg("c", "bob", 90_000, MessageState::Received),
            msg("d", "me", 120_000, MessageState::Read),
            msg("e", "me", 130_000, MessageState::Pending),
            msg("f", "bob", 140_000, MessageState::Received),
        ];
        for (i, m) in list.iter_mut().enumerate() {
            m.server_sequence = i as i64 + 1;
        }
        list[5].service = Some(turbo_pancake_protocol::v1::ServiceEvent {
            code: turbo_pancake_protocol::v1::ServiceCode::CallMissed as i32,
            ..Default::default()
        });
        // Read up to "b" when opened: "c" is the first new one and starts a series.
        let rows = message_rows_since(&list, 0, 0, Some(2));
        assert!(!rows[0].grouped && !rows[0].series_last);
        assert!(
            rows[1].grouped && rows[1].series_last,
            "the new line breaks the series"
        );
        assert!(rows[2].new_divider && !rows[2].grouped && rows[2].series_last);
        assert_eq!(rows.iter().filter(|r| r.new_divider).count(), 1);
        assert_eq!((rows[3].ticks, rows[4].ticks), (4, 1));
        assert!(!rows[3].series_last && rows[4].series_last);
        assert!(rows[5].service && rows[5].call_line && rows[5].missed);
        assert_eq!(rows[5].ticks, 0);
        assert!(!rows[5].grouped, "service lines stand alone");
        assert!(message_rows(&list, 0, 0).iter().all(|r| !r.new_divider));
    }

    #[test]
    fn typing_status_and_extras_of_2x() {
        let names = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(typing_text(&[], false), "");
        assert_eq!(typing_text(&names(&["Вера"]), false), "печатает…");
        assert_eq!(typing_text(&names(&["Вера"]), true), "Вера печатает…");
        assert_eq!(
            typing_text(&names(&["Вера", "Борис"]), true),
            "Вера и Борис печатают…"
        );
        assert_eq!(
            typing_text(&names(&["a", "b", "c"]), true),
            "3 человека печатают…"
        );
        let now = 86_400_000 * 20_000 + 12 * 3_600_000;
        assert_eq!(
            last_seen_text(now - 30_000, 0, now),
            "был(а) в сети только что"
        );
        assert_eq!(
            last_seen_text(now - 5 * 60_000, 0, now),
            "был(а) в сети 5 мин назад"
        );
        assert_eq!(
            last_seen_text(now - 2 * 3_600_000, 0, now),
            "был(а) в сети сегодня в 10:00"
        );
        assert_eq!(
            last_seen_text(now - 24 * 3_600_000, 0, now),
            "был(а) в сети вчера в 12:00"
        );
        let mut c = ConversationView {
            peer_username: "bob".into(),
            ..Default::default()
        };
        assert_eq!(status_line(&c, true, 0, now), "@bob · в сети");
        c.peer_presence = turbo_pancake_protocol::v1::UserPresence::Dnd as i32;
        c.peer_status_text = "в отпуске".into();
        assert_eq!(
            status_line(&c, true, 0, now),
            "@bob · не беспокоить · в отпуске"
        );
        c.peer_last_seen_ms = now - 120_000;
        assert_eq!(
            status_line(&c, false, 0, now),
            "@bob · был(а) в сети 2 мин назад · в отпуске"
        );
        c.typing = names(&["Борис"]);
        assert!(
            status_line(&c, true, 0, now).starts_with("@bob"),
            "typing is not in the header"
        );
        assert_eq!(typing_line(&c), "Борис печатает…");

        let mut m = msg("a", "me", 0, MessageState::Read);
        m.reactions = vec![turbo_pancake_messenger_client::ReactionView {
            emoji: "👍".into(),
            count: 2,
            mine: true,
            names: names(&["Я", "Борис"]),
        }];
        m.forwarded_from = Some(turbo_pancake_protocol::v1::ForwardInfo {
            user_id: "v".into(),
            display_name: "Вера".into(),
        });
        m.pinned = true;
        m.read_by = names(&["Борис", "Вера"]);
        m.attachments = vec![Default::default(), Default::default(), Default::default()];
        let row = &message_rows(&[m], 0, 0)[0];
        assert_eq!(
            row.reactions,
            vec![("👍".into(), 2, true, "Я, Борис".into())]
        );
        assert_eq!(row.forwarded, "Переслано от: Вера");
        assert!(row.pinned);
        assert_eq!(row.read_by, "Прочитали: Борис, Вера");
        assert_eq!(row.more_files, 2);
    }

    #[test]
    fn big_emoji_and_links() {
        for yes in ["👍", "😂😂", " 🔥 ❤️ 🎉 ", "👨‍👩‍👧", "👍🏽"] {
            assert!(emoji_only(yes), "{yes}");
        }
        for no in ["", "ок 👍", "👍👍👍👍", "1", "hi"] {
            assert!(!emoji_only(no), "{no}");
        }
        assert_eq!(
            first_link("смотри https://example.com/a?b=1, круто"),
            "https://example.com/a?b=1"
        );
        assert_eq!(first_link("(http://x.test/path)."), "http://x.test/path");
        assert_eq!(first_link("нет ссылки https://"), "");
        assert_eq!(first_link("просто текст"), "");
    }

    #[test]
    fn grouping_and_states() {
        let mut list = vec![
            msg("a", "bob", 0, MessageState::Received),
            msg("b", "bob", 60_000, MessageState::Received),
            msg("c", "me", 120_000, MessageState::Read),
            msg("d", "me", 180_000, MessageState::Delivered),
            msg(
                "e",
                "me",
                200_000,
                MessageState::Failed("you cannot message this user".into()),
            ),
        ];
        // Not accepted by the server: no sequence.
        list[4].server_sequence = 0;
        list[1].reply = Some(ReplyView {
            message_id: "a".into(),
            author_name: "BOB".into(),
            text: String::new(),
            deleted: true,
        });
        let rows = message_rows(&list, 0, 0);
        assert!(!rows[0].grouped);
        assert!(!rows[1].grouped, "a reply starts a new header");
        assert_eq!(rows[1].reply_text, "сообщение удалено");
        assert!(!rows[2].grouped);
        assert_eq!(rows[2].state, "", "older own message: no state line");
        assert_eq!(rows[3].state, "доставлено");
        assert!(rows[4].failed && rows[4].grouped);
        assert_eq!(
            error_text(&rows[4].error),
            "Вы не можете писать этому пользователю"
        );
    }

    #[test]
    fn normalize_server_url_and_hints() {
        assert_eq!(
            normalize_server_url("198.51.100.10").unwrap(),
            "wss://198.51.100.10:7878/v1/signal"
        );
        assert_eq!(
            normalize_server_url("example.com:8443").unwrap(),
            "wss://example.com:8443/v1/signal"
        );
        assert_eq!(
            normalize_server_url("https://example.com:7878/").unwrap(),
            "wss://example.com:7878/v1/signal"
        );
        assert_eq!(
            normalize_server_url("ws://127.0.0.1:7878/v1/signal").unwrap(),
            "ws://127.0.0.1:7878/v1/signal"
        );
        assert!(normalize_server_url("").is_err());
        assert!(normalize_server_url("ftp://bad").is_err());
        assert!(normalize_server_url("bad host").is_err());
        assert!(
            error_text_for_server("server unreachable: refused", "http://127.0.0.1:7878")
                .contains("Настроить сервер")
        );
        assert!(
            error_text_for_server(
                "server certificate is not trusted",
                "https://example.com:7878"
            )
            .contains("ca.pem")
        );
    }
}
