use super::{LayeredSurface, RenderContext, Rgba, UiPalette};
use crate::state::to_wide_null;
use std::time::Instant;
use windows::core::{Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1LinearGradientBrush, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};

struct CachedMarqueeLayout {
    primary: String,
    secondary: String,
    fmt_ptr: usize,
    rt_ptr: usize,
    line_h_bits: u32,
    sec_color_bits: [u32; 4],
    layout: IDWriteTextLayout,
    text_w: f32,
}

pub struct MarqueeState {
    pub signature: String,
    pub start: Instant,
    pub timed_duration_ms: Option<i64>,
    cached_layout: Option<CachedMarqueeLayout>,
}

impl Default for MarqueeState {
    fn default() -> Self {
        Self {
            signature: String::new(),
            start: Instant::now(),
            timed_duration_ms: None,
            cached_layout: None,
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
            self.cached_layout = None;
        }
    }
}

pub(super) fn draw_rounded_cover(
    ctx: &RenderContext,
    surface: &LayeredSurface,
    rect: D2D_RECT_F,
    radius: f32,
    fallback_fmt: &IDWriteTextFormat,
    bg_color: Rgba,
    border_color: Rgba,
    fallback_color: Rgba,
) {
    let _ = ctx;
    let rt = &surface.rt;
    unsafe {
        let rrect = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        if let Some((bmp, bbrush)) = surface.cover_brush() {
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
            bbrush.SetTransform(&transform);
            rt.FillRoundedRectangle(&rrect, bbrush);
        } else {
            rt.FillRoundedRectangle(&rrect, surface.brush(bg_color));
            draw_simple_text(surface, "\u{E8D6}", fallback_fmt, fallback_color, rect);
        }

        rt.DrawRoundedRectangle(&rrect, surface.brush(border_color), 1.0, None);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_icon_button(
    surface: &LayeredSurface,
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
    let rt = &surface.rt;
    unsafe {
        let rrect = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        if palette.high_contrast {
            if !enabled {
                draw_simple_text(surface, glyph, fmt, palette.border(1.0), rect);
                return;
            }
            let highlighted = active || pressed || hovered;
            if highlighted {
                rt.FillRoundedRectangle(&rrect, surface.brush(palette.highlight()));
            }
            if primary {
                rt.DrawRoundedRectangle(&rrect, surface.brush(palette.highlight()), 1.0, None);
            }
            let glyph_color = if highlighted {
                palette.highlight_text()
            } else {
                palette.text(1.0)
            };
            draw_simple_text(surface, glyph, fmt, glyph_color, rect);
            return;
        }
        if !enabled {
            draw_simple_text(surface, glyph, fmt, palette.text(0.28), rect);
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
            rt.FillRoundedRectangle(&rrect, surface.brush(palette.accent(bg_alpha)));
            draw_simple_text(surface, glyph, fmt, palette.accent(1.0), rect);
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
            rt.FillRoundedRectangle(&rrect, surface.brush(Rgba(ink, ink, ink, bg_alpha)));
        }
        if primary {
            rt.DrawRoundedRectangle(&rrect, surface.brush(Rgba(ink, ink, ink, 0.10)), 1.0, None);
        }

        draw_simple_text(surface, glyph, fmt, Rgba(ink, ink, ink, 0.95), rect);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_marquee_line(
    ctx: &RenderContext,
    surface: &LayeredSurface,
    primary: &str,
    secondary: &str,
    fmt: &IDWriteTextFormat,
    primary_color: Rgba,
    secondary_color: Rgba,
    x: f32,
    y: f32,
    viewport_w: f32,
    line_h: f32,
    state: &mut MarqueeState,
    _alpha_hint: f32,
    reduced_motion: bool,
) -> bool {
    if primary.is_empty() && secondary.is_empty() {
        return false;
    }

    let rt = &surface.rt;
    let fmt_ptr = fmt.as_raw() as usize;
    let rt_ptr = rt.as_raw() as usize;
    let line_h_bits = line_h.to_bits();
    let sec_color_bits = if secondary.is_empty() {
        [0; 4]
    } else {
        [
            secondary_color.0.to_bits(),
            secondary_color.1.to_bits(),
            secondary_color.2.to_bits(),
            secondary_color.3.to_bits(),
        ]
    };

    let cache_hit = state.cached_layout.as_ref().is_some_and(|c| {
        c.primary == primary
            && c.secondary == secondary
            && c.fmt_ptr == fmt_ptr
            && c.rt_ptr == rt_ptr
            && c.line_h_bits == line_h_bits
            && c.sec_color_bits == sec_color_bits
    });

    if !cache_hit {
        let combined = if secondary.is_empty() {
            primary.to_string()
        } else {
            format!("{primary}{secondary}")
        };
        let wide: Vec<u16> = combined.encode_utf16().collect();
        let primary_u16_len = primary.encode_utf16().count() as u32;
        let secondary_u16_len = secondary.encode_utf16().count() as u32;

        unsafe {
            let Ok(layout): windows::core::Result<IDWriteTextLayout> =
                ctx.dwrite_factory
                    .CreateTextLayout(&wide, fmt, 4096.0, line_h)
            else {
                return false;
            };
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if secondary_u16_len > 0 {
                let sec_range = DWRITE_TEXT_RANGE {
                    startPosition: primary_u16_len,
                    length: secondary_u16_len,
                };
                let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_NORMAL, sec_range);
                // Keep a dedicated brush on the layout so mutating `surface.solid_brush`
                // never clobbers the secondary run's drawing effect.
                if let Ok(sec_brush) = rt.CreateSolidColorBrush(&secondary_color.to_d2d(), None) {
                    let _ = layout.SetDrawingEffect(&sec_brush, sec_range);
                }
            }
            let mut metrics = std::mem::zeroed();
            if layout.GetMetrics(&mut metrics).is_err() {
                return false;
            }
            let text_w = metrics.widthIncludingTrailingWhitespace.ceil();
            state.cached_layout = Some(CachedMarqueeLayout {
                primary: primary.to_string(),
                secondary: secondary.to_string(),
                fmt_ptr,
                rt_ptr,
                line_h_bits,
                sec_color_bits,
                layout,
                text_w,
            });
        }
    }

    let Some(cached) = state.cached_layout.as_ref() else {
        return false;
    };
    let layout = &cached.layout;
    let text_w = cached.text_w;

    unsafe {
        let prim_brush = surface.brush(primary_color);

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
                layout,
                prim_brush,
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
            layout,
            prim_brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        if state.timed_duration_ms.is_none() {
            rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: x + offset_x + text_w + 36.0,
                    y,
                },
                layout,
                prim_brush,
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
    surface: &LayeredSurface,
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
        surface.rt.DrawText(
            &wide,
            fmt,
            &rect,
            surface.brush(color),
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

pub(super) fn make_text_format(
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

pub(super) fn set_ellipsis(dw: &IDWriteFactory, fmt: &IDWriteTextFormat) {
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

