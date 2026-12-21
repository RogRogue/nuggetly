pub mod art {
    include!("icon_art.rs");
}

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
