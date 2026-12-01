//! `sfu-camera` (2.x phase 3.5, FEATURES_PLAN risk "камера увеличивает нагрузку на SFU"):
//! N members of one room turn their cameras on (high + low layer, synthetic H.264-shaped
//! payloads at camera rates) and every member shows every other camera — large (high
//! layer) while the room is small (≤ `--high-up-to` members), small (low layer) beyond,
//! as the client does. Every member also talks (voice frames every 20 ms): the run shows
//! whether cameras disturb the voice. The server runs in its own process (its CPU is
//! measured apart from the members, which run here); real call drivers over loopback UDP.

use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;
use turbo_pancake_media_transport::call::{
    AudioOut, CallConfig, CallDriver, CallEvent, CallState, CameraIo, LocalSignal, MediaLink, Role,
    VideoIo,
};
use turbo_pancake_media_transport::video::VideoOut;
use turbo_pancake_protocol::v1::{self, client_envelope::Body as C, server_envelope::Body as S};

use crate::call_accounts::{self, Join};
use crate::sfu::cpu_ms;
use crate::{MIB, host_info, mem, spawn_lines, wait_line, with_child_diag, ws_send};

const ROOM: &str = "sfu-camera";
const WIRE_OVERHEAD: u64 = 28 + 12 + 16 + 10;
const VOICE_BYTES: usize = 100;
const FRAME: Duration = Duration::from_millis(20);

#[derive(Debug, Clone)]
pub struct Params {
    pub n: usize,
    pub seconds: u64,
    pub high_kbps: u32,
    pub high_fps: u32,
    pub low_kbps: u32,
    pub low_fps: u32,
    /// Rooms up to this size show cameras large (high layer).
    pub high_up_to: usize,
}

#[derive(Default)]
struct Counters {
    connected: AtomicUsize,
    camera_tracks: AtomicUsize,
    rx_high: AtomicU64,
    rx_low: AtomicU64,
    rx_bytes: AtomicU64,
    rx_audio: AtomicU64,
    audio_sent: AtomicU64,
}

#[derive(Default)]
struct PerMember {
    sent_high: AtomicU64,
    sent_low: AtomicU64,
}

enum Ctl {
    CameraOn,
    Show { high: Vec<String>, low: Vec<String> },
}

pub async fn sfu_camera(
    server_exe: &std::path::Path,
    p: Params,
) -> anyhow::Result<serde_json::Value> {
    if !(2..=50).contains(&p.n) {
        bail!("--n must be 2..=50");
    }
    turbo_pancake_media_transport::init_crypto();
    let mut cmd = Command::new(server_exe);
    cmd.args(["--bind", "127.0.0.1:0"]).env("RUST_LOG", "warn");
    let (mut child, rx, tail) = spawn_lines(cmd)?;
    let result = run(&child, &rx, &p)
        .await
        .map_err(|e| with_child_diag(e, &mut child, &tail));
    let _ = child.kill();
    let _ = child.wait();
    let summary = result?;
    Ok(json!({
        "scenario": "sfu-camera",
        "label": format!("cameras-{}", p.n),
        "host": host_info(),
        "params": {
            "n": p.n, "seconds": p.seconds, "high_kbps": p.high_kbps, "high_fps": p.high_fps,
            "low_kbps": p.low_kbps, "low_fps": p.low_fps, "high_up_to": p.high_up_to,
            "wire_overhead_bytes": WIRE_OVERHEAD,
        },
        "summary": summary,
    }))
}

#[allow(clippy::too_many_lines)]
async fn run(
    child: &Child,
    rx: &mpsc::Receiver<String>,
    p: &Params,
) -> anyhow::Result<serde_json::Value> {
    let pid = child.id();
    let total = p.n;
    let line = wait_line(rx, "TURBO_PANCAKE_LISTENING", Duration::from_secs(10))?;
    let addr = line
        .split_whitespace()
        .nth(1)
        .context("no addr")?
        .to_owned();
    let large = total <= p.high_up_to;
    let counters = Arc::new(Counters::default());
    let per: Arc<Vec<PerMember>> = Arc::new((0..total).map(|_| PerMember::default()).collect());
    let ids: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![String::new(); total]));
    let stop = Arc::new(AtomicBool::new(false));
    let mut feeds = Vec::new();
    let mut voices = Vec::new();
    let mut ctls = Vec::new();
    let mut tasks = Vec::new();
    for i in 0..total {
        let (htx, hrx) = sync_channel::<VideoOut>(32);
        let (ltx, lrx) = sync_channel::<VideoOut>(32);
        feeds.push((htx, ltx));
        let (atx, arx) = sync_channel::<AudioOut>(50);
        voices.push(atx);
        let (ctl_tx, ctl_rx) = tokio::sync::mpsc::unbounded_channel();
        ctls.push(ctl_tx);
        tasks.push(tokio::spawn(member(
            addr.clone(),
            Join::Room {
                name: format!("c{i:02}"),
                room: ROOM.into(),
            },
            i,
            (hrx, lrx, arx),
            ctl_rx,
            counters.clone(),
            per.clone(),
            ids.clone(),
            stop.clone(),
            (p.high_fps, total),
        )));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let feeder = std::thread::spawn({
        let (stop, p) = (stop.clone(), p.clone());
        move || feed(feeds, &p, &stop)
    });
    let voice = std::thread::spawn({
        let (stop, counters) = (stop.clone(), counters.clone());
        move || voice_feed(&voices, &stop, &counters)
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    // Every member hears of both camera layers of every other member.
    while counters.connected.load(Ordering::Relaxed) < total
        || counters.camera_tracks.load(Ordering::Relaxed) < 2 * total * (total - 1)
    {
        if Instant::now() > deadline {
            bail!(
                "setup: {} of {total} connected, {} of {} camera tracks",
                counters.connected.load(Ordering::Relaxed),
                counters.camera_tracks.load(Ordering::Relaxed),
                2 * total * (total - 1)
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let peers: Vec<String> = ids.lock().unwrap().clone();
    for c in &ctls {
        let _ = c.send(Ctl::CameraOn);
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    for (i, c) in ctls.iter().enumerate() {
        let others: Vec<String> = (0..total)
            .filter(|j| *j != i)
            .map(|j| peers[j].clone())
            .collect();
        let _ = c.send(if large {
            Ctl::Show {
                high: others,
                low: Vec::new(),
            }
        } else {
            Ctl::Show {
                high: Vec::new(),
                low: others,
            }
        });
    }
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mut sys = sysinfo::System::new().ok().context("sysinfo unavailable")?;
    let me = std::process::id();
    let mem0 = mem::sample(pid)?;
    let snapshot = || {
        (
            counters.rx_high.load(Ordering::Relaxed),
            counters.rx_low.load(Ordering::Relaxed),
            counters.rx_bytes.load(Ordering::Relaxed),
            counters.rx_audio.load(Ordering::Relaxed),
            counters.audio_sent.load(Ordering::Relaxed),
            per.iter()
                .map(|s| {
                    (
                        s.sent_high.load(Ordering::Relaxed),
                        s.sent_low.load(Ordering::Relaxed),
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    let (c0, h0, t0) = (
        cpu_ms(&mut sys, pid)?,
        cpu_ms(&mut sys, me)?,
        Instant::now(),
    );
    let (hi0, lo0, b0, a0, as0, s0) = snapshot();
    tokio::time::sleep(Duration::from_secs(p.seconds)).await;
    let (c1, h1, wall) = (
        cpu_ms(&mut sys, pid)?,
        cpu_ms(&mut sys, me)?,
        t0.elapsed().as_secs_f64(),
    );
    let (hi1, lo1, b1, a1, as1, s1) = snapshot();
    let mem1 = mem::sample(pid)?;
    // Each member's layer reaches every other member (high when large, low when small).
    let viewers = total as u64 - 1;
    let sent_high: u64 = (0..total).map(|i| s1[i].0 - s0[i].0).sum();
    let sent_low: u64 = (0..total).map(|i| s1[i].1 - s0[i].1).sum();
    let (expected_high, expected_low) = if large {
        (sent_high * viewers, 0)
    } else {
        (0, sent_low * viewers)
    };
    let (rx_high, rx_low, rx_audio) = (hi1 - hi0, lo1 - lo0, a1 - a0);
    let expected_audio = (as1 - as0) * viewers;
    let ratio = |got: u64, want: u64| {
        if want > 0 {
            got as f64 / want as f64
        } else {
            1.0
        }
    };
    let (dh, dl, da) = (
        ratio(rx_high, expected_high),
        ratio(rx_low, expected_low),
        ratio(rx_audio, expected_audio),
    );
    // Nothing of the layer nobody asked for may arrive.
    let unasked = if large { rx_low } else { rx_high };
    let pass = dh >= 0.98 && dl >= 0.98 && da >= 0.98 && unasked == 0;
    let out_pkts = rx_high + rx_low + rx_audio;
    let summary = json!({
        "pass": pass,
        "members": total,
        "layer_shown": if large { "high" } else { "low" },
        "camera_streams_forwarded": total * (total - 1),
        "wall_s": wall,
        "server_cpu_pct_of_one_core": (c1 - c0) as f64 / 10.0 / wall,
        "server_cpu_us_per_forwarded_packet": if out_pkts > 0 {
            (c1 - c0) as f64 * 1000.0 / out_pkts as f64 } else { 0.0 },
        "clients_cpu_pct_of_one_core": (h1 - h0) as f64 / 10.0 / wall,
        "ingress_pps": (sent_high + sent_low + (as1 - as0)) as f64 / wall,
        "out_pps": out_pkts as f64 / wall,
        "delivered_high": dh,
        "delivered_low": dl,
        "delivered_audio": da,
        "unasked_layer_packets": unasked,
        "egress_mbit_s_estimated": ((b1 - b0) + rx_audio * VOICE_BYTES as u64
            + out_pkts * WIRE_OVERHEAD) as f64 * 8.0 / wall / 1e6,
        "server_working_set_mib": mem1.working_set_bytes as f64 / MIB,
        "server_working_set_mib_before": mem0.working_set_bytes as f64 / MIB,
    });
    println!("{summary}");
    stop.store(true, Ordering::Relaxed);
    let _ = feeder.join();
    let _ = voice.join();
    for t in tasks {
        let _ = t.await;
    }
    Ok(summary)
}

fn feed(feeds: Vec<(SyncSender<VideoOut>, SyncSender<VideoOut>)>, p: &Params, stop: &AtomicBool) {
    let unit = |kbps: u32, fps: u32| -> Vec<u8> {
        let len = (kbps as usize * 1000 / 8 / fps.max(1) as usize).max(16);
        let mut v = vec![0, 0, 0, 1, 0x65];
        v.resize(len, 0x5A);
        v
    };
    let high = unit(p.high_kbps, p.high_fps);
    let low = unit(p.low_kbps, p.low_fps);
    let every = (p.high_fps / p.low_fps.max(1)).max(1);
    let interval = Duration::from_secs_f64(1.0 / f64::from(p.high_fps));
    let mut next = Instant::now();
    let mut n: u32 = 0;
    while !stop.load(Ordering::Relaxed) {
        let ts = n.wrapping_mul(90_000 / p.high_fps.max(1));
        for (h, l) in &feeds {
            let _ = h.try_send(VideoOut {
                timestamp: ts,
                data: high.clone(),
            });
            if n.is_multiple_of(every) {
                let _ = l.try_send(VideoOut {
                    timestamp: ts,
                    data: low.clone(),
                });
            }
        }
        n += 1;
        next += interval;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            next = now;
        }
    }
}

fn voice_feed(voices: &[SyncSender<AudioOut>], stop: &AtomicBool, counters: &Counters) {
    let (mut seq, mut ts) = (0u16, 0u32);
    let mut next = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        for v in voices {
            if v.try_send(AudioOut {
                seq,
                timestamp: ts,
                payload: vec![0xF8; VOICE_BYTES],
            })
            .is_ok()
            {
                counters.audio_sent.fetch_add(1, Ordering::Relaxed);
            }
        }
        seq = seq.wrapping_add(1);
        ts = ts.wrapping_add(960);
        next += FRAME;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            next = now;
        }
    }
}

type MemberMedia = (
    mpsc::Receiver<VideoOut>,
    mpsc::Receiver<VideoOut>,
    mpsc::Receiver<AudioOut>,
);

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn member(
    addr: String,
    join: Join,
    index: usize,
    (high, low, audio): MemberMedia,
    mut ctl: tokio::sync::mpsc::UnboundedReceiver<Ctl>,
    counters: Arc<Counters>,
    per: Arc<Vec<PerMember>>,
    ids: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    (fps, _total): (u32, usize),
) -> anyhow::Result<()> {
    let (mut ws, my_id, room) = call_accounts::enter(&addr, &join).await?;
    ids.lock().unwrap()[index] = my_id;
    let mut cc = CallConfig::new(Role::Offerer, "127.0.0.1:0".parse()?);
    cc.advertise = Some("127.0.0.1".parse()?);
    let rxc = counters.clone();
    let (_v, video_rx) = sync_channel::<VideoOut>(1);
    let (_p, preview_rx) = sync_channel::<VideoOut>(1);
    let (_a, share_audio_rx) = sync_channel::<AudioOut>(1);
    let io = VideoIo {
        outgoing: video_rx,
        preview: preview_rx,
        audio_out: share_audio_rx,
        camera: Some(CameraIo { high, low }),
        on_video: Box::new(move |p| {
            if p.camera {
                if p.preview {
                    rxc.rx_low.fetch_add(1, Ordering::Relaxed);
                } else {
                    rxc.rx_high.fetch_add(1, Ordering::Relaxed);
                }
                rxc.rx_bytes
                    .fetch_add(p.payload.len() as u64, Ordering::Relaxed);
            }
        }),
    };
    let rxa = counters.clone();
    let (driver, events) = CallDriver::start_media(
        cc,
        MediaLink::Udp,
        audio,
        move |_| {
            rxa.rx_audio.fetch_add(1, Ordering::Relaxed);
        },
        Some(io),
    )?;
    let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        while let Ok(e) = events.recv() {
            if ev_tx.send(e).is_err() {
                break;
            }
        }
    });
    let mut connected = false;
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut pings = 0u32;
    let result: anyhow::Result<()> = async {
        while !stop.load(Ordering::Relaxed) {
            tokio::select! {
                msg = ws.next() => {
                    let Some(msg) = msg else { bail!("server closed") };
                    let Message::Binary(b) = msg? else { continue };
                    let env = turbo_pancake_protocol::decode_server(&b)?;
                    match env.body {
                        Some(S::MediaAnswer(a)) => driver.remote_answer(a.sdp)?,
                        Some(S::TrackPublished(t)) => {
                            let rtx = (t.rtx_ssrc != 0).then_some(t.rtx_ssrc);
                            match t.kind() {
                                v1::TrackKind::Audio => driver.expect_source(t.ssrc)?,
                                v1::TrackKind::Camera => {
                                    driver.expect_camera_source(t.ssrc, rtx, false)?;
                                    counters.camera_tracks.fetch_add(1, Ordering::Relaxed);
                                }
                                v1::TrackKind::CameraLow => {
                                    driver.expect_camera_source(t.ssrc, rtx, true)?;
                                    counters.camera_tracks.fetch_add(1, Ordering::Relaxed);
                                }
                                _ => {}
                            }
                        }
                        Some(S::Error(e)) => bail!("server error: {}", e.message),
                        _ => {}
                    }
                }
                Some(ev) = ev_rx.recv() => match ev {
                    CallEvent::Signal(LocalSignal::Offer(sdp)) => {
                        ws_send(&mut ws, 3, C::MediaOffer(v1::MediaOffer {
                            room_id: room.clone(),
                            sdp,
                            transport: v1::MediaTransport::Udp as i32,
                            dialed_ip: "127.0.0.1".into(),
                        })).await?;
                    }
                    CallEvent::State(CallState::Connected) if !connected => {
                        connected = true;
                        counters.connected.fetch_add(1, Ordering::Relaxed);
                    }
                    CallEvent::State(CallState::Failed(e)) => bail!("member {index}: {e}"),
                    _ => {}
                },
                Some(c) = ctl.recv() => {
                    let body = match c {
                        Ctl::CameraOn => C::Camera(v1::CameraState {
                            room_id: room.clone(),
                            active: true,
                            width: 1280,
                            height: 720,
                            fps,
                            low: true,
                        }),
                        Ctl::Show { high, low } => C::SubscribeCameras(v1::SubscribeCameras {
                            room_id: room.clone(),
                            high,
                            low,
                        }),
                    };
                    ws_send(&mut ws, 4, body).await?;
                }
                _ = tick.tick() => {
                    let st = driver.stats();
                    per[index].sent_high.store(st.camera_packets_sent[0], Ordering::Relaxed);
                    per[index].sent_low.store(st.camera_packets_sent[1], Ordering::Relaxed);
                    pings += 1;
                    if pings.is_multiple_of(10) {
                        ws_send(&mut ws, 1, C::Ping(v1::Ping { client_time_us: 0 })).await?;
                    }
                }
            }
        }
        Ok(())
    }
    .await;
    driver.stop();
    let _ = ws.send(Message::Close(None)).await;
    if let Err(e) = &result {
        eprintln!("member {index}: {e:#}");
    }
    result
}
