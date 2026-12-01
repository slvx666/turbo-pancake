//! Readable Russian text of service lines (group events, call history). The author's
//! gender is unknown, so verbs use the neutral "(а)" form for other people.

use turbo_pancake_protocol::v1::{self, ServiceCode as C};

/// Who wrote the line and who reads it, for [`service_text`].
pub struct LineContext<'a> {
    pub author_name: &'a str,
    pub author_is_me: bool,
    pub my_user_id: &'a str,
    pub direct: bool,
}

/// `0:42`, `12:05`, `1:12:40`.
pub fn call_duration(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Is this a call line (shown with a handset, clickable to call back)?
pub fn is_call(e: &v1::ServiceEvent) -> bool {
    matches!(
        C::try_from(e.code),
        Ok(C::CallEnded | C::CallMissed | C::CallDeclined | C::VoiceStarted)
    )
}

/// A call to this user that nobody answered (counts as missed, notifies).
pub fn is_missed_call(e: &v1::ServiceEvent, author_is_me: bool) -> bool {
    !author_is_me && C::try_from(e.code) == Ok(C::CallMissed)
}

pub fn service_text(e: &v1::ServiceEvent, cx: &LineContext<'_>) -> String {
    let a = cx.author_name;
    let me = cx.author_is_me;
    let target = if e.target_user_id == cx.my_user_id {
        "вас".to_owned()
    } else {
        e.target_display_name.clone()
    };
    match C::try_from(e.code).unwrap_or(C::Unspecified) {
        C::GroupCreated if me => format!("Вы создали группу «{}»", e.text),
        C::GroupCreated => format!("{a} создал(а) группу «{}»", e.text),
        C::MemberAdded if me => format!("Вы добавили: {target}"),
        C::MemberAdded => format!("{a} добавил(а): {target}"),
        C::MemberRemoved if me => format!("Вы удалили из группы: {target}"),
        C::MemberRemoved => format!("{a} удалил(а) из группы: {target}"),
        C::MemberLeft if me => "Вы покинули группу".into(),
        C::MemberLeft => format!("{a} покинул(а) группу"),
        C::GroupRenamed if me => format!("Вы переименовали группу в «{}»", e.text),
        C::GroupRenamed => format!("{a} переименовал(а) группу в «{}»", e.text),
        C::CallEnded => {
            let d = call_duration(e.duration_ms);
            match (cx.direct, me) {
                (true, true) => format!("Исходящий звонок · {d}"),
                (true, false) => format!("Входящий звонок · {d}"),
                // A group's call is its voice chat (2.x phase 3).
                (false, _) => format!("Голосовой чат · {d}"),
            }
        }
        C::CallMissed => match (cx.direct, me) {
            (true, true) => "Звонок без ответа".into(),
            (true, false) => "Пропущенный звонок".into(),
            (false, true) => "Никто не ответил на звонок".into(),
            (false, false) => format!("Пропущенный звонок от: {a}"),
        },
        C::CallDeclined if me => "Звонок отклонён".into(),
        C::CallDeclined => "Вы отклонили звонок".into(),
        // 2.x: `text` = start of the pinned message / hash of the new avatar.
        C::MessagePinned if me && e.text.is_empty() => "Вы закрепили сообщение".into(),
        C::MessagePinned if me => format!("Вы закрепили «{}»", e.text),
        C::MessagePinned if e.text.is_empty() => format!("{a} закрепил(а) сообщение"),
        C::MessagePinned => format!("{a} закрепил(а) «{}»", e.text),
        C::GroupAvatar if me && e.text.is_empty() => "Вы удалили фото группы".into(),
        C::GroupAvatar if me => "Вы изменили фото группы".into(),
        C::GroupAvatar if e.text.is_empty() => format!("{a} удалил(а) фото группы"),
        C::GroupAvatar => format!("{a} изменил(а) фото группы"),
        C::VoiceStarted if me => "Вы начали голосовой чат".into(),
        C::VoiceStarted => format!("{a} начал(а) голосовой чат"),
        C::Unspecified => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(code: C) -> v1::ServiceEvent {
        v1::ServiceEvent {
            code: code as i32,
            target_user_id: "g".into(),
            target_display_name: "Глеб".into(),
            text: "Друзья".into(),
            duration_ms: 4_360_000,
            message_id: String::new(),
        }
    }

    fn text(code: C, me: bool, direct: bool) -> String {
        service_text(
            &event(code),
            &LineContext {
                author_name: "Вера",
                author_is_me: me,
                my_user_id: "me",
                direct,
            },
        )
    }

    #[test]
    fn lines_read_naturally() {
        assert_eq!(text(C::MemberAdded, false, false), "Вера добавил(а): Глеб");
        assert_eq!(text(C::MemberAdded, true, false), "Вы добавили: Глеб");
        assert_eq!(
            text(C::GroupRenamed, false, false),
            "Вера переименовал(а) группу в «Друзья»"
        );
        assert_eq!(text(C::MemberLeft, true, false), "Вы покинули группу");
        assert_eq!(text(C::CallEnded, true, true), "Исходящий звонок · 1:12:40");
        assert_eq!(text(C::CallEnded, false, true), "Входящий звонок · 1:12:40");
        assert_eq!(text(C::CallMissed, false, true), "Пропущенный звонок");
        assert_eq!(
            text(C::CallMissed, false, false),
            "Пропущенный звонок от: Вера"
        );
        assert_eq!(text(C::CallDeclined, false, true), "Вы отклонили звонок");
        let mut e = event(C::MemberRemoved);
        e.target_user_id = "me".into();
        let cx = LineContext {
            author_name: "Вера",
            author_is_me: false,
            my_user_id: "me",
            direct: false,
        };
        assert_eq!(service_text(&e, &cx), "Вера удалил(а) из группы: вас");
        assert!(is_call(&event(C::CallMissed)) && !is_call(&event(C::MemberLeft)));
        assert!(is_missed_call(&event(C::CallMissed), false));
        assert!(!is_missed_call(&event(C::CallMissed), true));
        assert_eq!(call_duration(42_400), "0:42");
        assert_eq!(
            text(C::MessagePinned, false, false),
            "Вера закрепил(а) «Друзья»"
        );
        assert_eq!(text(C::MessagePinned, true, true), "Вы закрепили «Друзья»");
        assert_eq!(
            text(C::GroupAvatar, false, false),
            "Вера изменил(а) фото группы"
        );
        let mut e = event(C::GroupAvatar);
        e.text.clear();
        assert_eq!(service_text(&e, &cx), "Вера удалил(а) фото группы");
        // 2.x phase 3: a group's voice chat.
        assert_eq!(
            text(C::VoiceStarted, false, false),
            "Вера начал(а) голосовой чат"
        );
        assert_eq!(
            text(C::VoiceStarted, true, false),
            "Вы начали голосовой чат"
        );
        assert_eq!(text(C::CallEnded, false, false), "Голосовой чат · 1:12:40");
        assert!(is_call(&event(C::VoiceStarted)));
    }
}
