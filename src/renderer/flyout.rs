use super::primitives::{
    draw_icon_button, draw_marquee_line, draw_rounded_cover, draw_simple_text, solid_brush,
};
use super::{LayeredSurface, MarqueeState, RenderContext, Rgba, SystemColors, UiPalette};
use crate::state::{format_time_ms, RepeatMode};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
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
    pub volume_percent: u32,
    pub volume_muted: bool,
    pub volume_pill_t: f32,
    pub dragging_volume: Option<f32>,
    pub hover_volume: bool,
    pub hover_mute: bool,
    pub press_mute: bool,
    pub hover_copy: bool,
    pub press_copy: bool,
    pub copied_feedback: bool,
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

pub fn flyout_copy_rect(width_dip: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: width_dip - 36.0,
        top: 14.0,
        right: width_dip - 12.0,
        bottom: 38.0,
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

pub fn flyout_volume_pill_rect(width_dip: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: 208.0,
        top: 136.0,
        right: width_dip - 10.0,
        bottom: 164.0,
    }
}

pub fn flyout_volume_hit_rect(width_dip: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: 248.0,
        top: 138.0,
        right: width_dip - 42.0,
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
        let title_width = (p.width_dip - 42.0 - info_left).max(40.0);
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
            title_width,
            20.0,
            p.title_marquee,
            1.0,
            p.reduced_motion,
        );

        // Quick copy track info button in top-right corner
        draw_icon_button(
            rt,
            flyout_copy_rect(p.width_dip),
            6.0,
            if p.copied_feedback {
                "\u{E73E}"
            } else {
                "\u{E8C8}"
            },
            &ctx.fmt_fl_icon_sm,
            p.hover_copy,
            p.press_copy,
            false,
            true,
            p.copied_feedback,
            ink,
            &palette,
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
        let pill_t = p.volume_pill_t.clamp(0.0, 1.0);
        if pill_t < 0.25 {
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
        }

        // Compact speaker icon at rest; smoothly expands into an inline frosted volume pill
        // on hover, slider drag, or mouse-wheel scroll (zero extra vertical height).
        let vol_ratio = match p.dragging_volume {
            Some(r) => r.clamp(0.0, 1.0),
            None => {
                if p.volume_muted {
                    0.0
                } else {
                    (p.volume_percent.min(100) as f32) / 100.0
                }
            }
        };
        let display_vol_pct = if let Some(r) = p.dragging_volume {
            (r.clamp(0.0, 1.0) * 100.0).round() as u32
        } else if p.volume_muted {
            0
        } else {
            p.volume_percent.min(100)
        };
        let speaker_glyph = if (p.volume_muted && p.dragging_volume.is_none()) || display_vol_pct == 0 {
            "\u{E74F}"
        } else if display_vol_pct <= 33 {
            "\u{E993}"
        } else if display_vol_pct <= 66 {
            "\u{E994}"
        } else {
            "\u{E767}"
        };

        if pill_t > 0.01 {
            let full_pill = flyout_volume_pill_rect(p.width_dip);
            let collapsed_left = flyout_mute_rect().left - 2.0;
            let cur_left = collapsed_left + (full_pill.left - collapsed_left) * pill_t;
            let pill_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cur_left,
                    top: full_pill.top,
                    right: full_pill.right,
                    bottom: full_pill.bottom,
                },
                radiusX: 14.0,
                radiusY: 14.0,
            };
            let pill_bg = if palette.high_contrast {
                palette.opaque_bg()
            } else if p.is_light {
                Rgba(0.97, 0.97, 0.99, 0.94 * pill_t)
            } else {
                Rgba(0.14, 0.14, 0.17, 0.94 * pill_t)
            };
            if let Ok(pb) = solid_brush(rt, pill_bg) {
                rt.FillRoundedRectangle(&pill_rr, &pb);
            }
            let pill_border = if palette.high_contrast {
                palette.border(1.0)
            } else if p.is_light {
                Rgba(0.0, 0.0, 0.0, 0.10 * pill_t)
            } else {
                Rgba(1.0, 1.0, 1.0, 0.12 * pill_t)
            };
            if let Ok(bd) = solid_brush(rt, pill_border) {
                rt.DrawRoundedRectangle(&pill_rr, &bd, 1.0, None);
            }

            if pill_t > 0.45 {
                let content_alpha = ((pill_t - 0.45) / 0.55).clamp(0.0, 1.0);
                let vol_hit = flyout_volume_hit_rect(p.width_dip);
                let vol_active = p.hover_volume || p.dragging_volume.is_some();
                let vol_bar_h = if vol_active { 4.0 } else { 2.5 };
                let vol_bar_top = 150.0 - vol_bar_h * 0.5;
                let vol_track = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: vol_hit.left,
                        top: vol_bar_top,
                        right: vol_hit.right,
                        bottom: vol_bar_top + vol_bar_h,
                    },
                    radiusX: vol_bar_h * 0.5,
                    radiusY: vol_bar_h * 0.5,
                };
                let vol_track_col = if palette.high_contrast {
                    palette.border(1.0)
                } else {
                    Rgba(
                        ink,
                        ink,
                        ink,
                        (if p.is_light { 0.15 } else { 0.18 }) * content_alpha,
                    )
                };
                if let Ok(tb) = solid_brush(rt, vol_track_col) {
                    rt.FillRoundedRectangle(&vol_track, &tb);
                }

                let vol_fill_w = (vol_hit.right - vol_hit.left) * vol_ratio;
                let vol_fill_col = if palette.high_contrast {
                    palette.highlight()
                } else if p.volume_muted && p.dragging_volume.is_none() {
                    Rgba(ink, ink, ink, 0.35 * content_alpha)
                } else {
                    palette.accent((if vol_active { 1.0 } else { 0.90 }) * content_alpha)
                };
                if vol_fill_w > 0.5 {
                    let fill_rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: vol_hit.left,
                            top: vol_bar_top,
                            right: vol_hit.left + vol_fill_w,
                            bottom: vol_bar_top + vol_bar_h,
                        },
                        radiusX: vol_bar_h * 0.5,
                        radiusY: vol_bar_h * 0.5,
                    };
                    if let Ok(fb) = solid_brush(rt, vol_fill_col) {
                        rt.FillRoundedRectangle(&fill_rr, &fb);
                    }
                }

                let cx = vol_hit.left + vol_fill_w;
                if vol_active && !palette.high_contrast {
                    let halo = D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: 150.0 },
                        radiusX: 7.5,
                        radiusY: 7.5,
                    };
                    let (hr, hg, hb) = palette.accent.unwrap_or((ink, ink, ink));
                    if let Ok(hb_brush) = solid_brush(rt, Rgba(hr, hg, hb, 0.24 * content_alpha)) {
                        rt.FillEllipse(&halo, &hb_brush);
                    }
                }
                let thumb_r = if vol_active { 4.5 } else { 3.5 };
                let thumb = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: 150.0 },
                    radiusX: thumb_r,
                    radiusY: thumb_r,
                };
                if let Ok(fb) = solid_brush(rt, vol_fill_col) {
                    rt.FillEllipse(&thumb, &fb);
                }

                let vol_pct_text = format!("{display_vol_pct}%");
                let text_alpha = (if vol_active {
                    0.90
                } else if p.volume_muted {
                    0.45
                } else {
                    0.72
                }) * content_alpha;
                draw_simple_text(
                    rt,
                    &vol_pct_text,
                    &ctx.fmt_fl_time_r,
                    palette.text(text_alpha),
                    D2D_RECT_F {
                        left: full_pill.left + 4.0,
                        top: 142.0,
                        right: vol_hit.left - 6.0,
                        bottom: 158.0,
                    },
                );
            }
        }

        draw_icon_button(
            rt,
            flyout_mute_rect(),
            12.0,
            speaker_glyph,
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
