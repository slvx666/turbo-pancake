//! Webcam capture (2.x phase 3.5): Media Foundation source reader bound to our D3D11
//! device, asked for NV12 — the reader converts the camera's own format (NV12, YUY2,
//! MJPG) on the GPU where the driver allows, and its samples are D3D11 surfaces. A reader
//! thread copies the newest picture into the capture's own NV12 texture (GPU copy) and
//! signals; the share pipeline then scales / encodes it like a captured monitor
//! ([`super::share`]), so the camera gets the same two layers and adaptation.
//!
//! Only when a driver hands out system-memory samples is the picture uploaded from the
//! CPU (one `UpdateSubresource` per frame, no conversion on the CPU).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{Interface, PWSTR};

use super::capture::texture;
use super::{OsContext, device_manager, pack, qpc_100ns, startup};
use crate::{CameraInfo, VideoError};

/// Raw COM pointers handed to the reader thread. The device is multithread-protected
/// (see `create_device`), the texture is only written there and read on the GPU.
struct SendBox<T>(T);
// SAFETY: see the type's docs; D3D11 objects of a multithread-protected device may be
// used from any thread.
unsafe impl<T> Send for SendBox<T> {}

impl<T> SendBox<T> {
    /// Moves the whole box into a closure (a field pattern would capture the field alone).
    fn into_inner(self) -> T {
        self.0
    }
}

fn attributes(n: u32) -> Result<IMFAttributes, VideoError> {
    let mut a = None;
    // SAFETY: out-param owned here.
    unsafe { MFCreateAttributes(&mut a, n) }.os("MFCreateAttributes")?;
    a.ok_or(VideoError::NoCodec("attributes"))
}

/// The video capture devices (activation objects) in the system's order.
fn activates() -> Result<Vec<IMFActivate>, VideoError> {
    startup()?;
    let attrs = attributes(1)?;
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: the array is allocated by MF, read once and freed with CoTaskMemFree.
    unsafe {
        attrs
            .SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
            .os("SetGUID")?;
        MFEnumDeviceSources(&attrs, &mut list, &mut count).os("MFEnumDeviceSources")?;
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            if let Some(a) = (*list.add(i)).take() {
                out.push(a);
            }
        }
        if !list.is_null() {
            CoTaskMemFree(Some(list as *const _));
        }
        Ok(out)
    }
}

fn string_of(a: &IMFActivate, key: &windows::core::GUID) -> String {
    let mut p = PWSTR::null();
    let mut len = 0u32;
    // SAFETY: MF allocates the string, we copy and free it.
    unsafe {
        if a.GetAllocatedString(key, &mut p, &mut len).is_err() || p.is_null() {
            return String::new();
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len as usize));
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// The cameras, in the system's order (index = position in this list). Empty when there
/// are none or Media Foundation is not available.
pub fn cameras() -> Vec<CameraInfo> {
    activates()
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(index, a)| CameraInfo {
            index,
            name: string_of(a, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME),
            id: string_of(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK),
        })
        .collect()
}

/// One native format of a camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mode {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// 0 = NV12, 1 = YUY2, 2 = MJPG, 3 = anything else.
    pub cost: u8,
}

/// The native mode closest to `want` (size, rate): a rate near the wanted one first
/// (never a slideshow when a fluent mode exists), then the size nearest to the wanted
/// area (bigger is fine: the pipeline scales on the GPU), then the cheapest format.
pub(crate) fn choose_mode(modes: &[Mode], want: (u32, u32, u32)) -> Option<usize> {
    let target_area = f64::from(want.0) * f64::from(want.1);
    let want_fps = f64::from(want.2.max(1));
    modes
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let key = |m: &Mode| {
                let fluent = m.fps + 0.5 >= want_fps.min(24.0);
                let area = f64::from(m.width) * f64::from(m.height);
                // Smaller than wanted counts double: detail cannot be added later.
                let size = if area < target_area {
                    (target_area - area) * 2.0
                } else {
                    area - target_area
                };
                let rate = (m.fps - want_fps).abs();
                (u8::from(!fluent), size, rate, m.cost)
            };
            let (ka, kb) = (key(a), key(b));
            ka.0.cmp(&kb.0)
                .then(ka.1.total_cmp(&kb.1))
                .then(ka.2.total_cmp(&kb.2))
                .then(ka.3.cmp(&kb.3))
        })
        .map(|(i, _)| i)
}

fn mode_of(t: &IMFMediaType) -> Option<Mode> {
    // SAFETY: attribute reads on a live media type.
    unsafe {
        let size = t.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
        let rate = t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(pack(30, 1));
        let sub = t.GetGUID(&MF_MT_SUBTYPE).ok()?;
        let (num, den) = ((rate >> 32) as u32, rate as u32);
        let cost = if sub == MFVideoFormat_NV12 {
            0
        } else if sub == MFVideoFormat_YUY2 {
            1
        } else if sub == MFVideoFormat_MJPG {
            2
        } else {
            3
        };
        Some(Mode {
            width: (size >> 32) as u32,
            height: size as u32,
            fps: f64::from(num) / f64::from(den.max(1)),
            cost,
        })
    }
}

#[derive(Default)]
struct Shared {
    count: u64,
    time: i64,
    error: Option<String>,
    done: bool,
}

/// A running camera. Same use as a monitor capture: [`CameraCapture::wait`], then
/// [`CameraCapture::take_latest`], then convert [`CameraCapture::texture`].
pub struct CameraCapture {
    latest: ID3D11Texture2D,
    size: (u32, u32),
    fps: f64,
    name: String,
    signal: Arc<(Mutex<Shared>, Condvar)>,
    seen: u64,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl CameraCapture {
    /// Opens camera `index` ([`cameras`]) in the native mode closest to `want`
    /// (width, height, fps) and starts reading.
    pub fn start(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        index: usize,
        want: (u32, u32, u32),
    ) -> Result<Self, VideoError> {
        let list = activates()?;
        let activate = list
            .get(index)
            .ok_or(VideoError::InvalidConfig("no such camera"))?;
        let name = string_of(activate, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
        // SAFETY: MF calls on live objects; out-params owned here.
        let (reader, mode) = unsafe {
            let source: IMFMediaSource = activate
                .ActivateObject()
                .map_err(|e| busy_or(e, "camera"))?;
            let attrs = attributes(4)?;
            let manager = device_manager(device)?;
            attrs
                .SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)
                .os("D3D manager")?;
            attrs
                .SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)
                .os("advanced processing")?;
            attrs
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .os("hardware transforms")?;
            let reader = MFCreateSourceReaderFromMediaSource(&source, &attrs)
                .os("MFCreateSourceReaderFromMediaSource")?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let mut natives = Vec::new();
            let mut modes = Vec::new();
            for i in 0..512 {
                let Ok(t) = reader.GetNativeMediaType(stream, i) else {
                    break;
                };
                if let Some(m) = mode_of(&t)
                    && m.width >= 16
                    && m.height >= 16
                {
                    natives.push(t);
                    modes.push(m);
                }
            }
            let pick = choose_mode(&modes, want).ok_or(VideoError::InvalidConfig(
                "the camera offers no video format",
            ))?;
            reader
                .SetCurrentMediaType(stream, None, &natives[pick])
                .os("camera format")?;
            let mode = modes[pick];
            let out = MFCreateMediaType().os("MFCreateMediaType")?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .os("major type")?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
                .os("subtype")?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, pack(mode.width, mode.height))
                .os("frame size")?;
            if let Ok(rate) = natives[pick].GetUINT64(&MF_MT_FRAME_RATE) {
                let _ = out.SetUINT64(&MF_MT_FRAME_RATE, rate);
            }
            reader
                .SetCurrentMediaType(stream, None, &out)
                .os("NV12 output")?;
            (reader, mode)
        };
        let size = (mode.width & !1, mode.height & !1);
        let latest = texture(
            device,
            size.0,
            size.1,
            DXGI_FORMAT_NV12,
            // No binding: a video processor input view refuses NV12 shader resources.
            D3D11_BIND_FLAG(0),
        )?;
        let signal = Arc::new((Mutex::new(Shared::default()), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let job = SendBox((reader, latest.clone(), context.clone()));
        let (sig, halt) = (signal.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("tp-camera".into())
            .spawn(move || {
                let (reader, latest, context) = job.into_inner();
                let _ = startup();
                let result = read_loop(&reader, &latest, &context, size, &sig, &halt);
                let (lock, cv) = &*sig;
                if let Ok(mut s) = lock.lock() {
                    if let Err(e) = result {
                        s.error = Some(e);
                    }
                    s.done = true;
                }
                cv.notify_all();
            })
            .map_err(|e| VideoError::Os {
                context: "camera thread",
                message: e.to_string(),
            })?;
        Ok(Self {
            latest,
            size,
            fps: mode.fps,
            name,
            signal,
            seen: 0,
            stop,
            thread: Some(thread),
        })
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The camera's native frame rate in the chosen mode.
    pub fn fps(&self) -> f64 {
        self.fps
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The NV12 texture [`CameraCapture::take_latest`] fills.
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.latest
    }

    pub fn wait(&mut self, timeout: Duration) {
        let (lock, cv) = &*self.signal;
        let Ok(guard) = lock.lock() else {
            return;
        };
        if guard.count != self.seen || guard.done {
            return;
        }
        let _ = cv.wait_timeout(guard, timeout);
    }

    /// Capture time and number of pictures since the last call, if a new one arrived.
    /// Errors once the camera stopped (unplugged, taken by another program).
    pub fn take_latest(&mut self) -> Result<Option<(i64, u64)>, VideoError> {
        let (lock, _) = &*self.signal;
        let s = lock
            .lock()
            .map_err(|_| VideoError::InvalidConfig("camera"))?;
        if s.done {
            return Err(VideoError::Os {
                context: "camera",
                message: s
                    .error
                    .clone()
                    .unwrap_or_else(|| "the camera stopped".into()),
            });
        }
        if s.count == self.seen {
            return Ok(None);
        }
        let arrived = s.count - self.seen;
        self.seen = s.count;
        Ok(Some((s.time, arrived)))
    }
}

impl Drop for CameraCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The reader returns with the next picture (a frame interval). A camera that
        // hangs inside its driver must not hang the caller: give it two seconds, then
        // leave the thread to finish on its own.
        let (lock, cv) = &*self.signal;
        if let Ok(guard) = lock.lock() {
            let _ = cv.wait_timeout_while(guard, Duration::from_secs(2), |s| !s.done);
        }
        if let Some(t) = self.thread.take()
            && t.is_finished()
        {
            let _ = t.join();
        }
    }
}

fn busy_or(e: windows::core::Error, what: &str) -> VideoError {
    // MF_E_HW_MFT_FAILED_START_STREAMING / access denied: another program holds the camera
    // or privacy settings block it.
    VideoError::Os {
        context: "camera",
        message: format!(
            "{what}: {} (занята другой программой или запрещена в настройках конфиденциальности Windows?)",
            e.message()
        ),
    }
}

fn read_loop(
    reader: &IMFSourceReader,
    latest: &ID3D11Texture2D,
    context: &ID3D11DeviceContext,
    size: (u32, u32),
    signal: &Arc<(Mutex<Shared>, Condvar)>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    while !stop.load(Ordering::Relaxed) {
        let mut flags = 0u32;
        let mut ts = 0i64;
        let mut sample = None;
        // SAFETY: synchronous read with out-params owned here.
        unsafe {
            reader
                .ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
                .map_err(|e| e.message().to_string())?;
        }
        if flags & (MF_SOURCE_READERF_ERROR.0 as u32 | MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0
        {
            return Err("камера отключена".into());
        }
        let Some(sample) = sample else {
            continue; // stream tick (a gap): nothing to show
        };
        let at = qpc_100ns();
        // SAFETY: the buffer and its surface are alive for the copy.
        unsafe {
            let buffer = sample
                .GetBufferByIndex(0)
                .map_err(|e| e.message().to_string())?;
            if let Ok(dxgi) = buffer.cast::<IMFDXGIBuffer>() {
                let mut raw = std::ptr::null_mut();
                dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)
                    .map_err(|e| e.message().to_string())?;
                let tex = ID3D11Texture2D::from_raw(raw);
                let sub = dxgi.GetSubresourceIndex().unwrap_or(0);
                let area = D3D11_BOX {
                    left: 0,
                    top: 0,
                    front: 0,
                    right: size.0,
                    bottom: size.1,
                    back: 1,
                };
                context.CopySubresourceRegion(latest, 0, 0, 0, 0, &tex, sub, Some(&area));
            } else {
                // System memory: NV12 rows of `pitch` bytes, chroma right after the luma.
                let (mut ptr, mut pitch) = (std::ptr::null_mut(), 0i32);
                let b2d = buffer.cast::<IMF2DBuffer>().ok();
                let locked = match &b2d {
                    Some(b) => b.Lock2D(&mut ptr, &mut pitch).is_ok(),
                    None => {
                        let mut len = 0u32;
                        pitch = size.0 as i32;
                        buffer.Lock(&mut ptr, None, Some(&mut len)).is_ok()
                            && len as usize >= (size.0 * size.1 * 3 / 2) as usize
                    }
                };
                if locked && pitch > 0 {
                    context.UpdateSubresource(latest, 0, None, ptr as *const _, pitch as u32, 0);
                }
                match &b2d {
                    Some(b) => {
                        let _ = b.Unlock2D();
                    }
                    None => {
                        let _ = buffer.Unlock();
                    }
                }
            }
        }
        let (lock, cv) = &**signal;
        if let Ok(mut s) = lock.lock() {
            s.count += 1;
            s.time = at;
        }
        cv.notify_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Mode, choose_mode};

    fn m(width: u32, height: u32, fps: f64, cost: u8) -> Mode {
        Mode {
            width,
            height,
            fps,
            cost,
        }
    }

    #[test]
    fn picks_the_fluent_mode_nearest_the_wanted_size() {
        let modes = [
            m(1920, 1080, 5.0, 1),  // big but a slideshow (YUY2 over USB 2)
            m(1920, 1080, 30.0, 2), // MJPG full rate
            m(1280, 720, 30.0, 2),
            m(1280, 720, 10.0, 1),
            m(640, 480, 30.0, 1),
        ];
        assert_eq!(choose_mode(&modes, (1280, 720, 30)), Some(2));
        // Smaller than wanted is worse than somewhat bigger.
        assert_eq!(choose_mode(&modes, (1600, 900, 30)), Some(1));
        assert_eq!(choose_mode(&modes, (640, 360, 30)), Some(4));
        assert_eq!(choose_mode(&[], (640, 360, 30)), None);
    }

    #[test]
    fn same_mode_in_two_formats_takes_the_cheaper() {
        let modes = [m(1280, 720, 30.0, 2), m(1280, 720, 30.0, 0)];
        assert_eq!(choose_mode(&modes, (1280, 720, 30)), Some(1));
    }

    /// The camera's NV12 picture goes through the GPU converter as studio-range YCbCr:
    /// white stays white, black stays black, and the size is scaled (WARP on CI).
    #[test]
    #[allow(unsafe_code)]
    fn nv12_camera_picture_converts_on_the_gpu() {
        use super::super::capture::{Converter, texture};
        use super::super::sources::read_back;
        use super::super::{create_device, startup};
        use windows::Win32::Graphics::Direct3D11::*;
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12,
        };
        startup().unwrap();
        let (device, context, _) = create_device().unwrap();
        let (w, h) = (640u32, 360u32);
        let nv12 = texture(&device, w, h, DXGI_FORMAT_NV12, D3D11_BIND_FLAG(0)).unwrap();
        // Left half white (Y 235), right half black (Y 16), no colour.
        let mut data = vec![128u8; (w * h * 3 / 2) as usize];
        for y in 0..h {
            for x in 0..w {
                data[(y * w + x) as usize] = if x < w / 2 { 235 } else { 16 };
            }
        }
        // SAFETY: the buffer holds a full NV12 picture with rows of `w` bytes.
        unsafe { context.UpdateSubresource(&nv12, 0, None, data.as_ptr() as *const _, w, 0) };
        let conv = Converter::with_format(
            &device,
            &context,
            &nv12,
            (w, h),
            (160, 90),
            30,
            1,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        );
        // Some adapters (CI's WARP) have no D3D11 video device: nothing to check there.
        let mut conv = match conv {
            Ok(c) => c,
            Err(crate::VideoError::Os {
                context: "ID3D11VideoDevice",
                ..
            }) => {
                eprintln!("skipped: no D3D11 video device on this adapter");
                return;
            }
            Err(e) => panic!("converter: {e}"),
        };
        let out = conv.convert().unwrap();
        let t = read_back(&device, &context, &out, (160, 90)).unwrap();
        let px = |x: u32, y: u32| {
            let i = ((y * 160 + x) * 4) as usize;
            [t.rgba[i], t.rgba[i + 1], t.rgba[i + 2]]
        };
        let (white, black) = (px(20, 45), px(140, 45));
        assert!(white.iter().all(|&c| c > 235), "white: {white:?}");
        assert!(black.iter().all(|&c| c < 20), "black: {black:?}");
    }

    #[test]
    fn only_slow_modes_still_give_a_picture() {
        let modes = [m(640, 480, 15.0, 1), m(320, 240, 15.0, 1)];
        assert_eq!(choose_mode(&modes, (1280, 720, 30)), Some(0));
    }
}
