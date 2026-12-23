use crate::state::{format_time_ms, to_wide_null, RepeatMode};
use std::time::Instant;
use windows::core::{Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1BitmapBrush, ID2D1Factory, ID2D1Geometry,
    ID2D1LinearGradientBrush, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BRUSH_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetSysColor, ReleaseDC,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWFRAME, COLOR_WINDOWTEXT,
    DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnDemand, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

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

/// System palette used when Windows high-contrast mode is active.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct SystemColors {
    pub window: (f32, f32, f32),
    pub window_text: (f32, f32, f32),
    pub highlight: (f32, f32, f32),
    pub highlight_text: (f32, f32, f32),
    pub window_frame: (f32, f32, f32),
}

impl SystemColors {
    pub fn load() -> Self {
        unsafe {
            Self {
                window: colorref_to_rgb(GetSysColor(COLOR_WINDOW)),
                window_text: colorref_to_rgb(GetSysColor(COLOR_WINDOWTEXT)),
                highlight: colorref_to_rgb(GetSysColor(COLOR_HIGHLIGHT)),
                highlight_text: colorref_to_rgb(GetSysColor(COLOR_HIGHLIGHTTEXT)),
                window_frame: colorref_to_rgb(GetSysColor(COLOR_WINDOWFRAME)),
            }
        }
    }
}

/// COLORREF is 0x00BBGGRR: red is the low byte.
pub fn colorref_to_rgb(color: u32) -> (f32, f32, f32) {
    let r = (color & 0xFF) as f32 / 255.0;
    let g = ((color >> 8) & 0xFF) as f32 / 255.0;
    let b = ((color >> 16) & 0xFF) as f32 / 255.0;
    (r, g, b)
}

/// Pure, testable color resolution for taskbar widget and flyout rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiPalette {
    pub high_contrast: bool,
    pub ink: f32,
    /// Effective accent; always None in high contrast (system palette is used instead).
    pub accent: Option<(f32, f32, f32)>,
    pub text_rgb: (f32, f32, f32),
    pub bg_rgb: (f32, f32, f32),
    pub border_rgb: (f32, f32, f32),
    pub highlight_rgb: (f32, f32, f32),
    pub highlight_text_rgb: (f32, f32, f32),
}

impl UiPalette {
    pub fn resolve(
        high_contrast: bool,
        is_light: bool,
        accent_rgb: Option<(f32, f32, f32)>,
        sys: SystemColors,
    ) -> Self {
        if high_contrast {
            return Self {
                high_contrast: true,
                ink: 1.0,
                accent: None,
                text_rgb: sys.window_text,
                bg_rgb: sys.window,
                border_rgb: sys.window_frame,
                highlight_rgb: sys.highlight,
                highlight_text_rgb: sys.highlight_text,
            };
        }
        let ink = if is_light { 0.08 } else { 1.0 };
        let panel_bg = if is_light {
            (246.0 / 255.0, 246.0 / 255.0, 246.0 / 255.0)
        } else {
            (22.0 / 255.0, 22.0 / 255.0, 22.0 / 255.0)
        };
        Self {
            high_contrast: false,
            ink,
            accent: accent_rgb,
            text_rgb: (ink, ink, ink),
            bg_rgb: panel_bg,
            border_rgb: (ink, ink, ink),
            highlight_rgb: accent_rgb.unwrap_or((ink, ink, ink)),
            highlight_text_rgb: (ink, ink, ink),
        }
    }

    pub fn text(&self, normal_alpha: f32) -> Rgba {
        if self.high_contrast {
            Rgba(self.text_rgb.0, self.text_rgb.1, self.text_rgb.2, 1.0)
        } else {
            Rgba(
                self.text_rgb.0,
                self.text_rgb.1,
                self.text_rgb.2,
                normal_alpha,
            )
        }
    }

    pub fn accent(&self, normal_alpha: f32) -> Rgba {
        if self.high_contrast {
            Rgba(
                self.highlight_rgb.0,
                self.highlight_rgb.1,
                self.highlight_rgb.2,
                1.0,
            )
        } else if let Some((r, g, b)) = self.accent {
            Rgba(r, g, b, normal_alpha)
        } else {
            Rgba(self.ink, self.ink, self.ink, normal_alpha)
        }
    }

    pub fn opaque_bg(&self) -> Rgba {
        Rgba(self.bg_rgb.0, self.bg_rgb.1, self.bg_rgb.2, 1.0)
    }

    pub fn panel_bg(&self, normal: Rgba) -> Rgba {
        if self.high_contrast {
            self.opaque_bg()
        } else {
            normal
        }
    }

    pub fn border(&self, normal_alpha: f32) -> Rgba {
        if self.high_contrast {
            Rgba(self.border_rgb.0, self.border_rgb.1, self.border_rgb.2, 1.0)
        } else {
            Rgba(self.ink, self.ink, self.ink, normal_alpha)
        }
    }

    pub fn highlight(&self) -> Rgba {
        Rgba(
            self.highlight_rgb.0,
            self.highlight_rgb.1,
            self.highlight_rgb.2,
            1.0,
        )
    }

    pub fn highlight_text(&self) -> Rgba {
        Rgba(
            self.highlight_text_rgb.0,
            self.highlight_text_rgb.1,
            self.highlight_text_rgb.2,
            1.0,
        )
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
            Some((
                r.clamp(0.15, 0.88),
                g.clamp(0.15, 0.88),
                b.clamp(0.15, 0.88),
            ))
        }
    }
}

pub struct LayeredSurface {
    pub width: i32,
    pub height: i32,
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

/// Layout metrics for the taskbar widget in standard and small-taskbar compact modes.
#[derive(Clone, Copy, Debug)]
pub struct TaskbarMetrics {
    pub width_dip: f32,
    pub height_dip: f32,
    pub compact: bool,
    pub single_line: bool,
    pub show_cover: bool,
}

impl TaskbarMetrics {
    pub fn new(width_dip: f32, height_dip: f32, compact: bool) -> Self {
        Self {
            width_dip,
            height_dip,
            compact,
            single_line: false,
            show_cover: true,
        }
    }

    pub fn with_single_line(mut self, single_line: bool) -> Self {
        self.single_line = single_line;
        self
    }

    pub fn with_show_cover(mut self, show_cover: bool) -> Self {
        self.show_cover = show_cover;
        self
    }

    pub fn cover_size(&self) -> f32 {
        if self.compact {
            22.0
        } else {
            32.0
        }
    }

    pub fn cover_left(&self) -> f32 {
        if self.compact {
            4.0
        } else {
            7.0
        }
    }

    pub fn cover_radius(&self) -> f32 {
        if self.compact {
            3.0
        } else {
            4.0
        }
    }

    pub fn cover_rect(&self) -> D2D_RECT_F {
        let size = self.cover_size();
        let left = self.cover_left();
        D2D_RECT_F {
            left,
            top: (self.height_dip - size) * 0.5,
            right: left + size,
            bottom: (self.height_dip + size) * 0.5,
        }
    }

    pub fn text_left(&self) -> f32 {
        if self.show_cover {
            if self.compact {
                30.0
            } else {
                49.0
            }
        } else if self.compact {
            8.0
        } else {
            12.0
        }
    }

    /// Horizontal space reserved for the transport controls plus gap before the text.
    pub fn controls_reserve(&self) -> f32 {
        if self.compact {
            76.0
        } else {
            101.0
        }
    }

    pub fn trailing_pad(&self) -> f32 {
        if self.compact {
            8.0
        } else {
            12.0
        }
    }

    pub fn text_right(&self, show_controls: bool) -> f32 {
        if show_controls {
            self.width_dip - self.controls_reserve()
        } else {
            self.width_dip - self.trailing_pad()
        }
    }

    pub fn line_height(&self) -> f32 {
        if self.compact {
            12.0
        } else {
            16.0
        }
    }

    pub fn bottom_line_height(&self) -> f32 {
        if self.compact {
            12.0
        } else {
            15.5
        }
    }

    pub fn title_y(&self) -> f32 {
        if self.single_line {
            return ((self.height_dip - self.line_height()) * 0.5).max(0.0);
        }
        let rows = if self.compact { 24.0 } else { 30.0 };
        ((self.height_dip - rows) * 0.5).max(0.0)
    }

    pub fn bottom_y(&self) -> f32 {
        self.title_y() + if self.compact { 12.0 } else { 15.0 }
    }

    pub fn progress_bar_height(&self) -> f32 {
        if self.compact {
            1.5
        } else {
            2.0
        }
    }

    pub fn progress_bar_top(&self) -> f32 {
        (self.height_dip - 0.5 - self.progress_bar_height()).max(0.0)
    }

    pub fn button_size(&self) -> f32 {
        if self.compact {
            20.0
        } else {
            28.0
        }
    }

    pub fn button_radius(&self) -> f32 {
        4.0
    }

    fn button_spacing(&self) -> f32 {
        self.button_size() + 2.0
    }

    fn control_right_edge(&self) -> f32 {
        self.width_dip - if self.compact { 4.0 } else { 5.0 }
    }

    pub fn next_rect(&self) -> D2D_RECT_F {
        let size = self.button_size();
        let left = self.control_right_edge() - size;
        let top = (self.height_dip - size) * 0.5;
        D2D_RECT_F {
            left,
            top,
            right: left + size,
            bottom: top + size,
        }
    }

    pub fn play_rect(&self) -> D2D_RECT_F {
        let size = self.button_size();
        let left = self.next_rect().left - self.button_spacing();
        let top = (self.height_dip - size) * 0.5;
        D2D_RECT_F {
            left,
            top,
            right: left + size,
            bottom: top + size,
        }
    }

    pub fn prev_rect(&self) -> D2D_RECT_F {
        let size = self.button_size();
        let left = self.play_rect().left - self.button_spacing();
        let top = (self.height_dip - size) * 0.5;
        D2D_RECT_F {
            left,
            top,
            right: left + size,
            bottom: top + size,
        }
    }
}

pub struct TaskbarDrawParams<'a> {
    pub width_dip: f32,
    pub offset_x_dip: f32,
    pub height_dip: f32,
    pub compact: bool,
    pub title: &'a str,
    pub artist: &'a str,
    pub lyrics_mode: bool,
    pub bottom_text: &'a str,
    pub bottom_is_instrumental: bool,
    pub is_playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub hover_alpha: f32,
    pub show_controls: bool,
    pub show_visualizer: bool,
    pub visualizer_levels: [f32; crate::visualizer::BAR_COUNT],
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
    pub single_line: bool,
    pub show_cover: bool,
    pub show_progress_bar: bool,
    pub background_opacity: u32,
    pub reduced_motion: bool,
    pub high_contrast: bool,
}

/// Returns true if any continuous animation (marquee scroll) is currently active.
pub fn draw_taskbar_widget(
    ctx: &RenderContext,
    surface: &LayeredSurface,
    p: TaskbarDrawParams<'_>,
) -> bool {
    let rt = &surface.rt;
    let mut needs_anim = false;
    let m = TaskbarMetrics::new(p.width_dip, p.height_dip, p.compact)
        .with_single_line(p.compact && p.single_line)
        .with_show_cover(p.show_cover);
    let single_line = m.single_line;
    let sys = if p.high_contrast {
        SystemColors::load()
    } else {
        SystemColors::default()
    };
    let palette = UiPalette::resolve(p.high_contrast, p.is_light, p.accent_rgb, sys);
    let ink = palette.ink;
    let title_fmt = if p.compact {
        &ctx.fmt_tb_title_sm
    } else {
        &ctx.fmt_tb_title
    };
    let artist_fmt = if p.compact {
        &ctx.fmt_tb_artist_sm
    } else {
        &ctx.fmt_tb_artist
    };
    let lyric_fmt = if p.compact {
        &ctx.fmt_tb_lyric_sm
    } else {
        &ctx.fmt_tb_lyric
    };
    let icon_fmt = if p.compact {
        &ctx.fmt_tb_icon_sm
    } else {
        &ctx.fmt_tb_icon
    };
    let note_fmt = if p.compact {
        &ctx.fmt_tb_note_sm
    } else {
        &ctx.fmt_tb_note
    };

    unsafe {
        rt.BeginDraw();
        // 1/255 alpha (matches WPF #01000000) so UpdateLayeredWindow hit-tests the
        // entire widget surface instead of clicking through alpha==0 pixels.
        rt.Clear(Some(&Rgba(0.0, 0.0, 0.0, 1.0 / 255.0).to_d2d()));

        // The hit surface may be wider than the layout (controls hidden): offset the
        // layout within it (right-aligned for right-positioned widgets).
        if p.offset_x_dip.abs() > 0.01 {
            rt.SetTransform(&windows::Foundation::Numerics::Matrix3x2::translation(
                p.offset_x_dip,
                0.0,
            ));
        }

        // Subtle Windows 11 hover/rest capsule (fully transparent at rest when opacity == 0)
        let capsule_radius = if p.compact { 4.0 } else { 6.0 };
        let rrect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: p.width_dip - 0.5,
                bottom: p.height_dip - 0.5,
            },
            radiusX: capsule_radius,
            radiusY: capsule_radius,
        };
        if palette.high_contrast {
            if let Ok(b) = solid_brush(rt, palette.opaque_bg()) {
                rt.FillRoundedRectangle(&rrect, &b);
            }
            let border = if p.hover_alpha > 0.5 {
                palette.highlight()
            } else {
                palette.border(1.0)
            };
            if let Ok(b) = solid_brush(rt, border) {
                rt.DrawRoundedRectangle(&rrect, &b, 1.0, None);
            }
        } else {
            let rest_o = (p.background_opacity.min(100) as f32) / 100.0;
            if rest_o > 0.005 {
                let rest_bg = if p.is_light {
                    Rgba(0.08, 0.08, 0.08, 0.14 * rest_o)
                } else {
                    Rgba(1.0, 1.0, 1.0, 0.22 * rest_o)
                };
                if let Ok(b) = solid_brush(rt, rest_bg) {
                    rt.FillRoundedRectangle(&rrect, &b);
                }
                // Subtle glass hairline border for resting capsule depth
                let rest_bd = if p.is_light {
                    Rgba(0.08, 0.08, 0.08, 0.10 * rest_o)
                } else {
                    Rgba(1.0, 1.0, 1.0, 0.14 * rest_o)
                };
                if let Ok(b) = solid_brush(rt, rest_bd) {
                    rt.DrawRoundedRectangle(&rrect, &b, 1.0, None);
                }
                // Crisp 1px top specular highlight
                let glint = if p.is_light {
                    Rgba(1.0, 1.0, 1.0, 0.52 * rest_o)
                } else {
                    Rgba(1.0, 1.0, 1.0, 0.22 * rest_o)
                };
                if let Ok(b) = solid_brush(rt, glint) {
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: capsule_radius,
                            y: 1.2,
                        },
                        D2D_POINT_2F {
                            x: (p.width_dip - capsule_radius).max(capsule_radius),
                            y: 1.2,
                        },
                        &b,
                        1.0,
                        None,
                    );
                }
            }
            if p.hover_alpha > 0.005 {
                let bg_alpha = if p.is_light { 0.06 } else { 0.08 } * p.hover_alpha;
                let bd_color = if let Some((ar, ag, ab)) = palette.accent {
                    Rgba(ar, ag, ab, 0.34 * p.hover_alpha)
                } else {
                    Rgba(
                        ink,
                        ink,
                        ink,
                        if p.is_light { 0.12 } else { 0.10 } * p.hover_alpha,
                    )
                };
                if let Ok(b) = solid_brush(rt, Rgba(ink, ink, ink, bg_alpha)) {
                    rt.FillRoundedRectangle(&rrect, &b);
                }
                if let Ok(b) = solid_brush(rt, bd_color) {
                    rt.DrawRoundedRectangle(&rrect, &b, 1.0, None);
                }
                // Subtle top edge highlight on hover
                let hover_glint = if p.is_light {
                    Rgba(1.0, 1.0, 1.0, 0.45 * p.hover_alpha)
                } else {
                    Rgba(1.0, 1.0, 1.0, 0.16 * p.hover_alpha)
                };
                if let Ok(b) = solid_brush(rt, hover_glint) {
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: capsule_radius,
                            y: 1.2,
                        },
                        D2D_POINT_2F {
                            x: (p.width_dip - capsule_radius).max(capsule_radius),
                            y: 1.2,
                        },
                        &b,
                        1.0,
                        None,
                    );
                }
            }
        }

        // Album cover (hidden when ShowCover is off)
        if p.show_cover {
            let cr = m.cover_rect();
            let rad = m.cover_radius();
            if !palette.high_contrast {
                // Soft grounding shadow beneath cover art
                let sh_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cr.left,
                        top: cr.top + 1.0,
                        right: cr.right,
                        bottom: cr.bottom + 1.0,
                    },
                    radiusX: rad,
                    radiusY: rad,
                };
                let sh_a = if p.is_light { 0.16 } else { 0.30 };
                if let Ok(sb) = solid_brush(rt, Rgba(0.0, 0.0, 0.0, sh_a)) {
                    rt.FillRoundedRectangle(&sh_rr, &sb);
                }
            }
            let cover_bg = palette.panel_bg(Rgba(ink, ink, ink, 0.08));
            let cover_border = if palette.high_contrast {
                palette.border(1.0)
            } else if p.is_light {
                Rgba(0.0, 0.0, 0.0, 0.12)
            } else {
                Rgba(1.0, 1.0, 1.0, 0.18)
            };
            draw_rounded_cover(
                ctx,
                rt,
                surface.cover(),
                cr,
                rad,
                note_fmt,
                cover_bg,
                cover_border,
                palette.text(0.70),
            );
        }

        // Text viewport between cover and buttons
        let text_left = m.text_left();
        let text_right = m.text_right(p.show_controls || p.show_visualizer);
        let text_width = (text_right - text_left).max(10.0);

        // In single-line mode the volume HUD replaces the title row.
        let hud_replaces_title = single_line && p.volume_hud.is_some();
        if !hud_replaces_title {
            // Top line: Title (or Title · Artist in lyrics mode and single-line mode)
            let secondary = if (single_line || p.lyrics_mode) && !p.artist.trim().is_empty() {
                format!(" · {}", p.artist)
            } else {
                String::new()
            };
            let top_sig = format!("{}\0{}", p.title, secondary);
            p.top_marquee.reset_if_changed(&top_sig, None);

            let top_y = m.title_y();
            let top_anim = draw_marquee_line(
                ctx,
                rt,
                p.title,
                &secondary,
                title_fmt,
                palette.text(0.96),
                palette.text(0.60),
                text_left,
                top_y,
                text_width,
                m.line_height(),
                p.top_marquee,
                1.0,
                p.reduced_motion,
            );
            needs_anim |= top_anim;
        }

        if let Some((pct, v_alpha)) = p.volume_hud {
            // Compact inline Spotify volume HUD (bottom row, or the single line in single-line mode)
            let (hud_y, hud_h) = if single_line {
                (m.title_y(), m.line_height())
            } else {
                (m.bottom_y(), m.bottom_line_height())
            };
            let glyph = if pct == 0 { "\u{E74F}" } else { "\u{E767}" };
            let glyph_w = if p.compact { 12.0 } else { 16.0 };
            let pct_w = if p.compact { 24.0 } else { 30.0 };
            let glyph_color = if palette.high_contrast {
                palette.text(1.0)
            } else {
                Rgba(ink, ink, ink, 0.90 * v_alpha)
            };
            draw_simple_text(
                rt,
                glyph,
                icon_fmt,
                glyph_color,
                D2D_RECT_F {
                    left: text_left - 2.0,
                    top: hud_y,
                    right: text_left - 2.0 + glyph_w,
                    bottom: hud_y + hud_h,
                },
            );
            let pct_str = format!("{pct}%");
            let pct_color = if palette.high_contrast {
                palette.text(1.0)
            } else {
                Rgba(ink, ink, ink, 0.85 * v_alpha)
            };
            draw_simple_text(
                rt,
                &pct_str,
                artist_fmt,
                pct_color,
                D2D_RECT_F {
                    left: text_right - pct_w,
                    top: hud_y,
                    right: text_right,
                    bottom: hud_y + hud_h,
                },
            );
            let bar_l = text_left - 2.0 + glyph_w + 2.0;
            let bar_r = (text_right - pct_w - if p.compact { 4.0 } else { 6.0 }).max(bar_l + 20.0);
            let bar_h = if p.compact { 3.0 } else { 3.5 };
            let bar_t = hud_y + (hud_h - bar_h) * 0.5;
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
            let track_color = if palette.high_contrast {
                palette.border(1.0)
            } else {
                Rgba(ink, ink, ink, 0.22 * v_alpha)
            };
            if let Ok(tb) = solid_brush(rt, track_color) {
                rt.FillRoundedRectangle(&track_rr, &tb);
            }
            let fill_w = (bar_r - bar_l) * (pct.min(100) as f32 / 100.0);
            if fill_w > 0.5 {
                let fill_col = palette.accent(0.95 * v_alpha);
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
        } else if !single_line {
            // Bottom line: Artist (normal) or synced lyric (lyrics mode)
            let bottom_color = if palette.high_contrast {
                palette.text(1.0)
            } else if p.lyrics_mode {
                if p.bottom_is_instrumental {
                    Rgba(ink, ink, ink, 0.54 * p.bottom_alpha)
                } else {
                    Rgba(ink, ink, ink, 0.92 * p.bottom_alpha)
                }
            } else {
                Rgba(ink, ink, ink, 0.65)
            };
            let bottom_fmt = if p.lyrics_mode { lyric_fmt } else { artist_fmt };
            let timed_opt = if p.lyrics_mode {
                p.timed_lyric_ms
            } else {
                None
            };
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
                m.bottom_y() + p.bottom_slide_y,
                text_width,
                m.bottom_line_height(),
                p.bottom_marquee,
                p.bottom_alpha,
                p.reduced_motion,
            );
            needs_anim |= bottom_anim;
        }

        if p.show_controls {
            let btn_radius = m.button_radius();
            // Previous button
            draw_icon_button(
                rt,
                m.prev_rect(),
                btn_radius,
                "\u{E892}",
                icon_fmt,
                p.hover_prev,
                p.press_prev,
                false,
                true,
                false,
                ink,
                &palette,
            );

            // Play / Pause button
            draw_icon_button(
                rt,
                m.play_rect(),
                btn_radius,
                if p.is_playing { "\u{E769}" } else { "\u{E768}" },
                icon_fmt,
                p.hover_play,
                p.press_play,
                false,
                true,
                false,
                ink,
                &palette,
            );

            // Next button
            draw_icon_button(
                rt,
                m.next_rect(),
                btn_radius,
                "\u{E893}",
                icon_fmt,
                p.hover_next,
                p.press_next,
                false,
                true,
                false,
                ink,
                &palette,
            );
        } else if p.show_visualizer {
            draw_taskbar_visualizer(rt, &m, &palette, &p.visualizer_levels);
        }

        if p.show_progress_bar && p.is_playing && p.duration_ms > 0 {
            let ratio = (p.position_ms.max(0) as f64 / p.duration_ms as f64).clamp(0.0, 1.0) as f32;
            draw_taskbar_progress_bar(ctx, rt, &p, &m, &palette, rrect, ratio);
            if !p.reduced_motion && ratio < 1.0 {
                needs_anim = true;
            }
        }

        if p.offset_x_dip.abs() > 0.01 {
            rt.SetTransform(&windows::Foundation::Numerics::Matrix3x2::identity());
        }
        let _ = rt.EndDraw(None, None);
    }

    needs_anim
}

/// FluentFlyout-style rounded vertical pill bars in the trailing control slot.
fn draw_taskbar_visualizer(
    rt: &ID2D1RenderTarget,
    m: &TaskbarMetrics,
    palette: &UiPalette,
    levels: &[f32; crate::visualizer::BAR_COUNT],
) {
    let slot_left = m.prev_rect().left;
    let slot_right = m.next_rect().right;
    let slot_w = (slot_right - slot_left).max(1.0);
    let pad_x = if m.compact { 2.0 } else { 3.0 };
    let gap = if m.compact { 1.8 } else { 2.4 };
    let usable = (slot_w - pad_x * 2.0).max(1.0);
    let n = crate::visualizer::BAR_COUNT as f32;
    let max_bar_w = if m.compact { 3.4 } else { 4.8 };
    let min_bar_w = if m.compact { 1.6 } else { 2.0 };
    let bar_w = ((usable - gap * (n - 1.0)) / n).clamp(min_bar_w, max_bar_w);
    let total_w = n * bar_w + (n - 1.0) * gap;
    let start_x = slot_left + (slot_w - total_w) * 0.5;
    let max_h = if m.compact {
        (m.height_dip * 0.55).clamp(9.0, 18.0)
    } else {
        (m.height_dip * 0.62).clamp(12.0, 26.0)
    };
    let min_h = if m.compact { 2.0 } else { 2.6 };
    let peak = levels.iter().copied().fold(0.0f32, f32::max);
    let bar_alpha = if peak < 0.02 { 0.42 } else { 0.95 };
    let color = palette.accent(bar_alpha);
    let Ok(brush) = solid_brush(rt, color) else {
        return;
    };
    unsafe {
        for (i, level) in levels.iter().enumerate() {
            // Gamma-expand so quiet/mid bands still read clearly in the taskbar.
            let v = level.clamp(0.0, 1.0).powf(0.6);
            let h = min_h + (max_h - min_h) * v;
            let x = start_x + i as f32 * (bar_w + gap);
            let top = (m.height_dip - h) * 0.5;
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x,
                    top,
                    right: x + bar_w,
                    bottom: top + h,
                },
                radiusX: bar_w * 0.5,
                radiusY: bar_w * 0.5,
            };
            rt.FillRoundedRectangle(&rr, &brush);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_progress_bar(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    p: &TaskbarDrawParams<'_>,
    m: &TaskbarMetrics,
    palette: &UiPalette,
    rrect: D2D1_ROUNDED_RECT,
    ratio: f32,
) {
    let draw_bars = || unsafe {
        let bar_top = m.progress_bar_top();
        let bar_bottom = bar_top + m.progress_bar_height();
        let track_col = if palette.high_contrast {
            palette.border(1.0)
        } else if p.is_light {
            Rgba(0.08, 0.08, 0.08, 0.16)
        } else {
            Rgba(1.0, 1.0, 1.0, 0.18)
        };
        let track_rect = D2D_RECT_F {
            left: 0.0,
            top: bar_top,
            right: p.width_dip,
            bottom: bar_bottom,
        };
        if let Ok(b) = solid_brush(rt, track_col) {
            let _ = rt.FillRectangle(&track_rect, &b);
        }
        let fill_w = p.width_dip * ratio.clamp(0.0, 1.0);
        if fill_w > 0.25 {
            let fill_rect = D2D_RECT_F {
                left: 0.0,
                top: bar_top,
                right: fill_w,
                bottom: bar_bottom,
            };
            if let Ok(b) = solid_brush(rt, palette.accent(0.95)) {
                let _ = rt.FillRectangle(&fill_rect, &b);
            }
        }
    };

    let mask = unsafe {
        ctx.d2d_factory
            .CreateRoundedRectangleGeometry(&rrect)
            .ok()
            .and_then(|g| g.cast::<ID2D1Geometry>().ok())
    };
    if let Some(mask) = mask {
        let layer_params = D2D1_LAYER_PARAMETERS {
            contentBounds: D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: p.width_dip,
                bottom: p.height_dip,
            },
            geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
            maskAntialiasMode:
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        unsafe {
            let _ = rt.PushLayer(&layer_params, None);
            draw_bars();
            let _ = rt.PopLayer();
        }
        let mut lp = layer_params;
        unsafe {
            std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
            std::mem::ManuallyDrop::drop(&mut lp.geometricMask);
        }
    } else {
        draw_bars();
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
    pub dragging_progress: Option<f32>,
    pub hover_progress: bool,
    pub hover_prev: bool,
    pub press_prev: bool,
    pub hover_play: bool,
    pub press_play: bool,
    pub hover_next: bool,
    pub press_next: bool,
    pub hover_shuffle: bool,
    pub press_shuffle: bool,
    pub hover_repeat: bool,
    pub press_repeat: bool,
    pub shuffle_active: bool,
    pub shuffle_enabled: bool,
    pub repeat_mode: RepeatMode,
    pub repeat_enabled: bool,
    pub volume_muted: bool,
    pub hover_mute: bool,
    pub press_mute: bool,
    pub title_marquee: &'a mut MarqueeState,
    pub is_light: bool,
    pub accent_rgb: Option<(f32, f32, f32)>,
    pub flyout_lyrics: Option<[&'a str; 5]>,
    pub lyric_transition: Option<(f32, f32)>,
    pub hover_lyric: Option<usize>,
    pub press_lyric: Option<usize>,
    pub reduced_motion: bool,
    pub high_contrast: bool,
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
    let target = [0.20_f32, 0.46, 1.0, 0.46, 0.20];
    let from = if dir >= 0.0 {
        [0.46, 1.0, 0.46, 0.20, 0.0]
    } else {
        [0.0, 0.20, 0.46, 1.0, 0.46]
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

pub fn flyout_shuffle_rect(width_dip: f32) -> D2D_RECT_F {
    let prev = flyout_prev_rect(width_dip);
    let left = prev.left - 12.0 - 36.0;
    D2D_RECT_F {
        left,
        top: 134.0,
        right: left + 36.0,
        bottom: 166.0,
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

pub fn flyout_repeat_rect(width_dip: f32) -> D2D_RECT_F {
    let next = flyout_next_rect(width_dip);
    let left = next.right + 12.0;
    D2D_RECT_F {
        left,
        top: 134.0,
        right: left + 36.0,
        bottom: 166.0,
    }
}

pub fn flyout_mute_rect() -> D2D_RECT_F {
    D2D_RECT_F {
        left: 326.0,
        top: 138.0,
        right: 350.0,
        bottom: 162.0,
    }
}

pub fn draw_flyout(ctx: &RenderContext, surface: &LayeredSurface, p: FlyoutDrawParams<'_>) -> bool {
    let rt = &surface.rt;
    let mut needs_anim = false;
    let sys = if p.high_contrast {
        SystemColors::load()
    } else {
        SystemColors::default()
    };
    let palette = UiPalette::resolve(p.high_contrast, p.is_light, p.accent_rgb, sys);
    let ink = palette.ink;

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&Rgba(0.0, 0.0, 0.0, 0.0).to_d2d()));

        // Subtle translucent tint over native ACCENT_ENABLE_BLURBEHIND (opaque system panel in high contrast)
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
        if let Ok(bg) = solid_brush(rt, palette.panel_bg(base_bg)) {
            rt.FillRoundedRectangle(&panel_rect, &bg);
        }
        if !palette.high_contrast {
            if let Some((ar, ag, ab)) = palette.accent {
                let tint_a = if p.is_light { 0.10 } else { 0.14 };
                if let Ok(tb) = solid_brush(rt, Rgba(ar, ag, ab, tint_a)) {
                    rt.FillRoundedRectangle(&panel_rect, &tb);
                }
            }
        }
        let bd_color = if palette.high_contrast {
            palette.border(1.0)
        } else if let Some((ar, ag, ab)) = palette.accent {
            Rgba(ar, ag, ab, 0.30)
        } else {
            Rgba(ink, ink, ink, if p.is_light { 0.14 } else { 0.16 })
        };
        if let Ok(bd) = solid_brush(rt, bd_color) {
            rt.DrawRoundedRectangle(&panel_rect, &bd, 1.0, None);
        }
        // Inner specular glass hairline for layered Windows 11 depth
        if !palette.high_contrast {
            let inner_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 1.5,
                    top: 1.5,
                    right: p.width_dip - 1.5,
                    bottom: p.height_dip - 1.5,
                },
                radiusX: 7.0,
                radiusY: 7.0,
            };
            let inner_col = if p.is_light {
                Rgba(1.0, 1.0, 1.0, 0.45)
            } else {
                Rgba(1.0, 1.0, 1.0, 0.11)
            };
            if let Ok(ib) = solid_brush(rt, inner_col) {
                rt.DrawRoundedRectangle(&inner_rect, &ib, 1.0, None);
            }
        }

        // Large 84x84 cover art with smooth radial ambient glow + grounding shadow
        let cover_rect = flyout_cover_rect();
        if !palette.high_contrast {
            let (gr, gg, gb) = palette.accent.unwrap_or((ink, ink, ink));
            let peak = if p.is_light { 0.16 } else { 0.30 };
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: Rgba(gr, gg, gb, peak).to_d2d(),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.42,
                    color: Rgba(gr, gg, gb, peak * 0.50).to_d2d(),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.72,
                    color: Rgba(gr, gg, gb, peak * 0.16).to_d2d(),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: Rgba(gr, gg, gb, 0.0).to_d2d(),
                },
            ];
            let cx = (cover_rect.left + cover_rect.right) * 0.5;
            let cy = (cover_rect.top + cover_rect.bottom) * 0.5;
            let glow_r = 78.0_f32;
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: cx, y: cy },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: glow_r,
                    radiusY: glow_r,
                };
                if let Ok(glow_brush) = rt.CreateRadialGradientBrush(&props, None, &sc) {
                    let clip_rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 1.0,
                            top: 1.0,
                            right: p.width_dip - 1.0,
                            bottom: p.height_dip - 1.0,
                        },
                        radiusX: 7.5,
                        radiusY: 7.5,
                    };
                    let _ = rt.FillRoundedRectangle(&clip_rr, &glow_brush);
                }
            }
            let shadow_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cover_rect.left + 0.5,
                    top: cover_rect.top + 2.5,
                    right: cover_rect.right - 0.5,
                    bottom: cover_rect.bottom + 2.5,
                },
                radiusX: 8.0,
                radiusY: 8.0,
            };
            let sh_a = if p.is_light { 0.18 } else { 0.34 };
            if let Ok(sb) = solid_brush(rt, Rgba(0.0, 0.0, 0.0, sh_a)) {
                rt.FillRoundedRectangle(&shadow_rr, &sb);
            }
        }
        let cover_bg = palette.panel_bg(Rgba(ink, ink, ink, 0.10));
        let cover_border = if palette.high_contrast {
            palette.border(1.0)
        } else if p.is_light {
            Rgba(0.0, 0.0, 0.0, 0.12)
        } else {
            Rgba(1.0, 1.0, 1.0, 0.20)
        };
        draw_rounded_cover(
            ctx,
            rt,
            surface.cover(),
            cover_rect,
            8.0,
            &ctx.fmt_fl_note,
            cover_bg,
            cover_border,
            palette.text(0.70),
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
            palette.text(0.98),
            palette.text(0.98),
            info_left,
            base_y,
            info_width,
            20.0,
            p.title_marquee,
            1.0,
            p.reduced_motion,
        );

        draw_simple_text(
            rt,
            p.artist,
            &ctx.fmt_fl_artist,
            palette.text(0.72),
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
                palette.text(0.48),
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
            palette.text(0.55),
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
            palette.text(0.55),
            D2D_RECT_F {
                left: p.width_dip - 46.0,
                top: 110.0,
                right: p.width_dip - 14.0,
                bottom: 126.0,
            },
        );

        let hit = flyout_progress_hit_rect(p.width_dip);
        let bar_h = if p.hover_progress || p.dragging_progress.is_some() {
            5.0
        } else {
            3.5
        };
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
        let track_col = if palette.high_contrast {
            palette.border(1.0)
        } else {
            Rgba(ink, ink, ink, 0.16)
        };
        if let Ok(tb) = solid_brush(rt, track_col) {
            rt.FillRoundedRectangle(&track_rrect, &tb);
        }
        let progress_ratio = if let Some(r) = p.dragging_progress {
            r.clamp(0.0, 1.0)
        } else if p.dur_ms > 0 {
            (p.pos_ms as f32 / p.dur_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let progress_fill_col = if palette.high_contrast {
            palette.highlight()
        } else if let Some((ar, ag, ab)) = palette.accent {
            Rgba(
                ar * 0.55 + ink * 0.45,
                ag * 0.55 + ink * 0.45,
                ab * 0.55 + ink * 0.45,
                0.94,
            )
        } else {
            Rgba(ink, ink, ink, 0.91)
        };
        let fill_w = (hit.right - hit.left) * progress_ratio;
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
            if let Ok(fb) = solid_brush(rt, progress_fill_col) {
                rt.FillRoundedRectangle(&fill_rrect, &fb);
            }
        }
        if p.hover_progress || p.dragging_progress.is_some() {
            let cx = hit.left + (hit.right - hit.left) * progress_ratio;
            if !palette.high_contrast {
                let halo = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: 118.0 },
                    radiusX: 9.0,
                    radiusY: 9.0,
                };
                let (hr, hg, hb) = palette.accent.unwrap_or((ink, ink, ink));
                if let Ok(hb_brush) = solid_brush(rt, Rgba(hr, hg, hb, 0.26)) {
                    rt.FillEllipse(&halo, &hb_brush);
                }
            }
            let thumb = D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: 118.0 },
                radiusX: 5.5,
                radiusY: 5.5,
            };
            if let Ok(fb) = solid_brush(rt, progress_fill_col) {
                rt.FillEllipse(&thumb, &fb);
            }
        }

        // Transport controls
        draw_icon_button(
            rt,
            flyout_shuffle_rect(p.width_dip),
            6.0,
            "\u{E8B1}",
            &ctx.fmt_fl_icon_sm,
            p.hover_shuffle,
            p.press_shuffle,
            false,
            p.shuffle_enabled,
            p.shuffle_active,
            ink,
            &palette,
        );
        draw_icon_button(
            rt,
            flyout_prev_rect(p.width_dip),
            6.0,
            "\u{E892}",
            &ctx.fmt_fl_icon_sm,
            p.hover_prev,
            p.press_prev,
            false,
            true,
            false,
            ink,
            &palette,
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
            true,
            false,
            ink,
            &palette,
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
            true,
            false,
            ink,
            &palette,
        );
        draw_icon_button(
            rt,
            flyout_repeat_rect(p.width_dip),
            6.0,
            if p.repeat_mode == RepeatMode::Track {
                "\u{E8ED}"
            } else {
                "\u{E8EE}"
            },
            &ctx.fmt_fl_icon_sm,
            p.hover_repeat,
            p.press_repeat,
            false,
            p.repeat_enabled,
            p.repeat_mode != RepeatMode::None,
            ink,
            &palette,
        );

        // Mute button beside the transport controls
        draw_icon_button(
            rt,
            flyout_mute_rect(),
            12.0,
            if p.volume_muted {
                "\u{E74F}"
            } else {
                "\u{E767}"
            },
            &ctx.fmt_fl_icon_sm,
            p.hover_mute,
            p.press_mute,
            false,
            true,
            false,
            ink,
            &palette,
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
            if let Ok(b) = solid_brush(rt, palette.panel_bg(card_bg)) {
                rt.FillRoundedRectangle(&card, &b);
            }
            let card_border = if palette.high_contrast {
                palette.border(1.0)
            } else {
                Rgba(ink, ink, ink, 0.07)
            };
            if let Ok(bd) = solid_brush(rt, card_border) {
                rt.DrawRoundedRectangle(&card, &bd, 1.0, None);
            }
            if !palette.high_contrast {
                let top_edge = if p.is_light {
                    Rgba(1.0, 1.0, 1.0, 0.36)
                } else {
                    Rgba(1.0, 1.0, 1.0, 0.08)
                };
                if let Ok(tb) = solid_brush(rt, top_edge) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: 18.0, y: 179.0 },
                        D2D_POINT_2F {
                            x: p.width_dip - 18.0,
                            y: 179.0,
                        },
                        &tb,
                        1.0,
                        None,
                    );
                }
            }

            let pill = D2D1_ROUNDED_RECT {
                rect: flyout_lyric_row_rect(p.width_dip, 2),
                radiusX: 6.0,
                radiusY: 6.0,
            };
            let active_pressed = p.press_lyric == Some(2);
            let active_hovered = p.hover_lyric == Some(2);
            let pill_bg = if palette.high_contrast {
                palette.highlight()
            } else if let Some((ar, ag, ab)) = palette.accent {
                let alpha = if active_pressed {
                    if p.is_light {
                        0.10
                    } else {
                        0.15
                    }
                } else if active_hovered {
                    if p.is_light {
                        0.19
                    } else {
                        0.26
                    }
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
            let bar_col = if palette.high_contrast {
                palette.highlight()
            } else {
                palette.accent(0.90)
            };
            if let Ok(bb) = solid_brush(rt, bar_col) {
                rt.FillRoundedRectangle(&bar, &bb);
            }

            let (offset_y, alphas) = match p.lyric_transition {
                Some((t, dir)) => flyout_lyric_transition(t, dir),
                None => (0.0, [0.20, 0.46, 1.0, 0.46, 0.20]),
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
                let is_active = slot == 2;

                if palette.high_contrast {
                    if (is_active || (is_non_empty && (is_pressed || is_hovered)))
                        && !(is_active && is_non_empty)
                    {
                        // Active row uses the pill drawn above; hovered non-active rows get a highlight fill.
                    }
                    if !is_active && is_non_empty && (is_pressed || is_hovered) {
                        let row_rr = D2D1_ROUNDED_RECT {
                            rect: flyout_lyric_row_rect(p.width_dip, slot),
                            radiusX: 5.0,
                            radiusY: 5.0,
                        };
                        if let Ok(rb) = solid_brush(rt, palette.highlight()) {
                            rt.FillRoundedRectangle(&row_rr, &rb);
                        }
                    }
                } else if slot != 2 && is_non_empty && (is_pressed || is_hovered) {
                    let row_rr = D2D1_ROUNDED_RECT {
                        rect: flyout_lyric_row_rect(p.width_dip, slot),
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    let row_alpha = if is_pressed {
                        if p.is_light {
                            0.09
                        } else {
                            0.07
                        }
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

                let text_color = if palette.high_contrast {
                    if is_active || (is_non_empty && (is_pressed || is_hovered)) {
                        palette.highlight_text()
                    } else {
                        palette.text(1.0)
                    }
                } else {
                    Rgba(ink, ink, ink, text_alpha)
                };

                draw_simple_text(
                    rt,
                    text,
                    fmts[slot],
                    text_color,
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
    fallback_color: Rgba,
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
                interpolationMode:
                    windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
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
            draw_simple_text(rt, "\u{E8D6}", fallback_fmt, fallback_color, rect);
        }

        if let Ok(bd) = solid_brush(rt, border_color) {
            rt.DrawRoundedRectangle(&rrect, &bd, 1.0, None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_icon_button(
    rt: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    glyph: &str,
    fmt: &IDWriteTextFormat,
    hovered: bool,
    pressed: bool,
    primary: bool,
    enabled: bool,
    active: bool,
    ink: f32,
    palette: &UiPalette,
) {
    unsafe {
        let rrect = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        if palette.high_contrast {
            if !enabled {
                draw_simple_text(rt, glyph, fmt, palette.border(1.0), rect);
                return;
            }
            let highlighted = active || pressed || hovered;
            if highlighted {
                if let Ok(bg) = solid_brush(rt, palette.highlight()) {
                    rt.FillRoundedRectangle(&rrect, &bg);
                }
            }
            if primary {
                if let Ok(bd) = solid_brush(rt, palette.highlight()) {
                    rt.DrawRoundedRectangle(&rrect, &bd, 1.0, None);
                }
            }
            let glyph_color = if highlighted {
                palette.highlight_text()
            } else {
                palette.text(1.0)
            };
            draw_simple_text(rt, glyph, fmt, glyph_color, rect);
            return;
        }
        if !enabled {
            draw_simple_text(rt, glyph, fmt, palette.text(0.28), rect);
            return;
        }
        if active {
            let bg_alpha = if pressed {
                0.12
            } else if hovered {
                0.24
            } else {
                0.18
            };
            if let Ok(bg) = solid_brush(rt, palette.accent(bg_alpha)) {
                rt.FillRoundedRectangle(&rrect, &bg);
            }
            draw_simple_text(rt, glyph, fmt, palette.accent(1.0), rect);
            return;
        }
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
    reduced_motion: bool,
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

        if reduced_motion || text_w <= viewport_w {
            rt.PushAxisAlignedClip(
                &clip_rect,
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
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
            maskAntialiasMode:
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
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
            rt.DrawText(
                &wide,
                fmt,
                &rect,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

pub(crate) fn solid_brush(
    rt: &ID2D1RenderTarget,
    c: Rgba,
) -> windows::core::Result<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&c.to_d2d(), None) }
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

        let first_lyric = flyout_lyric_row_rect(w, 0);
        assert!(first_lyric.top > mute.bottom);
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
}
