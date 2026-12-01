//! The incoming call card's window (FEATURES_PLAN 2.5): a small borderless window above
//! every other window (games included) that never takes the keyboard focus, in the
//! bottom-right corner of the work area of the monitor with the main window.

/// Gap between the card and the work area's edges, physical px.
pub const MARGIN: i32 = 16;

/// Where the card of `size` goes in a work area `(left, top, right, bottom)`.
pub fn corner(work: (i32, i32, i32, i32), size: (i32, i32)) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    (
        (right - size.0 - MARGIN).max(left),
        (bottom - size.1 - MARGIN).max(top),
    )
}

/// Picture-in-picture (2.x phase 3.6): `win` above every other window in the corner of
/// the monitor that shows `near` (`on`), or an ordinary window again. Unlike the call
/// card it can be clicked and dragged. `false` where this is not possible.
pub fn pip(win: isize, near: isize, size: (i32, i32), on: bool) -> bool {
    imp::pip(win, near, size, on)
}

/// Makes `card` a no-activate topmost tool window and puts it into the corner of the
/// monitor that shows `near` (the main window). `false` where this is not possible.
pub fn place(card: isize, near: isize, size: (i32, i32)) -> bool {
    imp::place(card, near, size)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetWindowLongPtrW, SetWindowPos, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    };

    pub fn pip(win: isize, near: isize, size: (i32, i32), on: bool) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{HWND_NOTOPMOST, SWP_NOMOVE};
        if win == 0 {
            return false;
        }
        let hwnd = HWND(win as *mut core::ffi::c_void);
        // SAFETY: plain Win32 calls on window handles of this process.
        unsafe {
            if !on {
                return SetWindowPos(
                    hwnd,
                    Some(HWND_NOTOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
                .is_ok();
            }
            let monitor = MonitorFromWindow(
                HWND(near as *mut core::ffi::c_void),
                MONITOR_DEFAULTTONEAREST,
            );
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return false;
            }
            let work = info.rcWork;
            let (x, y) = super::corner((work.left, work.top, work.right, work.bottom), size);
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            )
            .is_ok()
        }
    }

    pub fn place(card: isize, near: isize, size: (i32, i32)) -> bool {
        if card == 0 {
            return false;
        }
        let card = HWND(card as *mut core::ffi::c_void);
        let near = HWND(near as *mut core::ffi::c_void);
        // SAFETY: plain Win32 calls on window handles of this process; the monitor info
        // struct is initialised with its size as the API requires.
        unsafe {
            let style = GetWindowLongPtrW(card, GWL_EXSTYLE);
            let wanted =
                style | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
            if wanted != style {
                SetWindowLongPtrW(card, GWL_EXSTYLE, wanted);
            }
            let monitor = MonitorFromWindow(near, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let work: RECT = if GetMonitorInfoW(monitor, &mut info).as_bool() {
                info.rcWork
            } else {
                return false;
            };
            let (x, y) = super::corner((work.left, work.top, work.right, work.bottom), size);
            SetWindowPos(
                card,
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .is_ok()
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn place(_card: isize, _near: isize, _size: (i32, i32)) -> bool {
        false
    }
    pub fn pip(_win: isize, _near: isize, _size: (i32, i32), _on: bool) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_sits_in_the_bottom_right_corner_of_the_work_area() {
        // Second monitor to the right, taskbar at the bottom (40 px).
        assert_eq!(
            corner((1920, 0, 3840, 1040), (340, 160)),
            (3840 - 340 - MARGIN, 1040 - 160 - MARGIN)
        );
        // A work area smaller than the card: its top-left corner.
        assert_eq!(corner((0, 0, 200, 100), (340, 160)), (0, 0));
    }
}
