//! 2.x phase 3.5 (FEATURES_PLAN 3.5): the webcam in the interface — the camera list and
//! choice, the "Камера" buttons, the live preview in the settings, and which camera tiles
//! are visible (only those are received and decoded). Camera listing and the preview run
//! off the UI thread; the UI thread only takes their results.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, SharedPixelBuffer, VecModel};
use turbo_pancake_desktop::session::{Command as MediaCommand, CommandSender};
use turbo_pancake_media_video::{CameraInfo, Thumbnail};
use turbo_pancake_messenger_client::api::ServerInfo;

use crate::{MainWindow, X3};

/// The settings preview's picture size and rate.
const PREVIEW_SIDE: u32 = 320;
const PREVIEW_FPS: u32 = 15;
/// More members than this: everybody's camera comes in the low layer (small tiles).
pub const LARGE_TILES_UP_TO: usize = 4;

type PreviewResult = Arc<Mutex<Option<Result<Thumbnail, String>>>>;

#[derive(Default)]
struct X35State {
    media: Option<CommandSender>,
    cameras: Vec<CameraInfo>,
    #[cfg(windows)]
    preview: Option<turbo_pancake_media_video::CameraPreview>,
    preview_result: PreviewResult,
    preview_timer: Option<slint::Timer>,
    refresh_timer: Option<slint::Timer>,
    /// (high, low) last sent to the session.
    view_told: Option<(Vec<String>, Vec<String>)>,
}

thread_local! {
    static S: RefCell<X35State> = RefCell::new(X35State::default());
}

fn media(cmd: MediaCommand) {
    S.with_borrow(|s| {
        if let Some(m) = &s.media {
            m.send(cmd);
        }
    });
}

/// Which members' cameras to receive, large or small (pure, unit-tested): nothing while
/// the call screen is hidden (except the camera shown over other windows); small tiles
/// in a strip under a watched share or with many people; large tiles otherwise.
pub fn camera_view(
    call_screen: bool,
    watching_share: bool,
    members_with_camera: &[String],
    member_count: usize,
    pip_peer: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    let mut high = Vec::new();
    let mut low = Vec::new();
    if call_screen {
        if watching_share || member_count + 1 > LARGE_TILES_UP_TO {
            low.extend(members_with_camera.iter().cloned());
        } else {
            high.extend(members_with_camera.iter().cloned());
        }
    }
    // The camera over other windows is large however small its tile is.
    if let Some(p) = pip_peer
        && members_with_camera.iter().any(|m| m == p)
    {
        low.retain(|m| m != p);
        if !high.iter().any(|m| m == p) {
            high.push(p.to_owned());
        }
    }
    (high, low)
}

/// Tells the session which camera tiles are visible (only when that changed).
pub fn sync_view(view: (Vec<String>, Vec<String>)) {
    let changed = S.with_borrow_mut(|s| {
        if s.view_told.as_ref() == Some(&view) {
            false
        } else {
            s.view_told = Some(view.clone());
            true
        }
    });
    if changed {
        media(MediaCommand::SetCameraView {
            high: view.0,
            low: view.1,
        });
    }
}

fn image_of(t: &Thumbnail) -> slint::Image {
    slint::Image::from_rgba8(SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &t.rgba, t.width, t.height,
    ))
}

/// Lists the cameras off the UI thread and shows them; keeps the remembered choice.
fn refresh_cameras(w: &MainWindow) {
    let weak = w.as_weak();
    let _ = std::thread::Builder::new()
        .name("tp-camera-list".into())
        .spawn(move || {
            #[cfg(windows)]
            let list = turbo_pancake_media_video::cameras();
            #[cfg(not(windows))]
            let list: Vec<CameraInfo> = Vec::new();
            let _ = weak.upgrade_in_event_loop(move |w| show_cameras(&w, list));
        });
}

fn show_cameras(w: &MainWindow, list: Vec<CameraInfo>) {
    let same = S.with_borrow(|s| s.cameras == list);
    if same {
        return;
    }
    let chosen = crate::app_settings_snapshot()
        .map(|s| s.camera)
        .unwrap_or_default();
    let index = list
        .iter()
        .position(|c| !chosen.is_empty() && c.id == chosen)
        .unwrap_or(0);
    let names: Vec<slint::SharedString> = list.iter().map(|c| c.name.as_str().into()).collect();
    let x = w.global::<X3>();
    x.set_cameras(ModelRc::new(VecModel::from(names)));
    x.set_camera_index(index as i32);
    S.with_borrow_mut(|s| s.cameras = list);
}

/// The camera chosen in the settings (its index in the system's list now).
fn chosen_index(w: &MainWindow) -> Option<usize> {
    let i = usize::try_from(w.global::<X3>().get_camera_index()).ok()?;
    S.with_borrow(|s| (i < s.cameras.len()).then_some(s.cameras[i].index))
}

fn stop_preview(w: &MainWindow) {
    S.with_borrow_mut(|s| {
        #[cfg(windows)]
        {
            s.preview = None;
        }
        s.preview_timer = None;
        *s.preview_result.lock().unwrap() = None;
    });
    let x = w.global::<X3>();
    x.set_camera_preview(false);
    if !x.get_camera_on() {
        x.set_has_camera_self(false);
    }
}

fn start_preview(w: &MainWindow) {
    let Some(index) = chosen_index(w) else {
        return;
    };
    stop_preview(w);
    let result: PreviewResult = Arc::default();
    #[cfg(windows)]
    {
        let sink = result.clone();
        let preview = turbo_pancake_media_video::CameraPreview::start(
            index,
            PREVIEW_SIDE,
            PREVIEW_FPS,
            move |r| {
                *sink.lock().unwrap() = Some(r.map_err(|e| e.to_string()));
            },
        );
        S.with_borrow_mut(|s| s.preview = Some(preview));
    }
    #[cfg(not(windows))]
    let _ = index;
    let timer = slint::Timer::default();
    let (weak, slot) = (w.as_weak(), result.clone());
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(1000 / u64::from(PREVIEW_FPS)),
        move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let Some(r) = slot.lock().unwrap().take() else {
                return;
            };
            let x = w.global::<X3>();
            match r {
                Ok(t) => {
                    x.set_camera_self(image_of(&t));
                    x.set_has_camera_self(true);
                    x.set_camera_note("".into());
                }
                Err(e) => {
                    x.set_camera_note(format!("Камера недоступна: {e}").into());
                    stop_preview(&w);
                }
            }
        },
    );
    S.with_borrow_mut(|s| {
        s.preview_result = result;
        s.preview_timer = Some(timer);
    });
    let x = w.global::<X3>();
    x.set_camera_preview(true);
    x.set_camera_note("".into());
}

pub fn wire(w: &MainWindow, media_tx: Option<CommandSender>) {
    S.with_borrow_mut(|s| s.media = media_tx);
    refresh_cameras(w);
    let x = w.global::<X3>();
    let weak = w.as_weak();
    x.on_cameras_refresh(move || {
        if let Some(w) = weak.upgrade() {
            refresh_cameras(&w);
        }
    });
    let weak = w.as_weak();
    x.on_camera_toggle(move || {
        let Some(w) = weak.upgrade() else {
            return;
        };
        let x = w.global::<X3>();
        if x.get_camera_on() {
            media(MediaCommand::StopCamera);
            x.set_camera_on(false);
            x.set_has_camera_self(false);
        } else if let Some(index) = chosen_index(&w) {
            // The camera opens once: the settings preview gives it up first.
            stop_preview(&w);
            media(MediaCommand::StartCamera(index));
            x.set_camera_on(true);
        } else {
            refresh_cameras(&w);
        }
    });
    let weak = w.as_weak();
    x.on_camera_selected(move |i| {
        let Some(w) = weak.upgrade() else {
            return;
        };
        let id = S.with_borrow(|s| {
            usize::try_from(i)
                .ok()
                .and_then(|i| s.cameras.get(i))
                .map(|c| c.id.clone())
        });
        if let Some(id) = id {
            crate::app_setting(|s| s.camera = id);
        }
        let x = w.global::<X3>();
        if x.get_camera_on()
            && let Some(index) = chosen_index(&w)
        {
            media(MediaCommand::StartCamera(index));
        } else if x.get_camera_preview() {
            start_preview(&w);
        }
    });
    let weak = w.as_weak();
    x.on_camera_preview_changed(move |on| {
        if let Some(w) = weak.upgrade() {
            if on {
                start_preview(&w);
            } else {
                stop_preview(&w);
            }
        }
    });
    // A camera plugged in later appears while the settings are open.
    let timer = slint::Timer::default();
    let weak = w.as_weak();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(5),
        move || {
            if let Some(w) = weak.upgrade()
                && w.get_app_settings_open()
                && w.get_settings_section() == 3
            {
                refresh_cameras(&w);
            }
        },
    );
    S.with_borrow_mut(|s| s.refresh_timer = Some(timer));
}

/// What the server can do: cameras need the `camera` feature (an older SFU would misread
/// the camera m-lines, so the session offers them only then).
pub fn server(w: &MainWindow, info: &ServerInfo) {
    let can = info.has("camera");
    w.global::<X3>().set_can_camera(can);
    media(MediaCommand::SetCameraSupport(can));
}

/// The session's view of our camera (every status tick).
pub fn media_update(w: &MainWindow, camera_running: bool) {
    let x = w.global::<X3>();
    // The button follows what really runs (a camera that failed turns it off).
    if x.get_camera_on() != camera_running {
        x.set_camera_on(camera_running);
        if !camera_running && !x.get_camera_preview() {
            x.set_has_camera_self(false);
        }
    }
}

pub fn signed_out(w: &MainWindow) {
    stop_preview(w);
    let x = w.global::<X3>();
    if x.get_camera_on() {
        media(MediaCommand::StopCamera);
        x.set_camera_on(false);
    }
    S.with_borrow_mut(|s| s.view_told = None);
}

#[cfg(test)]
mod tests {
    use super::camera_view;

    fn v(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn hidden_call_screen_receives_no_cameras() {
        assert_eq!(
            camera_view(false, false, &v(&["a", "b"]), 2, None),
            (v(&[]), v(&[]))
        );
    }

    #[test]
    fn few_people_get_large_tiles_many_get_small() {
        assert_eq!(
            camera_view(true, false, &v(&["a"]), 1, None),
            (v(&["a"]), v(&[]))
        );
        assert_eq!(
            camera_view(true, false, &v(&["a", "b"]), 5, None),
            (v(&[]), v(&["a", "b"]))
        );
        // Under a watched share the tiles are a strip of small ones.
        assert_eq!(
            camera_view(true, true, &v(&["a"]), 1, None),
            (v(&[]), v(&["a"]))
        );
    }

    #[test]
    fn camera_over_other_windows_is_large_even_with_the_call_screen_hidden() {
        assert_eq!(
            camera_view(false, false, &v(&["a", "b"]), 2, Some("b")),
            (v(&["b"]), v(&[]))
        );
        assert_eq!(
            camera_view(true, false, &v(&["a", "b"]), 6, Some("a")),
            (v(&["a"]), v(&["b"]))
        );
        // A member without a camera on is not asked for.
        assert_eq!(
            camera_view(false, false, &v(&["a"]), 2, Some("z")),
            (v(&[]), v(&[]))
        );
    }
}
