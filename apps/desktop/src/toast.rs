//! Windows toast notifications with actions (FEATURES_PLAN 6.1): a message toast has a
//! reply field with "Отправить" and a "Прочитано" button, an incoming call toast has
//! "Принять" and "Отклонить". The app is unpackaged, so it registers its own
//! AppUserModelID under `HKCU\Software\Classes\AppUserModelId` and receives the clicks
//! in-process (`ToastNotification.Activated`) while it runs — it always runs while a
//! toast can be clicked, because toasts are only shown by the running app (the tray
//! keeps it alive). When toasts are unavailable the caller falls back to the tray
//! balloon.
//!
//! Nothing here sees or stores message text beyond putting it on the toast.

/// What the user did with a toast; `tag` is the alert's tag (see `alerts::Alerts::target`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastAction {
    Open(u64),
    Reply(u64, String),
    MarkRead(u64),
    Accept(u64),
    Decline(u64),
}

/// The application id the toasts are shown under.
pub const AUMID: &str = "turbo-pancake.desktop";

/// Escapes text for the toast XML.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// The toast XML of a message (reply + read) or a call (accept + decline).
pub fn toast_xml(title: &str, text: &str, tag: u64, call: bool) -> String {
    let visual = format!(
        "<visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>",
        xml_escape(title),
        xml_escape(text)
    );
    if call {
        format!(
            "<toast launch=\"open:{tag}\" scenario=\"incomingCall\" activationType=\"foreground\">{visual}\
             <actions><action content=\"Принять\" arguments=\"accept:{tag}\" activationType=\"foreground\"/>\
             <action content=\"Отклонить\" arguments=\"decline:{tag}\" activationType=\"foreground\"/></actions>\
             <audio silent=\"true\"/></toast>"
        )
    } else {
        format!(
            "<toast launch=\"open:{tag}\" activationType=\"foreground\">{visual}<actions>\
             <input id=\"reply\" type=\"text\" placeHolderContent=\"Ответить…\"/>\
             <action content=\"Отправить\" arguments=\"reply:{tag}\" activationType=\"foreground\" hint-inputId=\"reply\"/>\
             <action content=\"Прочитано\" arguments=\"read:{tag}\" activationType=\"foreground\"/></actions>\
             <audio silent=\"true\"/></toast>"
        )
    }
}

/// Reads the activation arguments back (`reply` is the text field's value).
pub fn parse_activation(arguments: &str, reply: Option<String>) -> Option<ToastAction> {
    let (kind, tag) = arguments.split_once(':')?;
    let tag: u64 = tag.parse().ok()?;
    Some(match kind {
        "open" => ToastAction::Open(tag),
        "reply" => {
            let text = reply.unwrap_or_default();
            if text.trim().is_empty() {
                ToastAction::Open(tag)
            } else {
                ToastAction::Reply(tag, text)
            }
        }
        "read" => ToastAction::MarkRead(tag),
        "accept" => ToastAction::Accept(tag),
        "decline" => ToastAction::Decline(tag),
        _ => return None,
    })
}

type Handler = Box<dyn Fn(ToastAction) + Send + Sync>;
static HANDLER: std::sync::OnceLock<Handler> = std::sync::OnceLock::new();

/// Where clicks go (called on a system thread: forward to the UI thread).
pub fn set_handler(f: impl Fn(ToastAction) + Send + Sync + 'static) {
    let _ = HANDLER.set(Box::new(f));
}

fn deliver(action: ToastAction) {
    if let Some(h) = HANDLER.get() {
        h(action);
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::{IPropertyValue, TypedEventHandler};
    use windows::UI::Notifications::{
        ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, IInspectable, Interface};

    /// Shown toasts stay referenced so their click handlers live (the last few only).
    static LIVE: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());

    fn set_string(key: HKEY, name: &str, value: &str) {
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: NUL-terminated UTF-16 data of the given byte length.
        let bytes =
            unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
        // SAFETY: valid key, name and data.
        unsafe {
            let _ = RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(bytes));
        }
    }

    /// Registers the AppUserModelID once per process (name shown on the toasts).
    fn register() -> bool {
        static DONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *DONE.get_or_init(|| {
            let path = HSTRING::from(format!(
                "Software\\Classes\\AppUserModelId\\{}",
                super::AUMID
            ));
            let mut key = HKEY::default();
            // SAFETY: valid out-pointer and NUL-terminated path.
            let r = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &path,
                    None,
                    None,
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut key,
                    None,
                )
            };
            if r.is_err() {
                return false;
            }
            set_string(key, "DisplayName", "turbo-pancake");
            // SAFETY: the key was created above.
            unsafe {
                let _ = RegCloseKey(key);
            }
            true
        })
    }

    pub fn show(xml: &str) -> bool {
        if !register() {
            return false;
        }
        let shown = (|| -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(xml))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                |_sender, args| {
                    if let Ok(args) = args.ok()
                        && let Ok(a) = args.cast::<ToastActivatedEventArgs>()
                    {
                        let arguments = a.Arguments().map(|h| h.to_string()).unwrap_or_default();
                        let reply = a
                            .UserInput()
                            .ok()
                            .and_then(|set| set.Lookup(&HSTRING::from("reply")).ok())
                            .and_then(|v| v.cast::<IPropertyValue>().ok())
                            .and_then(|v| v.GetString().ok())
                            .map(|h| h.to_string());
                        if let Some(action) = super::parse_activation(&arguments, reply) {
                            super::deliver(action);
                        }
                    }
                    Ok(())
                },
            ))?;
            let notifier =
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(super::AUMID))?;
            notifier.Show(&toast)?;
            let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            live.push_back(toast);
            while live.len() > 16 {
                live.pop_front();
            }
            Ok(())
        })();
        shown.is_ok()
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn show(_xml: &str) -> bool {
        false
    }
}

/// Shows a toast; `false` when toasts are unavailable (use the tray balloon instead).
pub fn show(title: &str, text: &str, tag: u64, call: bool) -> bool {
    imp::show(&toast_xml(title, text, tag, call))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_is_escaped_and_carries_the_actions() {
        let x = toast_xml("Вера <&>", "a\"b\u{7}", 7, false);
        assert!(x.contains("<text>Вера &lt;&amp;&gt;</text><text>a&quot;b</text>"));
        assert!(x.contains("arguments=\"reply:7\"") && x.contains("arguments=\"read:7\""));
        assert!(x.contains("hint-inputId=\"reply\""));
        let c = toast_xml("Борис", "звонит", 9, true);
        assert!(c.contains("scenario=\"incomingCall\""));
        assert!(c.contains("accept:9") && c.contains("decline:9"));
    }

    #[test]
    fn activations_are_read_back() {
        assert_eq!(
            parse_activation("reply:3", Some("ок".into())),
            Some(ToastAction::Reply(3, "ок".into()))
        );
        assert_eq!(
            parse_activation("reply:3", Some("  ".into())),
            Some(ToastAction::Open(3))
        );
        assert_eq!(
            parse_activation("read:4", None),
            Some(ToastAction::MarkRead(4))
        );
        assert_eq!(
            parse_activation("accept:5", None),
            Some(ToastAction::Accept(5))
        );
        assert_eq!(
            parse_activation("decline:5", None),
            Some(ToastAction::Decline(5))
        );
        assert_eq!(parse_activation("open:1", None), Some(ToastAction::Open(1)));
        assert_eq!(parse_activation("x:1", None), None);
        assert_eq!(parse_activation("open:z", None), None);
    }
}
