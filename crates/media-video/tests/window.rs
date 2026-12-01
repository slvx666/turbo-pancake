//! Window share (2.x phase 3): a window of another process is listed, its thumbnail
//! shows its picture, a share of it encodes and decodes, and closing the window ends the
//! share with an error. The window is this test binary run again as a helper: a small
//! red window on the secondary monitor's area that never takes focus (`WS_EX_NOACTIVATE`,
//! shown without activation). Skips where the OS cannot capture (no desktop session).

#![cfg(windows)]
#![allow(unsafe_code)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use turbo_pancake_media_video::win::{H264Decoder, startup};
use turbo_pancake_media_video::{
    EncodedFrame, ScreenShare, ShareConfig, ShareSource, ThumbnailGrabber, VideoError, windows,
};

/// Helper process: shows the red window for 6 s.
#[test]
#[ignore]
fn red_window_helper() {
    use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use ::windows::Win32::Graphics::Gdi::{CreateSolidBrush, HBRUSH};
    use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use ::windows::Win32::UI::WindowsAndMessaging::*;
    use ::windows::core::w;

    unsafe extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: default handling of our own window's messages.
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    // SAFETY: a plain window of this helper process; handles live until it exits.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: instance.into(),
            lpszClassName: w!("TpRedWindow"),
            hbrBackground: HBRUSH(
                CreateSolidBrush(::windows::Win32::Foundation::COLORREF(0x0000_20D0)).0,
            ),
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("TpRedWindow"),
            w!("turbo-pancake window share test"),
            WS_OVERLAPPEDWINDOW,
            2100,
            150,
            400,
            300,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut msg = MSG::default();
        while Instant::now() < deadline {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = DestroyWindow(hwnd);
    }
}

#[test]
fn a_window_is_listed_thumbnailed_shared_and_its_closing_ends_the_share() {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "red_window_helper"])
        .spawn()
        .unwrap();
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(5);
    let window = loop {
        if let Some(w) = windows().into_iter().find(|w| w.pid == pid) {
            break w;
        }
        assert!(
            Instant::now() < deadline,
            "the helper's window is not listed"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(window.title, "turbo-pancake window share test");
    assert!(window.exe.ends_with(".exe"), "{}", window.exe);
    assert!(
        !windows().iter().any(|w| w.pid == std::process::id()),
        "not our own"
    );

    // Thumbnail: red.
    let mut grabber = ThumbnailGrabber::new().unwrap();
    let thumb = match grabber.grab(ShareSource::Window(window.handle), 160) {
        Ok(t) => t,
        Err(e) => {
            println!("SKIP: window capture unavailable here: {e}");
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
    };
    assert!(thumb.width <= 160 && thumb.height <= 160 && thumb.width > 0);
    let mid = ((thumb.height / 2 * thumb.width + thumb.width / 2) * 4) as usize;
    let px = &thumb.rgba[mid..mid + 4];
    assert!(
        px[0] > 150 && px[1] < 80 && px[2] < 80,
        "red middle: {px:?}"
    );

    // Share: frames encode and decode.
    let frames = Arc::new(Mutex::new(Vec::<EncodedFrame>::new()));
    let sink = frames.clone();
    let mut config = ShareConfig::hd30(ShareSource::Window(window.handle));
    config.preview = None;
    let share = match ScreenShare::start(
        config,
        Box::new(move |f| {
            sink.lock().unwrap().push(f);
            true
        }),
    ) {
        Ok(s) => s,
        Err(VideoError::NoCodec(what)) => {
            println!("SKIP: no H.264 {what}");
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        Err(e) => panic!("window share: {e}"),
    };
    std::thread::sleep(Duration::from_millis(1500));
    let got = std::mem::take(&mut *frames.lock().unwrap());
    let st = share.stats();
    assert!(got.len() >= 10, "{} frames; {st:?}", got.len());
    assert!(
        st.width <= 400 && st.width >= 300,
        "window-sized picture: {st:?}"
    );
    startup().unwrap();
    let mut decoder = H264Decoder::new(None).unwrap();
    let mut decoded = 0;
    for f in &got {
        decoder.decode(&f.data, f.timestamp).unwrap();
        while decoder.poll_output().is_some() {
            decoded += 1;
        }
    }
    decoded += decoder.drain().unwrap().len();
    assert!(decoded >= 5, "{decoded} decoded");

    // The window goes away: the share ends with a reason.
    let _ = child.kill();
    let _ = child.wait();
    let deadline = Instant::now() + Duration::from_secs(5);
    while share.is_running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!share.is_running(), "a closed window ends the share");
    let err = share.stats().error.unwrap_or_default();
    assert!(err.contains("closed"), "{err}");
}
