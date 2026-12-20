// Pure-Rust 4x4 supersampled SDF renderer for the original Fluent 2 "Sonic Glass" icon.
// Shared between `build.rs` (multi-size embedded .exe resource) and runtime (`src/icon.rs`).

#[allow(dead_code)]
fn clamp01(v: f32) -> f32 {
    if v < 0.0 {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

#[allow(dead_code)]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[allow(dead_code)]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = clamp01((x - edge0) / (edge1 - edge0));
    t * t * (3.0 - 2.0 * t)
}

#[allow(dead_code)]
fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hw + r;
    let qy = (py - cy).abs() - hh + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[allow(dead_code)]
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-6);
    let h = clamp01((pax * bax + pay * bay) / denom);
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

/// Signed distance to a rounded triangle (right-pointing play prism).
#[allow(dead_code)]
fn sd_rounded_triangle(
    px: f32,
    py: f32,
    v0: (f32, f32),
    v1: (f32, f32),
    v2: (f32, f32),
    radius: f32,
) -> f32 {
    let d0 = sd_segment(px, py, v0.0, v0.1, v1.0, v1.1);
    let d1 = sd_segment(px, py, v1.0, v1.1, v2.0, v2.1);
    let d2 = sd_segment(px, py, v2.0, v2.1, v0.0, v0.1);
    let dist = d0.min(d1).min(d2);

    // Cross product winding signs to determine inside/outside
    let cross = |ax: f32, ay: f32, bx: f32, by: f32| -> f32 {
        (bx - ax) * (py - ay) - (by - ay) * (px - ax)
    };
    let c0 = cross(v0.0, v0.1, v1.0, v1.1);
    let c1 = cross(v1.0, v1.1, v2.0, v2.1);
    let c2 = cross(v2.0, v2.1, v0.0, v0.1);
    let all_neg = c0 <= 0.0 && c1 <= 0.0 && c2 <= 0.0;
    let all_pos = c0 >= 0.0 && c1 >= 0.0 && c2 >= 0.0;
    let inside = all_neg || all_pos;
    if inside {
        -dist - radius
    } else {
        dist - radius
    }
}

#[allow(dead_code)]
fn blend_over(dst: &mut [f32; 4], src_r: f32, src_g: f32, src_b: f32, src_a: f32) {
    let sa = clamp01(src_a);
    let out_a = sa + dst[3] * (1.0 - sa);
    if out_a <= 1e-6 {
        *dst = [0.0; 4];
        return;
    }
    dst[0] = (src_r * sa + dst[0] * dst[3] * (1.0 - sa)) / out_a;
    dst[1] = (src_g * sa + dst[1] * dst[3] * (1.0 - sa)) / out_a;
    dst[2] = (src_b * sa + dst[2] * dst[3] * (1.0 - sa)) / out_a;
    dst[3] = out_a;
}

/// Evaluates the Fluent 2 "Sonic Glass" icon at normalized coordinates (u, v) in [0, 1].
#[allow(dead_code)]
fn sample_icon(u: f32, v: f32, px_aa: f32) -> [f32; 4] {
    let mut col = [0.0_f32; 4];

    // 1. Tight crisp bottom drop shadow below the squircle (no fuzzy side/top halo)
    let d_shadow = sd_rounded_box(u, v - 0.018, 0.5, 0.492, 0.445, 0.445, 0.228);
    let sh_a = (1.0 - smoothstep(-0.004, 0.032, d_shadow)) * 0.22 * smoothstep(0.35, 0.85, v);
    if sh_a > 0.001 {
        blend_over(&mut col, 0.06, 0.01, 0.04, sh_a);
    }

    // 2. Base squircle with rich Rose-Magenta -> Coral-Pink -> Sunset-Orange Fluent 2 gradient
    let d_sq = sd_rounded_box(u, v, 0.5, 0.492, 0.455, 0.455, 0.235);
    let sq_a = 1.0 - smoothstep(-px_aa, px_aa, d_sq);
    if sq_a <= 0.001 {
        return col;
    }

    // Diagonal gradient parameter
    let t = clamp01((u * 0.58 + v * 0.62) - 0.10);
    // Fluent 2 Sunset: Rose-Magenta (#E02A7B) -> Coral-Pink (#FF4E6A) -> Warm Orange (#FF9626)
    let (mut br, mut bg, mut bb) = if t < 0.50 {
        let k = t / 0.50;
        (
            lerp(0.878, 1.000, k),
            lerp(0.165, 0.306, k),
            lerp(0.482, 0.416, k),
        )
    } else {
        let k = (t - 0.50) / 0.50;
        (
            lerp(1.000, 1.000, k),
            lerp(0.306, 0.588, k),
            lerp(0.416, 0.149, k),
        )
    };

    // Soft top-left warm peach-rose luminous sheen (Fluent light source)
    let dx_s = u - 0.26;
    let dy_s = v - 0.18;
    let sheen = (1.0 - clamp01((dx_s * dx_s + dy_s * dy_s).sqrt() / 0.62)).powi(2) * 0.32;
    br = lerp(br, 1.00, sheen);
    bg = lerp(bg, 0.85, sheen);
    bb = lerp(bb, 0.90, sheen);

    // Subtle bottom-right berry-plum ambient depth
    let dx_d = u - 0.82;
    let dy_d = v - 0.86;
    let depth = (1.0 - clamp01((dx_d * dx_d + dy_d * dy_d).sqrt() / 0.54)).powi(2) * 0.16;
    br = lerp(br, 0.26, depth * 0.45);
    bg = lerp(bg, 0.03, depth * 0.55);
    bb = lerp(bb, 0.12, depth * 0.40);

    // Crisp 1px specular inner glass rim along squircle edge
    let rim_mask = 1.0 - smoothstep(0.0, 0.011, (d_sq + 0.007).abs());
    let rim_light = clamp01(1.18 - (u + v) * 0.72);
    let rim_a = rim_mask * (0.16 + rim_light * 0.42);
    br = lerp(br, 1.0, rim_a);
    bg = lerp(bg, 1.0, rim_a);
    bb = lerp(bb, 1.0, rim_a);

    blend_over(&mut col, br, bg, bb, sq_a);

    // Clip all interior layers to the squircle
    let mut inner = [0.0_f32; 4];

    // 3. Crisp horizontal taskbar dock pill anchored near bottom of squircle
    let d_dock = sd_rounded_box(u, v, 0.50, 0.812, 0.210, 0.024, 0.024);
    let dock_a = (1.0 - smoothstep(-px_aa, px_aa, d_dock)) * 0.42;
    if dock_a > 0.001 {
        blend_over(&mut inner, 1.0, 0.95, 0.96, dock_a);
    }

    // 4. Three sculpted vertical equalizer / sound-wave bars (left-center)
    let bars: [(f32, f32, f32); 3] = [
        (0.268, 0.468, 0.118), // left short bar
        (0.386, 0.452, 0.208), // middle tall bar
        (0.504, 0.472, 0.146), // right medium bar
    ];
    let bar_hw = 0.042;

    // Tight crisp shadows for the 3 bars
    for (bx, by, bhh) in bars {
        let d_bsh = sd_rounded_box(u - 0.008, v - 0.018, bx, by, bar_hw, bhh, bar_hw);
        let bsh_a = (1.0 - smoothstep(-0.004, 0.024, d_bsh)) * 0.24;
        if bsh_a > 0.001 {
            blend_over(&mut inner, 0.24, 0.03, 0.10, bsh_a);
        }
    }
    // Crisp luminous pearl-white -> warm blush-ivory bars
    for (i, (bx, by, bhh)) in bars.iter().enumerate() {
        let d_b = sd_rounded_box(u, v, *bx, *by, bar_hw, *bhh, bar_hw);
        let ba = 1.0 - smoothstep(-px_aa, px_aa, d_b);
        if ba > 0.001 {
            let vy = clamp01((v - (by - bhh)) / (bhh * 2.0));
            let tint = i as f32 * 0.05;
            let cr = 1.0;
            let cg = lerp(1.0, 0.92 - tint * 0.3, vy * 0.55);
            let cb = lerp(1.0, 0.90 - tint * 0.2, vy * 0.60);
            blend_over(&mut inner, cr, cg, cb, ba * 0.99);
        }
    }

    // 5. Overlapping frosted-glass Play prism (right-center foreground)
    let tri_v0 = (0.534, 0.326);
    let tri_v1 = (0.534, 0.606);
    let tri_v2 = (0.764, 0.466);
    let tri_r = 0.028;

    // Tight crisp depth shadow cast by Play prism onto the equalizer bars behind it
    let d_tri_sh = sd_rounded_triangle(
        u - 0.012,
        v - 0.020,
        tri_v0,
        tri_v1,
        tri_v2,
        tri_r,
    );
    let tri_sh_a = (1.0 - smoothstep(-0.005, 0.028, d_tri_sh)) * 0.30;
    if tri_sh_a > 0.001 {
        blend_over(&mut inner, 0.24, 0.03, 0.10, tri_sh_a);
    }

    // Crisp translucent pearl-white -> warm blush Play prism with sharp edge glint
    let d_tri = sd_rounded_triangle(u, v, tri_v0, tri_v1, tri_v2, tri_r);
    let tri_a = 1.0 - smoothstep(-px_aa, px_aa, d_tri);
    if tri_a > 0.001 {
        let g = clamp01((u - 0.50) * 1.9 + (v - 0.30) * 1.5);
        let tr = 1.0;
        let tg = lerp(1.0, 0.92, g);
        let tb = lerp(1.0, 0.87, g);
        // Sharp top-left edge specular highlight on the glass triangle
        let edge_hi = (1.0 - smoothstep(0.0, 0.009, (d_tri + 0.005).abs()))
            * clamp01(1.15 - (v - 0.28) * 2.4);
        let fr = lerp(tr, 1.0, edge_hi * 0.80);
        let fg = lerp(tg, 1.0, edge_hi * 0.80);
        let fb = lerp(tb, 1.0, edge_hi * 0.80);
        blend_over(&mut inner, fr, fg, fb, tri_a * 0.94);
    }

    // Composite interior clipped cleanly inside the squircle
    if inner[3] > 0.001 {
        blend_over(&mut col, inner[0], inner[1], inner[2], inner[3] * sq_a);
    }

    col
}

/// Renders the icon top-down as 32-bit BGRA bytes (straight or premultiplied alpha).
#[allow(dead_code)]
pub fn render_icon_bgra(size: usize, premultiplied: bool) -> Vec<u8> {
    let ss = 4usize; // 4x4 supersampling for crisp sub-pixel edges
    let inv_s = 1.0 / size as f32;
    let inv_ss = 1.0 / ss as f32;
    let px_aa = inv_s * 0.60;
    let mut out = vec![0u8; size * size * 4];

    for y in 0..size {
        for x in 0..size {
            let mut acc_r = 0.0_f32;
            let mut acc_g = 0.0_f32;
            let mut acc_b = 0.0_f32;
            let mut acc_a = 0.0_f32;
            for sy in 0..ss {
                let v = (y as f32 + (sy as f32 + 0.5) * inv_ss) * inv_s;
                for sx in 0..ss {
                    let u = (x as f32 + (sx as f32 + 0.5) * inv_ss) * inv_s;
                    let c = sample_icon(u, v, px_aa);
                    acc_r += c[0] * c[3];
                    acc_g += c[1] * c[3];
                    acc_b += c[2] * c[3];
                    acc_a += c[3];
                }
            }
            let n = (ss * ss) as f32;
            let a = clamp01(acc_a / n);
            let (r, g, b) = if a > 1e-5 {
                if premultiplied {
                    (clamp01(acc_r / n), clamp01(acc_g / n), clamp01(acc_b / n))
                } else {
                    (
                        clamp01((acc_r / n) / a),
                        clamp01((acc_g / n) / a),
                        clamp01((acc_b / n) / a),
                    )
                }
            } else {
                (0.0, 0.0, 0.0)
            };

            let idx = (y * size + x) * 4;
            out[idx] = (b * 255.0).round() as u8;
            out[idx + 1] = (g * 255.0).round() as u8;
            out[idx + 2] = (r * 255.0).round() as u8;
            out[idx + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

/// Builds a bottom-up 32bpp DIB + 1bpp AND mask ready for Windows RT_ICON or CreateIconFromResourceEx.
#[allow(dead_code)]
pub fn build_icon_dib(size: usize) -> Vec<u8> {
    const HEADER: usize = 40;
    let color_bytes = size * size * 4;
    let mask_stride = ((size + 31) / 32) * 4;
    let mask_bytes = mask_stride * size;
    let bgra = render_icon_bgra(size, false);

    let mut dib = vec![0u8; HEADER + color_bytes + mask_bytes];
    dib[0..4].copy_from_slice(&(HEADER as u32).to_le_bytes());
    dib[4..8].copy_from_slice(&(size as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&((size * 2) as i32).to_le_bytes()); // color + mask height
    dib[12..14].copy_from_slice(&(1u16).to_le_bytes()); // biPlanes
    dib[14..16].copy_from_slice(&(32u16).to_le_bytes()); // biBitCount
    dib[20..24].copy_from_slice(&((color_bytes + mask_bytes) as u32).to_le_bytes());

    for y in 0..size {
        let dst_row = (size - 1) - y;
        for x in 0..size {
            let src_idx = (y * size + x) * 4;
            let dst_idx = HEADER + (dst_row * size + x) * 4;
            let a = bgra[src_idx + 3];
            dib[dst_idx] = bgra[src_idx];
            dib[dst_idx + 1] = bgra[src_idx + 1];
            dib[dst_idx + 2] = bgra[src_idx + 2];
            dib[dst_idx + 3] = a;
            if a <= 2 {
                let mask_idx = HEADER + color_bytes + dst_row * mask_stride + (x / 8);
                dib[mask_idx] |= 0x80 >> (x % 8);
            }
        }
    }
    dib
}
