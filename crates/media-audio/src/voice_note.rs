//! Voice messages (FEATURES_PLAN 4.4): recording from the microphone into Ogg Opus
//! (24 kbit/s, 20 ms frames, RFC 7845), the loudness waveform the server stores with the
//! file, and playback at 1×, 1.5× or 2× without changing the pitch (WSOLA time
//! stretching).
//!
//! The codec work runs on its own thread for both directions; the device callbacks only
//! copy samples into or out of lock-free rings (see the crate docs). The Ogg writer and
//! reader, the waveform reduction and the time stretcher are plain functions with unit
//! tests that need no audio hardware.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use crate::{
    AudioError, CODEC_RATE, EncoderConfig, FRAME_SAMPLES, MAX_PACKET, MonoResampler, VoiceDecoder,
    VoiceEncoder, device,
};

/// Bitrate of a voice message.
pub const VOICE_BITRATE: i32 = 24_000;
/// The longest recording (the server takes up to an hour).
pub const MAX_RECORDING_MS: u32 = 59 * 60 * 1000;
/// Bars in a waveform.
pub const WAVEFORM_BARS: usize = 100;
/// Samples the Opus encoder delays its output by (pre-skip, 6.5 ms at 48 kHz).
const PRE_SKIP: u16 = 312;

// ---- Ogg ----

fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let mut r = (i as u32) << 24;
            for _ in 0..8 {
                r = if r & 0x8000_0000 != 0 {
                    (r << 1) ^ 0x04c1_1db7
                } else {
                    r << 1
                };
            }
            *v = r;
        }
        t
    });
    data.iter().fold(0u32, |crc, &b| {
        (crc << 8) ^ table[((crc >> 24) as u8 ^ b) as usize]
    })
}

/// Writes an Ogg Opus stream: header pages, then one page per second of audio.
pub struct OggOpusWriter {
    out: Vec<u8>,
    serial: u32,
    sequence: u32,
    granule: u64,
    segments: Vec<u8>,
    body: Vec<u8>,
    packets_in_page: usize,
}

impl OggOpusWriter {
    pub fn new(serial: u32) -> Self {
        let mut w = Self {
            out: Vec::new(),
            serial,
            sequence: 0,
            granule: 0,
            segments: Vec::new(),
            body: Vec::new(),
            packets_in_page: 0,
        };
        let mut head = b"OpusHead".to_vec();
        head.push(1); // version
        head.push(1); // channels
        head.extend_from_slice(&PRE_SKIP.to_le_bytes());
        head.extend_from_slice(&CODEC_RATE.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes()); // output gain
        head.push(0); // channel mapping family
        w.page(&[&head], 0, 0x02);
        let vendor = b"turbo-pancake";
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor);
        tags.extend_from_slice(&0u32.to_le_bytes());
        w.page(&[&tags], 0, 0);
        w.granule = u64::from(PRE_SKIP);
        w
    }

    fn page(&mut self, packets: &[&[u8]], granule: u64, flags: u8) {
        let mut segments = Vec::new();
        for p in packets {
            let mut n = p.len();
            while n >= 255 {
                segments.push(255u8);
                n -= 255;
            }
            segments.push(n as u8);
        }
        let start = self.out.len();
        self.out.extend_from_slice(b"OggS");
        self.out.push(0);
        self.out.push(flags);
        self.out.extend_from_slice(&granule.to_le_bytes());
        self.out.extend_from_slice(&self.serial.to_le_bytes());
        self.out.extend_from_slice(&self.sequence.to_le_bytes());
        self.out.extend_from_slice(&0u32.to_le_bytes());
        self.out.push(segments.len() as u8);
        self.out.extend_from_slice(&segments);
        for p in packets {
            self.out.extend_from_slice(p);
        }
        let crc = crc32(&self.out[start..]);
        self.out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
        self.sequence += 1;
    }

    /// Adds one 20 ms packet.
    pub fn push(&mut self, packet: &[u8]) {
        let mut n = packet.len();
        while n >= 255 {
            self.segments.push(255);
            n -= 255;
        }
        self.segments.push(n as u8);
        self.body.extend_from_slice(packet);
        self.granule += FRAME_SAMPLES as u64;
        self.packets_in_page += 1;
        // 50 packets = one second per page; never more than 255 segments.
        if self.packets_in_page >= 50 || self.segments.len() > 240 {
            self.flush(0);
        }
    }

    fn flush(&mut self, flags: u8) {
        if self.packets_in_page == 0 && flags == 0 {
            return;
        }
        let start = self.out.len();
        self.out.extend_from_slice(b"OggS");
        self.out.push(0);
        self.out.push(flags);
        self.out.extend_from_slice(&self.granule.to_le_bytes());
        self.out.extend_from_slice(&self.serial.to_le_bytes());
        self.out.extend_from_slice(&self.sequence.to_le_bytes());
        self.out.extend_from_slice(&0u32.to_le_bytes());
        self.out.push(self.segments.len() as u8);
        self.out.extend_from_slice(&self.segments);
        self.out.extend_from_slice(&self.body);
        let crc = crc32(&self.out[start..]);
        self.out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
        self.sequence += 1;
        self.segments.clear();
        self.body.clear();
        self.packets_in_page = 0;
    }

    /// Ends the stream (the last page carries the end-of-stream flag).
    pub fn finish(mut self) -> Vec<u8> {
        self.flush(0x04);
        self.out
    }
}

/// The Opus packets of an Ogg Opus stream and its pre-skip. Checks page checksums and
/// stops at the first damaged page.
pub fn read_ogg_opus(data: &[u8]) -> Result<(u16, Vec<Vec<u8>>), AudioError> {
    let bad = |m: &str| AudioError::Device(format!("voice message: {m}"));
    let mut packets = Vec::new();
    let mut partial: Vec<u8> = Vec::new();
    let mut pos = 0;
    let mut pre_skip = None;
    let mut header_packets = 0;
    while pos + 27 <= data.len() {
        if &data[pos..pos + 4] != b"OggS" {
            return Err(bad("not an Ogg stream"));
        }
        let count = data[pos + 26] as usize;
        let table = pos + 27;
        if table + count > data.len() {
            break;
        }
        let body_len: usize = data[table..table + count].iter().map(|&b| b as usize).sum();
        let end = table + count + body_len;
        if end > data.len() {
            break;
        }
        let mut page = data[pos..end].to_vec();
        let stored = u32::from_le_bytes([page[22], page[23], page[24], page[25]]);
        page[22..26].fill(0);
        if crc32(&page) != stored {
            break;
        }
        let mut body = table + count;
        for &seg in &data[table..table + count] {
            partial.extend_from_slice(&data[body..body + seg as usize]);
            body += seg as usize;
            if seg < 255 {
                let packet = std::mem::take(&mut partial);
                if header_packets == 0 {
                    if packet.len() < 19 || &packet[..8] != b"OpusHead" {
                        return Err(bad("no Opus header"));
                    }
                    pre_skip = Some(u16::from_le_bytes([packet[10], packet[11]]));
                    header_packets = 1;
                } else if header_packets == 1 {
                    header_packets = 2; // OpusTags
                } else if !packet.is_empty() {
                    packets.push(packet);
                }
            }
        }
        pos = end;
    }
    Ok((pre_skip.ok_or_else(|| bad("no Opus header"))?, packets))
}

// ---- Waveform ----

/// Reduces per-frame loudness values (any scale, ≥ 0) to at most [`WAVEFORM_BARS`] bars
/// of 0..=255, the loudest bar at 255.
pub fn waveform(levels: &[f32]) -> Vec<u8> {
    if levels.is_empty() {
        return Vec::new();
    }
    let bars = levels.len().min(WAVEFORM_BARS);
    let mut out: Vec<f32> = (0..bars)
        .map(|b| {
            let from = b * levels.len() / bars;
            let to = ((b + 1) * levels.len() / bars).max(from + 1);
            levels[from..to].iter().copied().fold(0.0, f32::max)
        })
        .collect();
    let peak = out.iter().copied().fold(0.0, f32::max);
    if peak > 0.0 {
        for v in &mut out {
            *v /= peak;
        }
    }
    out.into_iter()
        .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

// ---- Time stretching ----

/// WSOLA time stretching of a mono 48 kHz signal: `speed` > 1 plays faster at the same
/// pitch. Feed decoded samples with [`push`](Self::push), take output with
/// [`pull`](Self::pull).
pub struct TimeStretch {
    speed: f32,
    input: Vec<f32>,
    /// Read position in `input` (fractional, samples).
    pos: f64,
    /// Start in `input` of the last chosen segment (for the natural continuation).
    last: Option<usize>,
    tail: Vec<f32>,
    window: Vec<f32>,
}

const STRETCH_WINDOW: usize = 960; // 20 ms
const STRETCH_HOP: usize = STRETCH_WINDOW / 2;
const STRETCH_SEEK: usize = 240; // ±5 ms

impl TimeStretch {
    pub fn new(speed: f32) -> Self {
        let window = (0..STRETCH_WINDOW)
            .map(|i| {
                let x = std::f32::consts::PI * 2.0 * i as f32 / STRETCH_WINDOW as f32;
                0.5 - 0.5 * x.cos()
            })
            .collect();
        Self {
            speed: speed.clamp(0.5, 3.0),
            input: Vec::new(),
            pos: 0.0,
            last: None,
            tail: vec![0.0; STRETCH_HOP],
            window,
        }
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed.clamp(0.5, 3.0);
    }

    pub fn push(&mut self, samples: &[f32]) {
        self.input.extend_from_slice(samples);
    }

    /// Input samples consumed so far that will not be read again (for position display).
    pub fn consumed(&self) -> usize {
        self.pos as usize
    }

    /// Produces as much output as the buffered input allows (appended to `out`).
    pub fn pull(&mut self, out: &mut Vec<f32>) {
        if (self.speed - 1.0).abs() < 0.01 {
            let start = (self.pos as usize).min(self.input.len());
            out.extend_from_slice(&self.input[start..]);
            self.pos = self.input.len() as f64;
            self.compact();
            return;
        }
        loop {
            let target = self.pos as usize;
            if target + STRETCH_WINDOW + STRETCH_SEEK * 2 >= self.input.len() {
                break;
            }
            let start = match self.last {
                None => target,
                Some(last) => {
                    // The segment that best continues the previous one's second half.
                    let natural = last + STRETCH_HOP;
                    let lo = target.saturating_sub(STRETCH_SEEK);
                    let hi = target + STRETCH_SEEK;
                    let mut best = target;
                    let mut best_score = f32::MIN;
                    let mut cand = lo;
                    while cand <= hi {
                        let mut score = 0.0;
                        let mut k = 0;
                        while k < STRETCH_HOP {
                            score += self.input[cand + k] * self.input[natural + k];
                            k += 2;
                        }
                        if score > best_score {
                            best_score = score;
                            best = cand;
                        }
                        cand += 2;
                    }
                    best
                }
            };
            let seg = &self.input[start..start + STRETCH_WINDOW];
            let (head, rest) = seg.split_at(STRETCH_HOP);
            let (w_head, w_rest) = self.window.split_at(STRETCH_HOP);
            for ((t, s), w) in self.tail.iter().zip(head).zip(w_head) {
                out.push(t + s * w);
            }
            for ((t, s), w) in self.tail.iter_mut().zip(rest).zip(w_rest) {
                *t = s * w;
            }
            self.last = Some(start);
            self.pos += STRETCH_HOP as f64 * f64::from(self.speed);
        }
        self.compact();
    }

    /// Drops input nobody will read any more.
    fn compact(&mut self) {
        let keep_from = (self.pos as usize)
            .saturating_sub(STRETCH_SEEK + STRETCH_WINDOW)
            .min(self.last.unwrap_or(usize::MAX));
        if keep_from > 48_000 {
            self.input.drain(..keep_from);
            self.pos -= keep_from as f64;
            self.last = self.last.map(|l| l - keep_from);
        }
    }
}

// ---- Recording ----

/// A finished recording.
#[derive(Clone, Debug)]
pub struct VoiceNote {
    pub ogg: Vec<u8>,
    pub duration_ms: u32,
    pub waveform: Vec<u8>,
}

struct RecShared {
    stop: AtomicBool,
    cancel: AtomicBool,
    /// Current loudness 0..=1000 (f32 bits would need more care; this is for a meter).
    level: AtomicU32,
    elapsed_ms: AtomicU32,
}

/// A recording in progress. [`finish`](Self::finish) returns the note,
/// [`cancel`](Self::cancel) (or dropping it) throws it away and frees the microphone.
pub struct Recorder {
    shared: Arc<RecShared>,
    thread: Option<std::thread::JoinHandle<Result<VoiceNote, AudioError>>>,
}

impl Recorder {
    /// Starts recording from the input device (`None` = system default).
    pub fn start(device_id: Option<String>) -> Result<Self, AudioError> {
        let shared = Arc::new(RecShared {
            stop: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            level: AtomicU32::new(0),
            elapsed_ms: AtomicU32::new(0),
        });
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("tp-voice-rec".into())
            .spawn(move || record(device_id, sh, ready_tx))
            .map_err(|e| AudioError::Device(e.to_string()))?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                shared,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                shared.cancel.store(true, Ordering::Relaxed);
                shared.stop.store(true, Ordering::Relaxed);
                Err(AudioError::Device("the microphone did not start".into()))
            }
        }
    }

    /// Loudness for the meter, 0..=1.
    pub fn level(&self) -> f32 {
        self.shared.level.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn elapsed_ms(&self) -> u32 {
        self.shared.elapsed_ms.load(Ordering::Relaxed)
    }

    /// The recording reached its limit and stopped by itself.
    pub fn at_limit(&self) -> bool {
        self.elapsed_ms() >= MAX_RECORDING_MS
    }

    pub fn finish(mut self) -> Result<VoiceNote, AudioError> {
        self.shared.stop.store(true, Ordering::Relaxed);
        match self.thread.take().map(|t| t.join()) {
            Some(Ok(r)) => r,
            _ => Err(AudioError::Device("the recording failed".into())),
        }
    }

    pub fn cancel(self) {
        drop(self);
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(t) = self.thread.take() {
            self.shared.cancel.store(true, Ordering::Relaxed);
            self.shared.stop.store(true, Ordering::Relaxed);
            let _ = t.join();
        }
    }
}

fn record(
    device_id: Option<String>,
    sh: Arc<RecShared>,
    ready: std::sync::mpsc::Sender<Result<(), AudioError>>,
) -> Result<VoiceNote, AudioError> {
    let setup = (|| {
        let (capture, ring) = device::open_capture(device_id.as_deref(), 500)?;
        let resampler = MonoResampler::new(capture.sample_rate, CODEC_RATE)?;
        let encoder = VoiceEncoder::new(EncoderConfig {
            bitrate: VOICE_BITRATE,
            fec: false,
            dtx: false,
            expected_loss_percent: 0,
            complexity: 9,
        })?;
        Ok((capture, ring, resampler, encoder))
    })();
    let (capture, mut ring, mut resampler, mut encoder) = match setup {
        Ok(v) => {
            let _ = ready.send(Ok(()));
            v
        }
        Err(e) => {
            let _ = ready.send(Err(AudioError::Device(format!("{e}"))));
            return Err(e);
        }
    };
    let mut writer = OggOpusWriter::new(rand_serial());
    let mut raw = Vec::with_capacity(4096);
    let mut pcm: Vec<f32> = Vec::with_capacity(FRAME_SAMPLES * 4);
    let mut packet = vec![0u8; MAX_PACKET];
    let mut levels = Vec::new();
    let mut frames: u32 = 0;
    let mut bar_peak = 0.0f32;
    while !sh.stop.load(Ordering::Relaxed) {
        raw.clear();
        let n = ring.slots();
        if n == 0 {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        if let Ok(chunk) = ring.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            raw.extend_from_slice(a);
            raw.extend_from_slice(b);
            chunk.commit_all();
        }
        resampler.process(&raw, &mut pcm)?;
        while pcm.len() >= FRAME_SAMPLES {
            let frame: Vec<f32> = pcm.drain(..FRAME_SAMPLES).collect();
            let rms = (frame.iter().map(|s| s * s).sum::<f32>() / FRAME_SAMPLES as f32).sqrt();
            bar_peak = bar_peak.max(rms);
            // One loudness value per 100 ms (5 frames).
            if frames % 5 == 4 {
                levels.push(bar_peak);
                bar_peak = 0.0;
            }
            let shown = (rms * 4.0).clamp(0.0, 1.0);
            sh.level.store((shown * 1000.0) as u32, Ordering::Relaxed);
            let len = encoder.encode(&frame, &mut packet)?;
            writer.push(&packet[..len]);
            frames += 1;
            let ms = frames * 20;
            sh.elapsed_ms.store(ms, Ordering::Relaxed);
            if ms >= MAX_RECORDING_MS {
                sh.stop.store(true, Ordering::Relaxed);
                break;
            }
        }
    }
    drop(capture);
    if sh.cancel.load(Ordering::Relaxed) {
        return Err(AudioError::Device("cancelled".into()));
    }
    Ok(VoiceNote {
        ogg: writer.finish(),
        duration_ms: frames * 20,
        waveform: waveform(&levels),
    })
}

fn rand_serial() -> u32 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
        .unwrap_or(0x5eed);
    t.wrapping_mul(2_654_435_761)
}

// ---- Playback ----

struct PlayShared {
    stop: AtomicBool,
    paused: AtomicBool,
    /// Speed × 100.
    speed: AtomicU32,
    /// Source position in milliseconds.
    position_ms: AtomicU32,
    /// A seek request in milliseconds + 1 (0 = none).
    seek: AtomicU64,
    finished: AtomicBool,
}

/// Plays one voice message on the output device (`None` = system default).
pub struct Player {
    shared: Arc<PlayShared>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub duration_ms: u32,
}

impl Player {
    pub fn start(ogg: Vec<u8>, device_id: Option<String>, speed: f32) -> Result<Self, AudioError> {
        let (pre_skip, packets) = read_ogg_opus(&ogg)?;
        if packets.is_empty() {
            return Err(AudioError::Device("voice message: no audio".into()));
        }
        let duration_ms = (packets.len() as u32 * 20).saturating_sub(u32::from(pre_skip) / 48);
        let shared = Arc::new(PlayShared {
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            speed: AtomicU32::new((speed * 100.0) as u32),
            position_ms: AtomicU32::new(0),
            seek: AtomicU64::new(0),
            finished: AtomicBool::new(false),
        });
        let (playback, producer) = device::open_playback(device_id.as_deref(), 400)?;
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("tp-voice-play".into())
            .spawn(move || play(playback, producer, packets, pre_skip, sh))
            .map_err(|e| AudioError::Device(e.to_string()))?;
        Ok(Self {
            shared,
            thread: Some(thread),
            duration_ms,
        })
    }

    pub fn position_ms(&self) -> u32 {
        self.shared.position_ms.load(Ordering::Relaxed)
    }

    pub fn finished(&self) -> bool {
        self.shared.finished.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Relaxed);
    }

    pub fn paused(&self) -> bool {
        self.shared.paused.load(Ordering::Relaxed)
    }

    pub fn set_speed(&self, speed: f32) {
        self.shared
            .speed
            .store((speed.clamp(0.5, 3.0) * 100.0) as u32, Ordering::Relaxed);
    }

    pub fn seek_ms(&self, ms: u32) {
        self.shared.seek.store(u64::from(ms) + 1, Ordering::Relaxed);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn play(
    playback: device::Playback,
    mut producer: rtrb::Producer<f32>,
    packets: Vec<Vec<u8>>,
    pre_skip: u16,
    sh: Arc<PlayShared>,
) {
    let Ok(mut decoder) = VoiceDecoder::new() else {
        sh.finished.store(true, Ordering::Relaxed);
        return;
    };
    let Ok(mut resampler) = MonoResampler::new(CODEC_RATE, playback.sample_rate) else {
        sh.finished.store(true, Ordering::Relaxed);
        return;
    };
    let mut stretch = TimeStretch::new(sh.speed.load(Ordering::Relaxed) as f32 / 100.0);
    let mut next = 0usize;
    let mut skip = usize::from(pre_skip);
    let mut frame = vec![0f32; FRAME_SAMPLES * 6];
    let mut stretched = Vec::new();
    let mut device_pcm = Vec::new();
    let mut queued: std::collections::VecDeque<f32> = std::collections::VecDeque::new();
    // Source samples handed to the stretcher (for the position).
    let mut fed = 0usize;
    let mut base_ms = 0u32;
    while !sh.stop.load(Ordering::Relaxed) {
        let seek = sh.seek.swap(0, Ordering::Relaxed);
        if seek > 0 {
            let ms = (seek - 1) as u32;
            next = ((ms / 20) as usize).min(packets.len());
            base_ms = next as u32 * 20;
            stretch = TimeStretch::new(sh.speed.load(Ordering::Relaxed) as f32 / 100.0);
            fed = 0;
            skip = 0;
            queued.clear();
            resampler.reset();
            sh.finished.store(false, Ordering::Relaxed);
        }
        let speed = sh.speed.load(Ordering::Relaxed) as f32 / 100.0;
        if (stretch.speed() - speed).abs() > 0.001 {
            stretch.set_speed(speed);
        }
        if sh.paused.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        // Keep about 100 ms queued for the device.
        let target = playback.sample_rate as usize / 10;
        while queued.len() < target && next < packets.len() {
            let n = decoder.decode(&packets[next], &mut frame).unwrap_or(0);
            next += 1;
            let mut pcm = &frame[..n];
            if skip > 0 {
                let s = skip.min(pcm.len());
                pcm = &pcm[s..];
                skip -= s;
            }
            fed += pcm.len();
            stretch.push(pcm);
            stretched.clear();
            stretch.pull(&mut stretched);
            device_pcm.clear();
            if resampler.process(&stretched, &mut device_pcm).is_err() {
                break;
            }
            queued.extend(device_pcm.iter().copied());
        }
        let consumed_ms = base_ms + (stretch.consumed().min(fed) / 48) as u32;
        sh.position_ms.store(consumed_ms, Ordering::Relaxed);
        let free = producer.slots();
        let n = free.min(queued.len());
        if n > 0
            && let Ok(mut chunk) = producer.write_chunk(n)
        {
            let (a, b) = chunk.as_mut_slices();
            for dst in a.iter_mut().chain(b.iter_mut()) {
                *dst = queued.pop_front().unwrap_or(0.0);
            }
            chunk.commit_all();
        }
        if next >= packets.len() && queued.is_empty() {
            // Let the device play out what it has, then report the end.
            std::thread::sleep(Duration::from_millis(250));
            sh.position_ms
                .store(base_ms.max(packets.len() as u32 * 20), Ordering::Relaxed);
            sh.finished.store(true, Ordering::Relaxed);
            // Wait for a seek (play again) or the stop.
            while !sh.stop.load(Ordering::Relaxed) && sh.seek.load(Ordering::Relaxed) == 0 {
                std::thread::sleep(Duration::from_millis(30));
            }
            continue;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(playback);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ogg_round_trip_keeps_every_packet_and_checksums() {
        let mut w = OggOpusWriter::new(7);
        let packets: Vec<Vec<u8>> = (0..130u32)
            .map(|i| vec![(i % 251) as u8; 20 + (i as usize * 7) % 400])
            .collect();
        for p in &packets {
            w.push(p);
        }
        let ogg = w.finish();
        assert!(ogg.starts_with(b"OggS"));
        let (pre, back) = read_ogg_opus(&ogg).unwrap();
        assert_eq!(pre, PRE_SKIP);
        assert_eq!(back, packets);
        // A damaged byte ends the stream at that page instead of returning garbage.
        let mut broken = ogg.clone();
        let last = broken.len() - 3;
        broken[last] ^= 0xff;
        let (_, part) = read_ogg_opus(&broken).unwrap();
        assert!(part.len() < packets.len() && part.len() >= 100);
        assert!(read_ogg_opus(b"RIFF....").is_err());
    }

    #[test]
    fn encoded_speech_decodes_through_the_ogg_container() {
        let mut enc = VoiceEncoder::new(EncoderConfig {
            bitrate: VOICE_BITRATE,
            fec: false,
            dtx: false,
            expected_loss_percent: 0,
            complexity: 5,
        })
        .unwrap();
        let mut w = OggOpusWriter::new(1);
        let mut buf = vec![0u8; MAX_PACKET];
        for f in 0..50 {
            let frame: Vec<f32> = (0..FRAME_SAMPLES)
                .map(|i| ((f * FRAME_SAMPLES + i) as f32 * 0.05).sin() * 0.3)
                .collect();
            let n = enc.encode(&frame, &mut buf).unwrap();
            w.push(&buf[..n]);
        }
        let ogg = w.finish();
        // 24 kbit/s for one second ≈ 3 KB.
        assert!(ogg.len() < 6000, "{} bytes", ogg.len());
        let (_, packets) = read_ogg_opus(&ogg).unwrap();
        let mut dec = VoiceDecoder::new().unwrap();
        let mut out = vec![0f32; FRAME_SAMPLES * 6];
        let mut energy = 0.0;
        for p in &packets {
            let n = dec.decode(p, &mut out).unwrap();
            assert_eq!(n, FRAME_SAMPLES);
            energy += out[..n].iter().map(|s| s * s).sum::<f32>();
        }
        assert!(energy > 10.0);
    }

    #[test]
    fn waveform_is_bounded_and_normalised() {
        assert!(waveform(&[]).is_empty());
        let w = waveform(&[0.0, 0.5, 1.0, 0.25]);
        assert_eq!(w, vec![0, 128, 255, 64]);
        let long: Vec<f32> = (0..1234).map(|i| (i % 10) as f32).collect();
        let w = waveform(&long);
        assert_eq!(w.len(), WAVEFORM_BARS);
        assert_eq!(*w.iter().max().unwrap(), 255);
    }

    #[test]
    fn time_stretch_keeps_the_pitch_and_shortens_the_signal() {
        // 1 s of 440 Hz at 48 kHz.
        let input: Vec<f32> = (0..48_000)
            .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48_000.0).sin() * 0.5)
            .collect();
        for speed in [1.5f32, 2.0] {
            let mut ts = TimeStretch::new(speed);
            let mut out = Vec::new();
            for chunk in input.chunks(960) {
                ts.push(chunk);
                ts.pull(&mut out);
            }
            let expected = 48_000.0 / speed;
            assert!(
                (out.len() as f32 - expected).abs() < 3_000.0,
                "speed {speed}: {} samples",
                out.len()
            );
            // Zero crossings per second stay at ~880 (same pitch).
            let body = &out[2_000..out.len() - 2_000];
            let crossings = body
                .windows(2)
                .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
                .count() as f32;
            let per_second = crossings / (body.len() as f32 / 48_000.0);
            assert!(
                (per_second - 880.0).abs() < 60.0,
                "speed {speed}: {per_second}"
            );
        }
        // 1×: the input as is.
        let mut ts = TimeStretch::new(1.0);
        let mut out = Vec::new();
        ts.push(&input[..1000]);
        ts.pull(&mut out);
        assert_eq!(out, input[..1000]);
    }
}
