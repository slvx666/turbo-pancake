//! Cameras through the SFU over real UDP (2.x phase 3.5): a member's camera layers reach
//! only the viewers that listed it — the high layer to "large", the low layer to
//! "small" — nothing reaches a viewer that scrolled it away, a session without camera
//! m-lines (an older client) hears nothing about cameras, and a viewer's keyframe request
//! reaches the camera's owner for the right layer.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use turbo_pancake_media_sfu::{
    CameraOn, Link, PeerSink, Sfu, SfuConfig, ShareInfo, Track, TrackKind,
};
use turbo_pancake_media_transport::call::{
    AudioOut, CallConfig, CallDriver, CallEvent, CallState, CameraIo, LocalSignal, MediaLink, Role,
    VideoIo,
};
use turbo_pancake_media_transport::video::{VideoIn, VideoOut};

enum ToClient {
    Answer(String),
    Track(String, Track, bool),
    Camera(String, Option<CameraOn>),
}

struct Sink(SyncSender<ToClient>);

impl PeerSink for Sink {
    fn answer(&mut self, result: Result<String, String>) {
        let _ = self.0.send(ToClient::Answer(result.expect("answer")));
    }
    fn datagram(&mut self, _data: Vec<u8>) {
        unreachable!("UDP members")
    }
    fn track(&mut self, peer: &str, track: Track, published: bool) {
        let _ = self
            .0
            .try_send(ToClient::Track(peer.to_owned(), track, published));
    }
    fn screen(&mut self, _peer: &str, _share: Option<ShareInfo>) {}
    fn camera(&mut self, peer: &str, camera: Option<CameraOn>) {
        let _ = self.0.try_send(ToClient::Camera(peer.to_owned(), camera));
    }
}

struct Member {
    driver: CallDriver,
    _audio: SyncSender<AudioOut>,
    _video: SyncSender<VideoOut>,
    _preview: SyncSender<VideoOut>,
    _screen_audio: SyncSender<AudioOut>,
    camera: Option<(SyncSender<VideoOut>, SyncSender<VideoOut>)>,
    received: Arc<Mutex<Vec<VideoIn>>>,
    events: Receiver<ToClient>,
    calls: Receiver<CallEvent>,
    /// Camera tracks seen: peer → (high ssrc, low ssrc).
    tracks: Vec<(String, Track)>,
    cameras: Vec<(String, Option<CameraOn>)>,
}

impl Member {
    fn pump(&mut self) {
        while let Ok(e) = self.events.try_recv() {
            match e {
                ToClient::Track(p, t, true) => self.tracks.push((p, t)),
                ToClient::Camera(p, c) => self.cameras.push((p, c)),
                _ => {}
            }
        }
    }

    fn camera_track(&mut self, peer: &str, kind: TrackKind) -> Option<Track> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            self.pump();
            if let Some((_, t)) = self
                .tracks
                .iter()
                .find(|(p, t)| p == peer && t.kind == kind)
            {
                return Some(*t);
            }
            if Instant::now() > deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn member(sfu: &Sfu, name: &str, with_camera: bool) -> Member {
    let (events_tx, events) = sync_channel::<ToClient>(256);
    let (audio, outgoing) = sync_channel::<AudioOut>(16);
    let (video, video_out) = sync_channel::<VideoOut>(8);
    let (preview, preview_out) = sync_channel::<VideoOut>(8);
    let (screen_audio, audio_out) = sync_channel::<AudioOut>(16);
    let (camera, camera_io) = if with_camera {
        let (h, high) = sync_channel::<VideoOut>(8);
        let (l, low) = sync_channel::<VideoOut>(8);
        (Some((h, l)), Some(CameraIo { high, low }))
    } else {
        (None, None)
    };
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink_rx = received.clone();
    let io = VideoIo {
        audio_out,
        outgoing: video_out,
        preview: preview_out,
        on_video: Box::new(move |p| sink_rx.lock().unwrap().push(p)),
        camera: camera_io,
    };
    let config = CallConfig::new(Role::Offerer, "127.0.0.1:0".parse().unwrap());
    let (driver, calls) =
        CallDriver::start_media(config, MediaLink::Udp, outgoing, |_| {}, Some(io)).unwrap();
    let CallEvent::Signal(LocalSignal::Offer(offer)) =
        calls.recv_timeout(Duration::from_secs(5)).unwrap()
    else {
        panic!("expected an offer")
    };
    let link = Link::Udp {
        candidate_ips: vec!["127.0.0.1".parse().unwrap()],
    };
    assert!(sfu.join(name, "cams", offer, link, Box::new(Sink(events_tx))));
    let ToClient::Answer(answer) = events.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("expected the answer first")
    };
    driver.remote_answer(answer).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match calls.recv_timeout(left).expect("call did not connect") {
            CallEvent::State(CallState::Connected) => break,
            CallEvent::State(CallState::Failed(e)) => panic!("call failed: {e}"),
            _ => {}
        }
    }
    Member {
        driver,
        _audio: audio,
        _video: video,
        _preview: preview,
        _screen_audio: screen_audio,
        camera,
        received,
        events,
        calls,
        tracks: Vec::new(),
        cameras: Vec::new(),
    }
}

fn frame(key: bool, fill: u8, scale: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if key {
        out.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x64, 0x00, 0x28, 0, 0, 0, 1, 0x68, 0xeb]);
    }
    out.extend_from_slice(&[0, 0, 0, 1, if key { 0x65 } else { 0x41 }]);
    out.extend(std::iter::repeat_n(
        fill,
        if key { 20_000 } else { 3_000 } / scale,
    ));
    out
}

/// A sends `n` frames on both camera layers at 30 fps.
fn send_frames(a: &Member, n: u32, start: u32) {
    let (high, low) = a.camera.as_ref().unwrap();
    for i in start..start + n {
        let key = i % 30 == 0;
        let _ = high.try_send(VideoOut {
            timestamp: i * 3000,
            data: frame(key, 1, 1),
        });
        if i % 2 == 0 {
            let _ = low.try_send(VideoOut {
                timestamp: i * 3000,
                data: frame(key, 2, 8),
            });
        }
        std::thread::sleep(Duration::from_millis(33));
    }
    std::thread::sleep(Duration::from_millis(300));
}

fn take(m: &Member) -> Vec<VideoIn> {
    std::mem::take(&mut *m.received.lock().unwrap())
}

#[test]
fn cameras_reach_only_their_subscribers_in_the_right_layer() {
    let sfu = Sfu::start(SfuConfig {
        udp_bind: Some("127.0.0.1:0".parse().unwrap()),
        ..Default::default()
    })
    .unwrap();
    let mut a = member(&sfu, "a", true);
    let mut b = member(&sfu, "b", true);
    let mut c = member(&sfu, "c", true);
    let mut old = member(&sfu, "old", false);
    let a_high = b
        .camera_track("a", TrackKind::Camera)
        .expect("b told a's camera");
    let a_low = c
        .camera_track("a", TrackKind::CameraLow)
        .expect("c told a's low camera");
    assert_eq!(
        c.camera_track("a", TrackKind::Camera).unwrap().ssrc,
        a_high.ssrc
    );
    assert!(
        a.camera_track("b", TrackKind::Camera).is_some(),
        "both ways"
    );
    assert!(
        old.camera_track("a", TrackKind::Camera).is_none(),
        "an older client hears nothing about cameras"
    );
    for m in [&b, &c] {
        m.driver
            .expect_camera_source(a_high.ssrc, a_high.rtx, false)
            .unwrap();
        m.driver
            .expect_camera_source(a_low.ssrc, a_low.rtx, true)
            .unwrap();
    }

    // Camera off: nothing is forwarded even to subscribers.
    assert!(sfu.cameras("b", vec!["a".into()], vec![]));
    assert!(sfu.cameras("c", vec![], vec!["a".into()]));
    send_frames(&a, 10, 0);
    assert!(
        take(&b).is_empty() && take(&c).is_empty(),
        "camera not announced yet"
    );

    let on = CameraOn {
        width: 1280,
        height: 720,
        fps: 30,
        low: true,
    };
    assert!(sfu.camera("a", Some(on)));
    std::thread::sleep(Duration::from_millis(200));
    for m in [&mut b, &mut c] {
        m.pump();
        assert!(
            m.cameras.contains(&("a".into(), Some(on))),
            "told the camera is on"
        );
    }
    old.pump();
    assert!(old.cameras.is_empty());
    send_frames(&a, 45, 30);
    let got_b = take(&b);
    let got_c = take(&c);
    let got_old = take(&old);
    println!(
        "TURBO_PANCAKE_CAMERA b(high) {} packets, c(low) {} packets, old {} packets; {:?}",
        got_b.len(),
        got_c.len(),
        got_old.len(),
        sfu.stats()
    );
    assert!(got_b.len() > 100, "b gets the high layer: {}", got_b.len());
    assert!(
        got_b
            .iter()
            .all(|p| p.camera && !p.preview && p.ssrc == a_high.ssrc)
    );
    assert!(got_c.len() > 20, "c gets the low layer: {}", got_c.len());
    assert!(
        got_c
            .iter()
            .all(|p| p.camera && p.preview && p.ssrc == a_low.ssrc)
    );
    assert!(
        got_c.len() < got_b.len() / 2,
        "the low layer is much smaller"
    );
    assert!(got_old.is_empty());
    let st = sfu.stats();
    assert_eq!(st.camera_high_subscriptions, 1);
    assert_eq!(st.camera_low_subscriptions, 1);

    // A viewer's keyframe request reaches A for the high layer.
    while a.calls.try_recv().is_ok() {}
    std::thread::sleep(Duration::from_millis(150));
    b.driver.request_keyframe(a_high.ssrc).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut asked = None;
    while Instant::now() < deadline && asked.is_none() {
        if let Ok(CallEvent::CameraKeyframeRequested { low }) =
            a.calls.recv_timeout(Duration::from_millis(100))
        {
            asked = Some(low);
        }
    }
    assert_eq!(asked, Some(false), "keyframe of the high layer requested");

    // B scrolls the tile away: nothing more for B; C keeps its small picture.
    assert!(sfu.cameras("b", vec![], vec![]));
    std::thread::sleep(Duration::from_millis(200));
    take(&b);
    take(&c);
    send_frames(&a, 20, 80);
    assert!(take(&b).is_empty(), "an invisible tile costs nothing");
    assert!(!take(&c).is_empty());

    // Camera off: C is told and gets nothing more.
    assert!(sfu.camera("a", None));
    std::thread::sleep(Duration::from_millis(200));
    c.pump();
    assert_eq!(c.cameras.last(), Some(&("a".to_owned(), None)));
    take(&c);
    send_frames(&a, 10, 100);
    assert!(take(&c).is_empty());
}

#[test]
fn high_cameras_are_capped_per_viewer() {
    use turbo_pancake_media_sfu::MAX_HIGH_CAMERAS;
    let sfu = Sfu::start(SfuConfig {
        udp_bind: Some("127.0.0.1:0".parse().unwrap()),
        ..Default::default()
    })
    .unwrap();
    let members: Vec<Member> = (0..MAX_HIGH_CAMERAS + 2)
        .map(|i| member(&sfu, &format!("m{i}"), true))
        .collect();
    let on = CameraOn {
        width: 640,
        height: 360,
        fps: 30,
        low: true,
    };
    for i in 1..members.len() {
        assert!(sfu.camera(&format!("m{i}"), Some(on)));
    }
    let all: Vec<String> = (1..members.len()).map(|i| format!("m{i}")).collect();
    assert!(sfu.cameras("m0", all, vec![]));
    std::thread::sleep(Duration::from_millis(700));
    let st = sfu.stats();
    assert_eq!(st.camera_high_subscriptions, MAX_HIGH_CAMERAS);
    assert_eq!(
        st.camera_low_subscriptions,
        members.len() - 1 - MAX_HIGH_CAMERAS
    );
}
