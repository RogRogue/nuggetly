use super::primitives::{
    draw_icon_button, draw_marquee_line, draw_rounded_cover, draw_simple_text, solid_brush,
};
use super::{LayeredSurface, MarqueeState, RenderContext, Rgba, SystemColors, UiPalette};
use windows::core::Interface;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Geometry, ID2D1RenderTarget, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_ROUNDED_RECT,
};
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

