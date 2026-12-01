//! Global hotkeys and push-to-talk (FEATURES_PLAN 3.2, 3.3) — they work while another
//! window (a game) has the focus.
//!
//! * **Hotkeys** (mute, sound, disconnect, screen share, answer) use `RegisterHotKey` on a
//!   thread of their own: the OS tells that thread's message queue (`WM_HOTKEY`), nothing
//!   watches the keyboard. A combination another program holds is reported as taken.
//! * **Push-to-talk** needs to see a key go down *and up*, which only a low-level hook
//!   (`WH_KEYBOARD_LL`, and `WH_MOUSE_LL` for a mouse button) can do. The hook is
//!   installed only while push-to-talk is switched on (games with anti-cheat may dislike
//!   hooks: the default is no hook at all), the mouse hook only when the key is a mouse
//!   button. The hook never swallows input — the game still gets the key. The thread waits
//!   in `GetMessageW` (no polling); the release delay is a thread timer (`SetTimer`).
//!
//! Key texts are platform-neutral (`Binding::parse` / `PttKey::parse`) and unit-tested;
//! the OS parts are `cfg(windows)`.

use std::fmt;

/// What a global hotkey does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    ToggleMute,
    ToggleDeafen,
    Disconnect,
    ToggleShare,
    AnswerCall,
}

impl Action {
    pub const ALL: [Action; 5] = [
        Action::ToggleMute,
        Action::ToggleDeafen,
        Action::Disconnect,
        Action::ToggleShare,
        Action::AnswerCall,
    ];

    /// Settings key.
    pub fn key(self) -> &'static str {
        match self {
            Self::ToggleMute => "mute",
            Self::ToggleDeafen => "deafen",
            Self::Disconnect => "leave",
            Self::ToggleShare => "share",
            Self::AnswerCall => "answer",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == key)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::ToggleMute => "Микрофон вкл/выкл",
            Self::ToggleDeafen => "Звук вкл/выкл",
            Self::Disconnect => "Отключиться от звонка",
            Self::ToggleShare => "Показ экрана: начать/остановить",
            Self::AnswerCall => "Принять входящий звонок",
        }
    }
}

/// Modifier bits as `RegisterHotKey` takes them.
pub const MOD_ALT: u32 = 0x1;
pub const MOD_CONTROL: u32 = 0x2;
pub const MOD_SHIFT: u32 = 0x4;
pub const MOD_WIN: u32 = 0x8;

/// A key combination: modifiers + one virtual key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub mods: u32,
    pub vk: u32,
}

/// Names of the keys a combination may end with (virtual key codes of Windows; the same
/// numbers are used as an opaque id elsewhere).
fn key_name(vk: u32) -> Option<String> {
    Some(match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk)?.to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x20 => "Space".into(),
        0x09 => "Tab".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x13 => "Pause".into(),
        0x91 => "ScrollLock".into(),
        0xC0 => "`".into(),
        0xBD => "-".into(),
        0xBB => "+".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        0xDC => "\\".into(),
        0xBC => ",".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xDE => "'".into(),
        _ => return None,
    })
}

fn key_code(name: &str) -> Option<u32> {
    let upper = name.to_ascii_uppercase();
    if upper.chars().count() == 1 {
        let c = upper.chars().next()?;
        if c.is_ascii_alphanumeric() {
            return Some(c as u32);
        }
    }
    if let Some(n) = upper.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }
    if let Some(n) = upper
        .strip_prefix("NUM")
        .and_then(|n| n.parse::<u32>().ok())
        && n <= 9
    {
        return Some(0x60 + n);
    }
    (0..=0xFF).find(|vk| key_name(*vk).is_some_and(|k| k.eq_ignore_ascii_case(name)))
}

impl Binding {
    /// `Ctrl+Shift+M`, `Alt+F9`, `F10`. A letter or digit needs a modifier (it would be
    /// stolen from every program otherwise); function keys may stand alone.
    pub fn parse(text: &str) -> Option<Self> {
        let mut mods = 0;
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        // "Ctrl++" (the plus key) splits into an empty last part.
        let (key, rest) = if text.ends_with("++") {
            ("+", &parts[..parts.len().saturating_sub(2)])
        } else {
            (*parts.last()?, &parts[..parts.len() - 1])
        };
        for m in rest {
            mods |= match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => MOD_CONTROL,
                "alt" => MOD_ALT,
                "shift" => MOD_SHIFT,
                "win" => MOD_WIN,
                _ => return None,
            };
        }
        let b = Self {
            mods,
            vk: key_code(key)?,
        };
        b.allowed().then_some(b)
    }

    /// A combination that does not take a plain typing key from every program.
    pub fn allowed(&self) -> bool {
        let function = (0x70..=0x87).contains(&self.vk) || matches!(self.vk, 0x13 | 0x91);
        key_name(self.vk).is_some()
            && (function || self.mods & (MOD_CONTROL | MOD_ALT | MOD_WIN) != 0)
    }

    /// From a key the UI saw (Slint's `KeyEvent.text` and modifiers).
    pub fn from_ui(text: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> Option<Self> {
        let mut mods = 0;
        if ctrl {
            mods |= MOD_CONTROL;
        }
        if alt {
            mods |= MOD_ALT;
        }
        if shift {
            mods |= MOD_SHIFT;
        }
        if meta {
            mods |= MOD_WIN;
        }
        let vk = ui_key_code(text)?;
        let b = Self { mods, vk };
        b.allowed().then_some(b)
    }
}

/// Slint key texts: printable characters, and private-use code points for F1–F24
/// (`Key.F1` = U+F704 …).
fn ui_key_code(text: &str) -> Option<u32> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    match c as u32 {
        0xF704..=0xF71B => Some(0x70 + (c as u32 - 0xF704)),
        0x20 => Some(0x20),
        _ => key_code(&c.to_string()),
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bit, name) in [
            (MOD_CONTROL, "Ctrl"),
            (MOD_ALT, "Alt"),
            (MOD_SHIFT, "Shift"),
            (MOD_WIN, "Win"),
        ] {
            if self.mods & bit != 0 {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&key_name(self.vk).unwrap_or_else(|| format!("#{}", self.vk)))
    }
}

/// The push-to-talk key: any keyboard key (by virtual key code) or a mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PttKey {
    Key(u32),
    /// 3 = middle, 4 and 5 = the side buttons ("back" / "forward").
    Mouse(u8),
}

impl PttKey {
    /// `vk:192`, `mouse:4`.
    pub fn parse(text: &str) -> Option<Self> {
        let (kind, n) = text.split_once(':')?;
        match kind {
            "vk" => n
                .parse::<u32>()
                .ok()
                .filter(|v| (1..=0xFE).contains(v))
                .map(Self::Key),
            "mouse" => n
                .parse::<u8>()
                .ok()
                .filter(|b| (3..=5).contains(b))
                .map(Self::Mouse),
            _ => None,
        }
    }

    pub fn to_setting(self) -> String {
        match self {
            Self::Key(vk) => format!("vk:{vk}"),
            Self::Mouse(b) => format!("mouse:{b}"),
        }
    }

    /// Human name (the OS name of a keyboard key where available).
    pub fn label(self) -> String {
        match self {
            Self::Mouse(3) => "Средняя кнопка мыши".into(),
            Self::Mouse(4) => "Кнопка мыши 4 (назад)".into(),
            Self::Mouse(5) => "Кнопка мыши 5 (вперёд)".into(),
            Self::Mouse(b) => format!("Кнопка мыши {b}"),
            Self::Key(vk) => os_key_label(vk)
                .or_else(|| key_name(vk))
                .unwrap_or_else(|| format!("Клавиша {vk}")),
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn os_key_label(vk: u32) -> Option<String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyNameTextW, MAPVK_VK_TO_VSC, MapVirtualKeyW,
    };
    // SAFETY: plain conversions; the buffer outlives the call.
    unsafe {
        let scan = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        if scan == 0 {
            return None;
        }
        let mut buf = [0u16; 64];
        let n = GetKeyNameTextW((scan << 16) as i32, &mut buf);
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }
}

#[cfg(not(windows))]
fn os_key_label(_vk: u32) -> Option<String> {
    None
}

/// What the push-to-talk hook reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PttEvent {
    /// The key went down: open the microphone.
    Pressed,
    /// The key is up and the release delay passed: close it.
    Released,
    /// "Press the key you want" saw this key.
    Captured(PttKey),
}

#[cfg(windows)]
pub use imp::{Hotkeys, PushToTalk};

#[cfg(not(windows))]
pub use stub::{Hotkeys, PushToTalk};

#[cfg(not(windows))]
mod stub {
    use super::*;

    pub struct Hotkeys;

    impl Hotkeys {
        pub fn start(_on_action: impl Fn(Action) + Send + Sync + 'static) -> Option<Self> {
            None
        }
        pub fn set(&self, _list: Vec<(Action, Binding)>) -> Vec<(Action, bool)> {
            Vec::new()
        }
    }

    pub struct PushToTalk;

    impl PushToTalk {
        pub fn start(
            _key: Option<PttKey>,
            _delay_ms: u32,
            _on_event: impl Fn(PttEvent) + Send + Sync + 'static,
        ) -> Option<Self> {
            None
        }
        pub fn capture(&self) {}
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    use super::*;

    const WM_APPLY: u32 = WM_APP + 1;
    const WM_CAPTURE: u32 = WM_APP + 2;

    fn message_queue() {
        let mut msg = MSG::default();
        // SAFETY: creates this thread's message queue (the first call to a message
        // function does it).
        unsafe {
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        }
    }

    fn post(thread: u32, message: u32) {
        // SAFETY: posting to a thread id we own; fails harmlessly once it exited.
        unsafe {
            let _ = PostThreadMessageW(thread, message, WPARAM(0), LPARAM(0));
        }
    }

    type Results = Arc<Mutex<Option<Sender<Vec<(Action, bool)>>>>>;

    /// The hotkey thread. Dropping it unregisters every hotkey.
    pub struct Hotkeys {
        thread_id: u32,
        pending: Arc<Mutex<Vec<(Action, Binding)>>>,
        results: Results,
        thread: Option<JoinHandle<()>>,
    }

    impl Hotkeys {
        pub fn start(on_action: impl Fn(Action) + Send + Sync + 'static) -> Option<Self> {
            let pending: Arc<Mutex<Vec<(Action, Binding)>>> = Arc::default();
            let results: Results = Arc::default();
            let (id_tx, id_rx) = channel();
            let (p, r) = (pending.clone(), results.clone());
            let thread = std::thread::Builder::new()
                .name("tp-hotkeys".into())
                .spawn(move || {
                    message_queue();
                    // SAFETY: plain query.
                    let _ = id_tx.send(unsafe { GetCurrentThreadId() });
                    let mut active: Vec<Action> = Vec::new();
                    let mut msg = MSG::default();
                    // SAFETY: a standard message loop of this thread; hotkeys belong to it.
                    unsafe {
                        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                            match msg.message {
                                WM_HOTKEY => {
                                    if let Some(a) = active.get(msg.wParam.0.wrapping_sub(1)) {
                                        on_action(*a);
                                    }
                                }
                                WM_APPLY => {
                                    for i in 0..active.len() {
                                        let _ = UnregisterHotKey(None, i as i32 + 1);
                                    }
                                    let list = std::mem::take(&mut *p.lock().unwrap());
                                    let mut report = Vec::new();
                                    active = list.iter().map(|(a, _)| *a).collect();
                                    for (i, (a, b)) in list.iter().enumerate() {
                                        let ok = RegisterHotKey(
                                            None,
                                            i as i32 + 1,
                                            HOT_KEY_MODIFIERS(b.mods) | MOD_NOREPEAT,
                                            b.vk,
                                        )
                                        .is_ok();
                                        report.push((*a, ok));
                                    }
                                    if let Some(tx) = r.lock().unwrap().take() {
                                        let _ = tx.send(report);
                                    }
                                }
                                _ => {}
                            }
                        }
                        for i in 0..active.len() {
                            let _ = UnregisterHotKey(None, i as i32 + 1);
                        }
                    }
                })
                .ok()?;
            let thread_id = id_rx.recv_timeout(Duration::from_secs(2)).ok()?;
            Some(Self {
                thread_id,
                pending,
                results,
                thread: Some(thread),
            })
        }

        /// Replaces the registered hotkeys; returns which could be registered (a
        /// combination held by another program cannot).
        pub fn set(&self, list: Vec<(Action, Binding)>) -> Vec<(Action, bool)> {
            let (tx, rx) = channel();
            *self.results.lock().unwrap() = Some(tx);
            *self.pending.lock().unwrap() = list;
            post(self.thread_id, WM_APPLY);
            rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default()
        }
    }

    impl Drop for Hotkeys {
        fn drop(&mut self) {
            post(self.thread_id, WM_QUIT);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    /// What the hook procedures need; set while a hook is installed.
    struct HookState {
        key: Option<PttKey>,
        delay_ms: u32,
        held: bool,
        capturing: bool,
        timer: usize,
        on_event: Arc<dyn Fn(PttEvent) + Send + Sync>,
    }

    static HOOK: Mutex<Option<HookState>> = Mutex::new(None);

    fn key_down(key: PttKey) {
        let mut cb = None;
        let mut event = None;
        if let Ok(mut g) = HOOK.lock()
            && let Some(st) = g.as_mut()
        {
            if st.capturing {
                st.capturing = false;
                event = Some(PttEvent::Captured(key));
            } else if st.key == Some(key) {
                if st.timer != 0 {
                    // SAFETY: a timer of this (the hook's) thread.
                    unsafe {
                        let _ = KillTimer(None, st.timer);
                    }
                    st.timer = 0;
                }
                if !st.held {
                    st.held = true;
                    event = Some(PttEvent::Pressed);
                }
            }
            cb = Some(st.on_event.clone());
        }
        if let (Some(cb), Some(e)) = (cb, event) {
            cb(e);
        }
    }

    fn key_up(key: PttKey) {
        let mut cb = None;
        if let Ok(mut g) = HOOK.lock()
            && let Some(st) = g.as_mut()
            && st.key == Some(key)
            && st.held
        {
            st.held = false;
            if st.delay_ms == 0 {
                cb = Some(st.on_event.clone());
            } else {
                // SAFETY: a thread timer of the hook's thread (the hook runs on it).
                st.timer = unsafe { SetTimer(None, 0, st.delay_ms, None) };
            }
        }
        if let Some(cb) = cb {
            cb(PttEvent::Released);
        }
    }

    unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            // SAFETY: for HC_ACTION the system passes a KBDLLHOOKSTRUCT.
            let info = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
            let key = PttKey::Key(info.vkCode);
            match w.0 as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => key_down(key),
                WM_KEYUP | WM_SYSKEYUP => key_up(key),
                _ => {}
            }
        }
        // Never swallowed: the game gets the key too.
        // SAFETY: passing the event on, as required.
        unsafe { CallNextHookEx(None, code, w, l) }
    }

    unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let message = w.0 as u32;
            if message != WM_MOUSEMOVE {
                // SAFETY: for HC_ACTION the system passes an MSLLHOOKSTRUCT.
                let info = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
                let x = (info.mouseData >> 16) as u16;
                let button = match message {
                    WM_MBUTTONDOWN | WM_MBUTTONUP => Some(3),
                    WM_XBUTTONDOWN | WM_XBUTTONUP if x == 1 => Some(4),
                    WM_XBUTTONDOWN | WM_XBUTTONUP if x == 2 => Some(5),
                    _ => None,
                };
                if let Some(b) = button {
                    match message {
                        WM_MBUTTONDOWN | WM_XBUTTONDOWN => key_down(PttKey::Mouse(b)),
                        _ => key_up(PttKey::Mouse(b)),
                    }
                }
            }
        }
        // SAFETY: passing the event on, as required.
        unsafe { CallNextHookEx(None, code, w, l) }
    }

    /// The push-to-talk hook thread; exists only while push-to-talk is on. Dropping it
    /// removes the hooks.
    pub struct PushToTalk {
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    impl PushToTalk {
        /// Installs the hooks for `key` (`None`: no key chosen yet — only "press the key
        /// you want" works). Only one exists at a time.
        pub fn start(
            key: Option<PttKey>,
            delay_ms: u32,
            on_event: impl Fn(PttEvent) + Send + Sync + 'static,
        ) -> Option<Self> {
            let (id_tx, id_rx) = channel();
            let on_event: Arc<dyn Fn(PttEvent) + Send + Sync> = Arc::new(on_event);
            let thread = std::thread::Builder::new()
                .name("tp-push-to-talk".into())
                .spawn(move || {
                    message_queue();
                    *HOOK.lock().unwrap() = Some(HookState {
                        key,
                        delay_ms,
                        held: false,
                        capturing: false,
                        timer: 0,
                        on_event: on_event.clone(),
                    });
                    // SAFETY: global low-level hooks owned by this thread; removed below.
                    let (kb, mut ms) = unsafe {
                        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), None, 0).ok();
                        // The mouse hook sees every mouse move: only when needed.
                        let ms = matches!(key, Some(PttKey::Mouse(_)))
                            .then(|| SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0).ok())
                            .flatten();
                        (kb, ms)
                    };
                    // SAFETY: plain query.
                    let _ = id_tx.send(unsafe { GetCurrentThreadId() });
                    let mut msg = MSG::default();
                    // SAFETY: a standard message loop of this thread.
                    unsafe {
                        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                            match msg.message {
                                WM_TIMER => {
                                    // The release delay passed.
                                    let _ = KillTimer(None, msg.wParam.0);
                                    let cb = HOOK.lock().ok().and_then(|mut g| {
                                        let st = g.as_mut()?;
                                        (st.timer == msg.wParam.0).then(|| {
                                            st.timer = 0;
                                            st.on_event.clone()
                                        })
                                    });
                                    if let Some(cb) = cb {
                                        cb(PttEvent::Released);
                                    }
                                }
                                WM_CAPTURE => {
                                    if let Some(st) = HOOK.lock().unwrap().as_mut() {
                                        st.capturing = true;
                                    }
                                    // A mouse button may be chosen: the mouse hook is
                                    // needed while choosing.
                                    if ms.is_none() {
                                        ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0)
                                            .ok();
                                    }
                                }
                                _ => {
                                    let _ = TranslateMessage(&msg);
                                    DispatchMessageW(&msg);
                                }
                            }
                        }
                        if let Some(h) = kb {
                            let _ = UnhookWindowsHookEx(h);
                        }
                        if let Some(h) = ms {
                            let _ = UnhookWindowsHookEx(h);
                        }
                    }
                    let held = HOOK
                        .lock()
                        .ok()
                        .and_then(|mut g| g.take())
                        .is_some_and(|st| st.held || st.timer != 0);
                    if held {
                        on_event(PttEvent::Released);
                    }
                })
                .ok()?;
            let thread_id = id_rx.recv_timeout(Duration::from_secs(2)).ok()?;
            Some(Self {
                thread_id,
                thread: Some(thread),
            })
        }

        /// The next key or mouse button (middle, side) pressed anywhere is reported as
        /// [`PttEvent::Captured`].
        pub fn capture(&self) {
            post(self.thread_id, WM_CAPTURE);
        }
    }

    impl Drop for PushToTalk {
        fn drop(&mut self) {
            post(self.thread_id, WM_QUIT);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_parse_print_and_refuse_typing_keys() {
        let b = Binding::parse("Ctrl+Shift+M").unwrap();
        assert_eq!(b.mods, MOD_CONTROL | MOD_SHIFT);
        assert_eq!(b.vk, 'M' as u32);
        assert_eq!(b.to_string(), "Ctrl+Shift+M");
        assert_eq!(Binding::parse("F9").unwrap().to_string(), "F9");
        assert_eq!(Binding::parse("alt+f12").unwrap().to_string(), "Alt+F12");
        assert_eq!(Binding::parse("Ctrl+`").unwrap().vk, 0xC0);
        assert_eq!(Binding::parse("Ctrl++").unwrap().vk, 0xBB);
        // A bare letter or Shift+letter would steal typing from every program.
        assert!(Binding::parse("M").is_none());
        assert!(Binding::parse("Shift+M").is_none());
        assert!(Binding::parse("Hyper+M").is_none());
        assert!(Binding::parse("Ctrl+").is_none());
        for text in ["Ctrl+Alt+Delete", "Win+F1", "Ctrl+Num5", "Alt+Space"] {
            let b = Binding::parse(text).unwrap();
            assert_eq!(Binding::parse(&b.to_string()), Some(b), "{text}");
        }
    }

    #[test]
    fn bindings_from_the_ui() {
        assert_eq!(
            Binding::from_ui("m", true, false, true, false)
                .unwrap()
                .to_string(),
            "Ctrl+Shift+M"
        );
        // Slint's F5 is a private-use code point.
        assert_eq!(
            Binding::from_ui("\u{F708}", false, false, false, false)
                .unwrap()
                .to_string(),
            "F5"
        );
        assert!(Binding::from_ui("m", false, false, false, false).is_none());
        assert!(Binding::from_ui("", true, false, false, false).is_none());
    }

    #[test]
    fn push_to_talk_keys() {
        assert_eq!(PttKey::parse("vk:192"), Some(PttKey::Key(192)));
        assert_eq!(PttKey::parse("mouse:4"), Some(PttKey::Mouse(4)));
        assert_eq!(
            PttKey::parse("mouse:1"),
            None,
            "the left button is never a PTT key"
        );
        assert_eq!(PttKey::parse("vk:0"), None);
        assert_eq!(PttKey::parse("garbage"), None);
        for k in [PttKey::Key(0x14), PttKey::Mouse(5)] {
            assert_eq!(PttKey::parse(&k.to_setting()), Some(k));
        }
        assert_eq!(PttKey::Mouse(4).label(), "Кнопка мыши 4 (назад)");
        assert!(!PttKey::Key(0xC0).label().is_empty());
    }

    #[test]
    fn actions_round_trip() {
        for a in Action::ALL {
            assert_eq!(Action::from_key(a.key()), Some(a));
            assert!(!a.title().is_empty());
        }
    }
}
