pub mod art {
    include!("icon_art.rs");
}

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1RenderTarget, D2D1_BITMAP_PROPERTIES,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, LoadIconW, HICON, IDI_APPLICATION, LR_DEFAULTCOLOR,
};

pub fn create_app_hicon(size: usize) -> (HICON, bool) {
    let dib = art::build_icon_dib(size);
    unsafe {
        if let Ok(hicon) = CreateIconFromResourceEx(
            &dib,
            true,
            0x00030000,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        ) {
            if !hicon.is_invalid() {
                return (hicon, true);
            }
        }
        let fallback = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        (fallback, false)
    }
}

pub fn create_d2d_bgra_bitmap(
    rt: &ID2D1RenderTarget,
    size: u32,
    straight_bgra: &[u8],
) -> Option<ID2D1Bitmap> {
    let s = size as usize;
    if s == 0 || straight_bgra.len() < s * s * 4 {
        return None;
    }
    let mut premul = vec![0u8; s * s * 4];
    for i in 0..(s * s) {
        let a = straight_bgra[i * 4 + 3];
        let af = a as f32 / 255.0;
        premul[i * 4] = (straight_bgra[i * 4] as f32 * af).round() as u8;
        premul[i * 4 + 1] = (straight_bgra[i * 4 + 1] as f32 * af).round() as u8;
        premul[i * 4 + 2] = (straight_bgra[i * 4 + 2] as f32 * af).round() as u8;
        premul[i * 4 + 3] = a;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    unsafe {
        rt.CreateBitmap(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: size,
                height: size,
            },
            Some(premul.as_ptr() as *const _),
            (s * 4) as u32,
            &props,
        )
        .ok()
    }
}

pub fn create_d2d_app_icon(rt: &ID2D1RenderTarget, size_px: u32) -> Option<ID2D1Bitmap> {
    let s = size_px.max(16) as usize;
    let pixels = art::render_icon_bgra(s, true);
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    unsafe {
        rt.CreateBitmap(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: s as u32,
                height: s as u32,
            },
            Some(pixels.as_ptr() as *const _),
            (s * 4) as u32,
            &props,
        )
        .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::art::*;

    #[test]
    fn icon_corners_transparent_center_opaque() {
        let px = render_icon_bgra(64, false);
        // Top-left corner pixel alpha == 0
        assert_eq!(px[3], 0);
        // Center pixel alpha near 255
        let center = (32 * 64 + 32) * 4;
        assert!(px[center + 3] > 240);
    }

    #[test]
    fn icon_dib_lengths_valid() {
        for s in [16usize, 32, 48, 64, 128] {
            let dib = build_icon_dib(s);
            let mask_stride = ((s + 31) / 32) * 4;
            assert_eq!(dib.len(), 40 + s * s * 4 + mask_stride * s);
        }
    }

    #[test]
    #[ignore]
    fn export_raw_256_bgra() {
        let px = render_icon_bgra(256, false);
        std::fs::write("docs/icon_256.bgra", &px).expect("failed to write raw icon");
    }
}
