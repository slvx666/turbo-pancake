//! The embedded sticker pack (see `build.rs`): stickers travel as an id in a message,
//! the pictures are in the executable. Pictures are decoded only when shown and kept
//! small (no decoded pack in memory while the panel is closed and no sticker is on
//! screen).

/// One embedded sticker.
pub struct Sticker {
    /// Sent in messages: `[a-z0-9_]{1,32}`.
    pub id: &'static str,
    /// The name it is found by in the panel's search.
    pub code: &'static str,
    pub width: u32,
    pub height: u32,
    /// Shown when received, not offered in the panel.
    pub hidden: bool,
    /// WebP (still or animated; animated ones play only while on screen).
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/stickers.rs"));

pub fn find(id: &str) -> Option<&'static Sticker> {
    STICKERS.iter().find(|s| s.id == id)
}

/// Stickers offered in the panel, filtered by `query` (id or name, case-insensitive).
pub fn offered(query: &str) -> Vec<&'static Sticker> {
    let q = query.trim().to_lowercase();
    STICKERS
        .iter()
        .filter(|s| !s.hidden)
        .filter(|s| q.is_empty() || s.id.contains(&q) || s.code.to_lowercase().contains(&q))
        .collect()
}

/// Is `id` a well-formed sticker id (the same rule as the server's)?
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The first frame scaled to fit `max` px, as RGBA8 (width, height, pixels).
pub fn decode(sticker: &Sticker, max: u32) -> Option<(u32, u32, Vec<u8>)> {
    let image =
        image::load_from_memory_with_format(sticker.bytes, image::ImageFormat::WebP).ok()?;
    let image = if image.width() > max || image.height() > max {
        image.resize(max, max, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

/// One frame of an animated sticker: how long it shows and its RGBA8 pixels.
pub struct Frame {
    pub delay_ms: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Most frames decoded of one animation (longer ones are cut, the loop restarts).
pub const MAX_FRAMES: usize = 90;

/// Does the WebP carry an animation (an `ANIM` chunk in its extended header)?
pub fn animated(sticker: &Sticker) -> bool {
    let b = sticker.bytes;
    b.len() > 30 && &b[0..4] == b"RIFF" && &b[8..16] == b"WEBPVP8X" && b[20] & 0x02 != 0
}

/// Every frame of an animated sticker scaled to fit `max` px (up to [`MAX_FRAMES`]);
/// `None` for still or broken pictures. Decoded only while the sticker is on screen.
pub fn frames(sticker: &Sticker, max: u32) -> Option<Vec<Frame>> {
    use image::AnimationDecoder;
    if !animated(sticker) {
        return None;
    }
    let decoder =
        image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(sticker.bytes)).ok()?;
    let mut out = Vec::new();
    for frame in decoder.into_frames().take(MAX_FRAMES) {
        let frame = frame.ok()?;
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = (num / den.max(1)).clamp(20, 1000);
        let picture = image::DynamicImage::ImageRgba8(frame.into_buffer());
        let picture = if picture.width() > max || picture.height() > max {
            picture.resize(max, max, image::imageops::FilterType::Triangle)
        } else {
            picture
        };
        let rgba = picture.to_rgba8();
        out.push(Frame {
            delay_ms,
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw(),
        });
    }
    (out.len() > 1).then_some(out)
}

/// The frame shown `elapsed_ms` after the animation started (it loops).
pub fn frame_at(delays: &[u32], elapsed_ms: u64) -> usize {
    let total: u64 = delays.iter().map(|&d| u64::from(d)).sum();
    if total == 0 {
        return 0;
    }
    let mut t = elapsed_ms % total;
    for (i, &d) in delays.iter().enumerate() {
        if t < u64::from(d) {
            return i;
        }
        t -= u64::from(d);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_embedded_pack() {
        assert!(valid_id("aga") && valid_id("sad_smile2"));
        for bad in ["", "Aga", "a-b", "a b", &"a".repeat(33)] {
            assert!(!valid_id(bad), "{bad}");
        }
        // Builds without the private pack have none; with it, each one decodes.
        for s in STICKERS {
            assert!(valid_id(s.id));
            let (w, h, px) = decode(s, 64).expect(s.id);
            assert!(w <= 64 && h <= 64 && px.len() == (w * h * 4) as usize);
        }
        assert!(offered("").iter().all(|s| !s.hidden));
        for s in STICKERS.iter().filter(|s| animated(s)) {
            let f = frames(s, 64).expect(s.id);
            assert!(f.len() > 1 && f.len() <= MAX_FRAMES);
            assert!(f.iter().all(|f| f.width <= 64 && f.delay_ms >= 20));
        }
    }

    #[test]
    fn animation_loops_over_the_frame_delays() {
        let d = [100, 50, 200];
        assert_eq!(frame_at(&d, 0), 0);
        assert_eq!(frame_at(&d, 99), 0);
        assert_eq!(frame_at(&d, 100), 1);
        assert_eq!(frame_at(&d, 151), 2);
        assert_eq!(frame_at(&d, 350), 0, "loops");
        assert_eq!(frame_at(&[], 10), 0);
    }
}
