//! Webcams in a call (2.x phase 3.5): our camera (the share pipeline with a camera source
//! and two layers, on the session's camera m-lines), the cameras of the others (decoded
//! only for the tiles the UI says are visible: large tiles get the high layer, small ones
//! the low layer, invisible ones nothing) and our own picture (our low layer decoded
//! locally, so the camera is opened once).

use super::*;
use turbo_pancake_media_transport::video::VideoPacketizer;

/// Key of our own camera picture in the camera slots (never a real SSRC: the SFU assigns
/// non-zero ones).
pub const SELF_CAMERA: u32 = 0;

/// Another member's camera as the server announced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CameraState {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub low: bool,
}

/// Another member's camera for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraView {
    pub peer_id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// The stream we decode now (key of its pictures in [`Session::cameras`]), if the
    /// tile is visible.
    pub ssrc: Option<u32>,
    /// That stream is the high layer.
    pub high: bool,
}

pub(super) struct OwnCamera {
    pub share: ScreenShare,
    pub config: ShareConfig,
    pub announced: (u32, u32, u32),
}

impl Core {
    /// Turns our camera on (or switches camera); announced with the next chance.
    pub(super) fn start_camera(&mut self, index: usize) {
        if !self.camera_supported {
            self.snap.last_error =
                Some("камера: сервер не поддерживает видео с камеры — нужно обновление".into());
            return;
        }
        if let Some(old) = self.camera.take() {
            old.share.stop();
        }
        let route = self.camera_route.clone();
        let high = Box::new(move |f: turbo_pancake_media_video::EncodedFrame| {
            let route = route.lock().unwrap();
            let Some(tx) = route.as_ref() else {
                return false;
            };
            tx.try_send(VideoOut {
                timestamp: rtp_time(f.timestamp),
                data: f.data,
            })
            .is_ok()
        });
        let (route, own, own_ssrcs) = (
            self.camera_low_route.clone(),
            self.camera_decoder_route.clone(),
            self.camera_ssrcs.clone(),
        );
        let mut packetizer = VideoPacketizer::default();
        let mut seq = 0u64;
        let low = Box::new(move |f: turbo_pancake_media_video::EncodedFrame| {
            let timestamp = rtp_time(f.timestamp);
            // Our own tile: the low layer decoded here like anybody else's.
            if own_ssrcs.lock().unwrap().contains(&SELF_CAMERA)
                && let Some(tx) = own.lock().unwrap().as_ref()
            {
                let parts = packetizer.packetize(&f.data);
                let n = parts.len();
                for (i, payload) in parts.into_iter().enumerate() {
                    let _ = tx.try_send(VideoIn {
                        ssrc: SELF_CAMERA,
                        seq,
                        timestamp,
                        marker: i + 1 == n,
                        payload,
                        arrival: Instant::now(),
                        preview: true,
                        camera: true,
                    });
                    seq += 1;
                }
            }
            let route = route.lock().unwrap();
            let Some(tx) = route.as_ref() else {
                return false;
            };
            tx.try_send(VideoOut {
                timestamp,
                data: f.data,
            })
            .is_ok()
        });
        let config = ShareConfig::camera(index);
        match ScreenShare::start_layers(config, high, Some(low)) {
            Ok(share) => {
                self.camera = Some(OwnCamera {
                    share,
                    config,
                    announced: (0, 0, 0),
                });
                self.snap.last_error = None;
                self.announce_camera();
                self.sync_cameras();
            }
            Err(VideoError::Unsupported) => {
                self.snap.last_error = Some("камера на этой ОС пока не поддерживается".into());
            }
            Err(e) => self.snap.last_error = Some(format!("камера: {e}")),
        }
        self.dirty = true;
    }

    pub(super) fn stop_camera(&mut self) {
        if let Some(c) = self.camera.take() {
            c.share.stop();
            self.announce_camera();
            self.sync_cameras();
        }
        self.dirty = true;
    }

    /// Tells the server whether our camera is on (repeated after every media offer).
    pub(super) fn announce_camera(&mut self) {
        let (Some(room), true, true) = (
            self.joined.clone(),
            self.media.is_some(),
            self.camera_supported,
        ) else {
            return;
        };
        let body = match &mut self.camera {
            Some(c) => {
                let st = c.share.stats();
                let (w, h, fps) = if st.width > 0 {
                    (st.width, st.height, st.fps)
                } else {
                    (c.config.width, c.config.height, c.config.fps)
                };
                c.announced = (w, h, fps);
                v1::CameraState {
                    room_id: room,
                    active: true,
                    width: w,
                    height: h,
                    fps,
                    low: c.config.preview.is_some(),
                }
            }
            None => v1::CameraState {
                room_id: room,
                ..Default::default()
            },
        };
        self.push(C::Camera(body));
    }

    /// The cameras we want: the UI's visible tiles (large → high layer, small → low),
    /// limited to members whose camera is on. Tells the server and the decoder when it
    /// changed.
    pub(super) fn sync_cameras(&mut self) {
        let on = |p: &String| self.cameras_on.contains_key(p) && self.members.contains_key(p);
        let mut high: Vec<String> = self
            .camera_view
            .0
            .iter()
            .filter(|p| on(p))
            .take(proto::MAX_HIGH_CAMERAS)
            .cloned()
            .collect();
        let mut low: Vec<String> = Vec::new();
        for p in self.camera_view.0.iter().chain(&self.camera_view.1) {
            if on(p) && !high.contains(p) && !low.contains(p) {
                low.push(p.clone());
            }
        }
        // A camera without a low layer is shown with its only (high) layer.
        let (move_up, keep): (Vec<String>, Vec<String>) = low
            .into_iter()
            .partition(|p| self.cameras_on.get(p).is_some_and(|c| !c.low));
        high.extend(move_up);
        low = keep;
        let mut streams: Vec<(u32, Option<KeyframeRequester>)> = Vec::new();
        let mut shown = HashMap::new();
        for (peer, is_high) in high
            .iter()
            .map(|p| (p, true))
            .chain(low.iter().map(|p| (p, false)))
        {
            let Some(&(hi, lo)) = self.camera_tracks.get(peer) else {
                continue;
            };
            let (ssrc, _) = if is_high { hi } else { lo };
            if ssrc == 0 {
                continue;
            }
            shown.insert(peer.clone(), (ssrc, is_high));
            streams.push((
                ssrc,
                self.media
                    .as_ref()
                    .map(|m| m.driver.keyframe_requester(ssrc)),
            ));
        }
        if self.camera.is_some() && self.camera_self_view {
            streams.push((SELF_CAMERA, None));
        }
        *self.camera_ssrcs.lock().unwrap() = streams.iter().map(|(s, _)| *s).collect();
        self.camera_shown = shown;
        if streams.is_empty() {
            *self.camera_decoder_route.lock().unwrap() = None;
            if let Some(d) = self.camera_decoder.take() {
                d.stop();
            }
            self.camera_slots.lock().unwrap().clear();
        } else {
            if self.camera_decoder.is_none() {
                match PreviewDecoder::start(self.camera_slots.clone()) {
                    Ok(d) => {
                        *self.camera_decoder_route.lock().unwrap() = Some(d.sender());
                        self.camera_decoder = Some(d);
                    }
                    Err(e) => self.snap.last_error = Some(format!("камеры: {e}")),
                }
            }
            if let Some(d) = &self.camera_decoder {
                d.set_streams(streams);
            }
        }
        let want = (high, low);
        if want != self.camera_told
            && self.camera_supported
            && let (Some(room), true) = (self.joined.clone(), self.media.is_some())
        {
            self.camera_told = want.clone();
            self.push(C::SubscribeCameras(v1::SubscribeCameras {
                room_id: room,
                high: want.0,
                low: want.1,
            }));
        }
    }

    /// A camera track of another member (high or low layer) was published / ended.
    pub(super) fn camera_track(&mut self, t: &v1::TrackPublished, published: bool) {
        let low = t.kind() == v1::TrackKind::CameraLow;
        let rtx = (t.rtx_ssrc != 0).then_some(t.rtx_ssrc);
        let entry = self
            .camera_tracks
            .entry(t.peer_id.clone())
            .or_insert(((0, None), (0, None)));
        let slot = if low { &mut entry.1 } else { &mut entry.0 };
        if published {
            let old = slot.0;
            *slot = (t.ssrc, rtx);
            if let Some(m) = &self.media {
                if old != 0 && old != t.ssrc {
                    let _ = m.driver.forget_source(old);
                }
                let _ = m.driver.expect_camera_source(t.ssrc, rtx, low);
            }
        } else if slot.0 == t.ssrc {
            *slot = (0, None);
            if let Some(m) = &self.media {
                let _ = m.driver.forget_source(t.ssrc);
            }
        }
        self.sync_cameras();
    }

    /// Our camera's stats and the others' cameras for the snapshot.
    pub(super) fn publish_cameras(&mut self) {
        if let Some(c) = &self.camera
            && !c.share.is_running()
        {
            let why = c
                .share
                .stats()
                .error
                .unwrap_or_else(|| "остановлена".into());
            self.stop_camera();
            self.snap.last_error = Some(format!("камера: {why}"));
        }
        if let Some(c) = &self.camera {
            let st = c.share.stats();
            if st.width > 0 && (st.width, st.height, st.fps) != c.announced {
                self.announce_camera();
            }
        }
        self.snap.camera = self.camera.as_ref().map(|c| c.share.stats());
        self.snap.camera_supported = self.camera_supported;
        self.snap.camera_decoder = self.camera_decoder.as_ref().map(PreviewDecoder::stats);
        let mut cams: Vec<(u64, CameraView)> = self
            .cameras_on
            .iter()
            .filter_map(|(peer, c)| {
                let (order, name) = self.members.get(peer)?;
                let shown = self.camera_shown.get(peer).copied();
                Some((
                    *order,
                    CameraView {
                        peer_id: peer.clone(),
                        name: name.clone(),
                        width: c.width,
                        height: c.height,
                        ssrc: shown.map(|(s, _)| s),
                        high: shown.is_some_and(|(_, h)| h),
                    },
                ))
            })
            .collect();
        cams.sort_by_key(|(o, _)| *o);
        self.snap.cameras = cams.into_iter().map(|(_, c)| c).collect();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn self_camera_key_is_not_an_sfu_ssrc() {
        // The SFU never assigns 0 (`new_ssrc_besides` skips it).
        assert_eq!(super::SELF_CAMERA, 0);
    }
}
