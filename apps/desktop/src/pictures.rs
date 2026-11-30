//! Pictures for the interface (FEATURES_PLAN 4.5, 5.1): round avatars made once from the
//! server's JPEG (the corners are cut out here, so every renderer draws them the same
//! way), the avatar crop, photo compression before sending, and bounded decoding for the
//! photo viewer. Everything here is plain image work, called off the UI thread.

use std::path::{Path, PathBuf};

/// RGBA pixels with their size.
pub type Pixels = (u32, u32, Vec<u8>);

/// The longest side of a photo after compression.
pub const PHOTO_MAX_SIDE: u32 = 2560;
/// Photos smaller than this and within the size limit are sent as they are.
pub const PHOTO_KEEP_BYTES: u64 = 400 * 1024;
/// Side of the avatar file sent to the server (it makes 64 and 256 px itself).
pub const AVATAR_UPLOAD_SIDE: u32 = 512;

/// Decodes `bytes`, crops the centre square, scales it to `side` and makes the corners
/// transparent: a circle, or a rounded square (`group`) like the group avatars.
pub fn avatar(bytes: &[u8], side: u32, group: bool) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    let s = w.min(h).max(1);
    let square = img.crop_imm((w - s) / 2, (h - s) / 2, s, s);
    let mut rgba = square
        .resize_exact(side, side, image::imageops::FilterType::Triangle)
        .to_rgba8();
    mask(&mut rgba, group);
    Some((side, side, rgba.into_raw()))
}

/// Cuts the corners: alpha follows the distance to the shape's edge (one pixel of
/// anti-aliasing).
fn mask(img: &mut image::RgbaImage, group: bool) {
    let side = img.width() as f32;
    let r = side / 2.0;
    let corner = if group { side * 0.3 } else { r };
    for (x, y, p) in img.enumerate_pixels_mut() {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        // Distance outside the rounded square of corner radius `corner`.
        let dx = (px - r).abs() - (r - corner);
        let dy = (py - r).abs() - (r - corner);
        let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() - corner;
        let a = (0.5 - outside).clamp(0.0, 1.0);
        p.0[3] = (f32::from(p.0[3]) * a).round() as u8;
    }
}

/// The crop chosen in the avatar dialog: the square's left and top as fractions of the
/// picture's width and height, its side as a fraction of the shorter side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub side: f32,
}

/// Pixel rectangle of `crop` in a `w`×`h` picture, kept inside it.
pub fn crop_rect(w: u32, h: u32, crop: Crop) -> (u32, u32, u32) {
    let short = w.min(h).max(1) as f32;
    let side = (crop.side.clamp(0.05, 1.0) * short).round().max(1.0) as u32;
    let side = side.min(w).min(h).max(1);
    let x = ((crop.left.clamp(0.0, 1.0) * w as f32).round() as u32).min(w - side);
    let y = ((crop.top.clamp(0.0, 1.0) * h as f32).round() as u32).min(h - side);
    (x, y, side)
}

/// Crops `source` and writes a square PNG of [`AVATAR_UPLOAD_SIDE`] px to `out`.
pub fn crop_avatar(source: &Path, crop: Crop, out: &Path) -> Result<(), String> {
    let img = image::open(source).map_err(|e| e.to_string())?;
    let (x, y, side) = crop_rect(img.width(), img.height(), crop);
    let target = side.min(AVATAR_UPLOAD_SIDE);
    let square = img.crop_imm(x, y, side, side).resize_exact(
        target,
        target,
        image::imageops::FilterType::Lanczos3,
    );
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    square
        .to_rgba8()
        .save_with_format(out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())
}

/// A photo to send, made lighter: JPEG of at most [`PHOTO_MAX_SIDE`] px written into
/// `dir`. `None` = send the original (not a photo, an animation, already small, or the
/// result would not be smaller).
pub fn compress_photo(source: &Path, dir: &Path) -> Option<PathBuf> {
    let ext = source
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp") {
        return None;
    }
    let size = std::fs::metadata(source).ok()?.len();
    let img = image::open(source).ok()?;
    let big = img.width().max(img.height()) > PHOTO_MAX_SIDE;
    if !big && size <= PHOTO_KEEP_BYTES {
        return None;
    }
    // Pictures with transparency (screenshots of icons, stickers) keep it as PNG.
    if ext == "png" && img.color().has_alpha() && !big {
        return None;
    }
    let img = if big {
        img.resize(
            PHOTO_MAX_SIDE,
            PHOTO_MAX_SIDE,
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        img
    };
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "photo".into());
    std::fs::create_dir_all(dir).ok()?;
    let out = dir.join(format!("{stem}.jpg"));
    let file = std::fs::File::create(&out).ok()?;
    let mut writer = std::io::BufWriter::new(file);
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 85);
    img.to_rgb8().write_with_encoder(encoder).ok()?;
    drop(writer);
    let new_size = std::fs::metadata(&out).ok()?.len();
    if new_size >= size {
        let _ = std::fs::remove_file(&out);
        return None;
    }
    Some(out)
}

/// Decodes a picture scaled to fit `max_w`×`max_h` (the viewer shows one at a time).
pub fn decode_fit(path: &Path, max_w: u32, max_h: u32) -> Option<Pixels> {
    let img = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let img = if img.width() > max_w || img.height() > max_h {
        img.resize(max_w, max_h, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

/// Decodes a small picture held in memory (thumbnails, the blurred previews).
pub fn decode_bytes(bytes: &[u8], max_side: u32) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width().max(img.height()) > max_side {
        img.resize(max_side, max_side, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 100, 50, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn avatars_are_square_with_transparent_corners() {
        let (w, h, px) = avatar(&png(300, 200), 64, false).unwrap();
        assert_eq!((w, h), (64, 64));
        let alpha = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(32, 32), 255);
        assert_eq!(alpha(32, 1), 255);
        // A group's rounded square keeps more of the corner than a circle.
        let (_, _, g) = avatar(&png(64, 64), 64, true).unwrap();
        assert!(g[((6 * 64 + 6) * 4 + 3) as usize] > alpha(6, 6));
        assert!(avatar(b"not a picture", 64, false).is_none());
    }

    #[test]
    fn crop_stays_inside_the_picture() {
        assert_eq!(
            crop_rect(
                400,
                200,
                Crop {
                    left: 0.25,
                    top: 0.0,
                    side: 1.0
                }
            ),
            (100, 0, 200)
        );
        assert_eq!(
            crop_rect(
                400,
                200,
                Crop {
                    left: 0.9,
                    top: 0.9,
                    side: 0.5
                }
            ),
            (300, 100, 100)
        );
        let dir = std::env::temp_dir().join(format!("tp-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.png");
        std::fs::write(&src, png(900, 600)).unwrap();
        let out = dir.join("avatar.png");
        crop_avatar(
            &src,
            Crop {
                left: 0.1,
                top: 0.0,
                side: 0.8,
            },
            &out,
        )
        .unwrap();
        let img = image::open(&out).unwrap();
        assert_eq!((img.width(), img.height()), (480, 480));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn photos_are_compressed_only_when_it_helps() {
        let dir = std::env::temp_dir().join(format!("tp-photos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A noisy big picture: worth compressing, scaled to 2560.
        let mut img = image::RgbImage::new(2700, 1800);
        let mut seed = 0x1234_5678u32;
        for p in img.pixels_mut() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_le_bytes();
            *p = image::Rgb([a, b, c]);
        }
        let big = dir.join("big.png");
        img.save(&big).unwrap();
        let out = compress_photo(&big, &dir.join("out")).expect("compressed");
        let back = image::open(&out).unwrap();
        assert_eq!(back.width(), PHOTO_MAX_SIDE);
        assert!(std::fs::metadata(&out).unwrap().len() < std::fs::metadata(&big).unwrap().len());
        // Small pictures and other files go as they are.
        let small = dir.join("small.png");
        std::fs::write(&small, png(64, 64)).unwrap();
        assert!(compress_photo(&small, &dir.join("out")).is_none());
        let text = dir.join("notes.txt");
        std::fs::write(&text, "hi").unwrap();
        assert!(compress_photo(&text, &dir.join("out")).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
