//! Windows.Graphics.Capture of a whole monitor (spec §5.1) or, since 2.x phase 3, of one
//! window (a game or an application), and GPU conversion BGRA → NV12 with scaling (D3D11
//! video processor). The CPU never touches pixels: the captured surface is copied into
//! our own texture (so the capture pool gets its buffer back at once) and converted on the
//! GPU for the encoder.
//!
//! A window may change size while it is shared: the frame pool follows the new size, and
//! the picture is copied into the texture of the size the share started with (cropped
//! when bigger, black margins when smaller), so the encoder keeps running. A closed
//! window ends the share with an error the UI shows.

use std::mem::ManuallyDrop;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use std::sync::atomic::{AtomicBool, Ordering};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW,
    HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{BOOL, Interface};

use super::OsContext;
use crate::{MonitorInfo, VideoError};

fn handles() -> Vec<HMONITOR> {
    unsafe extern "system" fn collect(hmon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut Vec<HMONITOR>` passed below, alive for the call.
        let list = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
        list.push(hmon);
        true.into()
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only pushes into the vector that outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut handles as *mut _ as isize),
        );
    }
    handles
}

/// The monitors, in the system's enumeration order (index = position in this list).
pub fn monitors() -> Vec<MonitorInfo> {
    handles()
        .into_iter()
        .enumerate()
        .map(|(index, handle)| {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            let mut mode = DEVMODEW {
                dmSize: size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            // SAFETY: both structs are sized and owned here.
            unsafe {
                let _ = GetMonitorInfoW(handle, &mut info.monitorInfo as *mut MONITORINFO);
                let _ = EnumDisplaySettingsW(
                    windows::core::PCWSTR(info.szDevice.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut mode,
                );
            }
            let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(32);
            let r = info.monitorInfo.rcMonitor;
            MonitorInfo {
                index,
                name: String::from_utf16_lossy(&info.szDevice[..len]),
                x: r.left,
                y: r.top,
                width: (r.right - r.left).max(0) as u32,
                height: (r.bottom - r.top).max(0) as u32,
                refresh_hz: mode.dmDisplayFrequency,
                primary: info.monitorInfo.dwFlags & 1 != 0,
            }
        })
        .collect()
}

pub(crate) fn texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    bind: D3D11_BIND_FLAG,
) -> Result<ID3D11Texture2D, VideoError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex = None;
    // SAFETY: descriptor and out-param owned here.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex)) }.os("CreateTexture2D")?;
    tex.ok_or(VideoError::NoCodec("texture"))
}

/// GPU colour conversion + scaling from a BGRA texture into a small pool of NV12 textures.
pub struct Converter {
    video_context: ID3D11VideoContext1,
    processor: ID3D11VideoProcessor,
    input_view: ID3D11VideoProcessorInputView,
    outputs: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    next: usize,
}

impl Converter {
    /// `source` (BGRA, `src` size) → NV12 `dst` size; `pool` textures rotate so the
    /// encoder can still read one while the next is written.
    pub fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        source: &ID3D11Texture2D,
        src: (u32, u32),
        dst: (u32, u32),
        fps: u32,
        pool: usize,
    ) -> Result<Self, VideoError> {
        Self::with_format(
            device,
            context,
            source,
            src,
            dst,
            fps,
            pool,
            DXGI_FORMAT_NV12,
        )
    }

    /// As [`Converter::new`] with another output format (BGRA for thumbnails).
    #[allow(clippy::too_many_arguments)]
    pub fn with_format(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        source: &ID3D11Texture2D,
        src: (u32, u32),
        dst: (u32, u32),
        fps: u32,
        pool: usize,
        format: DXGI_FORMAT,
    ) -> Result<Self, VideoError> {
        let video_device: ID3D11VideoDevice = device.cast().os("ID3D11VideoDevice")?;
        let video_context: ID3D11VideoContext1 = context.cast().os("ID3D11VideoContext1")?;
        let rate = DXGI_RATIONAL {
            Numerator: fps,
            Denominator: 1,
        };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: src.0,
            InputHeight: src.1,
            OutputFrameRate: rate,
            OutputWidth: dst.0,
            OutputHeight: dst.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        // SAFETY: COM calls with descriptors owned here; views reference live textures.
        unsafe {
            let enumerator = video_device
                .CreateVideoProcessorEnumerator(&desc)
                .os("video processor enumerator")?;
            let processor = video_device
                .CreateVideoProcessor(&enumerator, 0)
                .os("video processor")?;
            let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV {
                        MipSlice: 0,
                        ArraySlice: 0,
                    },
                },
            };
            let mut input_view = None;
            video_device
                .CreateVideoProcessorInputView(source, &enumerator, &in_desc, Some(&mut input_view))
                .os("input view")?;
            let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut outputs = Vec::new();
            for _ in 0..pool.max(1) {
                let tex = texture(device, dst.0, dst.1, format, D3D11_BIND_RENDER_TARGET)?;
                let mut view = None;
                video_device
                    .CreateVideoProcessorOutputView(&tex, &enumerator, &out_desc, Some(&mut view))
                    .os("output view")?;
                outputs.push((tex, view.ok_or(VideoError::NoCodec("output view"))?));
            }
            // A camera's picture arrives as NV12 (studio-range YCbCr), a capture as BGRA.
            let mut src_desc = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut src_desc);
            video_context.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                if src_desc.Format == DXGI_FORMAT_NV12 {
                    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709
                } else {
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
                },
            );
            video_context.VideoProcessorSetOutputColorSpace1(
                &processor,
                if format == DXGI_FORMAT_NV12 {
                    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709
                } else {
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
                },
            );
            Ok(Self {
                video_context,
                processor,
                input_view: input_view.ok_or(VideoError::NoCodec("input view"))?,
                outputs,
                next: 0,
            })
        }
    }

    /// Converts the current source picture into the next pool texture.
    pub fn convert(&mut self) -> Result<ID3D11Texture2D, VideoError> {
        let (tex, view) = &self.outputs[self.next % self.outputs.len()];
        self.next += 1;
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(self.input_view.clone())),
            ..Default::default()
        };
        // SAFETY: the stream holds a cloned view reference, released right after the call.
        let result = unsafe {
            self.video_context.VideoProcessorBlt(
                &self.processor,
                view,
                0,
                std::slice::from_ref(&stream),
            )
        };
        // SAFETY: releases the reference taken above exactly once.
        unsafe { ManuallyDrop::drop(&mut stream.pInputSurface) };
        result.os("VideoProcessorBlt")?;
        Ok(tex.clone())
    }
}

/// A running capture of one monitor or window. New frames are signalled to whoever waits
/// in [`MonitorCapture::wait`]; [`MonitorCapture::take_latest`] copies the newest one into
/// the capture's own texture and drops older ones unseen.
pub struct MonitorCapture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    latest: ID3D11Texture2D,
    /// Clears margins when a shared window became smaller than the share.
    latest_view: Option<ID3D11RenderTargetView>,
    context: ID3D11DeviceContext,
    device: IDirect3DDevice,
    size: (u32, u32),
    /// Size of the frame pool's buffers (a window's current size).
    pool_size: (u32, u32),
    window: bool,
    /// The shared window (0 for a monitor); checked twice a second, as the capture item's
    /// `Closed` event does not reliably fire when the owning process dies.
    hwnd: isize,
    last_alive_check: std::time::Instant,
    closed: Arc<AtomicBool>,
    signal: Arc<(Mutex<u64>, Condvar)>,
    seen: u64,
    pub border_disabled: bool,
}

/// The WinRT device for capture items and frame pools on `device`.
fn winrt_device(device: &ID3D11Device) -> Result<IDirect3DDevice, VideoError> {
    let dxgi: IDXGIDevice = device.cast().os("IDXGIDevice")?;
    // SAFETY: WinRT interop call on a live interface.
    unsafe {
        CreateDirect3D11DeviceFromDXGIDevice(&dxgi)
            .and_then(|d| d.cast())
            .os("WinRT device")
    }
}

impl MonitorCapture {
    pub fn start(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        monitor: usize,
    ) -> Result<Self, VideoError> {
        let handle = *handles()
            .get(monitor)
            .ok_or(VideoError::InvalidConfig("no such monitor"))?;
        // SAFETY: WinRT interop calls on live interfaces.
        let item: GraphicsCaptureItem = unsafe {
            windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .os("capture interop")?
                .CreateForMonitor(handle)
                .os("capture item for monitor")?
        };
        Self::start_item(device, context, item, false)
    }

    /// Captures one window (2.x phase 3) by its native handle.
    pub fn start_window(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        hwnd: isize,
    ) -> Result<Self, VideoError> {
        // SAFETY: WinRT interop calls on live interfaces; a stale handle is refused by
        // the OS with an error.
        let item: GraphicsCaptureItem = unsafe {
            windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .os("capture interop")?
                .CreateForWindow(HWND(hwnd as *mut _))
                .os("capture item for window")?
        };
        let mut capture = Self::start_item(device, context, item, true)?;
        capture.hwnd = hwnd;
        Ok(capture)
    }

    fn start_item(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        item: GraphicsCaptureItem,
        window: bool,
    ) -> Result<Self, VideoError> {
        let winrt_device = winrt_device(device)?;
        let size = item.Size().os("capture size")?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(VideoError::InvalidConfig(
                "the window has no picture (minimised?)",
            ));
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .os("frame pool")?;
        let session = pool.CreateCaptureSession(&item).os("capture session")?;
        let border_disabled = session.SetIsBorderRequired(false).is_ok();
        let _ = session.SetIsCursorCaptureEnabled(true);
        let signal = Arc::new((Mutex::new(0u64), Condvar::new()));
        let handler_signal = signal.clone();
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let (count, cv) = &*handler_signal;
            if let Ok(mut c) = count.lock() {
                *c += 1;
            }
            cv.notify_one();
            Ok(())
        }))
        .os("FrameArrived")?;
        let closed = Arc::new(AtomicBool::new(false));
        let (closed_flag, closed_signal) = (closed.clone(), signal.clone());
        item.Closed(&TypedEventHandler::new(move |_, _| {
            closed_flag.store(true, Ordering::Relaxed);
            closed_signal.1.notify_one();
            Ok(())
        }))
        .os("Closed")?;
        // Even sizes: the encoder needs them, and a window may have odd ones.
        let (w, h) = ((size.Width as u32) & !1, (size.Height as u32) & !1);
        let (w, h) = (w.max(2), h.max(2));
        let latest = texture(
            device,
            w,
            h,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_RENDER_TARGET,
        )?;
        let latest_view = if window {
            let mut view = None;
            // SAFETY: a render target view of our own texture.
            unsafe { device.CreateRenderTargetView(&latest, None, Some(&mut view)) }
                .os("render target view")?;
            view
        } else {
            None
        };
        session.StartCapture().os("StartCapture")?;
        Ok(Self {
            pool,
            session,
            latest,
            latest_view,
            context: context.clone(),
            device: winrt_device,
            size: (w, h),
            pool_size: (size.Width as u32, size.Height as u32),
            window,
            hwnd: 0,
            last_alive_check: std::time::Instant::now(),
            closed,
            signal,
            seen: 0,
            border_disabled,
        })
    }

    /// Captured picture size (the monitor's resolution).
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The texture [`MonitorCapture::take_latest`] copies into (input of a [`Converter`]).
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.latest
    }

    /// Waits up to `timeout` for a frame newer than the last one taken.
    pub fn wait(&mut self, timeout: Duration) {
        let (count, cv) = &*self.signal;
        let Ok(guard) = count.lock() else {
            return;
        };
        if *guard != self.seen {
            return;
        }
        let _ = cv.wait_timeout(guard, timeout);
    }

    /// Copies the newest captured frame (if any arrived) into [`MonitorCapture::texture`].
    /// Returns its capture time (100 ns units of the performance counter) and how many
    /// frames arrived since the last call. Errors when the monitor's resolution changed.
    pub fn take_latest(&mut self) -> Result<Option<(i64, u64)>, VideoError> {
        if self.hwnd != 0 && self.last_alive_check.elapsed() >= Duration::from_millis(500) {
            self.last_alive_check = std::time::Instant::now();
            // SAFETY: a read-only query on a window handle.
            let alive = unsafe {
                windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(HWND(self.hwnd as *mut _)))
            };
            if !alive.as_bool() {
                self.closed.store(true, Ordering::Relaxed);
            }
        }
        if self.closed.load(Ordering::Relaxed) {
            return Err(VideoError::InvalidConfig("the shared window was closed"));
        }
        if let Ok(c) = self.signal.0.lock() {
            self.seen = *c;
        }
        let mut newest = None;
        let mut arrived = 0;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            arrived += 1;
            let content = frame.ContentSize().os("ContentSize")?;
            let content = (content.Width.max(0) as u32, content.Height.max(0) as u32);
            let access: IDirect3DDxgiInterfaceAccess =
                frame.Surface().and_then(|s| s.cast()).os("frame surface")?;
            if !self.window {
                if content != self.size {
                    return Err(VideoError::InvalidConfig(
                        "the monitor's resolution changed during the share",
                    ));
                }
                // SAFETY: GPU copy between two live textures of the same size and format.
                unsafe {
                    let tex: ID3D11Texture2D = access.GetInterface().os("frame texture")?;
                    self.context.CopyResource(&self.latest, &tex);
                }
            } else {
                if content != self.pool_size && content.0 > 0 && content.1 > 0 {
                    // The window changed size: later frames come in buffers of the new size.
                    self.pool
                        .Recreate(
                            &self.device,
                            DirectXPixelFormat::B8G8R8A8UIntNormalized,
                            2,
                            windows::Graphics::SizeInt32 {
                                Width: content.0 as i32,
                                Height: content.1 as i32,
                            },
                        )
                        .os("frame pool resize")?;
                    self.pool_size = content;
                }
                let (w, h) = (content.0.min(self.size.0), content.1.min(self.size.1));
                // SAFETY: GPU copy of the window's part into our texture (inside both).
                unsafe {
                    let tex: ID3D11Texture2D = access.GetInterface().os("frame texture")?;
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    tex.GetDesc(&mut desc);
                    let (w, h) = (w.min(desc.Width), h.min(desc.Height));
                    if (w, h) != self.size
                        && let Some(view) = &self.latest_view
                    {
                        self.context
                            .ClearRenderTargetView(view, &[0.0, 0.0, 0.0, 1.0]);
                    }
                    if w > 0 && h > 0 {
                        let area = D3D11_BOX {
                            left: 0,
                            top: 0,
                            front: 0,
                            right: w,
                            bottom: h,
                            back: 1,
                        };
                        self.context.CopySubresourceRegion(
                            &self.latest,
                            0,
                            0,
                            0,
                            0,
                            &tex,
                            0,
                            Some(&area),
                        );
                    }
                }
            }
            newest = Some(frame.SystemRelativeTime().os("frame time")?.Duration);
        }
        Ok(newest.map(|t| (t, arrived)))
    }
}

impl Drop for MonitorCapture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
