//! Webcam (2.x phase 3.5): the camera list, a camera share through the same pipeline as a
//! screen share (both layers encode, the high layer decodes), and the live preview.
//! Machines without a camera (CI runners) only check that listing works and skip the rest;
//! a camera held by another program is reported, not a failure of the test.

#![cfg(windows)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use turbo_pancake_media_video::win::{H264Decoder, startup};
use turbo_pancake_media_video::{
    CameraPreview, EncodedFrame, ScreenShare, ShareConfig, ShareSource, VideoError, cameras,
};

fn first_camera() -> Option<usize> {
    let list = cameras();
    for c in &list {
        assert!(
            !c.name.is_empty() || !c.id.is_empty(),
            "a camera without any name: {c:?}"
        );
    }
    eprintln!(
        "cameras: {:?}",
        list.iter().map(|c| &c.name).collect::<Vec<_>>()
    );
    list.first().map(|c| c.index)
}

fn busy(e: &VideoError) -> bool {
    let text = e.to_string();
    eprintln!("camera unavailable: {text}");
    text.contains("camera")
}

#[test]
fn camera_share_encodes_both_layers_and_decodes() {
    let Some(index) = first_camera() else {
        eprintln!("skipped: no camera");
        return;
    };
    let high: Arc<Mutex<Vec<EncodedFrame>>> = Arc::default();
    let low: Arc<Mutex<Vec<EncodedFrame>>> = Arc::default();
    let (h, l) = (high.clone(), low.clone());
    let share = match ScreenShare::start_layers(
        ShareConfig::camera(index),
        Box::new(move |f| {
            h.lock().unwrap().push(f);
            true
        }),
        Some(Box::new(move |f| {
            l.lock().unwrap().push(f);
            true
        })),
    ) {
        Ok(s) => s,
        Err(e) if busy(&e) => return,
        Err(e) => panic!("camera share: {e}"),
    };
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline
        && (high.lock().unwrap().len() < 20 || low.lock().unwrap().len() < 5)
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    let stats = share.stats();
    eprintln!("{stats:?}");
    assert!(share.is_running(), "pipeline stopped: {:?}", stats.error);
    share.stop();
    let high = high.lock().unwrap();
    let low = low.lock().unwrap();
    assert!(high.len() >= 20, "high layer frames: {}", high.len());
    assert!(low.len() >= 5, "preview frames: {}", low.len());
    assert!(high[0].keyframe, "the first frame is a keyframe");
    assert!(stats.width <= 1280 && stats.height <= 720);
    assert!(stats.preview_width <= 320 && stats.preview_height <= 320);
    startup().unwrap();
    let mut decoder = H264Decoder::new(None).unwrap();
    let mut decoded = 0;
    for f in high.iter() {
        decoder.decode(&f.data, f.timestamp).unwrap();
        while decoder.poll_output().is_some() {
            decoded += 1;
        }
    }
    decoded += decoder.drain().unwrap().len();
    assert!(decoded >= 10, "decoded {decoded}");
}

#[test]
fn camera_preview_delivers_small_pictures() {
    let Some(index) = first_camera() else {
        eprintln!("skipped: no camera");
        return;
    };
    // (width, height, bytes) of every picture, or the error.
    type Got = Vec<Result<(u32, u32, usize), String>>;
    let got: Arc<Mutex<Got>> = Arc::default();
    let g = got.clone();
    let preview = CameraPreview::start(index, 240, 15, move |r| {
        g.lock().unwrap().push(
            r.map(|t| (t.width, t.height, t.rgba.len()))
                .map_err(|e| e.to_string()),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && got.lock().unwrap().len() < 5 {
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(preview);
    let got = got.lock().unwrap();
    if let Some(Err(e)) = got.first() {
        eprintln!("camera unavailable: {e}");
        return;
    }
    assert!(got.len() >= 3, "pictures: {}", got.len());
    for r in got.iter() {
        let (w, h, n) = r.clone().unwrap();
        assert!(w <= 240 && h <= 240 && w > 0 && h > 0);
        assert_eq!(n, (w * h * 4) as usize);
    }
}

#[test]
fn camera_index_out_of_range_is_an_error_not_a_hang() {
    let n = cameras().len();
    let r = ScreenShare::start(ShareConfig::camera(n + 5), Box::new(|_| true));
    assert!(r.is_err());
    let _ = ShareSource::Camera(0);
}
