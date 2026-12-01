//! Colour emoji pictures (FEATURES_PLAN 5.4 risk "emoji in Slint"): the software renderer
//! draws Segoe UI Emoji glyphs in one colour, so the emoji panel and emoji-only messages
//! show pictures that Direct2D/DirectWrite draw from the system's own colour emoji font.
//! Nothing is shipped with the app (no third-party art); pictures are made when first
//! shown (the panel being open) and kept in a small cache.

/// Premultiplied RGBA8 picture of `text` (one emoji or a few) drawn `px` high, centred
/// in a `width_em` × 1 em box; `None` where the system cannot draw it.
pub fn render(text: &str, px: u32, width_em: u32) -> Option<(u32, u32, Vec<u8>)> {
    if text.is_empty() || !(8..=256).contains(&px) || !(1..=4).contains(&width_em) {
        return None;
    }
    imp::render(text, px, width_em)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::cell::RefCell;

    use windows::Win32::Graphics::Direct2D::Common::{
        D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
        D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1CreateFactory,
        ID2D1Factory1,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory,
        IDWriteFactory,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapCacheOnLoad, WICBitmapLockRead, WICRect,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::core::w;

    struct Factories {
        wic: IWICImagingFactory,
        d2d: ID2D1Factory1,
        dw: IDWriteFactory,
    }

    thread_local! {
        // Leaked on purpose: released in a thread-local destructor at exit, after COM
        // shut down, the factories crash the process (seen as STATUS_INVALID_PARAMETER).
        static FACTORIES: RefCell<Option<Option<&'static Factories>>> = const { RefCell::new(None) };
    }

    fn factories() -> Option<Factories> {
        // SAFETY: plain COM factory creation on this thread; COM may already be
        // initialised by the windowing library (then the call is a no-op).
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let d2d: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            Some(Factories { wic, d2d, dw })
        }
    }

    pub fn render(text: &str, px: u32, width_em: u32) -> Option<(u32, u32, Vec<u8>)> {
        FACTORIES.with_borrow_mut(|slot| {
            let f = (*slot.get_or_insert_with(|| factories().map(|f| &*Box::leak(Box::new(f)))))?;
            draw(f, text, px, width_em)
        })
    }

    fn draw(f: &Factories, text: &str, px: u32, width_em: u32) -> Option<(u32, u32, Vec<u8>)> {
        let (w, h) = (px * width_em, px);
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: COM calls on objects created above; the locked pixel memory is read
        // only while the lock lives and within the size WIC reports.
        unsafe {
            let bitmap = f
                .wic
                .CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
                .ok()?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let target = f.d2d.CreateWicBitmapRenderTarget(&bitmap, &props).ok()?;
            let format =
                f.dw.CreateTextFormat(
                    w!("Segoe UI Emoji"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    px as f32 * 0.78,
                    w!("en-us"),
                )
                .ok()?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER).ok()?;
            format
                .SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
                .ok()?;
            let black = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            };
            let brush = target.CreateSolidColorBrush(&black, None).ok()?;
            let rect = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: w as f32,
                bottom: h as f32,
            };
            target.BeginDraw();
            target.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            target.DrawText(
                &utf16,
                &format,
                &rect,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            target.EndDraw(None, None).ok()?;
            drop(target);
            let area = WICRect {
                X: 0,
                Y: 0,
                Width: w as i32,
                Height: h as i32,
            };
            let lock = bitmap.Lock(&area, WICBitmapLockRead.0 as u32).ok()?;
            let stride = lock.GetStride().ok()? as usize;
            let mut size = 0u32;
            let mut ptr = std::ptr::null_mut();
            lock.GetDataPointer(&mut size, &mut ptr).ok()?;
            if ptr.is_null() || (size as usize) < stride * h as usize {
                return None;
            }
            let data = std::slice::from_raw_parts(ptr, size as usize);
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for row in 0..h as usize {
                for px in data[row * stride..row * stride + w as usize * 4]
                    .as_chunks::<4>()
                    .0
                {
                    // BGRA → RGBA, still premultiplied.
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            }
            if out.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
                return None;
            }
            Some((w, h, out))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn render(_text: &str, _px: u32, _width_em: u32) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn draws_a_coloured_emoji() {
        let Some((w, h, px)) = super::render("🔥", 32, 1) else {
            // A system without the emoji font (server core): nothing to check.
            return;
        };
        assert_eq!((w, h, px.len()), (32, 32, 32 * 32 * 4));
        // Colour, not a grey glyph: some pixel has clearly different channels.
        assert!(
            px.as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 128 && (i32::from(p[0]) - i32::from(p[2])).abs() > 40),
            "monochrome"
        );
        assert!(super::render("", 32, 1).is_none());
        assert!(super::render("x", 4, 1).is_none());
    }
}
