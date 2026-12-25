mod flyout;
mod palette;
mod primitives;
mod taskbar;

pub use flyout::{
    draw_flyout, flyout_cover_rect, flyout_lyric_row_rect, flyout_mute_rect, flyout_next_rect,
    flyout_play_rect, flyout_prev_rect, flyout_progress_hit_rect, flyout_repeat_rect,
    flyout_shuffle_rect, flyout_volume_hit_rect, flyout_volume_pill_rect, FlyoutDrawParams,
};
#[cfg(test)]
pub use flyout::flyout_lyric_transition;
pub use palette::{Rgba, SystemColors, UiPalette};
pub use primitives::{point_in_rect, MarqueeState};
pub use taskbar::{draw_taskbar_widget, TaskbarDrawParams, TaskbarMetrics};

use primitives::{make_text_format, set_ellipsis};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1BitmapBrush, ID2D1Factory, ID2D1RenderTarget,
    ID2D1SolidColorBrush, D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnDemand, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
pub struct RenderContext {
    pub d2d_factory: ID2D1Factory,
    pub dwrite_factory: IDWriteFactory,
    pub wic_factory: IWICImagingFactory,

    pub fmt_tb_title: IDWriteTextFormat,
    pub fmt_tb_artist: IDWriteTextFormat,
    pub fmt_tb_lyric: IDWriteTextFormat,
    pub fmt_tb_icon: IDWriteTextFormat,
    pub fmt_tb_note: IDWriteTextFormat,

    pub fmt_tb_title_sm: IDWriteTextFormat,
    pub fmt_tb_artist_sm: IDWriteTextFormat,
    pub fmt_tb_lyric_sm: IDWriteTextFormat,
    pub fmt_tb_icon_sm: IDWriteTextFormat,
    pub fmt_tb_note_sm: IDWriteTextFormat,

    pub fmt_fl_title: IDWriteTextFormat,
    pub fmt_fl_artist: IDWriteTextFormat,
    pub fmt_fl_album: IDWriteTextFormat,
    pub fmt_fl_time_l: IDWriteTextFormat,
    pub fmt_fl_time_r: IDWriteTextFormat,
    pub fmt_fl_icon_sm: IDWriteTextFormat,
    pub fmt_fl_icon_lg: IDWriteTextFormat,
    pub fmt_fl_note: IDWriteTextFormat,
    pub fmt_fl_lyric_active: IDWriteTextFormat,
    pub fmt_fl_lyric_dim: IDWriteTextFormat,
    pub fmt_fl_lyric_far: IDWriteTextFormat,
}

pub struct DecodedCover {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Computes a weighted vibrant accent color from premultiplied BGRA32 pixels.
pub fn extract_accent_from_pbgra(pixels: &[u8]) -> Option<(f32, f32, f32)> {
    let mut sum_r = 0.0_f64;
    let mut sum_g = 0.0_f64;
    let mut sum_b = 0.0_f64;
    let mut sum_w = 0.0_f64;

    // Sample up to ~1024 pixels evenly so 64x64 and 32x32 give identical quality at low cost.
    let total_px = pixels.len() / 4;
    let stride_px = (total_px / 1024).max(1);
    for idx in (0..total_px).step_by(stride_px) {
        let base = idx * 4;
        let b = pixels[base] as f64;
        let g = pixels[base + 1] as f64;
        let r = pixels[base + 2] as f64;
        let a = pixels[base + 3] as f64;
        if a < 128.0 {
            continue;
        }
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let sat = max_c - min_c;
        if max_c < 35.0 || min_c > 220.0 || sat < 28.0 {
            continue;
        }
        let w = (sat / 255.0).powi(2) * (max_c / 255.0);
        sum_r += r * w;
        sum_g += g * w;
        sum_b += b * w;
        sum_w += w;
    }

    if sum_w < 1.5 {
        return None;
    }
    let mut r = (sum_r / sum_w / 255.0) as f32;
    let mut g = (sum_g / sum_w / 255.0) as f32;
    let mut b = (sum_b / sum_w / 255.0) as f32;
    let max_v = r.max(g).max(b);
    if max_v > 0.001 && max_v < 0.55 {
        let k = 0.55 / max_v;
        r = (r * k).min(0.88);
        g = (g * k).min(0.88);
        b = (b * k).min(0.88);
    } else if max_v > 0.88 {
        let k = 0.88 / max_v;
        r *= k;
        g *= k;
        b *= k;
    }
    Some((
        r.clamp(0.15, 0.88),
        g.clamp(0.15, 0.88),
        b.clamp(0.15, 0.88),
    ))
}

impl RenderContext {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic_factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;

            let ui_font = "Segoe UI Variable Text";
            let icon_font = "Segoe Fluent Icons";

            let fmt_tb_title = make_text_format(
                &dwrite_factory,
                ui_font,
                12.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_tb_artist = make_text_format(
                &dwrite_factory,
                ui_font,
                11.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_tb_lyric = make_text_format(
                &dwrite_factory,
                ui_font,
                11.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_tb_icon = make_text_format(
                &dwrite_factory,
                icon_font,
                11.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let fmt_tb_note = make_text_format(
                &dwrite_factory,
                icon_font,
                14.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;

            // Small-taskbar compact variants: slightly smaller so two rows fit a 28-32 dip strip
            let fmt_tb_title_sm = make_text_format(
                &dwrite_factory,
                ui_font,
                10.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_tb_artist_sm = make_text_format(
                &dwrite_factory,
                ui_font,
                9.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_tb_lyric_sm = make_text_format(
                &dwrite_factory,
                ui_font,
                9.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_tb_icon_sm = make_text_format(
                &dwrite_factory,
                icon_font,
                9.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let fmt_tb_note_sm = make_text_format(
                &dwrite_factory,
                icon_font,
                11.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;

            let fmt_fl_title = make_text_format(
                &dwrite_factory,
                ui_font,
                14.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_fl_artist = make_text_format(
                &dwrite_factory,
                ui_font,
                12.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_fl_album = make_text_format(
                &dwrite_factory,
                ui_font,
                11.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_fl_time_l = make_text_format(
                &dwrite_factory,
                ui_font,
                10.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_fl_time_r = make_text_format(
                &dwrite_factory,
                ui_font,
                10.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?;
            let fmt_fl_icon_sm = make_text_format(
                &dwrite_factory,
                icon_font,
                13.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let fmt_fl_icon_lg = make_text_format(
                &dwrite_factory,
                icon_font,
                14.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let fmt_fl_note = make_text_format(
                &dwrite_factory,
                icon_font,
                28.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let fmt_fl_lyric_active = make_text_format(
                &dwrite_factory,
                ui_font,
                13.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let fmt_fl_lyric_dim = make_text_format(
                &dwrite_factory,
                ui_font,
                11.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let fmt_fl_lyric_far = make_text_format(
                &dwrite_factory,
                ui_font,
                10.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;

            // Enable character ellipsis trimming on single-line flyout artist/album/lyric text
            set_ellipsis(&dwrite_factory, &fmt_fl_artist);
            set_ellipsis(&dwrite_factory, &fmt_fl_album);
            set_ellipsis(&dwrite_factory, &fmt_fl_lyric_active);
            set_ellipsis(&dwrite_factory, &fmt_fl_lyric_dim);
            set_ellipsis(&dwrite_factory, &fmt_fl_lyric_far);

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                wic_factory,
                fmt_tb_title,
                fmt_tb_artist,
                fmt_tb_lyric,
                fmt_tb_icon,
                fmt_tb_note,
                fmt_tb_title_sm,
                fmt_tb_artist_sm,
                fmt_tb_lyric_sm,
                fmt_tb_icon_sm,
                fmt_tb_note_sm,
                fmt_fl_title,
                fmt_fl_artist,
                fmt_fl_album,
                fmt_fl_time_l,
                fmt_fl_time_r,
                fmt_fl_icon_sm,
                fmt_fl_icon_lg,
                fmt_fl_note,
                fmt_fl_lyric_active,
                fmt_fl_lyric_dim,
                fmt_fl_lyric_far,
            })
        }
    }

    pub fn decode_cover_pixels(&self, bytes: &[u8], target_px: u32) -> Option<DecodedCover> {
        unsafe {
            let stream = self.wic_factory.CreateStream().ok()?;
            stream.InitializeFromMemory(bytes).ok()?;
            let decoder = self
                .wic_factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;

            let scaler = self.wic_factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&frame, target_px, target_px, WICBitmapInterpolationModeFant)
                .ok()?;

            let converter = self.wic_factory.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    &scaler,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;

            let stride = target_px * 4;
            let mut pixels = vec![0u8; (stride * target_px) as usize];
            converter
                .CopyPixels(std::ptr::null(), stride, &mut pixels)
                .ok()?;
            Some(DecodedCover {
                width: target_px,
                height: target_px,
                pixels,
            })
        }
    }
}

pub struct LayeredSurface {
    pub width: i32,
    pub height: i32,
    wic_bitmap: IWICBitmap,
    pub rt: ID2D1RenderTarget,
    solid_brush: ID2D1SolidColorBrush,
    hdc_mem: HDC,
    hbmp: HBITMAP,
    dib_bits: *mut u8,
    cover_cache: Option<ID2D1Bitmap>,
    cover_brush: Option<ID2D1BitmapBrush>,
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        self.cover_brush = None;
        self.cover_cache = None;
        unsafe {
            if !self.hbmp.is_invalid() {
                let _ = DeleteObject(self.hbmp);
            }
            if !self.hdc_mem.is_invalid() {
                let _ = DeleteDC(self.hdc_mem);
            }
        }
    }
}

impl LayeredSurface {
    pub fn new(
        ctx: &RenderContext,
        width: i32,
        height: i32,
        dpi: f32,
    ) -> windows::core::Result<Self> {
        unsafe {
            let w = width.max(1) as u32;
            let h = height.max(1) as u32;
            let wic_bitmap = ctx.wic_factory.CreateBitmap(
                w,
                h,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnDemand,
            )?;

            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi,
                dpiY: dpi,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };

            let rt = ctx
                .d2d_factory
                .CreateWicBitmapRenderTarget(&wic_bitmap, &props)?;
            rt.SetDpi(dpi, dpi);
            let solid_brush = rt.CreateSolidColorBrush(&Rgba(1.0, 1.0, 1.0, 1.0).to_d2d(), None)?;

            let hdc_screen = GetDC(HWND::default());
            let hdc_mem = CreateCompatibleDC(hdc_screen);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut dib_bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut dib_bits, None, 0)?;
            SelectObject(hdc_mem, hbmp);
            ReleaseDC(HWND::default(), hdc_screen);

            Ok(Self {
                width: w as i32,
                height: h as i32,
                wic_bitmap,
                rt,
                solid_brush,
                hdc_mem,
                hbmp,
                dib_bits: dib_bits as *mut u8,
                cover_cache: None,
                cover_brush: None,
            })
        }
    }

    pub(super) fn brush(&self, c: Rgba) -> &ID2D1SolidColorBrush {
        unsafe {
            self.solid_brush.SetColor(&c.to_d2d());
        }
        &self.solid_brush
    }

    pub fn clear_cover(&mut self) {
        self.cover_brush = None;
        self.cover_cache = None;
    }

    pub fn set_cover_from_decoded(&mut self, decoded: Option<&DecodedCover>) {
        self.cover_brush = None;
        self.cover_cache = None;
        let Some(decoded) = decoded else {
            return;
        };
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: decoded.width,
            height: decoded.height,
        };
        let stride = decoded.width * 4;
        let bmp = unsafe {
            self.rt
                .CreateBitmap(size, Some(decoded.pixels.as_ptr() as *const _), stride, &props)
                .ok()
        };
        if let Some(bmp) = bmp {
            let bb_props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let brush = unsafe {
                self.rt
                    .CreateBitmapBrush(&bmp, Some(&bb_props), None)
                    .ok()
            };
            self.cover_cache = Some(bmp);
            self.cover_brush = brush;
        }
    }

    pub fn set_cover(&mut self, ctx: &RenderContext, bytes: Option<&[u8]>, target_px: u32) {
        let decoded = bytes.and_then(|b| ctx.decode_cover_pixels(b, target_px));
        self.set_cover_from_decoded(decoded.as_ref());
    }

    pub(super) fn cover_brush(&self) -> Option<(&ID2D1Bitmap, &ID2D1BitmapBrush)> {
        Some((self.cover_cache.as_ref()?, self.cover_brush.as_ref()?))
    }

    pub fn present(&self, hwnd: HWND, screen_pos: POINT, window_alpha: u8) {
        unsafe {
            let stride = (self.width * 4) as u32;
            let buf_size = (self.width * self.height * 4) as usize;
            let dst = std::slice::from_raw_parts_mut(self.dib_bits, buf_size);
            if self
                .wic_bitmap
                .CopyPixels(std::ptr::null(), stride, dst)
                .is_err()
            {
                return;
            }

            let hdc_screen = GetDC(HWND::default());
            let pt_src = POINT { x: 0, y: 0 };
            let sz = SIZE {
                cx: self.width,
                cy: self.height,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: window_alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                hdc_screen,
                Some(&screen_pos),
                Some(&sz),
                self.hdc_mem,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(HWND::default(), hdc_screen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::palette::colorref_to_rgb;
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

    #[test]
    fn taskbar_button_rects_layout() {
        for (w, h, compact) in [(316.0, 40.0, false), (262.0, 28.0, true)] {
            let m = TaskbarMetrics::new(w, h, compact);
            let prev = m.prev_rect();
            let play = m.play_rect();
            let next = m.next_rect();
            let size = m.button_size();

            assert!((prev.right - prev.left - size).abs() < 1e-4);
            assert!((play.right - play.left - size).abs() < 1e-4);
            assert!((next.right - next.left - size).abs() < 1e-4);
            assert!((prev.bottom - prev.top - size).abs() < 1e-4);
            assert!((play.bottom - play.top - size).abs() < 1e-4);
            assert!((next.bottom - next.top - size).abs() < 1e-4);
            assert!(prev.top >= 0.0 && next.bottom <= h);

            assert!(prev.right < play.left);
            assert!(play.right < next.left);
            assert!(next.right <= w);
            // Text viewport must not overlap the cover or the first button.
            let text_left = m.text_left();
            let text_right = m.text_right(true);
            assert!(text_left > m.cover_rect().right);
            assert!(text_right < prev.left);
            assert!(m.cover_rect().top >= 0.0 && m.cover_rect().bottom <= h);
        }
    }

    #[test]
    fn flyout_lyric_row_rects_non_overlapping() {
        let rows: Vec<D2D_RECT_F> = (0..5).map(|i| flyout_lyric_row_rect(364.0, i)).collect();
        for r in &rows {
            assert_eq!(r.left, 16.0);
            assert_eq!(r.right, 348.0);
            assert!(r.top >= 178.0);
            assert!(r.bottom <= 308.0);
            assert!(r.top < r.bottom);
        }
        for i in 0..4 {
            assert!(rows[i].bottom < rows[i + 1].top);
        }
    }

    #[test]
    fn high_contrast_palette_ignores_accent_and_is_opaque() {
        let sys = SystemColors {
            window: (0.1, 0.2, 0.3),
            window_text: (0.9, 0.8, 0.7),
            highlight: (0.0, 0.6, 0.4),
            highlight_text: (1.0, 1.0, 1.0),
            window_frame: (0.5, 0.5, 0.5),
        };
        let accent = Some((0.9, 0.1, 0.1));
        let p = UiPalette::resolve(true, true, accent, sys);
        assert!(p.high_contrast);
        assert_eq!(p.accent, None);
        assert_eq!(p.text_rgb, sys.window_text);
        assert_eq!(p.bg_rgb, sys.window);
        assert_eq!(p.border_rgb, sys.window_frame);
        assert_eq!(p.highlight_rgb, sys.highlight);
        assert_eq!(p.highlight_text_rgb, sys.highlight_text);

        assert_eq!(p.text(0.25).3, 1.0);
        assert_eq!(p.accent(0.25).3, 1.0);
        assert_eq!(p.opaque_bg().3, 1.0);
        assert_eq!(p.panel_bg(Rgba(1.0, 2.0, 3.0, 0.2)).3, 1.0);
        assert_eq!(p.border(0.1).3, 1.0);
        assert_eq!(p.highlight().3, 1.0);
        assert_eq!(p.highlight_text().3, 1.0);
        let a = p.accent(0.25);
        assert_eq!((a.0, a.1, a.2), sys.highlight);
        let t = p.text(0.25);
        assert_eq!((t.0, t.1, t.2), sys.window_text);

        // Normal mode keeps the cover accent and requested alpha.
        let normal = UiPalette::resolve(false, false, accent, sys);
        assert_eq!(normal.accent, accent);
        assert_eq!(normal.accent(0.5).3, 0.5);
        assert!((normal.text(0.5).3 - 0.5).abs() < 1e-6);
        // COLORREF 0x00BBGGRR -> red is the low byte.
        assert_eq!(
            colorref_to_rgb(0x00332211),
            (
                0x11 as f32 / 255.0,
                0x22 as f32 / 255.0,
                0x33 as f32 / 255.0
            )
        );
    }

    #[test]
    fn single_line_metrics_center_title_and_skip_bottom_row() {
        let m = TaskbarMetrics::new(212.0, 32.0, true).with_single_line(true);
        assert!(m.single_line);
        let expected = (32.0 - m.line_height()) * 0.5;
        assert!((m.title_y() - expected).abs() < 1e-4);
        assert!(m.title_y() >= 0.0);

        let short = TaskbarMetrics::new(148.0, 24.0, true).with_single_line(true);
        assert!(((24.0 - short.line_height()) * 0.5 - short.title_y()).abs() < 1e-4);

        // Non-single-line compact layout keeps the two-row centering.
        let two = TaskbarMetrics::new(240.0, 32.0, true);
        assert!(!two.single_line);
        assert!(((32.0 - 24.0) * 0.5 - two.title_y()).abs() < 1e-4);
        assert!(two.bottom_y() > two.title_y());
    }

    #[test]
    fn flyout_mute_button_layout() {
        let mute = flyout_mute_rect();
        assert_eq!(mute.right - mute.left, 24.0);
        assert_eq!(mute.bottom - mute.top, 24.0);

        let w = 364.0;
        let shuffle = flyout_shuffle_rect(w);
        let prev = flyout_prev_rect(w);
        let play = flyout_play_rect(w);
        let next = flyout_next_rect(w);
        let repeat = flyout_repeat_rect(w);
        let pill = flyout_volume_pill_rect(w);
        let vol = flyout_volume_hit_rect(w);
        assert!(shuffle.left >= 14.0);
        assert!(shuffle.right < prev.left);
        assert!(prev.right < play.left);
        assert!(play.right < next.left);
        assert!(next.right < repeat.left);
        assert!(mute.left > repeat.right);
        assert!(mute.top >= play.top && mute.bottom <= play.bottom);
        assert!((mute.right - (w - 14.0)).abs() < 1e-4);
        // Shuffle and repeat flank the centered transport group symmetrically.
        assert!((shuffle.left - (w - repeat.right)).abs() < 1e-4);
        assert_eq!(shuffle.bottom - shuffle.top, repeat.bottom - repeat.top);

        // Hover volume pill expands cleanly on the right without overlapping Play or lyrics.
        assert!(pill.left > play.right);
        assert!(pill.right <= w);
        assert!(vol.left > pill.left + 30.0);
        assert!(vol.right < mute.left);

        let first_lyric = flyout_lyric_row_rect(w, 0);
        assert!(first_lyric.top > mute.bottom);
        assert!(first_lyric.top > pill.bottom);
    }

    #[test]
    fn no_cover_metrics_shift_text_left() {
        let std_cov = TaskbarMetrics::new(316.0, 40.0, false);
        let std_no = TaskbarMetrics::new(279.0, 40.0, false).with_show_cover(false);
        assert_eq!(std_cov.text_left(), 49.0);
        assert_eq!(std_no.text_left(), 12.0);
        assert_eq!(std_cov.text_left() - std_no.text_left(), 37.0);

        let sm_cov = TaskbarMetrics::new(240.0, 32.0, true);
        let sm_no = TaskbarMetrics::new(218.0, 32.0, true).with_show_cover(false);
        assert_eq!(sm_cov.text_left(), 30.0);
        assert_eq!(sm_no.text_left(), 8.0);
        assert_eq!(sm_cov.text_left() - sm_no.text_left(), 22.0);
    }

    #[test]
    fn extract_accent_from_pbgra_picks_vibrant_color() {
        // 32x32 solid vibrant teal (BGRA: B=166, G=184, R=20, A=255)
        let mut pixels = vec![0u8; 32 * 32 * 4];
        for px in pixels.chunks_exact_mut(4) {
            px.copy_from_slice(&[166, 184, 20, 255]);
        }
        let accent = extract_accent_from_pbgra(&pixels).expect("vibrant pixels produce accent");
        assert!(accent.1 > accent.0 && accent.2 > accent.0);

        // Desaturated gray pixels return None.
        let gray = vec![128u8; 32 * 32 * 4];
        assert!(extract_accent_from_pbgra(&gray).is_none());
    }
}
