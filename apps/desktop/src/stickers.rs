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
    /// WebP (still or animated; animated ones show their first frame).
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
    }
}
