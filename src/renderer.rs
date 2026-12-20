use crate::state::{format_time_ms, to_wide_null};
use std::time::Instant;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1BitmapBrush, ID2D1Factory, ID2D1LinearGradientBrush,
    ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_BITMAP_BRUSH_PROPERTIES,
    D2D1_BRUSH_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_RANGE,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, HBITMAP, HDC, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnDemand, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
use windows::Foundation::Numerics::Matrix3x2;

#[derive(Clone, Copy)]
pub struct Rgba(pub f32, pub f32, pub f32, pub f32);

impl Rgba {
    pub fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.0,
            g: self.1,
            b: self.2,
            a: self.3,
        }
    }
}

pub struct MarqueeState {
    pub signature: String,
    pub start: Instant,
    pub timed_duration_ms: Option<i64>,
}

impl Default for MarqueeState {
    fn default() -> Self {
        Self {
            signature: String::new(),
            start: Instant::now(),
            timed_duration_ms: None,
        }
    }
}

impl MarqueeState {
    pub fn reset_if_changed(&mut self, sig: &str, timed_ms: Option<i64>) {
        if self.signature != sig || self.timed_duration_ms != timed_ms {
            self.signature.clear();
            self.signature.push_str(sig);
            self.timed_duration_ms = timed_ms;
            self.start = Instant::now();
        }
    }
}

pub struct RenderContext {
    pub d2d_factory: ID2D1Factory,
    pub dwrite_factory: IDWriteFactory,
    pub wic_factory: IWICImagingFactory,

    pub fmt_tb_title: IDWriteTextFormat,
    pub fmt_tb_artist: IDWriteTextFormat,
    pub fmt_tb_lyric: IDWriteTextFormat,
    pub fmt_tb_icon: IDWriteTextFormat,
    pub fmt_tb_note: IDWriteTextFormat,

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

    // Fluent 2 Windows 11 Settings type ramp
    pub fmt_set_titlebar: IDWriteTextFormat,
    pub fmt_set_page_title: IDWriteTextFormat,
    pub fmt_set_section: IDWriteTextFormat,
    pub fmt_set_card_title: IDWriteTextFormat,
    pub fmt_set_card_desc: IDWriteTextFormat,
    pub fmt_set_body: IDWriteTextFormat,
    pub fmt_set_body_strong: IDWriteTextFormat,
    pub fmt_set_body_center: IDWriteTextFormat,
    pub fmt_set_caption: IDWriteTextFormat,
    pub fmt_set_caption_right: IDWriteTextFormat,
    pub fmt_set_icon_caption: IDWriteTextFormat,
    pub fmt_set_icon_chevron: IDWriteTextFormat,
    pub fmt_set_icon_nav: IDWriteTextFormat,
    pub fmt_set_icon_card: IDWriteTextFormat,
    pub fmt_set_icon_check: IDWriteTextFormat,
    pub fmt_set_preview_title: IDWriteTextFormat,
    pub fmt_set_preview_sub: IDWriteTextFormat,
    pub fmt_set_preview_icon: IDWriteTextFormat,
    pub fmt_set_preview_tray: IDWriteTextFormat,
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

            let fmt_tb_title = make_text_format(&dwrite_factory, ui_font, 12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_tb_artist = make_text_format(&dwrite_factory, ui_font, 11.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_tb_lyric = make_text_format(&dwrite_factory, ui_font, 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_tb_icon = make_text_format(&dwrite_factory, icon_font, 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_tb_note = make_text_format(&dwrite_factory, icon_font, 14.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;

            let fmt_fl_title = make_text_format(&dwrite_factory, ui_font, 14.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_fl_artist = make_text_format(&dwrite_factory, ui_font, 12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_fl_album = make_text_format(&dwrite_factory, ui_font, 11.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_fl_time_l = make_text_format(&dwrite_factory, ui_font, 10.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_fl_time_r = make_text_format(&dwrite_factory, ui_font, 10.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            let fmt_fl_icon_sm = make_text_format(&dwrite_factory, icon_font, 13.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_fl_icon_lg = make_text_format(&dwrite_factory, icon_font, 14.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_fl_note = make_text_format(&dwrite_factory, icon_font, 28.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_fl_lyric_active = make_text_format(&dwrite_factory, ui_font, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_fl_lyric_dim = make_text_format(&dwrite_factory, ui_font, 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_fl_lyric_far = make_text_format(&dwrite_factory, ui_font, 10.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;

            let display_font = "Segoe UI Variable Display";
            let fmt_set_titlebar = make_text_format(&dwrite_factory, ui_font, 12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_page_title = make_text_format(&dwrite_factory, display_font, 26.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_section = make_text_format(&dwrite_factory, ui_font, 13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_card_title = make_text_format(&dwrite_factory, ui_font, 14.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_card_desc = make_text_format(&dwrite_factory, ui_font, 12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_body = make_text_format(&dwrite_factory, ui_font, 13.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_body_strong = make_text_format(&dwrite_factory, ui_font, 13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_body_center = make_text_format(&dwrite_factory, ui_font, 13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_set_caption = make_text_format(&dwrite_factory, ui_font, 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_caption_right = make_text_format(&dwrite_factory, ui_font, 12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            let fmt_set_icon_caption = make_text_format(&dwrite_factory, icon_font, 10.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_set_icon_chevron = make_text_format(&dwrite_factory, icon_font, 10.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_set_icon_nav = make_text_format(&dwrite_factory, icon_font, 15.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_set_icon_card = make_text_format(&dwrite_factory, icon_font, 18.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_set_icon_check = make_text_format(&dwrite_factory, icon_font, 10.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_set_preview_title = make_text_format(&dwrite_factory, ui_font, 10.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_preview_sub = make_text_format(&dwrite_factory, ui_font, 9.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_set_preview_icon = make_text_format(&dwrite_factory, icon_font, 8.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_set_preview_tray = make_text_format(&dwrite_factory, ui_font, 9.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)?;

            // Enable character ellipsis trimming on single-line flyout artist/album/lyric text
            set_ellipsis(&dwrite_factory, &fmt_fl_artist);
            set_ellipsis(&dwrite_factory, &fmt_fl_album);
            set_ellipsis(&dwrite_factory, &fmt_fl_lyric_active);
            set_ellipsis(&dwrite_factory, &fmt_fl_lyric_dim);
            set_ellipsis(&dwrite_factory, &fmt_fl_lyric_far);
            set_ellipsis(&dwrite_factory, &fmt_set_titlebar);
            set_ellipsis(&dwrite_factory, &fmt_set_page_title);
            set_ellipsis(&dwrite_factory, &fmt_set_card_title);
            set_ellipsis(&dwrite_factory, &fmt_set_card_desc);
            set_ellipsis(&dwrite_factory, &fmt_set_body);
            set_ellipsis(&dwrite_factory, &fmt_set_body_strong);
            set_ellipsis(&dwrite_factory, &fmt_set_caption);
            set_ellipsis(&dwrite_factory, &fmt_set_preview_title);
            set_ellipsis(&dwrite_factory, &fmt_set_preview_sub);

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                wic_factory,
                fmt_tb_title,
                fmt_tb_artist,
                fmt_tb_lyric,
                fmt_tb_icon,
                fmt_tb_note,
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
                fmt_set_titlebar,
                fmt_set_page_title,
                fmt_set_section,
                fmt_set_card_title,
                fmt_set_card_desc,
                fmt_set_body,
                fmt_set_body_strong,
                fmt_set_body_center,
                fmt_set_caption,
                fmt_set_caption_right,
                fmt_set_icon_caption,
                fmt_set_icon_chevron,
                fmt_set_icon_nav,
                fmt_set_icon_card,
                fmt_set_icon_check,
                fmt_set_preview_title,
                fmt_set_preview_sub,
                fmt_set_preview_icon,
                fmt_set_preview_tray,
            })
        }
    }

    pub fn decode_cover_bitmap(
        &self,
        rt: &ID2D1RenderTarget,
        bytes: &[u8],
        target_px: u32,
    ) -> Option<ID2D1Bitmap> {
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

            rt.CreateBitmapFromWicBitmap(&converter, None).ok()
        }
    }

    pub fn extract_accent_color(&self, bytes: &[u8]) -> Option<(f32, f32, f32)> {
        unsafe {
            let stream = self.wic_factory.CreateStream().ok()?;
            stream.InitializeFromMemory(bytes).ok()?;
            let decoder = self
                .wic_factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;

            const S: u32 = 32;
            let scaler = self.wic_factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&frame, S, S, WICBitmapInterpolationModeFant)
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

            let mut buf = vec![0u8; (S * S * 4) as usize];
            converter
                .CopyPixels(std::ptr::null(), S * 4, &mut buf)
                .ok()?;

            let mut sum_r = 0.0_f64;
            let mut sum_g = 0.0_f64;
            let mut sum_b = 0.0_f64;
            let mut sum_w = 0.0_f64;

            for px in buf.chunks_exact(4) {
                let b = px[0] as f64;
                let g = px[1] as f64;
                let r = px[2] as f64;
                let a = px[3] as f64;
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
            Some((r.clamp(0.15, 0.88), g.clamp(0.15, 0.88), b.clamp(0.15, 0.88)))
        }
    }
}

pub struct LayeredSurface {
    pub width: i32,
    pub height: i32,
    #[allow(dead_code)]
    pub dpi: f32,
    wic_bitmap: IWICBitmap,
    pub rt: ID2D1RenderTarget,
    hdc_mem: HDC,
    hbmp: HBITMAP,
    dib_bits: *mut u8,
    cover_cache: Option<ID2D1Bitmap>,
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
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
    pub fn new(ctx: &RenderContext, width: i32, height: i32, dpi: f32) -> windows::core::Result<Self> {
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
                dpi,
                wic_bitmap,
                rt,
                hdc_mem,
                hbmp,
                dib_bits: dib_bits as *mut u8,
                cover_cache: None,
            })
        }
    }

    pub fn set_cover(&mut self, ctx: &RenderContext, bytes: Option<&[u8]>, target_px: u32) {
        self.cover_cache = bytes.and_then(|b| ctx.decode_cover_bitmap(&self.rt, b, target_px));
    }

    pub fn cover(&self) -> Option<&ID2D1Bitmap> {
        self.cover_cache.as_ref()
    }

    pub fn present(&self, hwnd: HWND, screen_pos: POINT, window_alpha: u8) {
        unsafe {
            let stride = (self.width * 4) as u32;
            let buf_size = (self.width * self.height * 4) as usize;
            let dst = std::slice::from_raw_parts_mut(self.dib_bits, buf_size);
            if self.wic_bitmap.CopyPixels(std::ptr::null(), stride, dst).is_err() {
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

    pub fn blit_to_hdc(&self, hdc: HDC) {
        unsafe {
            let stride = (self.width * 4) as u32;
            let buf_size = (self.width * self.height * 4) as usize;
            let dst = std::slice::from_raw_parts_mut(self.dib_bits, buf_size);
            if self.wic_bitmap.CopyPixels(std::ptr::null(), stride, dst).is_err() {
                return;
            }
            let _ = BitBlt(hdc, 0, 0, self.width, self.height, self.hdc_mem, 0, 0, SRCCOPY);
        }
    }
}

pub struct TaskbarDrawParams<'a> {
    pub width_dip: f32,
    pub height_dip: f32,
    pub title: &'a str,
    pub artist: &'a str,
    pub lyrics_mode: bool,
    pub bottom_text: &'a str,
    pub bottom_is_instrumental: bool,
    pub is_playing: bool,
    pub hover_alpha: f32,
    pub show_controls: bool,
    pub hover_prev: bool,
    pub press_prev: bool,
    pub hover_play: bool,
    pub press_play: bool,
    pub hover_next: bool,
    pub press_next: bool,
    pub bottom_slide_y: f32,
    pub bottom_alpha: f32,
    pub top_marquee: &'a mut MarqueeState,
    pub bottom_marquee: &'a mut MarqueeState,
    pub timed_lyric_ms: Option<i64>,
    pub is_light: bool,
    pub accent_rgb: Option<(f32, f32, f32)>,
    pub volume_hud: Option<(u32, f32)>,
}

/// Returns true if any continuous animation (marquee scroll) is currently active.
pub fn draw_taskbar_widget(
    ctx: &RenderContext,
    surface: &LayeredSurface,
    p: TaskbarDrawParams<'_>,
) -> bool {
    let rt = &surface.rt;
    let mut needs_anim = false;
    let ink = if p.is_light { 0.08 } else { 1.0 };

    unsafe {
        rt.BeginDraw();
        // 1/255 alpha (matches WPF #01000000) so UpdateLayeredWindow hit-tests the
        // entire widget surface instead of clicking through alpha==0 pixels.
        rt.Clear(Some(&Rgba(0.0, 0.0, 0.0, 1.0 / 255.0).to_d2d()));

        // Subtle Windows 11 hover capsule (fully transparent at rest)
        if p.hover_alpha > 0.005 {
            let bg_alpha = if p.is_light { 0.06 } else { 0.08 } * p.hover_alpha;
            let bd_color = if let Some((ar, ag, ab)) = p.accent_rgb {
                Rgba(ar, ag, ab, 0.28 * p.hover_alpha)
            } else {
                Rgba(ink, ink, ink, if p.is_light { 0.12 } else { 0.08 } * p.hover_alpha)
            };
            let bg_brush = solid_brush(rt, Rgba(ink, ink, ink, bg_alpha));
            let bd_brush = solid_brush(rt, bd_color);
            let rrect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: p.width_dip - 0.5,
                    bottom: p.height_dip - 0.5,
                },
                radiusX: 4.0,
                radiusY: 4.0,
            };
            if let Ok(b) = bg_brush {
                rt.FillRoundedRectangle(&rrect, &b);
            }
            if let Ok(b) = bd_brush {
                rt.DrawRoundedRectangle(&rrect, &b, 1.0, None);
            }
        }

        // Album cover (32x32, centered vertically, left 7px)
        let cover_rect = D2D_RECT_F {
            left: 7.0,
            top: (p.height_dip - 32.0) * 0.5,
            right: 39.0,
            bottom: (p.height_dip + 32.0) * 0.5,
        };
        draw_rounded_cover(
            ctx,
            rt,
            surface.cover(),
            cover_rect,
            4.0,
            &ctx.fmt_tb_note,
            Rgba(ink, ink, ink, 0.08),
            Rgba(ink, ink, ink, 0.14),
            ink,
        );

        // Text viewport between cover and buttons
        let text_left = 49.0;
        let text_right = if p.show_controls {
            p.width_dip - 101.0
        } else {
            p.width_dip - 12.0
        };
        let text_width = (text_right - text_left).max(10.0);

        // Top line: Title (or Title · Artist in lyrics mode)
        let secondary = if p.lyrics_mode && !p.artist.trim().is_empty() {
            format!(" · {}", p.artist)
        } else {
            String::new()
        };
        let top_sig = format!("{}\0{}", p.title, secondary);
        p.top_marquee.reset_if_changed(&top_sig, None);

        let top_y = (p.height_dip - 30.0) * 0.5;
        let top_anim = draw_marquee_line(
            ctx,
            rt,
            p.title,
            &secondary,
            &ctx.fmt_tb_title,
            Rgba(ink, ink, ink, 0.96),
            Rgba(ink, ink, ink, 0.60),
            text_left,
            top_y,
            text_width,
            16.0,
            p.top_marquee,
            1.0,
        );
        needs_anim |= top_anim;

        let bottom_y = top_y + 15.0;
        if let Some((pct, v_alpha)) = p.volume_hud {
            // Compact inline Spotify volume HUD in the bottom row
            let glyph = if pct == 0 { "\u{E74F}" } else { "\u{E767}" };
            draw_simple_text(
                rt,
                glyph,
                &ctx.fmt_tb_icon,
                Rgba(ink, ink, ink, 0.90 * v_alpha),
                D2D_RECT_F {
                    left: text_left - 2.0,
                    top: bottom_y,
                    right: text_left + 14.0,
                    bottom: bottom_y + 15.0,
                },
            );
            let pct_str = format!("{pct}%");
            let pct_w = 30.0;
            draw_simple_text(
                rt,
                &pct_str,
                &ctx.fmt_tb_artist,
                Rgba(ink, ink, ink, 0.85 * v_alpha),
                D2D_RECT_F {
                    left: text_right - pct_w,
                    top: bottom_y,
                    right: text_right,
                    bottom: bottom_y + 15.0,
                },
            );
            let bar_l = text_left + 18.0;
            let bar_r = (text_right - pct_w - 6.0).max(bar_l + 20.0);
            let bar_h = 3.5;
            let bar_t = bottom_y + (15.0 - bar_h) * 0.5;
            let track_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_l,
                    top: bar_t,
                    right: bar_r,
                    bottom: bar_t + bar_h,
                },
                radiusX: bar_h * 0.5,
                radiusY: bar_h * 0.5,
            };
            if let Ok(tb) = solid_brush(rt, Rgba(ink, ink, ink, 0.22 * v_alpha)) {
                rt.FillRoundedRectangle(&track_rr, &tb);
            }
            let fill_w = (bar_r - bar_l) * (pct.min(100) as f32 / 100.0);
            if fill_w > 0.5 {
                let fill_col = if let Some((ar, ag, ab)) = p.accent_rgb {
                    Rgba(ar, ag, ab, 0.95 * v_alpha)
                } else {
                    Rgba(ink, ink, ink, 0.92 * v_alpha)
                };
                let fill_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bar_l,
                        top: bar_t,
                        right: bar_l + fill_w,
                        bottom: bar_t + bar_h,
                    },
                    radiusX: bar_h * 0.5,
                    radiusY: bar_h * 0.5,
                };
                if let Ok(fb) = solid_brush(rt, fill_col) {
                    rt.FillRoundedRectangle(&fill_rr, &fb);
                }
            }
        } else {
            // Bottom line: Artist (normal) or synced lyric (lyrics mode)
            let bottom_color = if p.lyrics_mode {
                if p.bottom_is_instrumental {
                    Rgba(ink, ink, ink, 0.54 * p.bottom_alpha)
                } else {
                    Rgba(ink, ink, ink, 0.92 * p.bottom_alpha)
                }
            } else {
                Rgba(ink, ink, ink, 0.65)
            };
            let bottom_fmt = if p.lyrics_mode {
                &ctx.fmt_tb_lyric
            } else {
                &ctx.fmt_tb_artist
            };
            let timed_opt = if p.lyrics_mode { p.timed_lyric_ms } else { None };
            let bottom_sig = format!("{}\0{:?}", p.bottom_text, timed_opt);
            p.bottom_marquee.reset_if_changed(&bottom_sig, timed_opt);

            let bottom_anim = draw_marquee_line(
                ctx,
                rt,
                p.bottom_text,
                "",
                bottom_fmt,
                bottom_color,
                bottom_color,
                text_left,
                bottom_y + p.bottom_slide_y,
                text_width,
                15.5,
                p.bottom_marquee,
                p.bottom_alpha,
            );
            needs_anim |= bottom_anim;
        }

        if p.show_controls {
            // Previous button (28x28)
            let prev_rect = taskbar_prev_rect(p.width_dip, p.height_dip);
            draw_icon_button(
                rt,
                prev_rect,
                4.0,
                "\u{E892}",
                &ctx.fmt_tb_icon,
                p.hover_prev,
                p.press_prev,
                false,
                ink,
            );

            // Play / Pause button (28x28)
            let play_rect = taskbar_play_rect(p.width_dip, p.height_dip);
            draw_icon_button(
                rt,
                play_rect,
                4.0,
                if p.is_playing { "\u{E769}" } else { "\u{E768}" },
                &ctx.fmt_tb_icon,
                p.hover_play,
                p.press_play,
                false,
                ink,
            );

            // Next button (28x28)
            let next_rect = taskbar_next_rect(p.width_dip, p.height_dip);
            draw_icon_button(
                rt,
                next_rect,
                4.0,
                "\u{E893}",
                &ctx.fmt_tb_icon,
                p.hover_next,
                p.press_next,
                false,
                ink,
            );
        }

        let _ = rt.EndDraw(None, None);
    }

    needs_anim
}

pub fn taskbar_prev_rect(width_dip: f32, height_dip: f32) -> D2D_RECT_F {
    let left = width_dip - 93.0;
    let top = (height_dip - 28.0) * 0.5;
    D2D_RECT_F {
        left,
        top,
        right: left + 28.0,
        bottom: top + 28.0,
    }
}

pub fn taskbar_play_rect(width_dip: f32, height_dip: f32) -> D2D_RECT_F {
    let left = width_dip - 63.0;
    let top = (height_dip - 28.0) * 0.5;
    D2D_RECT_F {
        left,
        top,
        right: left + 28.0,
        bottom: top + 28.0,
    }
}

pub fn taskbar_next_rect(width_dip: f32, height_dip: f32) -> D2D_RECT_F {
    let left = width_dip - 33.0;
    let top = (height_dip - 28.0) * 0.5;
    D2D_RECT_F {
        left,
        top,
        right: left + 28.0,
        bottom: top + 28.0,
    }
}

pub struct FlyoutDrawParams<'a> {
    pub width_dip: f32,
    pub height_dip: f32,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub is_playing: bool,
    pub pos_ms: i64,
    pub dur_ms: i64,
    pub hover_progress: bool,
    pub hover_prev: bool,
    pub press_prev: bool,
    pub hover_play: bool,
    pub press_play: bool,
    pub hover_next: bool,
    pub press_next: bool,
    pub title_marquee: &'a mut MarqueeState,
    pub is_light: bool,
    pub accent_rgb: Option<(f32, f32, f32)>,
    pub flyout_lyrics: Option<[&'a str; 5]>,
    pub lyric_transition: Option<(f32, f32)>,
    pub hover_lyric: Option<usize>,
    pub press_lyric: Option<usize>,
}

pub const FLYOUT_LYRIC_ROWS: [(f32, f32); 5] = [
    (185.0, 204.0),
    (205.0, 226.0),
    (229.0, 257.0),
    (260.0, 281.0),
    (282.0, 301.0),
];

pub fn flyout_lyric_row_rect(width_dip: f32, slot: usize) -> D2D_RECT_F {
    let (top, bottom) = FLYOUT_LYRIC_ROWS[slot];
    D2D_RECT_F {
        left: 16.0,
        top,
        right: width_dip - 16.0,
        bottom,
    }
}

pub fn flyout_lyric_transition(t: f32, dir: f32) -> (f32, [f32; 5]) {
    let t = t.clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t).powi(3);
    let offset_y = (1.0 - ease) * 24.0 * dir;
    let target = [0.26_f32, 0.52, 0.98, 0.52, 0.26];
    let from = if dir >= 0.0 {
        [0.52, 0.98, 0.52, 0.26, 0.0]
    } else {
        [0.0, 0.26, 0.52, 0.98, 0.52]
    };
    let alphas = std::array::from_fn(|i| from[i] + (target[i] - from[i]) * ease);
    (offset_y, alphas)
}

pub fn flyout_cover_rect() -> D2D_RECT_F {
    D2D_RECT_F {
        left: 14.0,
        top: 14.0,
        right: 98.0,
        bottom: 98.0,
    }
}

pub fn flyout_progress_hit_rect(width_dip: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: 48.0,
        top: 108.0,
        right: width_dip - 48.0,
        bottom: 128.0,
    }
}

pub fn flyout_prev_rect(width_dip: f32) -> D2D_RECT_F {
    let play_left = (width_dip - 42.0) * 0.5;
    let left = play_left - 12.0 - 36.0;
    D2D_RECT_F {
        left,
        top: 134.0,
        right: left + 36.0,
        bottom: 166.0,
    }
}

pub fn flyout_play_rect(width_dip: f32) -> D2D_RECT_F {
    let left = (width_dip - 42.0) * 0.5;
    D2D_RECT_F {
        left,
        top: 133.0,
        right: left + 42.0,
        bottom: 167.0,
    }
}

pub fn flyout_next_rect(width_dip: f32) -> D2D_RECT_F {
    let play_right = (width_dip + 42.0) * 0.5;
    let left = play_right + 12.0;
    D2D_RECT_F {
        left,
        top: 134.0,
        right: left + 36.0,
        bottom: 166.0,
    }
}

pub fn draw_flyout(
    ctx: &RenderContext,
    surface: &LayeredSurface,
    p: FlyoutDrawParams<'_>,
) -> bool {
    let rt = &surface.rt;
    let mut needs_anim = false;
    let ink = if p.is_light { 0.08 } else { 1.0 };

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&Rgba(0.0, 0.0, 0.0, 0.0).to_d2d()));

        // Subtle translucent tint over native ACCENT_ENABLE_BLURBEHIND
        let panel_rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: p.width_dip - 0.5,
                bottom: p.height_dip - 0.5,
            },
            radiusX: 8.0,
            radiusY: 8.0,
        };
        let base_bg = if p.is_light {
            Rgba(246.0 / 255.0, 246.0 / 255.0, 246.0 / 255.0, 0.62)
        } else {
            Rgba(22.0 / 255.0, 22.0 / 255.0, 22.0 / 255.0, 0.34)
        };
        if let Ok(bg) = solid_brush(rt, base_bg) {
            rt.FillRoundedRectangle(&panel_rect, &bg);
        }
        if let Some((ar, ag, ab)) = p.accent_rgb {
            let tint_a = if p.is_light { 0.10 } else { 0.14 };
            if let Ok(tb) = solid_brush(rt, Rgba(ar, ag, ab, tint_a)) {
                rt.FillRoundedRectangle(&panel_rect, &tb);
            }
        }
        let bd_color = if let Some((ar, ag, ab)) = p.accent_rgb {
            Rgba(ar, ag, ab, 0.28)
        } else {
            Rgba(ink, ink, ink, if p.is_light { 0.14 } else { 0.15 })
        };
        if let Ok(bd) = solid_brush(rt, bd_color) {
            rt.DrawRoundedRectangle(&panel_rect, &bd, 1.0, None);
        }

        // Large 84x84 cover art
        draw_rounded_cover(
            ctx,
            rt,
            surface.cover(),
            flyout_cover_rect(),
            8.0,
            &ctx.fmt_fl_note,
            Rgba(ink, ink, ink, 0.10),
            Rgba(ink, ink, ink, 0.14),
            ink,
        );

        // Right metadata block
        let info_left = 112.0;
        let info_width = (p.width_dip - 14.0 - info_left).max(40.0);
        let has_album = !p.album.trim().is_empty();
        let base_y = if has_album { 28.0 } else { 37.0 };

        p.title_marquee.reset_if_changed(p.title, None);
        needs_anim |= draw_marquee_line(
            ctx,
            rt,
            p.title,
            "",
            &ctx.fmt_fl_title,
            Rgba(ink, ink, ink, 0.98),
            Rgba(ink, ink, ink, 0.98),
            info_left,
            base_y,
            info_width,
            20.0,
            p.title_marquee,
            1.0,
        );

        draw_simple_text(
            rt,
            p.artist,
            &ctx.fmt_fl_artist,
            Rgba(ink, ink, ink, 0.72),
            D2D_RECT_F {
                left: info_left,
                top: base_y + 22.0,
                right: info_left + info_width,
                bottom: base_y + 40.0,
            },
        );

        if has_album {
            draw_simple_text(
                rt,
                p.album,
                &ctx.fmt_fl_album,
                Rgba(ink, ink, ink, 0.48),
                D2D_RECT_F {
                    left: info_left,
                    top: base_y + 41.0,
                    right: info_left + info_width,
                    bottom: base_y + 57.0,
                },
            );
        }

        // Progress row
        let elapsed_s = format_time_ms(p.pos_ms);
        let total_s = format_time_ms(p.dur_ms);
        draw_simple_text(
            rt,
            &elapsed_s,
            &ctx.fmt_fl_time_l,
            Rgba(ink, ink, ink, 0.55),
            D2D_RECT_F {
                left: 14.0,
                top: 110.0,
                right: 46.0,
                bottom: 126.0,
            },
        );
        draw_simple_text(
            rt,
            &total_s,
            &ctx.fmt_fl_time_r,
            Rgba(ink, ink, ink, 0.55),
            D2D_RECT_F {
                left: p.width_dip - 46.0,
                top: 110.0,
                right: p.width_dip - 14.0,
                bottom: 126.0,
            },
        );

        let hit = flyout_progress_hit_rect(p.width_dip);
        let bar_h = if p.hover_progress { 5.0 } else { 3.5 };
        let bar_top = 118.0 - bar_h * 0.5;
        let track_rrect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: hit.left,
                top: bar_top,
                right: hit.right,
                bottom: bar_top + bar_h,
            },
            radiusX: bar_h * 0.5,
            radiusY: bar_h * 0.5,
        };
        if let Ok(tb) = solid_brush(rt, Rgba(ink, ink, ink, 0.16)) {
            rt.FillRoundedRectangle(&track_rrect, &tb);
        }
        if p.dur_ms > 0 {
            let ratio = (p.pos_ms as f32 / p.dur_ms as f32).clamp(0.0, 1.0);
            let fill_w = (hit.right - hit.left) * ratio;
            if fill_w > 0.5 {
                let fill_rrect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: hit.left,
                        top: bar_top,
                        right: hit.left + fill_w,
                        bottom: bar_top + bar_h,
                    },
                    radiusX: bar_h * 0.5,
                    radiusY: bar_h * 0.5,
                };
                let fill_col = if let Some((ar, ag, ab)) = p.accent_rgb {
                    Rgba(ar * 0.55 + ink * 0.45, ag * 0.55 + ink * 0.45, ab * 0.55 + ink * 0.45, 0.94)
                } else {
                    Rgba(ink, ink, ink, 0.91)
                };
                if let Ok(fb) = solid_brush(rt, fill_col) {
                    rt.FillRoundedRectangle(&fill_rrect, &fb);
                }
            }
        }

        // Transport controls
        draw_icon_button(
            rt,
            flyout_prev_rect(p.width_dip),
            6.0,
            "\u{E892}",
            &ctx.fmt_fl_icon_sm,
            p.hover_prev,
            p.press_prev,
            false,
            ink,
        );
        draw_icon_button(
            rt,
            flyout_play_rect(p.width_dip),
            6.0,
            if p.is_playing { "\u{E769}" } else { "\u{E768}" },
            &ctx.fmt_fl_icon_lg,
            p.hover_play,
            p.press_play,
            true,
            ink,
        );
        draw_icon_button(
            rt,
            flyout_next_rect(p.width_dip),
            6.0,
            "\u{E893}",
            &ctx.fmt_fl_icon_sm,
            p.hover_next,
            p.press_next,
            false,
            ink,
        );

        // Optional 5-line synced lyrics panel at bottom of flyout
        if let Some(lines) = p.flyout_lyrics {
            let card = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 10.0,
                    top: 178.0,
                    right: p.width_dip - 10.0,
                    bottom: p.height_dip - 10.0,
                },
                radiusX: 8.0,
                radiusY: 8.0,
            };
            let card_bg = if p.is_light {
                Rgba(0.0, 0.0, 0.0, 0.045)
            } else {
                Rgba(0.0, 0.0, 0.0, 0.16)
            };
            if let Ok(b) = solid_brush(rt, card_bg) {
                rt.FillRoundedRectangle(&card, &b);
            }
            if let Ok(bd) = solid_brush(rt, Rgba(ink, ink, ink, 0.07)) {
                rt.DrawRoundedRectangle(&card, &bd, 1.0, None);
            }

            let pill = D2D1_ROUNDED_RECT {
                rect: flyout_lyric_row_rect(p.width_dip, 2),
                radiusX: 6.0,
                radiusY: 6.0,
            };
            let active_pressed = p.press_lyric == Some(2);
            let active_hovered = p.hover_lyric == Some(2);
            let pill_bg = if let Some((ar, ag, ab)) = p.accent_rgb {
                let alpha = if active_pressed {
                    if p.is_light { 0.10 } else { 0.15 }
                } else if active_hovered {
                    if p.is_light { 0.19 } else { 0.26 }
                } else if p.is_light {
                    0.14
                } else {
                    0.20
                };
                Rgba(ar, ag, ab, alpha)
            } else {
                let alpha = if active_pressed {
                    0.06
                } else if active_hovered {
                    0.13
                } else {
                    0.08
                };
                Rgba(ink, ink, ink, alpha)
            };
            if let Ok(pb) = solid_brush(rt, pill_bg) {
                rt.FillRoundedRectangle(&pill, &pb);
            }

            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 20.0,
                    top: 236.0,
                    right: 22.5,
                    bottom: 250.0,
                },
                radiusX: 1.25,
                radiusY: 1.25,
            };
            let bar_col = if let Some((ar, ag, ab)) = p.accent_rgb {
                Rgba(ar, ag, ab, 0.90)
            } else {
                Rgba(ink, ink, ink, 0.55)
            };
            if let Ok(bb) = solid_brush(rt, bar_col) {
                rt.FillRoundedRectangle(&bar, &bb);
            }

            let (offset_y, alphas) = match p.lyric_transition {
                Some((t, dir)) => flyout_lyric_transition(t, dir),
                None => (0.0, [0.26, 0.52, 0.98, 0.52, 0.26]),
            };

            let clip = D2D_RECT_F {
                left: 10.0,
                top: 180.0,
                right: p.width_dip - 10.0,
                bottom: p.height_dip - 12.0,
            };
            rt.PushAxisAlignedClip(
                &clip,
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );

            let lr = 26.0;
            let rr = p.width_dip - 26.0;
            let fmts = [
                &ctx.fmt_fl_lyric_far,
                &ctx.fmt_fl_lyric_dim,
                &ctx.fmt_fl_lyric_active,
                &ctx.fmt_fl_lyric_dim,
                &ctx.fmt_fl_lyric_far,
            ];
            for slot in 0..5 {
                let text = lines[slot];
                let (top, bottom) = FLYOUT_LYRIC_ROWS[slot];
                let is_non_empty = !text.trim().is_empty();
                let is_pressed = p.press_lyric == Some(slot);
                let is_hovered = p.hover_lyric == Some(slot);

                if slot != 2 && is_non_empty && (is_pressed || is_hovered) {
                    let row_rr = D2D1_ROUNDED_RECT {
                        rect: flyout_lyric_row_rect(p.width_dip, slot),
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    let row_alpha = if is_pressed {
                        if p.is_light { 0.09 } else { 0.07 }
                    } else if p.is_light {
                        0.06
                    } else {
                        0.09
                    };
                    if let Ok(rb) = solid_brush(rt, Rgba(ink, ink, ink, row_alpha)) {
                        rt.FillRoundedRectangle(&row_rr, &rb);
                    }
                }

                let text_alpha = if slot != 2 && is_non_empty {
                    if is_pressed {
                        alphas[slot].max(0.92)
                    } else if is_hovered {
                        alphas[slot].max(0.86)
                    } else {
                        alphas[slot]
                    }
                } else {
                    alphas[slot]
                };

                draw_simple_text(
                    rt,
                    text,
                    fmts[slot],
                    Rgba(ink, ink, ink, text_alpha),
                    D2D_RECT_F {
                        left: lr,
                        top: top + offset_y,
                        right: rr,
                        bottom: bottom + offset_y,
                    },
                );
            }
            rt.PopAxisAlignedClip();
        }

        let _ = rt.EndDraw(None, None);
    }

    needs_anim
}

fn draw_rounded_cover(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    cover: Option<&ID2D1Bitmap>,
    rect: D2D_RECT_F,
    radius: f32,
    fallback_fmt: &IDWriteTextFormat,
    bg_color: Rgba,
    border_color: Rgba,
    ink: f32,
) {
    let _ = ctx;
    unsafe {
        let rrect = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        if let Some(bmp) = cover {
            let bmp_size = bmp.GetSize();
            let scale_x = (rect.right - rect.left) / bmp_size.width.max(1.0);
            let scale_y = (rect.bottom - rect.top) / bmp_size.height.max(1.0);
            let transform = Matrix3x2 {
                M11: scale_x,
                M12: 0.0,
                M21: 0.0,
                M22: scale_y,
                M31: rect.left,
                M32: rect.top,
            };
            let bb_props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let brush_props = D2D1_BRUSH_PROPERTIES {
                opacity: 1.0,
                transform,
            };
            if let Ok(bbrush) = rt.CreateBitmapBrush(bmp, Some(&bb_props), Some(&brush_props)) {
                let bbrush_ref: ID2D1BitmapBrush = bbrush;
                rt.FillRoundedRectangle(&rrect, &bbrush_ref);
            }
        } else {
            if let Ok(bg) = solid_brush(rt, bg_color) {
                rt.FillRoundedRectangle(&rrect, &bg);
            }
            draw_simple_text(rt, "\u{E8D6}", fallback_fmt, Rgba(ink, ink, ink, 0.70), rect);
        }

        if let Ok(bd) = solid_brush(rt, border_color) {
            rt.DrawRoundedRectangle(&rrect, &bd, 1.0, None);
        }
    }
}

fn draw_icon_button(
    rt: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    glyph: &str,
    fmt: &IDWriteTextFormat,
    hovered: bool,
    pressed: bool,
    primary: bool,
    ink: f32,
) {
    unsafe {
        let rrect = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        let bg_alpha = if primary {
            if pressed {
                0.08
            } else if hovered {
                0.16
            } else {
                0.095
            }
        } else if pressed {
            0.07
        } else if hovered {
            0.12
        } else {
            0.0
        };

        if bg_alpha > 0.001 {
            if let Ok(bg) = solid_brush(rt, Rgba(ink, ink, ink, bg_alpha)) {
                rt.FillRoundedRectangle(&rrect, &bg);
            }
        }
        if primary {
            if let Ok(bd) = solid_brush(rt, Rgba(ink, ink, ink, 0.10)) {
                rt.DrawRoundedRectangle(&rrect, &bd, 1.0, None);
            }
        }

        draw_simple_text(rt, glyph, fmt, Rgba(ink, ink, ink, 0.95), rect);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_marquee_line(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    primary: &str,
    secondary: &str,
    fmt: &IDWriteTextFormat,
    primary_color: Rgba,
    secondary_color: Rgba,
    x: f32,
    y: f32,
    viewport_w: f32,
    line_h: f32,
    state: &MarqueeState,
    _alpha_hint: f32,
) -> bool {
    if primary.is_empty() && secondary.is_empty() {
        return false;
    }

    let combined = if secondary.is_empty() {
        primary.to_string()
    } else {
        format!("{primary}{secondary}")
    };
    let wide: Vec<u16> = combined.encode_utf16().collect();
    let primary_u16_len = primary.encode_utf16().count() as u32;
    let secondary_u16_len = secondary.encode_utf16().count() as u32;

    unsafe {
        let Ok(layout): windows::core::Result<IDWriteTextLayout> = ctx
            .dwrite_factory
            .CreateTextLayout(&wide, fmt, 4096.0, line_h)
        else {
            return false;
        };
        let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

        let Ok(prim_brush) = solid_brush(rt, primary_color) else {
            return false;
        };
        if secondary_u16_len > 0 {
            let sec_range = DWRITE_TEXT_RANGE {
                startPosition: primary_u16_len,
                length: secondary_u16_len,
            };
            let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_NORMAL, sec_range);
            if let Ok(sec_brush) = solid_brush(rt, secondary_color) {
                let _ = layout.SetDrawingEffect(&sec_brush, sec_range);
            }
        }

        let mut metrics = std::mem::zeroed();
        if layout.GetMetrics(&mut metrics).is_err() {
            return false;
        }
        let text_w = metrics.widthIncludingTrailingWhitespace.ceil();

        let clip_rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + viewport_w,
            bottom: y + line_h + 2.0,
        };

        if text_w <= viewport_w {
            rt.PushAxisAlignedClip(&clip_rect, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.DrawTextLayout(
                D2D_POINT_2F { x, y },
                &layout,
                &prim_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            rt.PopAxisAlignedClip();
            return false;
        }

        // Compute scroll offset & edge mask alphas
        let elapsed = state.start.elapsed().as_secs_f32();
        let (offset_x, left_fade, right_fade, still_animating) =
            if let Some(dur_ms) = state.timed_duration_ms {
                let overflow = (text_w - viewport_w) + 8.0;
                let total_sec = (dur_ms as f32 / 1000.0).clamp(1.8, 12.0);
                let start_pause = (total_sec * 0.14).clamp(0.35, 0.75);
                let end_pause = (total_sec * 0.12).clamp(0.25, 0.60);
                let avail = (total_sec - start_pause - end_pause).max(0.7);
                let scroll_sec = (overflow / 42.0).clamp(avail.min(0.7), avail);
                let end_at = start_pause + scroll_sec;

                let ox = if elapsed <= start_pause {
                    0.0
                } else if elapsed >= end_at {
                    -overflow
                } else {
                    -overflow * ((elapsed - start_pause) / scroll_sec)
                };

                let lf = if elapsed <= start_pause {
                    1.0
                } else {
                    1.0 - ((elapsed - start_pause) / 0.15).clamp(0.0, 1.0)
                };
                let rf = if elapsed >= end_at {
                    1.0
                } else if elapsed >= end_at - 0.18 {
                    ((elapsed - (end_at - 0.18)) / 0.18).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (ox, lf, rf, elapsed < end_at + 0.05)
            } else {
                let gap = 36.0;
                let distance = text_w + gap;
                let pause = 1.8;
                let speed = 26.0;
                let scroll_sec = distance / speed;
                let total = pause + scroll_sec;
                let t = elapsed % total;

                let ox = if t <= pause {
                    0.0
                } else {
                    -distance * ((t - pause) / scroll_sec)
                };
                let lf = if t <= pause {
                    1.0
                } else if t <= pause + 0.18 {
                    1.0 - (t - pause) / 0.18
                } else if t >= total - 0.18 {
                    (t - (total - 0.18)) / 0.18
                } else {
                    0.0
                };
                (ox, lf, 0.0, true)
            };

        let left_stop_pos = (6.0 / viewport_w).clamp(0.01, 0.06);
        let right_stop_pos = (1.0 - 14.0 / viewport_w).clamp(0.80, 0.99);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: Rgba(1.0, 1.0, 1.0, left_fade).to_d2d(),
            },
            D2D1_GRADIENT_STOP {
                position: left_stop_pos,
                color: Rgba(1.0, 1.0, 1.0, 1.0).to_d2d(),
            },
            D2D1_GRADIENT_STOP {
                position: right_stop_pos,
                color: Rgba(1.0, 1.0, 1.0, 1.0).to_d2d(),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: Rgba(1.0, 1.0, 1.0, right_fade).to_d2d(),
            },
        ];

        let grad_brush: Option<ID2D1LinearGradientBrush> = rt
            .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            .ok()
            .and_then(|coll| {
                let lg_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x, y },
                    endPoint: D2D_POINT_2F {
                        x: x + viewport_w,
                        y,
                    },
                };
                rt.CreateLinearGradientBrush(&lg_props, None, &coll).ok()
            });

        let layer_params = D2D1_LAYER_PARAMETERS {
            contentBounds: clip_rect,
            geometricMask: std::mem::ManuallyDrop::new(None),
            maskAntialiasMode: windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(grad_brush.map(|b| b.cast().unwrap())),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };

        rt.PushLayer(&layer_params, None);
        rt.DrawTextLayout(
            D2D_POINT_2F { x: x + offset_x, y },
            &layout,
            &prim_brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        if state.timed_duration_ms.is_none() {
            rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: x + offset_x + text_w + 36.0,
                    y,
                },
                &layout,
                &prim_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        rt.PopLayer();

        // Manually drop ManuallyDrop brushes inside layer_params
        let mut lp = layer_params;
        std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
        std::mem::ManuallyDrop::drop(&mut lp.geometricMask);

        still_animating
    }
}

pub(crate) fn draw_simple_text(
    rt: &ID2D1RenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    color: Rgba,
    rect: D2D_RECT_F,
) {
    if text.is_empty() {
        return;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        if let Ok(brush) = solid_brush(rt, color) {
            rt.DrawText(&wide, fmt, &rect, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }
}

pub(crate) fn radial_glow_brush(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    inner: Rgba,
    outer: Rgba,
) -> windows::core::Result<windows::Win32::Graphics::Direct2D::ID2D1RadialGradientBrush> {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: inner.to_d2d(),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: outer.to_d2d(),
        },
    ];
    unsafe {
        let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: D2D_POINT_2F { x: cx, y: cy },
            gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
            radiusX: rx,
            radiusY: ry,
        };
        rt.CreateRadialGradientBrush(&props, None, &coll)
    }
}

pub(crate) fn solid_brush(rt: &ID2D1RenderTarget, c: Rgba) -> windows::core::Result<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&c.to_d2d(), None) }
}

pub(crate) fn vertical_gradient_brush(
    rt: &ID2D1RenderTarget,
    top: f32,
    bottom: f32,
    c_top: Rgba,
    c_bottom: Rgba,
) -> windows::core::Result<ID2D1LinearGradientBrush> {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: c_top.to_d2d(),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: c_bottom.to_d2d(),
        },
    ];
    unsafe {
        let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: 0.0, y: top },
            endPoint: D2D_POINT_2F { x: 0.0, y: bottom },
        };
        rt.CreateLinearGradientBrush(&props, None, &coll)
    }
}

fn make_text_format(
    dw: &IDWriteFactory,
    font_name: &str,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) -> windows::core::Result<IDWriteTextFormat> {
    let name_w = to_wide_null(font_name);
    let locale_w = to_wide_null("en-us");
    unsafe {
        let fmt = dw.CreateTextFormat(
            PCWSTR(name_w.as_ptr()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            PCWSTR(locale_w.as_ptr()),
        )?;
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        Ok(fmt)
    }
}

fn set_ellipsis(dw: &IDWriteFactory, fmt: &IDWriteTextFormat) {
    unsafe {
        if let Ok(sign) = dw.CreateEllipsisTrimmingSign(fmt) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = fmt.SetTrimming(&trimming, &sign);
        }
    }
}

pub fn point_in_rect(x: f32, y: f32, r: D2D_RECT_F) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbar_button_rects_layout() {
        let w = 316.0;
        let h = 40.0;
        let prev = taskbar_prev_rect(w, h);
        let play = taskbar_play_rect(w, h);
        let next = taskbar_next_rect(w, h);

        assert!((prev.right - prev.left - 28.0).abs() < 1e-4);
        assert!((play.right - play.left - 28.0).abs() < 1e-4);
        assert!((next.right - next.left - 28.0).abs() < 1e-4);
        assert!((prev.bottom - prev.top - 28.0).abs() < 1e-4);
        assert!((play.bottom - play.top - 28.0).abs() < 1e-4);
        assert!((next.bottom - next.top - 28.0).abs() < 1e-4);

        assert!(prev.right < play.left);
        assert!(play.right < next.left);
        assert!(next.right <= w);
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
}
