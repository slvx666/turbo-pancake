//! What can be shared besides monitors (2.x phase 3): the windows a user sees in the
//! taskbar, and small live pictures of every source for the share picker.
//!
//! Thumbnails are taken only while the picker is open, one source at a time on the
//! picker's own thread: a short Windows.Graphics.Capture session per source, the newest
//! frame scaled on the GPU (video processor, BGRA) to at most `max_side`, then one small
//! read-back. A minimised window delivers no frame (its thumbnail stays empty).

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

use super::capture::{Converter, MonitorCapture};
use super::{OsContext, create_device, startup};
use crate::adapt::fit;
use crate::{ShareSource, Thumbnail, VideoError, WindowInfo};

/// Shell windows that are visible but are not applications.
const SHELL_CLASSES: [&str; 4] = [
    "Progman",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "WorkerW",
];

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: the buffer outlives the call.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn exe_name(pid: u32) -> String {
    // SAFETY: a limited query handle, closed below; the buffer outlives the call.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().unwrap_or("").to_owned()
    }
}

/// Top-level windows of other applications a user would pick: visible, not cloaked (other
/// virtual desktops, suspended apps), not tool windows or owned dialogs, with a title.
/// Our own windows are left out.
pub fn windows() -> Vec<WindowInfo> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut Vec<HWND>` passed below, alive for the call.
        let list = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        list.push(hwnd);
        true.into()
    }
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes into the vector that outlives the call.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut handles as *mut _ as isize));
    }
    // SAFETY: plain query of our own id.
    let own = unsafe { GetCurrentProcessId() };
    let mut out = Vec::new();
    for hwnd in handles {
        // SAFETY: read-only queries on a window handle (a vanished window answers zero).
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                continue;
            }
            if GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
                continue;
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW.0 != 0 {
                continue;
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut _,
                size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
            {
                continue;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                continue;
            }
            let mut title = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(hwnd, &mut title);
            let title = String::from_utf16_lossy(&title[..n.max(0) as usize])
                .trim()
                .to_owned();
            if title.is_empty() || SHELL_CLASSES.contains(&class_name(hwnd).as_str()) {
                continue;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == own || pid == 0 {
                continue;
            }
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let (width, height) = (
                (r.right - r.left).max(0) as u32,
                (r.bottom - r.top).max(0) as u32,
            );
            let minimized = IsIconic(hwnd).as_bool();
            if !minimized && (width < 64 || height < 48) {
                continue;
            }
            out.push(WindowInfo {
                handle: hwnd.0 as isize,
                title,
                pid,
                exe: exe_name(pid),
                width,
                height,
                minimized,
            });
        }
    }
    out
}

/// Takes thumbnails of share sources on one D3D11 device (keep it while the picker is
/// open; drop it when it closes).
pub struct ThumbnailGrabber {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl ThumbnailGrabber {
    pub fn new() -> Result<Self, VideoError> {
        startup()?;
        let (device, context, _) = create_device()?;
        Ok(Self { device, context })
    }

    /// The newest picture of `source`, at most `max_side` on its longest side. Waits at
    /// most ≈ 250 ms for a frame (a minimised window gives none: an error).
    pub fn grab(&mut self, source: ShareSource, max_side: u32) -> Result<Thumbnail, VideoError> {
        let mut capture = match source {
            ShareSource::Monitor(i) => MonitorCapture::start(&self.device, &self.context, i)?,
            ShareSource::Window(h) => MonitorCapture::start_window(&self.device, &self.context, h)?,
            ShareSource::Camera(_) | ShareSource::Synthetic => {
                return Err(VideoError::InvalidConfig("no thumbnail of this source"));
            }
        };
        let deadline = Instant::now() + Duration::from_millis(250);
        loop {
            if capture.take_latest()?.is_some() {
                break;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(VideoError::InvalidConfig("no picture (minimised?)"));
            }
            capture.wait(left.min(Duration::from_millis(20)));
        }
        let src = capture.size();
        let (w, h) = fit(src, (max_side.max(16), max_side.max(16)));
        let mut scaler = Converter::with_format(
            &self.device,
            &self.context,
            capture.texture(),
            src,
            (w, h),
            30,
            1,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?;
        let small = scaler.convert()?;
        read_back(&self.device, &self.context, &small, (w, h))
    }
}

/// Copies a small BGRA texture to the CPU as RGBA.
pub(crate) fn read_back(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    (w, h): (u32, u32),
) -> Result<Thumbnail, VideoError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut staging = None;
    // SAFETY: descriptor and out-param owned here; the mapping is released below.
    unsafe {
        device
            .CreateTexture2D(&desc, None, Some(&mut staging))
            .os("staging texture")?;
        let staging = staging.ok_or(VideoError::NoCodec("staging texture"))?;
        context.CopyResource(&staging, tex);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .os("Map")?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let row = std::slice::from_raw_parts(
                (mapped.pData as *const u8).add(y * mapped.RowPitch as usize),
                w as usize * 4,
            );
            for px in row.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
        context.Unmap(&staging, 0);
        Ok(Thumbnail {
            width: w,
            height: h,
            rgba,
        })
    }
}

/// A live small picture of a camera (2.x phase 3.5: the preview in the settings and the
/// user's own tile while the camera is on): its own thread opens the camera, scales on
/// the GPU and reads back ≈ `max_side` px at `fps`. Pictures go to `deliver` (must not
/// block); an error ends the thread and is passed as `Err` once. Stops when dropped.
pub struct CameraPreview {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl CameraPreview {
    pub fn start(
        index: usize,
        max_side: u32,
        fps: u32,
        mut deliver: impl FnMut(Result<Thumbnail, VideoError>) + Send + 'static,
    ) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let halt = stop.clone();
        let thread = std::thread::Builder::new()
            .name("tp-camera-preview".into())
            .spawn(move || {
                let mut run = || -> Result<(), VideoError> {
                    startup()?;
                    let (device, context, _) = create_device()?;
                    let side = max_side.max(16);
                    let mut cam = super::camera::CameraCapture::start(
                        &device,
                        &context,
                        index,
                        (side * 2, side * 2 * 9 / 16, fps.max(1)),
                    )?;
                    let src = cam.size();
                    let (w, h) = fit(src, (side, side));
                    let mut scaler = Converter::with_format(
                        &device,
                        &context,
                        cam.texture(),
                        src,
                        (w, h),
                        fps.max(1),
                        1,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                    )?;
                    let interval = Duration::from_millis(1000 / u64::from(fps.clamp(1, 60)));
                    let mut last = Instant::now() - interval;
                    while !halt.load(Ordering::Relaxed) {
                        cam.wait(Duration::from_millis(50));
                        if cam.take_latest()?.is_none() || last.elapsed() < interval {
                            continue;
                        }
                        last = Instant::now();
                        let small = scaler.convert()?;
                        deliver(Ok(read_back(&device, &context, &small, (w, h))?));
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    deliver(Err(e));
                }
            })
            .ok();
        Self { stop, thread }
    }
}

impl Drop for CameraPreview {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
