//! "Now playing" (FEATURES_PLAN 3.10, off by default): when the user switched it on, the
//! name of a known game the user brings to the front is shown to friends.
//!
//! Nothing is polled: a `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` (out of context) tells
//! a thread of its own which window came to the front; its process' executable is looked
//! up in a small local list of games ([`game_name`]). The game stays "now playing" while
//! its process runs (the user may switch to the messenger meanwhile); a wait on the
//! process handle (`RegisterWaitForSingleObject`) clears it when the game exits. Only the
//! game's name ever leaves the computer, and only while the switch is on.

/// Executable file name (lower case) → the name shown. Text only, no logos.
const GAMES: &[(&str, &str)] = &[
    ("cs2.exe", "Counter-Strike 2"),
    ("csgo.exe", "Counter-Strike: Global Offensive"),
    ("dota2.exe", "Dota 2"),
    ("valorant-win64-shipping.exe", "VALORANT"),
    ("leagueoflegends.exe", "League of Legends"),
    ("league of legends.exe", "League of Legends"),
    ("fortniteclient-win64-shipping.exe", "Fortnite"),
    ("minecraft.windows.exe", "Minecraft"),
    ("javaw.exe", "Minecraft (Java)"),
    ("r5apex.exe", "Apex Legends"),
    ("r5apex_dx12.exe", "Apex Legends"),
    ("overwatch.exe", "Overwatch 2"),
    ("rocketleague.exe", "Rocket League"),
    ("gta5.exe", "Grand Theft Auto V"),
    ("gta5_enhanced.exe", "Grand Theft Auto V"),
    ("rdr2.exe", "Red Dead Redemption 2"),
    ("eldenring.exe", "Elden Ring"),
    ("cyberpunk2077.exe", "Cyberpunk 2077"),
    ("witcher3.exe", "The Witcher 3"),
    ("bg3.exe", "Baldur's Gate 3"),
    ("bg3_dx11.exe", "Baldur's Gate 3"),
    ("pubg.exe", "PUBG: Battlegrounds"),
    ("tslgame.exe", "PUBG: Battlegrounds"),
    ("rainbowsix.exe", "Rainbow Six Siege"),
    ("rainbowsix_vulkan.exe", "Rainbow Six Siege"),
    ("destiny2.exe", "Destiny 2"),
    ("warframe.x64.exe", "Warframe"),
    ("pathofexile.exe", "Path of Exile"),
    ("pathofexile_x64.exe", "Path of Exile"),
    ("pathofexile2.exe", "Path of Exile 2"),
    ("wow.exe", "World of Warcraft"),
    ("diablo iv.exe", "Diablo IV"),
    ("hearthstone.exe", "Hearthstone"),
    ("starcraft ii.exe", "StarCraft II"),
    ("sc2_x64.exe", "StarCraft II"),
    ("terraria.exe", "Terraria"),
    ("stardew valley.exe", "Stardew Valley"),
    ("factorio.exe", "Factorio"),
    ("rust.exe", "Rust"),
    ("rustclient.exe", "Rust"),
    ("tarkov.exe", "Escape from Tarkov"),
    ("escapefromtarkov.exe", "Escape from Tarkov"),
    ("deadbydaylight-win64-shipping.exe", "Dead by Daylight"),
    ("among us.exe", "Among Us"),
    ("phasmophobia.exe", "Phasmophobia"),
    ("lethal company.exe", "Lethal Company"),
    ("valheim.exe", "Valheim"),
    ("helldivers2.exe", "Helldivers 2"),
    ("palworld-win64-shipping.exe", "Palworld"),
    ("arma3_x64.exe", "Arma 3"),
    ("dayz_x64.exe", "DayZ"),
    ("hoi4.exe", "Hearts of Iron IV"),
    ("eu4.exe", "Europa Universalis IV"),
    ("stellaris.exe", "Stellaris"),
    ("ck3.exe", "Crusader Kings III"),
    ("civilizationvi.exe", "Civilization VI"),
    ("civilizationvi_dx12.exe", "Civilization VI"),
    ("aoe2de_s.exe", "Age of Empires II: DE"),
    ("worldoftanks.exe", "World of Tanks"),
    ("wotblitz.exe", "World of Tanks Blitz"),
    ("worldofwarships.exe", "World of Warships"),
    ("aces.exe", "War Thunder"),
    ("genshinimpact.exe", "Genshin Impact"),
    ("starrail.exe", "Honkai: Star Rail"),
    ("zenlesszonezero.exe", "Zenless Zone Zero"),
    ("osu!.exe", "osu!"),
    ("beatsaber.exe", "Beat Saber"),
    ("fallout4.exe", "Fallout 4"),
    ("skyrimse.exe", "Skyrim"),
    ("starfield.exe", "Starfield"),
    ("hollow_knight.exe", "Hollow Knight"),
    ("re4.exe", "Resident Evil 4"),
    ("sottr.exe", "Shadow of the Tomb Raider"),
    ("forzahorizon5.exe", "Forza Horizon 5"),
    ("fc25.exe", "EA SPORTS FC 25"),
    ("cod.exe", "Call of Duty"),
    ("cod24-cod.exe", "Call of Duty"),
    ("bf2042.exe", "Battlefield 2042"),
    ("thefinals.exe", "THE FINALS"),
    ("deadlock.exe", "Deadlock"),
    ("marvel-win64-shipping.exe", "Marvel Rivals"),
    ("satisfactory.exe", "Satisfactory"),
    ("sons of the forest.exe", "Sons of the Forest"),
    ("cities2.exe", "Cities: Skylines II"),
    ("hl2.exe", "Half-Life 2"),
    ("portal2.exe", "Portal 2"),
    ("left4dead2.exe", "Left 4 Dead 2"),
    ("tf_win64.exe", "Team Fortress 2"),
    ("gmod.exe", "Garry's Mod"),
];

/// The game an executable belongs to.
pub fn game_name(exe: &str) -> Option<&'static str> {
    let exe = exe.to_lowercase();
    GAMES.iter().find(|(e, _)| *e == exe).map(|(_, n)| *n)
}

#[cfg(windows)]
pub use imp::Watcher;

#[cfg(not(windows))]
pub struct Watcher;

#[cfg(not(windows))]
impl Watcher {
    pub fn start(_on_change: impl Fn(Option<String>) + Send + Sync + 'static) -> Option<Self> {
        None
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
    use windows::Win32::System::Threading::{
        GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, RegisterWaitForSingleObject,
        UnregisterWaitEx, WT_EXECUTEONLYONCE,
    };
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::PWSTR;

    use super::game_name;

    const WM_GAME_EXITED: u32 = WM_APP + 3;

    struct Current {
        pid: u32,
        process: HANDLE,
        wait: HANDLE,
    }

    struct State {
        thread_id: u32,
        current: Option<Current>,
        on_change: Arc<dyn Fn(Option<String>) + Send + Sync>,
    }

    // HANDLEs are plain kernel handles; the state is only touched under the lock.
    unsafe impl Send for State {}

    static STATE: Mutex<Option<State>> = Mutex::new(None);

    fn exe_of(pid: u32) -> Option<(String, HANDLE)> {
        // SAFETY: a limited query + synchronize handle; the caller keeps or closes it.
        unsafe {
            let h = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
            .ok()?;
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_err()
            {
                let _ = CloseHandle(h);
                return None;
            }
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            Some((path.rsplit(['\\', '/']).next().unwrap_or("").to_owned(), h))
        }
    }

    fn clear(st: &mut State) {
        if let Some(c) = st.current.take() {
            // SAFETY: our own wait and handle, released once.
            unsafe {
                let _ = UnregisterWaitEx(c.wait, None);
                let _ = CloseHandle(c.process);
            }
        }
    }

    unsafe extern "system" fn exited(context: *mut core::ffi::c_void, _timeout: bool) {
        let thread = context as usize as u32;
        // SAFETY: posting to the watcher thread (fails harmlessly after it exited).
        unsafe {
            let _ = PostThreadMessageW(thread, WM_GAME_EXITED, WPARAM(0), LPARAM(0));
        }
    }

    fn foreground(hwnd: HWND) {
        let mut pid = 0u32;
        // SAFETY: a read-only query.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            return;
        }
        let mut changed = None;
        if let Ok(mut g) = STATE.lock()
            && let Some(st) = g.as_mut()
        {
            if st.current.as_ref().is_some_and(|c| c.pid == pid) {
                return;
            }
            let Some((exe, process)) = exe_of(pid) else {
                return;
            };
            let Some(name) = game_name(&exe) else {
                // Not a game: whatever plays keeps playing (alt-tab to the messenger).
                // SAFETY: closing the handle just opened.
                unsafe {
                    let _ = CloseHandle(process);
                }
                return;
            };
            clear(st);
            let mut wait = HANDLE::default();
            // SAFETY: a one-shot wait on our process handle; its callback only posts.
            let ok = unsafe {
                RegisterWaitForSingleObject(
                    &mut wait,
                    process,
                    Some(exited),
                    Some(st.thread_id as usize as *const _),
                    u32::MAX,
                    WT_EXECUTEONLYONCE,
                )
            }
            .is_ok();
            if ok {
                st.current = Some(Current { pid, process, wait });
            } else {
                // SAFETY: closing the handle just opened.
                unsafe {
                    let _ = CloseHandle(process);
                }
            }
            changed = Some((st.on_change.clone(), name.to_owned()));
        }
        if let Some((cb, name)) = changed {
            cb(Some(name));
        }
    }

    unsafe extern "system" fn on_event(
        _hook: HWINEVENTHOOK,
        _event: u32,
        hwnd: HWND,
        _object: i32,
        _child: i32,
        _thread: u32,
        _time: u32,
    ) {
        foreground(hwnd);
    }

    /// The watcher thread; exists only while the user shares "now playing". Dropping it
    /// removes the hook (the last game is cleared by the caller).
    pub struct Watcher {
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    impl Watcher {
        pub fn start(on_change: impl Fn(Option<String>) + Send + Sync + 'static) -> Option<Self> {
            let (id_tx, id_rx) = std::sync::mpsc::channel();
            let on_change: Arc<dyn Fn(Option<String>) + Send + Sync> = Arc::new(on_change);
            let thread = std::thread::Builder::new()
                .name("tp-now-playing".into())
                .spawn(move || {
                    // SAFETY: a message queue, an out-of-context event hook of this
                    // thread and a standard message loop; all released below.
                    unsafe {
                        let mut msg = MSG::default();
                        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                        let me = GetCurrentThreadId();
                        *STATE.lock().unwrap() = Some(State {
                            thread_id: me,
                            current: None,
                            on_change: on_change.clone(),
                        });
                        let hook = SetWinEventHook(
                            EVENT_SYSTEM_FOREGROUND,
                            EVENT_SYSTEM_FOREGROUND,
                            None,
                            Some(on_event),
                            0,
                            0,
                            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                        );
                        let _ = id_tx.send(me);
                        // What is in front right now counts too.
                        foreground(GetForegroundWindow());
                        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                            if msg.message == WM_GAME_EXITED {
                                let cb = STATE.lock().ok().and_then(|mut g| {
                                    let st = g.as_mut()?;
                                    clear(st);
                                    Some(st.on_change.clone())
                                });
                                if let Some(cb) = cb {
                                    cb(None);
                                }
                            }
                        }
                        if !hook.is_invalid() {
                            let _ = UnhookWinEvent(hook);
                        }
                        if let Some(mut st) = STATE.lock().unwrap().take() {
                            clear(&mut st);
                        }
                    }
                })
                .ok()?;
            let thread_id = id_rx.recv_timeout(Duration::from_secs(2)).ok()?;
            Some(Self {
                thread_id,
                thread: Some(thread),
            })
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            // SAFETY: posting to our own thread id.
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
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
    fn known_games_only_case_insensitive() {
        assert_eq!(game_name("Dota2.exe"), Some("Dota 2"));
        assert_eq!(game_name("cs2.exe"), Some("Counter-Strike 2"));
        assert_eq!(game_name("explorer.exe"), None);
        assert_eq!(game_name("turbo-pancake.exe"), None);
        // Every name fits the server's limit.
        for (exe, name) in GAMES {
            assert!(exe.ends_with(".exe") && *exe == exe.to_lowercase(), "{exe}");
            turbo_pancake_protocol::validate_activity(name).unwrap();
        }
    }
}
