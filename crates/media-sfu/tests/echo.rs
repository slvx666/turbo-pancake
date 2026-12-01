//! Connection test rooms (2.x phase 3): the member hears its own voice, `ECHO_DELAY`
//! later, and only in rooms with the echo prefix.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use turbo_pancake_media_sfu::{
    ECHO_DELAY, ECHO_ROOM_PREFIX, Link, PeerSink, Sfu, SfuConfig, ShareInfo, Track, TrackKind,
};
use turbo_pancake_media_transport::call::{
    AudioOut, CallConfig, CallDriver, CallEvent, CallState, LocalSignal, MediaLink, Role,
};

enum ToClient {
    Answer(String),
    Track(u32),
}

struct Sink {
    events: SyncSender<ToClient>,
    datagrams: SyncSender<Vec<u8>>,
}

impl PeerSink for Sink {
    fn answer(&mut self, result: Result<String, String>) {
        let _ = self.events.send(ToClient::Answer(result.expect("answer")));
    }
    fn datagram(&mut self, data: Vec<u8>) {
        let _ = self.datagrams.try_send(data);
    }
    fn track(&mut self, _peer: &str, track: Track, published: bool) {
        if published && track.kind == TrackKind::Audio {
            let _ = self.events.send(ToClient::Track(track.ssrc));
        }
    }
    fn screen(&mut self, _peer: &str, _share: Option<ShareInfo>) {}
}

struct Member {
    driver: CallDriver,
    audio: SyncSender<AudioOut>,
    received: Arc<AtomicU64>,
}

/// Connects one tunnel member to the SFU and waits until its session is up.
fn member(
    sfu: &Arc<Sfu>,
    name: &str,
    room: &str,
) -> (Member, Receiver<ToClient>, Receiver<CallEvent>) {
    let (to_client, inbound) = sync_channel::<Vec<u8>>(4096);
    let (events_tx, events) = sync_channel::<ToClient>(64);
    let (audio, outgoing) = sync_channel::<AudioOut>(256);
    let received = Arc::new(AtomicU64::new(0));
    let counter = received.clone();
    let (s, peer) = (sfu.clone(), name.to_owned());
    let link = MediaLink::Tunnel {
        inbound,
        outbound: Box::new(move |d| {
            s.datagram(&peer, d);
        }),
    };
    let config = CallConfig::new(Role::Offerer, "127.0.0.1:0".parse().unwrap());
    let (driver, call_events) = CallDriver::start_with(config, link, outgoing, move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    let CallEvent::Signal(LocalSignal::Offer(offer)) =
        call_events.recv_timeout(Duration::from_secs(5)).unwrap()
    else {
        panic!("expected an offer")
    };
    let sink = Sink {
        events: events_tx,
        datagrams: to_client,
    };
    assert!(sfu.join(name, room, offer, Link::Tunnel, Box::new(sink)));
    let ToClient::Answer(answer) = events.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("expected the answer first")
    };
    driver.remote_answer(answer).unwrap();
    (
        Member {
            driver,
            audio,
            received,
        },
        events,
        call_events,
    )
}

fn wait_connected(events: &Receiver<CallEvent>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left).expect("call did not connect") {
            CallEvent::State(CallState::Connected) => return,
            CallEvent::State(CallState::Failed(e)) => panic!("call failed: {e}"),
            _ => {}
        }
    }
}

/// Sends 50 frames (1 s of voice) and counts what comes back, and when.
fn talk(m: &Member) -> (u64, Duration) {
    let start = Instant::now();
    for seq in 0..50u16 {
        m.audio
            .try_send(AudioOut {
                seq,
                timestamp: u32::from(seq) * 960,
                payload: vec![0xF8; 80],
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut first_back = None;
    let deadline = start + ECHO_DELAY + Duration::from_secs(3);
    while Instant::now() < deadline {
        if first_back.is_none() && m.received.load(Ordering::Relaxed) > 0 {
            first_back = Some(start.elapsed());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    (
        m.received.load(Ordering::Relaxed),
        first_back.unwrap_or(Duration::MAX),
    )
}

#[test]
fn a_connection_test_hears_itself_after_the_delay() {
    turbo_pancake_media_transport::init_crypto();
    let sfu = Arc::new(Sfu::start(SfuConfig::default()).unwrap());
    let room = format!("{ECHO_ROOM_PREFIX}0123456789abcdef0123456789abcdef");
    let (a, a_events, a_calls) = member(&sfu, "a", &room);
    wait_connected(&a_calls);
    // Its own stream is announced to it.
    let ssrc = match a_events.recv_timeout(Duration::from_secs(5)).unwrap() {
        ToClient::Track(s) => s,
        ToClient::Answer(_) => panic!("second answer"),
    };
    a.driver.expect_source(ssrc).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let (back, first) = talk(&a);
    assert!(back >= 45, "only {back} of 50 frames came back");
    assert!(
        first >= ECHO_DELAY - Duration::from_millis(100),
        "the voice came back too early: {first:?}"
    );
    assert!(
        first < ECHO_DELAY + Duration::from_millis(800),
        "too late: {first:?}"
    );
}

#[test]
fn an_ordinary_room_never_echoes() {
    turbo_pancake_media_transport::init_crypto();
    let sfu = Arc::new(Sfu::start(SfuConfig::default()).unwrap());
    let (a, a_events, a_calls) = member(&sfu, "a", "call_ordinary");
    wait_connected(&a_calls);
    assert!(
        a_events.recv_timeout(Duration::from_millis(300)).is_err(),
        "nothing is announced to a lone member"
    );
    let (back, _) = talk(&a);
    assert_eq!(back, 0);
}
