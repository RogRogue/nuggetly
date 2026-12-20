// Embedded 128x128 straight-alpha BGRA master for the Ruby Velvet Headphone Nugget icon.
// Shared between `build.rs` (multi-size embedded .exe resource) and runtime (`src/icon.rs`).

#[allow(dead_code)]
const ICON_MASTER_SIZE: usize = 128;

#[allow(dead_code)]
const ICON_MASTER_128_BGRA: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon_128.bgra"));

/// Renders the app icon into a top-down `size x size` BGRA buffer using
/// premultiplied area-averaging downscale so transparent borders never bleed.
/// When `premul` is true, RGB channels are premultiplied by alpha (Direct2D format).
#[allow(dead_code)]
pub fn render_icon_bgra(size: usize, premul: bool) -> Vec<u8> {
    let mut out = vec![0u8; size * size * 4];
    if size == 0 {
        return out;
    }

    if size == ICON_MASTER_SIZE {
        for i in 0..(size * size) {
            let b = ICON_MASTER_128_BGRA[i * 4];
            let g = ICON_MASTER_128_BGRA[i * 4 + 1];
            let r = ICON_MASTER_128_BGRA[i * 4 + 2];
            let a = ICON_MASTER_128_BGRA[i * 4 + 3];
            if premul {
                let af = a as f32 / 255.0;
                out[i * 4] = (b as f32 * af).round() as u8;
                out[i * 4 + 1] = (g as f32 * af).round() as u8;
                out[i * 4 + 2] = (r as f32 * af).round() as u8;
                out[i * 4 + 3] = a;
            } else {
                out[i * 4] = b;
                out[i * 4 + 1] = g;
                out[i * 4 + 2] = r;
                out[i * 4 + 3] = a;
            }
        }
        return out;
    }

    let scale = ICON_MASTER_SIZE as f32 / size as f32;
    for y in 0..size {
        let sy0 = y as f32 * scale;
        let sy1 = ((y + 1) as f32 * scale).min(ICON_MASTER_SIZE as f32);
        let iy0 = sy0.floor() as usize;
        let iy1 = sy1.ceil().min(ICON_MASTER_SIZE as f32) as usize;

        for x in 0..size {
            let sx0 = x as f32 * scale;
            let sx1 = ((x + 1) as f32 * scale).min(ICON_MASTER_SIZE as f32);
            let ix0 = sx0.floor() as usize;
            let ix1 = sx1.ceil().min(ICON_MASTER_SIZE as f32) as usize;

            let mut acc_b = 0.0_f32;
            let mut acc_g = 0.0_f32;
            let mut acc_r = 0.0_f32;
            let mut acc_a = 0.0_f32;
            let mut w_sum = 0.0_f32;

            for sy in iy0..iy1 {
                let wy = (sy1.min((sy + 1) as f32) - sy0.max(sy as f32)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                for sx in ix0..ix1 {
                    let wx = (sx1.min((sx + 1) as f32) - sx0.max(sx as f32)).max(0.0);
                    let w = wx * wy;
                    if w <= 0.0 {
                        continue;
                    }
                    let idx = (sy * ICON_MASTER_SIZE + sx) * 4;
                    let a = ICON_MASTER_128_BGRA[idx + 3] as f32 / 255.0;
                    acc_b += (ICON_MASTER_128_BGRA[idx] as f32 / 255.0) * a * w;
                    acc_g += (ICON_MASTER_128_BGRA[idx + 1] as f32 / 255.0) * a * w;
                    acc_r += (ICON_MASTER_128_BGRA[idx + 2] as f32 / 255.0) * a * w;
                    acc_a += a * w;
                    w_sum += w;
                }
            }

            let oi = (y * size + x) * 4;
            if w_sum <= 1e-6 || acc_a <= 1e-6 {
                continue;
            }
            let out_a = (acc_a / w_sum).clamp(0.0, 1.0);
            let (ob, og, or) = if premul {
                (acc_b / w_sum, acc_g / w_sum, acc_r / w_sum)
            } else {
                (acc_b / acc_a, acc_g / acc_a, acc_r / acc_a)
            };
            out[oi] = (ob.clamp(0.0, 1.0) * 255.0).round() as u8;
            out[oi + 1] = (og.clamp(0.0, 1.0) * 255.0).round() as u8;
            out[oi + 2] = (or.clamp(0.0, 1.0) * 255.0).round() as u8;
            out[oi + 3] = (out_a * 255.0).round() as u8;
        }
    }

    out
}

/// Builds a Windows ICONIMAGE DIB payload (`BITMAPINFOHEADER` + bottom-up 32bpp BGRA + 1bpp AND mask).
#[allow(dead_code)]
pub fn build_icon_dib(size: usize) -> Vec<u8> {
    let px = render_icon_bgra(size, false);
    let mask_stride = ((size + 31) / 32) * 4;
    let xor_size = size * size * 4;
    let and_size = mask_stride * size;
    let mut dib = Vec::with_capacity(40 + xor_size + and_size);

    // BITMAPINFOHEADER (40 bytes)
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(size as i32).to_le_bytes());
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // doubled height for XOR + AND
    dib.extend_from_slice(&1u16.to_le_bytes()); // planes
    dib.extend_from_slice(&32u16.to_le_bytes()); // bit count
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&(xor_size as u32).to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    // Bottom-up 32bpp BGRA XOR bitmap
    for y in (0..size).rev() {
        let start = y * size * 4;
        dib.extend_from_slice(&px[start..start + size * 4]);
    }

    // Bottom-up 1bpp AND mask (1 = transparent when alpha == 0)
    for y in (0..size).rev() {
        let mut row = vec![0u8; mask_stride];
        for x in 0..size {
            let a = px[(y * size + x) * 4 + 3];
            if a == 0 {
                row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        dib.extend_from_slice(&row);
    }

    dib
}
