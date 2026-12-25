use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{
    GetSysColor, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWFRAME,
    COLOR_WINDOWTEXT,
};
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
