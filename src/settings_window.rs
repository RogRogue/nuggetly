use crate::flyout::{enable_blur_behind, get_taskbar_dpi};
use crate::i18n;
use crate::icon::{create_app_hicon, create_d2d_app_icon, create_d2d_bgra_bitmap};
use crate::renderer::{
    draw_simple_text, point_in_rect, radial_glow_brush, solid_brush, vertical_gradient_brush,
    LayeredSurface, RenderContext, Rgba,
};
use crate::settings::{display_app_name, AppLanguage, FilterMode, WidgetPosition};
use crate::state::to_wide_null;
use crate::updater::{self, UpdateErrorKind, UpdateStatus};
use std::collections::HashMap;
use std::time::Instant;
use windows::core::{s, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_RANGE,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmFlush, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC, HDC};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyIcon, DestroyWindow, GetSystemMetrics, IsIconic, IsZoomed, LoadCursorW,
    PostMessageW, RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowPos, ShowWindow,
    HICON, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
    HTTOPLEFT, HTTOPRIGHT, ICON_BIG, ICON_SMALL, IDC_ARROW, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE,
    SM_CXSCREEN, SM_CYSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SW_RESTORE, SW_SHOW, WM_SETICON, WM_SYSCOMMAND, WNDCLASSW, WS_EX_APPWINDOW,
    WS_OVERLAPPEDWINDOW,
};

pub const SETTINGS_INIT_W_DIP: f32 = 840.0;
pub const SETTINGS_INIT_H_DIP: f32 = 668.0;
pub const SETTINGS_MIN_W_DIP: f32 = 600.0;
pub const SETTINGS_MIN_H_DIP: f32 = 440.0;

const PREVIEW_COVER_32_BGRA: &[u8] = include_bytes!("../assets/preview_cover_32.bgra");
const DOCK_EXPLORER_32_BGRA: &[u8] = include_bytes!("../assets/dock_explorer_32.bgra");
const DOCK_SPOTIFY_32_BGRA: &[u8] = include_bytes!("../assets/dock_spotify_32.bgra");

const DWMWA_SYSTEMBACKDROP_TYPE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);
const DWMSBT_NONE: i32 = 1;
const DWMSBT_TABBEDWINDOW: i32 = 4; // Official Windows 11 Mica Alt

const TITLEBAR_H: f32 = 48.0;
const PANE_COLLAPSED_W: f32 = 52.0;
const PANE_EXPANDED_W: f32 = 224.0;
const PANE_AUTO_COLLAPSE_W: f32 = 680.0;
const CONTENT_MAX_W: f32 = 800.0;
const CARD_H: f32 = 62.0;
const CARD_RADIUS: f32 = 8.0;

const ANIM_OPEN_SECS: f32 = 0.22;
const ANIM_TAB_SECS: f32 = 0.24;
const ANIM_PANE_SECS: f32 = 0.24;
const ANIM_TOGGLE_SECS: f32 = 0.20;
const ANIM_DROP_OPEN_SECS: f32 = 0.16;
const ANIM_DROP_CLOSE_SECS: f32 = 0.11;
const ANIM_PREVIEW_POS_SECS: f32 = 0.28;
const ANIM_PREVIEW_LYRICS_SECS: f32 = 0.24;
const TOAST_TOTAL_SECS: f32 = 1.9;
const MAX_CUSTOM_APP_LEN: usize = 28;
const CF_UNICODETEXT_FMT: u32 = 13;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SettingsTab {
    General,
    Media,
    About,
}

impl SettingsTab {
    fn index(self) -> usize {
        match self {
            SettingsTab::General => 0,
            SettingsTab::Media => 1,
            SettingsTab::About => 2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum OpenDropdown {
    None,
    Position,
    Language,
    FilterMode,
    ActiveAppPicker,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum SettingsAction {
    Minimize,
    ToggleMaximize,
    Close,
    TogglePane,
    SelectTab(SettingsTab),
    ToggleDropdown(OpenDropdown),
    ToggleLyrics,
    ToggleControls,
    SetPosition(WidgetPosition),
    SetLanguage(AppLanguage),
    ToggleStartup,
    ToggleFilterEnabled,
    ToggleFilterExpander,
    SetFilterMode(FilterMode),
    SelectActiveApp(String),
    AddSelectedActiveApp,
    RemoveFilterApp(String),
    FocusCustomInput,
    ClearCustomInput,
    AddCustomApp,
    CheckForUpdates,
    InstallUpdate,
    Refresh,
    Exit,
}

impl SettingsAction {
    pub fn is_caption_button(&self) -> bool {
        matches!(
            self,
            SettingsAction::Minimize | SettingsAction::ToggleMaximize | SettingsAction::Close
        )
    }
}

pub struct SettingsDrawParams<'a> {
    pub show_lyrics: bool,
    pub show_controls: bool,
    pub position: WidgetPosition,
    pub language: AppLanguage,
    pub startup: bool,
    pub filter_enabled: bool,
    pub filter_mode: FilterMode,
    pub allowed_apps: &'a [String],
    pub blocked_apps: &'a [String],
    pub discovered_apps: &'a [String],
    pub is_light: bool,
    pub accent_rgb: (f32, f32, f32),
    pub track_title: &'a str,
    pub track_artist: &'a str,
    pub track_active: bool,
    pub update_status: &'a UpdateStatus,
    pub last_update_check: Option<u64>,
}

impl<'a> SettingsDrawParams<'a> {
    fn active_list(&self) -> &'a [String] {
        match self.filter_mode {
            FilterMode::Whitelist => self.allowed_apps,
            FilterMode::Blacklist => self.blocked_apps,
        }
    }
}

struct Theme {
    is_light: bool,
    accent: (f32, f32, f32),
    accent_hover: (f32, f32, f32),
    accent_press: (f32, f32, f32),
    on_accent: Rgba,
    ink_primary: f32,
    text_primary: Rgba,
    text_secondary: Rgba,
    text_tertiary: Rgba,
    window_veil: Rgba,
    card_bg: Rgba,
    card_bg_hover: Rgba,
    card_bg_press: Rgba,
    card_border_top: Rgba,
    card_border_bottom: Rgba,
    divider: Rgba,
    control_bg: Rgba,
    control_bg_hover: Rgba,
    control_bg_press: Rgba,
    control_border_top: Rgba,
    control_border_bottom: Rgba,
    popup_bg: Rgba,
    popup_border: Rgba,
    nav_hover: Rgba,
    nav_active: Rgba,
}

impl Theme {
    fn new(is_light: bool, _system_accent: (f32, f32, f32)) -> Self {
        if is_light {
            let accent = (0.784, 0.118, 0.243); // Ruby Crimson #C81E3E
            Self {
                is_light,
                accent,
                accent_hover: (0.882, 0.176, 0.294), // Luminous Ruby #E12D4B
                accent_press: (0.620, 0.078, 0.184), // Deep Ruby #9E142F
                on_accent: Rgba(1.0, 1.0, 1.0, 1.0),
                ink_primary: 0.14,
                text_primary: Rgba(0.16, 0.05, 0.09, 0.94),
                text_secondary: Rgba(0.24, 0.09, 0.14, 0.70),
                text_tertiary: Rgba(0.28, 0.11, 0.16, 0.50),
                window_veil: Rgba(0.99, 0.94, 0.95, 0.56),
                card_bg: Rgba(1.0, 0.97, 0.98, 0.66),
                card_bg_hover: Rgba(1.0, 0.98, 0.99, 0.82),
                card_bg_press: Rgba(0.99, 0.93, 0.95, 0.56),
                card_border_top: Rgba(0.82, 0.18, 0.32, 0.15),
                card_border_bottom: Rgba(0.75, 0.12, 0.26, 0.22),
                divider: Rgba(0.45, 0.10, 0.19, 0.09),
                control_bg: Rgba(1.0, 0.97, 0.98, 0.72),
                control_bg_hover: Rgba(1.0, 0.98, 0.99, 0.88),
                control_bg_press: Rgba(0.99, 0.92, 0.94, 0.58),
                control_border_top: Rgba(0.82, 0.18, 0.32, 0.15),
                control_border_bottom: Rgba(0.75, 0.12, 0.26, 0.24),
                popup_bg: Rgba(0.996, 0.968, 0.975, 0.96),
                popup_border: Rgba(0.82, 0.18, 0.32, 0.20),
                nav_hover: Rgba(0.82, 0.18, 0.32, 0.07),
                nav_active: Rgba(0.82, 0.18, 0.32, 0.13),
            }
        } else {
            let accent = (0.941, 0.243, 0.369); // Luminous Ruby #F03E5E
            Self {
                is_light,
                accent,
                accent_hover: (1.000, 0.361, 0.475), // Bright Ruby #FF5C79
                accent_press: (0.788, 0.141, 0.263), // Deep Ruby #C92443
                on_accent: Rgba(1.0, 1.0, 1.0, 1.0),
                ink_primary: 1.0,
                text_primary: Rgba(1.0, 0.96, 0.97, 0.96),
                text_secondary: Rgba(1.0, 0.87, 0.90, 0.76),
                text_tertiary: Rgba(1.0, 0.80, 0.85, 0.54),
                window_veil: Rgba(0.14, 0.02, 0.055, 0.20),
                card_bg: Rgba(1.0, 0.88, 0.91, 0.072),
                card_bg_hover: Rgba(1.0, 0.88, 0.91, 0.115),
                card_bg_press: Rgba(1.0, 0.85, 0.89, 0.045),
                card_border_top: Rgba(1.0, 0.72, 0.80, 0.16),
                card_border_bottom: Rgba(0.16, 0.02, 0.06, 0.26),
                divider: Rgba(1.0, 0.72, 0.80, 0.10),
                control_bg: Rgba(1.0, 0.88, 0.91, 0.08),
                control_bg_hover: Rgba(1.0, 0.90, 0.92, 0.13),
                control_bg_press: Rgba(1.0, 0.84, 0.88, 0.05),
                control_border_top: Rgba(1.0, 0.72, 0.80, 0.18),
                control_border_bottom: Rgba(0.88, 0.18, 0.30, 0.12),
                popup_bg: Rgba(0.125, 0.032, 0.060, 0.94),
                popup_border: Rgba(1.0, 0.48, 0.58, 0.22),
                nav_hover: Rgba(1.0, 0.52, 0.62, 0.085),
                nav_active: Rgba(0.94, 0.24, 0.37, 0.18),
            }
        }
    }
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    surface: LayeredSurface,
    app_icon_title_bmp: Option<ID2D1Bitmap>,
    app_icon_hero_bmp: Option<ID2D1Bitmap>,
    preview_cover_bmp: Option<ID2D1Bitmap>,
    dock_explorer_bmp: Option<ID2D1Bitmap>,
    dock_spotify_bmp: Option<ID2D1Bitmap>,
    hicon_big: (HICON, bool),
    hicon_small: (HICON, bool),
    pub width_dip: f32,
    pub height_dip: f32,
    pub scale: f32,
    pub visible: bool,
    pub window_active: bool,
    pub active_tab: SettingsTab,
    pub pane_open: bool,
    pane_user_pref: bool,
    pub open_dropdown: OpenDropdown,
    pub custom_input: String,
    pub selected_active_app: Option<String>,
    pub expander_open: bool,
    pub input_focused: bool,
    pub caret_visible: bool,
    pub hover_action: Option<SettingsAction>,
    pub pressed_action: Option<SettingsAction>,
    pub scroll_y: f32,
    pub target_scroll_y: f32,
    content_height: f32,
    pub scrollbar_dragging: bool,
    scrollbar_drag_grab_y: f32,
    pub scrollbar_hover: bool,

    // Smooth Fluent 2 animation states
    last_frame: Instant,
    active_t: f32,
    open_anim: Option<Instant>,
    tab_anim: Option<(Instant, SettingsTab)>,
    pane_pos: f32,
    pane_anim: Option<(Instant, bool)>,
    lyrics_pos: f32,
    lyrics_anim: Option<(Instant, bool)>,
    controls_pos: f32,
    controls_anim: Option<(Instant, bool)>,
    startup_pos: f32,
    startup_anim: Option<(Instant, bool)>,
    filter_enabled_pos: f32,
    filter_enabled_anim: Option<(Instant, bool)>,
    expander_t: f32,
    expander_anim: Option<(Instant, bool)>,
    preview_pos_x: f32,
    preview_pos_anim: Option<(Instant, bool)>,
    preview_lyrics_t: f32,
    preview_lyrics_anim: Option<(Instant, bool)>,
    preview_controls_t: f32,
    preview_controls_anim: Option<(Instant, bool)>,
    dropdown_anim: Option<Instant>,
    closing_dropdown: Option<(OpenDropdown, Instant)>,
    focus_bar_t: f32,
    hover_vals: HashMap<SettingsAction, f32>,
    press_vals: HashMap<SettingsAction, f32>,
    toast: Option<(String, Instant)>,
}

impl SettingsWindow {
    pub fn new(
        ctx: &RenderContext,
        wndproc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    ) -> windows::core::Result<Self> {
        unsafe {
            let hicon_big = create_app_hicon(48);
            let hicon_small = create_app_hicon(16);
            let hinst = GetModuleHandleW(None)?;
            let class_name = to_wide_null("NuggetlySettings");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                hIcon: hicon_big.0,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let dpi = get_taskbar_dpi();
            let scale = dpi / 96.0;
            let w_px = (SETTINGS_INIT_W_DIP * scale).round() as i32;
            let h_px = (SETTINGS_INIT_H_DIP * scale).round() as i32;
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            let x = ((screen_w - w_px) / 2).max(0);
            let y = ((screen_h - h_px) / 2).max(0);

            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(to_wide_null("Nuggetly").as_ptr()),
                WS_OVERLAPPEDWINDOW,
                x,
                y,
                w_px,
                h_px,
                HWND::default(),
                None,
                hinst,
                None,
            )?;

            disable_nc_theme_drawing(hwnd);

            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let corner: i32 = DWMWCP_ROUND.0;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

            // Official Windows 11 Mica Alt (smooth wallpaper-tinted backdrop, edge/animation-safe)
            let mica_alt: i32 = DWMSBT_TABBEDWINDOW;
            if DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &mica_alt as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            )
            .is_err()
            {
                enable_blur_behind(hwnd);
            }

            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );

            let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(hicon_big.0 .0 as isize));
            let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(hicon_small.0 .0 as isize));

            let surface = LayeredSurface::new(ctx, w_px.max(1), h_px.max(1), dpi)?;
            let app_icon_title_bmp = create_d2d_app_icon(&surface.rt, (19.0 * scale).round().max(16.0) as u32);
            let app_icon_hero_bmp = create_d2d_app_icon(&surface.rt, (44.0 * scale).round().max(32.0) as u32);
            let preview_cover_bmp = create_d2d_bgra_bitmap(&surface.rt, 32, PREVIEW_COVER_32_BGRA);
            let dock_explorer_bmp = create_d2d_bgra_bitmap(&surface.rt, 32, DOCK_EXPLORER_32_BGRA);
            let dock_spotify_bmp = create_d2d_bgra_bitmap(&surface.rt, 32, DOCK_SPOTIFY_32_BGRA);

            Ok(Self {
                hwnd,
                surface,
                app_icon_title_bmp,
                app_icon_hero_bmp,
                preview_cover_bmp,
                dock_explorer_bmp,
                dock_spotify_bmp,
                hicon_big,
                hicon_small,
                width_dip: SETTINGS_INIT_W_DIP,
                height_dip: SETTINGS_INIT_H_DIP,
                scale,
                visible: false,
                window_active: true,
                active_tab: SettingsTab::General,
                pane_open: true,
                pane_user_pref: true,
                open_dropdown: OpenDropdown::None,
                custom_input: String::new(),
                selected_active_app: None,
                expander_open: true,
                input_focused: false,
                caret_visible: true,
                hover_action: None,
                pressed_action: None,
                scroll_y: 0.0,
                target_scroll_y: 0.0,
                content_height: 0.0,
                scrollbar_dragging: false,
                scrollbar_drag_grab_y: 0.0,
                scrollbar_hover: false,
                last_frame: Instant::now(),
                active_t: 1.0,
                open_anim: None,
                tab_anim: None,
                pane_pos: 1.0,
                pane_anim: None,
                lyrics_pos: 1.0,
                lyrics_anim: None,
                controls_pos: 1.0,
                controls_anim: None,
                startup_pos: 0.0,
                startup_anim: None,
                filter_enabled_pos: 1.0,
                filter_enabled_anim: None,
                expander_t: 1.0,
                expander_anim: None,
                preview_pos_x: 0.0,
                preview_pos_anim: None,
                preview_lyrics_t: 1.0,
                preview_lyrics_anim: None,
                preview_controls_t: 1.0,
                preview_controls_anim: None,
                dropdown_anim: None,
                closing_dropdown: None,
                focus_bar_t: 0.0,
                hover_vals: HashMap::new(),
                press_vals: HashMap::new(),
                toast: None,
            })
        }
    }

    pub fn is_animating(&self) -> bool {
        self.open_anim.is_some()
            || self.tab_anim.is_some()
            || self.pane_anim.is_some()
            || self.lyrics_anim.is_some()
            || self.controls_anim.is_some()
            || self.preview_controls_anim.is_some()
            || self.startup_anim.is_some()
            || self.filter_enabled_anim.is_some()
            || self.expander_anim.is_some()
            || self.preview_pos_anim.is_some()
            || self.preview_lyrics_anim.is_some()
            || self.dropdown_anim.is_some()
            || self.closing_dropdown.is_some()
            || self.toast.is_some()
            || (self.scroll_y - self.target_scroll_y).abs() > 0.35
            || (self.active_t - if self.window_active { 1.0 } else { 0.0 }).abs() > 0.01
            || (self.focus_bar_t - if self.input_focused { 1.0 } else { 0.0 }).abs() > 0.01
            || self.hover_vals.values().any(|&v| v > 0.004 && v < 0.996)
            || self.press_vals.values().any(|&v| v > 0.004 && v < 0.996)
    }

    pub fn set_light_theme(&self, is_light: bool) {
        self.refresh_backdrop(is_light);
    }

    pub fn refresh_backdrop(&self, is_light: bool) {
        Self::refresh_backdrop_hwnd(self.hwnd, is_light);
    }

    pub fn refresh_backdrop_hwnd(hwnd: HWND, is_light: bool) {
        let dark: i32 = if is_light { 0 } else { 1 };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let corner: i32 = DWMWCP_ROUND.0;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            // Toggle NONE -> DwmFlush -> TABBEDWINDOW so Windows 11 DWM re-binds Mica Alt
            // after SW_HIDE -> SW_SHOW instead of leaving a flat inactive fallback cached.
            let none: i32 = DWMSBT_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &none as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmFlush();
            let mica_alt: i32 = DWMSBT_TABBEDWINDOW;
            if DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &mica_alt as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            )
            .is_err()
            {
                enable_blur_behind(hwnd);
            }
            let _ = DwmFlush();
        }
    }

    pub fn set_active(&mut self, active: bool) {
        self.window_active = active;
        if !active && self.open_dropdown != OpenDropdown::None {
            self.close_dropdown();
        }
        self.last_frame = Instant::now();
    }

    pub fn sync_initial_state(
        &mut self,
        lyrics: bool,
        controls: bool,
        startup: bool,
        pos: WidgetPosition,
        filter_enabled: bool,
    ) {
        self.lyrics_pos = if lyrics { 1.0 } else { 0.0 };
        self.controls_pos = if controls { 1.0 } else { 0.0 };
        self.startup_pos = if startup { 1.0 } else { 0.0 };
        self.filter_enabled_pos = if filter_enabled { 1.0 } else { 0.0 };
        self.preview_lyrics_t = if lyrics { 1.0 } else { 0.0 };
        self.preview_controls_t = if controls { 1.0 } else { 0.0 };
        self.preview_pos_x = if pos == WidgetPosition::Right { 1.0 } else { 0.0 };
    }

    pub fn resize(&mut self, ctx: &RenderContext, w_px: i32, h_px: i32, dpi: f32) {
        let dpi = if dpi > 0.0 { dpi } else { self.scale * 96.0 };
        let scale = (dpi / 96.0).max(0.5);
        let w = w_px.max(1);
        let h = h_px.max(1);
        self.scale = scale;
        self.width_dip = w as f32 / scale;
        self.height_dip = h as f32 / scale;

        // Responsive NavigationView auto-collapse below 680 DIP
        if self.width_dip < PANE_AUTO_COLLAPSE_W && self.pane_open {
            self.pane_open = false;
            self.pane_anim = Some((Instant::now(), true));
        } else if self.width_dip >= PANE_AUTO_COLLAPSE_W && !self.pane_open && self.pane_user_pref {
            self.pane_open = true;
            self.pane_anim = Some((Instant::now(), false));
        }

        let size_changed = self.surface.width != w || self.surface.height != h;
        if size_changed {
            self.open_dropdown = OpenDropdown::None;
            self.closing_dropdown = None;
            self.dropdown_anim = None;
            self.hover_action = None;
            self.pressed_action = None;
        }

        self.clamp_scroll();
        if size_changed || (self.surface.dpi - dpi).abs() > 0.5 {
            if let Ok(new_surface) = LayeredSurface::new(ctx, w, h, dpi) {
                self.app_icon_title_bmp =
                    create_d2d_app_icon(&new_surface.rt, (19.0 * scale).round().max(16.0) as u32);
                self.app_icon_hero_bmp =
                    create_d2d_app_icon(&new_surface.rt, (44.0 * scale).round().max(32.0) as u32);
                self.preview_cover_bmp =
                    create_d2d_bgra_bitmap(&new_surface.rt, 32, PREVIEW_COVER_32_BGRA);
                self.dock_explorer_bmp =
                    create_d2d_bgra_bitmap(&new_surface.rt, 32, DOCK_EXPLORER_32_BGRA);
                self.dock_spotify_bmp =
                    create_d2d_bgra_bitmap(&new_surface.rt, 32, DOCK_SPOTIFY_32_BGRA);
                self.surface = new_surface;
            }
        }
    }

    pub fn is_maximized(&self) -> bool {
        unsafe { IsZoomed(self.hwnd).as_bool() }
    }

    pub fn prepare_show_or_restore(&mut self, animate: bool) -> HWND {
        let was_visible = self.visible;
        self.visible = true;
        self.window_active = true;
        self.last_frame = Instant::now();
        if animate && !was_visible {
            self.open_anim = Some(Instant::now());
        } else {
            self.open_anim = None;
        }
        self.hwnd
    }

    pub fn show_or_restore(&mut self, animate: bool) {
        let hwnd = self.prepare_show_or_restore(animate);
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }

    pub fn minimize(&self) {
        unsafe {
            let _ = PostMessageW(
                self.hwnd,
                WM_SYSCOMMAND,
                WPARAM(SC_MINIMIZE as usize),
                LPARAM(0),
            );
        }
    }

    pub fn toggle_maximize(&self) {
        unsafe {
            let cmd = if IsZoomed(self.hwnd).as_bool() {
                SC_RESTORE
            } else {
                SC_MAXIMIZE
            };
            let _ = PostMessageW(self.hwnd, WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
        }
    }

    pub fn prepare_hide(&mut self) -> HWND {
        self.visible = false;
        self.open_anim = None;
        self.open_dropdown = OpenDropdown::None;
        self.closing_dropdown = None;
        self.input_focused = false;
        self.hover_action = None;
        self.pressed_action = None;
        self.scrollbar_dragging = false;
        self.scrollbar_hover = false;
        self.hover_vals.clear();
        self.press_vals.clear();
        self.hwnd
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
        self.last_frame = Instant::now();
    }

    pub fn toggle_pane(&mut self) {
        let from = self.pane_open;
        self.pane_open = !from;
        self.pane_user_pref = self.pane_open;
        self.pane_anim = Some((Instant::now(), from));
        self.last_frame = Instant::now();
    }

    pub fn trigger_tab(&mut self, next: SettingsTab) {
        self.close_dropdown();
        self.input_focused = false;
        if self.active_tab != next {
            self.tab_anim = Some((Instant::now(), self.active_tab));
            self.active_tab = next;
            self.scroll_y = 0.0;
            self.target_scroll_y = 0.0;
            self.scrollbar_dragging = false;
            self.scrollbar_hover = false;
            self.last_frame = Instant::now();
        }
    }

    pub fn close_dropdown(&mut self) {
        if self.open_dropdown != OpenDropdown::None {
            self.closing_dropdown = Some((self.open_dropdown, Instant::now()));
            self.open_dropdown = OpenDropdown::None;
            self.dropdown_anim = None;
            self.last_frame = Instant::now();
        }
    }

    pub fn toggle_dropdown(&mut self, which: OpenDropdown) {
        self.input_focused = false;
        if which == OpenDropdown::None || self.open_dropdown == which {
            self.close_dropdown();
        } else {
            self.closing_dropdown = None;
            self.open_dropdown = which;
            self.dropdown_anim = Some(Instant::now());
            self.last_frame = Instant::now();
        }
    }

    pub fn trigger_lyrics(&mut self, from_on: bool) {
        self.lyrics_anim = Some((Instant::now(), from_on));
        self.preview_lyrics_anim = Some((Instant::now(), from_on));
        self.last_frame = Instant::now();
    }

    pub fn trigger_controls(&mut self, from_on: bool) {
        self.controls_anim = Some((Instant::now(), from_on));
        self.preview_controls_anim = Some((Instant::now(), from_on));
        self.last_frame = Instant::now();
    }

    pub fn trigger_startup(&mut self, from_on: bool) {
        self.startup_anim = Some((Instant::now(), from_on));
        self.last_frame = Instant::now();
    }

    pub fn trigger_filter_enabled(&mut self, from_on: bool) {
        self.filter_enabled_anim = Some((Instant::now(), from_on));
        self.last_frame = Instant::now();
    }

    pub fn toggle_filter_expander(&mut self) {
        let from = self.expander_open;
        self.expander_open = !from;
        self.expander_anim = Some((Instant::now(), from));
        self.last_frame = Instant::now();
    }

    pub fn trigger_position(&mut self, from_right: bool) {
        self.preview_pos_anim = Some((Instant::now(), from_right));
        self.last_frame = Instant::now();
    }

    pub fn handle_wheel(&mut self, delta: i32) {
        let step = (delta as f32 / 120.0) * 64.0;
        self.target_scroll_y -= step;
        self.clamp_scroll();
        self.last_frame = Instant::now();
    }

    fn max_scroll(&self) -> f32 {
        (self.content_height - self.height_dip).max(0.0)
    }

    pub fn scrollbar_geom(&self) -> Option<(D2D_RECT_F, D2D_RECT_F)> {
        let max_s = self.max_scroll();
        if max_s <= 1.0 {
            return None;
        }
        let w = self.width_dip;
        let h = self.height_dip;
        let track_top = TITLEBAR_H + 6.0;
        let track_bot = (h - 6.0).max(track_top + 40.0);
        let track_h = (track_bot - track_top).max(1.0);
        let vp_h = (h - TITLEBAR_H).max(1.0);
        let ratio = (vp_h / self.content_height.max(1.0)).clamp(0.15, 0.95);
        let thumb_h = (track_h * ratio).max(28.0).min(track_h);
        let scroll_frac = (self.scroll_y / max_s).clamp(0.0, 1.0);
        let thumb_y = track_top + scroll_frac * (track_h - thumb_h);
        // Track strictly inside HTCLIENT (outside the 6px HTRIGHT resize edge)
        let track = D2D_RECT_F {
            left: w - 18.0,
            top: track_top,
            right: w - 6.5,
            bottom: track_bot,
        };
        let thumb_w = if self.scrollbar_hover || self.scrollbar_dragging {
            6.0
        } else {
            4.0
        };
        let thumb_cx = w - 10.5;
        let thumb = D2D_RECT_F {
            left: thumb_cx - thumb_w * 0.5,
            top: thumb_y,
            right: thumb_cx + thumb_w * 0.5,
            bottom: thumb_y + thumb_h,
        };
        Some((track, thumb))
    }

    pub fn begin_scrollbar_drag(&mut self, x: f32, y: f32) -> bool {
        let Some((track, thumb)) = self.scrollbar_geom() else {
            return false;
        };
        if !point_in_rect(x, y, track) {
            return false;
        }
        let thumb_h = thumb.bottom - thumb.top;
        let track_h = (track.bottom - track.top - thumb_h).max(1.0);
        let max_s = self.max_scroll();
        if y >= thumb.top && y <= thumb.bottom {
            self.scrollbar_dragging = true;
            self.scrollbar_drag_grab_y = y - thumb.top;
        } else {
            let new_top = (y - thumb_h * 0.5 - track.top).clamp(0.0, track_h);
            let frac = new_top / track_h;
            self.scroll_y = frac * max_s;
            self.target_scroll_y = self.scroll_y;
            self.scrollbar_dragging = true;
            self.scrollbar_drag_grab_y = thumb_h * 0.5;
        }
        self.scrollbar_hover = true;
        self.last_frame = Instant::now();
        true
    }

    pub fn update_scrollbar_drag(&mut self, y: f32) -> bool {
        if !self.scrollbar_dragging {
            return false;
        }
        let Some((track, thumb)) = self.scrollbar_geom() else {
            self.scrollbar_dragging = false;
            return false;
        };
        let thumb_h = thumb.bottom - thumb.top;
        let track_h = (track.bottom - track.top - thumb_h).max(1.0);
        let max_s = self.max_scroll();
        let new_top = (y - self.scrollbar_drag_grab_y - track.top).clamp(0.0, track_h);
        let frac = new_top / track_h;
        self.scroll_y = frac * max_s;
        self.target_scroll_y = self.scroll_y;
        self.last_frame = Instant::now();
        true
    }

    pub fn end_scrollbar_drag(&mut self) -> bool {
        if self.scrollbar_dragging {
            self.scrollbar_dragging = false;
            self.last_frame = Instant::now();
            true
        } else {
            false
        }
    }

    pub fn update_scrollbar_hover(&mut self, x: f32, y: f32) -> bool {
        let next = self
            .scrollbar_geom()
            .map(|(track, _)| point_in_rect(x, y, track))
            .unwrap_or(false);
        if next != self.scrollbar_hover {
            self.scrollbar_hover = next;
            self.last_frame = Instant::now();
            true
        } else {
            false
        }
    }

    fn clamp_scroll(&mut self) {
        let max_s = self.max_scroll();
        self.target_scroll_y = self.target_scroll_y.clamp(0.0, max_s);
        if self.scroll_y > max_s {
            self.scroll_y = max_s;
        }
    }

    pub fn handle_char(&mut self, ch: char) -> bool {
        if !self.input_focused || self.active_tab != SettingsTab::Media {
            return false;
        }
        if ch.is_control() {
            return false;
        }
        if self.custom_input.chars().count() < MAX_CUSTOM_APP_LEN {
            self.custom_input.push(ch);
            self.caret_visible = true;
            return true;
        }
        false
    }

    pub fn handle_key(&mut self, vk: u16) -> Option<SettingsAction> {
        const VK_BACK: u16 = 0x08;
        const VK_RETURN: u16 = 0x0D;
        const VK_ESCAPE: u16 = 0x1B;
        const VK_PRIOR: u16 = 0x21;
        const VK_NEXT: u16 = 0x22;
        const VK_UP: u16 = 0x26;
        const VK_DOWN: u16 = 0x28;
        const VK_V: u16 = 0x56;
        let ctrl_down = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };

        match vk {
            VK_ESCAPE => {
                if self.open_dropdown != OpenDropdown::None {
                    self.close_dropdown();
                    None
                } else if self.input_focused {
                    self.input_focused = false;
                    self.last_frame = Instant::now();
                    None
                } else {
                    Some(SettingsAction::Close)
                }
            }
            VK_BACK if self.input_focused && self.active_tab == SettingsTab::Media => {
                if ctrl_down {
                    self.custom_input.clear();
                } else {
                    self.custom_input.pop();
                }
                self.caret_visible = true;
                None
            }
            VK_V if ctrl_down && self.input_focused && self.active_tab == SettingsTab::Media => {
                if let Some(pasted) = read_clipboard_text(self.hwnd) {
                    for ch in pasted.chars() {
                        if ch.is_control() {
                            continue;
                        }
                        if self.custom_input.chars().count() >= MAX_CUSTOM_APP_LEN {
                            break;
                        }
                        self.custom_input.push(ch);
                    }
                    self.caret_visible = true;
                }
                None
            }
            VK_RETURN if self.input_focused && self.active_tab == SettingsTab::Media => {
                Some(SettingsAction::AddCustomApp)
            }
            VK_UP if !self.input_focused => {
                self.target_scroll_y -= 48.0;
                self.clamp_scroll();
                self.last_frame = Instant::now();
                None
            }
            VK_DOWN if !self.input_focused => {
                self.target_scroll_y += 48.0;
                self.clamp_scroll();
                self.last_frame = Instant::now();
                None
            }
            VK_PRIOR if !self.input_focused => {
                self.target_scroll_y -= 200.0;
                self.clamp_scroll();
                self.last_frame = Instant::now();
                None
            }
            VK_NEXT if !self.input_focused => {
                self.target_scroll_y += 200.0;
                self.clamp_scroll();
                self.last_frame = Instant::now();
                None
            }
            _ => None,
        }
    }

    pub fn nc_hit_test(&self, x_dip: f32, y_dip: f32) -> isize {
        nc_hit_test_geom(x_dip, y_dip, self.width_dip, self.height_dip, self.is_maximized())
    }

    fn current_pane_w(&self) -> f32 {
        lerp(PANE_COLLAPSED_W, PANE_EXPANDED_W, self.pane_pos)
    }

    pub fn hit_test(
        &self,
        x: f32,
        y: f32,
        filter_enabled: bool,
        filter_mode: FilterMode,
        discovered_apps: &[String],
        allowed_apps: &[String],
        blocked_apps: &[String],
        update_status: &UpdateStatus,
    ) -> Option<SettingsAction> {
        let w = self.width_dip;
        let h = self.height_dip;
        let pane_w = self.current_pane_w();
        let (cx, cw) = content_bounds(w, pane_w);
        let active_list = match filter_mode {
            FilterMode::Whitelist => allowed_apps,
            FilterMode::Blacklist => blocked_apps,
        };

        // Open ComboBox popup takes priority over everything below it
        if self.open_dropdown != OpenDropdown::None {
            let (cb_rect, items) =
                dropdown_spec(self.open_dropdown, cx, cw, self.scroll_y, discovered_apps);
            let popup = popup_rect(cb_rect, items.len().max(1), h);
            if point_in_rect(x, y, popup) && !items.is_empty() {
                let idx = ((y - popup.top - 5.0) / 34.0).floor() as isize;
                if idx >= 0 && (idx as usize) < items.len() {
                    return Some(items[idx as usize].1.clone());
                }
            }
            return Some(SettingsAction::ToggleDropdown(OpenDropdown::None));
        }

        // Caption buttons
        if point_in_rect(x, y, min_rect(w)) {
            return Some(SettingsAction::Minimize);
        }
        if point_in_rect(x, y, max_rect(w)) {
            return Some(SettingsAction::ToggleMaximize);
        }
        if point_in_rect(x, y, close_rect(w)) {
            return Some(SettingsAction::Close);
        }

        // NavigationView rail
        let rw = pane_w - 12.0;
        if point_in_rect(x, y, rail_rect(rw, TITLEBAR_H + 6.0, 36.0)) {
            return Some(SettingsAction::TogglePane);
        }
        if point_in_rect(x, y, rail_rect(rw, TITLEBAR_H + 52.0, 36.0)) {
            return Some(SettingsAction::SelectTab(SettingsTab::General));
        }
        if point_in_rect(x, y, rail_rect(rw, TITLEBAR_H + 92.0, 36.0)) {
            return Some(SettingsAction::SelectTab(SettingsTab::Media));
        }
        if point_in_rect(x, y, rail_rect(rw, TITLEBAR_H + 132.0, 36.0)) {
            return Some(SettingsAction::SelectTab(SettingsTab::About));
        }
        if point_in_rect(x, y, rail_rect(rw, h - 88.0, 36.0)) {
            return Some(SettingsAction::Refresh);
        }
        if point_in_rect(x, y, rail_rect(rw, h - 48.0, 36.0)) {
            return Some(SettingsAction::Exit);
        }

        // Ignore clicks inside the titlebar region or nav rail for content hit-testing
        if y < TITLEBAR_H || x < pane_w {
            return None;
        }
        let cy = y + self.scroll_y;

        match self.active_tab {
            SettingsTab::General => {
                if point_in_rect(x, cy, combobox_rect(cx, cw, GEN_POS_Y, 152.0)) {
                    return Some(SettingsAction::ToggleDropdown(OpenDropdown::Position));
                }
                if point_in_rect(x, cy, card_rect(cx, cw, GEN_LYRICS_Y, CARD_H)) {
                    return Some(SettingsAction::ToggleLyrics);
                }
                if point_in_rect(x, cy, card_rect(cx, cw, GEN_CONTROLS_Y, CARD_H)) {
                    return Some(SettingsAction::ToggleControls);
                }
                if point_in_rect(x, cy, card_rect(cx, cw, GEN_STARTUP_Y, CARD_H)) {
                    return Some(SettingsAction::ToggleStartup);
                }
                if point_in_rect(x, cy, combobox_rect(cx, cw, GEN_LANG_Y, 152.0)) {
                    return Some(SettingsAction::ToggleDropdown(OpenDropdown::Language));
                }
                for (rect, act) in update_card_actions(cx, cw, GEN_UPDATE_Y, update_status) {
                    if point_in_rect(x, cy, rect) {
                        return Some(act);
                    }
                }
            }
            SettingsTab::Media => {
                // Card 1: Enable Filtering ToggleSwitch (always interactive)
                if point_in_rect(x, cy, card_rect(cx, cw, MED_ENABLE_Y, CARD_H)) {
                    return Some(SettingsAction::ToggleFilterEnabled);
                }
                if !filter_enabled {
                    return None;
                }
                // Card 2: Filtering Mode ComboBox
                if point_in_rect(x, cy, combobox_rect(cx, cw, MED_MODE_Y, 168.0)) {
                    return Some(SettingsAction::ToggleDropdown(OpenDropdown::FilterMode));
                }
                // Card 3: FluentFlyout CardExpander Header
                if point_in_rect(x, cy, card_rect(cx, cw, MED_EXP_Y, MED_EXP_HEADER_H)) {
                    return Some(SettingsAction::ToggleFilterExpander);
                }
                if self.expander_open && self.expander_t > 0.5 {
                    let g = media_expander_geom(cx, cw, active_list.len());
                    if point_in_rect(x, cy, g.picker_cb) {
                        return Some(SettingsAction::ToggleDropdown(OpenDropdown::ActiveAppPicker));
                    }
                    if self.selected_active_app.is_some() && point_in_rect(x, cy, g.picker_add) {
                        return Some(SettingsAction::AddSelectedActiveApp);
                    }
                    for (i, token) in active_list.iter().enumerate() {
                        let rm_r = media_remove_btn_rect(g.list_box, i);
                        if point_in_rect(x, cy, rm_r) {
                            return Some(SettingsAction::RemoveFilterApp(token.clone()));
                        }
                    }
                    if !self.custom_input.is_empty() && point_in_rect(x, cy, clear_btn_rect(g.manual_input)) {
                        return Some(SettingsAction::ClearCustomInput);
                    }
                    if point_in_rect(x, cy, g.manual_input) {
                        return Some(SettingsAction::FocusCustomInput);
                    }
                    if point_in_rect(x, cy, g.manual_add) {
                        return Some(SettingsAction::AddCustomApp);
                    }
                }
            }
            SettingsTab::About => {
                for (rect, act) in update_card_actions(cx, cw, ABOUT_UPD_CARD_Y, update_status) {
                    if point_in_rect(x, cy, rect) {
                        return Some(act);
                    }
                }
                let btn_refresh = about_refresh_btn_rect(cx);
                if point_in_rect(x, cy, btn_refresh) {
                    return Some(SettingsAction::Refresh);
                }
            }
        }
        None
    }

    pub fn update_hover(
        &mut self,
        x: f32,
        y: f32,
        filter_enabled: bool,
        filter_mode: FilterMode,
        discovered_apps: &[String],
        allowed_apps: &[String],
        blocked_apps: &[String],
        update_status: &UpdateStatus,
    ) -> bool {
        let next = self.hit_test(
            x,
            y,
            filter_enabled,
            filter_mode,
            discovered_apps,
            allowed_apps,
            blocked_apps,
            update_status,
        );
        if next != self.hover_action {
            self.hover_action = next;
            self.last_frame = Instant::now();
            true
        } else {
            false
        }
    }

    pub fn clear_hover(&mut self) -> bool {
        let changed = self.hover_action.take().is_some() || self.scrollbar_hover;
        self.scrollbar_hover = false;
        self.pressed_action = None;
        if changed {
            self.last_frame = Instant::now();
        }
        changed
    }

    fn step_animations(&mut self, p: &SettingsDrawParams<'_>) -> (bool, f32, f32, SettingsTab, f32) {
        let now = Instant::now();
        let dt = (now.duration_since(self.last_frame).as_secs_f32()).clamp(0.001, 0.05);
        self.last_frame = now;
        let mut anim = false;

        // Window active dimming
        let target_act = if self.window_active { 1.0 } else { 0.0 };
        self.active_t = smooth_step(self.active_t, target_act, 14.0, dt, &mut anim);

        // Open entrance animation
        let open_t = if let Some(start) = self.open_anim {
            let t = (start.elapsed().as_secs_f32() / ANIM_OPEN_SECS).clamp(0.0, 1.0);
            if t < 1.0 {
                anim = true;
            } else {
                self.open_anim = None;
            }
            ease_out_quint(t)
        } else {
            1.0
        };

        // Tab slide + fade + selection pill stretch
        let (tab_t, tab_from) = poll_anim(&mut self.tab_anim, ANIM_TAB_SECS, &mut anim)
            .map(|(t, from)| (t, from))
            .unwrap_or((1.0, self.active_tab));

        // Navigation pane expand/collapse
        self.pane_pos = poll_bool_anim(
            &mut self.pane_anim,
            ANIM_PANE_SECS,
            self.pane_open,
            ease_out_quint,
            &mut anim,
        );

        // Toggles & live taskbar preview
        self.lyrics_pos = poll_bool_anim(
            &mut self.lyrics_anim,
            ANIM_TOGGLE_SECS,
            p.show_lyrics,
            ease_out_cubic,
            &mut anim,
        );
        self.controls_pos = poll_bool_anim(
            &mut self.controls_anim,
            ANIM_TOGGLE_SECS,
            p.show_controls,
            ease_out_cubic,
            &mut anim,
        );
        self.startup_pos = poll_bool_anim(
            &mut self.startup_anim,
            ANIM_TOGGLE_SECS,
            p.startup,
            ease_out_cubic,
            &mut anim,
        );
        self.filter_enabled_pos = poll_bool_anim(
            &mut self.filter_enabled_anim,
            ANIM_TOGGLE_SECS,
            p.filter_enabled,
            ease_out_cubic,
            &mut anim,
        );
        self.expander_t = poll_bool_anim(
            &mut self.expander_anim,
            ANIM_PANE_SECS,
            self.expander_open,
            ease_out_quint,
            &mut anim,
        );
        self.preview_pos_x = poll_bool_anim(
            &mut self.preview_pos_anim,
            ANIM_PREVIEW_POS_SECS,
            p.position == WidgetPosition::Right,
            ease_out_cubic,
            &mut anim,
        );
        self.preview_lyrics_t = poll_bool_anim(
            &mut self.preview_lyrics_anim,
            ANIM_PREVIEW_LYRICS_SECS,
            p.show_lyrics,
            ease_out_cubic,
            &mut anim,
        );
        self.preview_controls_t = poll_bool_anim(
            &mut self.preview_controls_anim,
            ANIM_PREVIEW_LYRICS_SECS,
            p.show_controls,
            ease_out_cubic,
            &mut anim,
        );

        // TextBox focus bar expansion
        let target_focus = if self.input_focused { 1.0 } else { 0.0 };
        self.focus_bar_t = smooth_step(self.focus_bar_t, target_focus, 18.0, dt, &mut anim);

        // Smooth scroll interpolation
        self.scroll_y = smooth_step(self.scroll_y, self.target_scroll_y, 16.0, dt, &mut anim);

        // Hover & press channel smoothing
        if let Some(ref h) = self.hover_action {
            self.hover_vals.entry(h.clone()).or_insert(0.0);
        }
        let hover_ref = self.hover_action.as_ref();
        self.hover_vals.retain(|k, v| {
            let target = if hover_ref == Some(k) { 1.0 } else { 0.0 };
            *v = smooth_step(*v, target, 18.0, dt, &mut anim);
            target > 0.0 || *v > 0.004
        });

        if let Some(ref pr) = self.pressed_action {
            self.press_vals.entry(pr.clone()).or_insert(0.0);
        }
        let press_ref = self.pressed_action.as_ref();
        self.press_vals.retain(|k, v| {
            let target = if press_ref == Some(k) { 1.0 } else { 0.0 };
            *v = smooth_step(*v, target, 24.0, dt, &mut anim);
            target > 0.0 || *v > 0.004
        });

        // Toast lifetime
        if let Some((_, start)) = &self.toast {
            let el = start.elapsed().as_secs_f32();
            if el >= TOAST_TOTAL_SECS {
                self.toast = None;
            } else {
                anim = true;
            }
        }

        (anim, open_t, tab_t, tab_from, 0.0)
    }

    fn hover_f(&self, action: &SettingsAction) -> f32 {
        self.hover_vals.get(action).copied().unwrap_or(0.0)
    }

    fn press_f(&self, action: &SettingsAction) -> f32 {
        self.press_vals.get(action).copied().unwrap_or(0.0)
    }

    pub fn render(
        &mut self,
        ctx: &RenderContext,
        p: SettingsDrawParams<'_>,
        target_hdc: Option<HDC>,
    ) -> bool {
        if !self.visible {
            return false;
        }

        let (mut anim, open_t, tab_raw_t, tab_from, _) = self.step_animations(&p);
        let tab_t = ease_out_quint(tab_raw_t);

        // Compute content height for scrolling
        self.content_height = match self.active_tab {
            SettingsTab::General => GEN_UPDATE_Y + CARD_H + 24.0,
            SettingsTab::Media => {
                let g = media_expander_geom(0.0, 400.0, p.active_list().len());
                MED_EXP_Y + MED_EXP_HEADER_H + g.body_h * self.expander_t + 30.0
            }
            SettingsTab::About => 596.0,
        };
        self.clamp_scroll();

        // ComboBox open/close animation
        let (active_drop, drop_t) = if self.open_dropdown != OpenDropdown::None {
            if let Some(start) = self.dropdown_anim {
                let t = (start.elapsed().as_secs_f32() / ANIM_DROP_OPEN_SECS).clamp(0.0, 1.0);
                if t < 1.0 {
                    anim = true;
                } else {
                    self.dropdown_anim = None;
                }
                (self.open_dropdown, ease_out_cubic(t))
            } else {
                (self.open_dropdown, 1.0)
            }
        } else if let Some((which, start)) = self.closing_dropdown {
            let t = (start.elapsed().as_secs_f32() / ANIM_DROP_CLOSE_SECS).clamp(0.0, 1.0);
            if t < 1.0 {
                anim = true;
                (which, 1.0 - ease_out_cubic(t))
            } else {
                self.closing_dropdown = None;
                (OpenDropdown::None, 0.0)
            }
        } else {
            (OpenDropdown::None, 0.0)
        };

        let is_max = self.is_maximized();
        let theme = Theme::new(p.is_light, p.accent_rgb);

        draw_settings(
            ctx,
            &self.surface.rt,
            self,
            &theme,
            is_max,
            open_t,
            tab_raw_t,
            tab_t,
            tab_from,
            active_drop,
            drop_t,
            &p,
        );

        unsafe {
            if let Some(hdc) = target_hdc {
                self.surface.blit_to_hdc(hdc);
            } else {
                let hdc = GetDC(self.hwnd);
                if !hdc.0.is_null() {
                    self.surface.blit_to_hdc(hdc);
                    ReleaseDC(self.hwnd, hdc);
                }
            }
        }

        anim
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.app_icon_title_bmp = None;
        self.app_icon_hero_bmp = None;
        self.preview_cover_bmp = None;
        self.dock_explorer_bmp = None;
        self.dock_spotify_bmp = None;
        unsafe {
            if self.hicon_big.1 && !self.hicon_big.0.is_invalid() {
                let _ = DestroyIcon(self.hicon_big.0);
            }
            if self.hicon_small.1 && !self.hicon_small.0.is_invalid() {
                let _ = DestroyIcon(self.hicon_small.0);
            }
            if !self.hwnd.0.is_null() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Geometry constants (all DIPs)
// ---------------------------------------------------------------------------

const PAGE_TITLE_Y: f32 = TITLEBAR_H + 6.0;
const GEN_PREVIEW_Y: f32 = TITLEBAR_H + 50.0;
const GEN_PREVIEW_H: f32 = 128.0;
const GEN_SEC_APP_Y: f32 = GEN_PREVIEW_Y + GEN_PREVIEW_H + 14.0;
const GEN_POS_Y: f32 = GEN_SEC_APP_Y + 24.0;
const GEN_LYRICS_Y: f32 = GEN_POS_Y + CARD_H + 4.0;
const GEN_CONTROLS_Y: f32 = GEN_LYRICS_Y + CARD_H + 4.0;
const GEN_SEC_SYS_Y: f32 = GEN_CONTROLS_Y + CARD_H + 14.0;
const GEN_STARTUP_Y: f32 = GEN_SEC_SYS_Y + 24.0;
const GEN_LANG_Y: f32 = GEN_STARTUP_Y + CARD_H + 4.0;
const GEN_UPDATE_Y: f32 = GEN_LANG_Y + CARD_H + 4.0;

const ABOUT_HERO_Y: f32 = TITLEBAR_H + 54.0;
const ABOUT_HERO_H: f32 = 84.0;
const ABOUT_SEC_UPD_Y: f32 = ABOUT_HERO_Y + ABOUT_HERO_H + 16.0;
const ABOUT_UPD_CARD_Y: f32 = ABOUT_SEC_UPD_Y + 24.0;
const ABOUT_SEC_STATUS_Y: f32 = ABOUT_UPD_CARD_Y + CARD_H + 16.0;
const ABOUT_STATUS_CARD_Y: f32 = ABOUT_SEC_STATUS_Y + 24.0;

const MED_ENABLE_Y: f32 = TITLEBAR_H + 56.0;
const MED_MODE_Y: f32 = MED_ENABLE_Y + CARD_H + 12.0;
const MED_EXP_Y: f32 = MED_MODE_Y + CARD_H + 14.0;
const MED_EXP_HEADER_H: f32 = 62.0;
const MED_ROW_H: f32 = 38.0;

fn content_bounds(w: f32, pane_w: f32) -> (f32, f32) {
    let pad_l = 20.0;
    let pad_r = 26.0;
    let avail = (w - pane_w - pad_l - pad_r).max(240.0);
    let cw = avail.min(CONTENT_MAX_W);
    let left = pane_w + pad_l + ((avail - cw) * 0.5).max(0.0);
    (left, cw)
}

fn min_rect(w: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: w - 138.0, top: 0.0, right: w - 92.0, bottom: 32.0 }
}

fn max_rect(w: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: w - 92.0, top: 0.0, right: w - 46.0, bottom: 32.0 }
}

fn close_rect(w: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: w - 46.0, top: 0.0, right: w, bottom: 32.0 }
}

fn rail_rect(rw: f32, top: f32, height: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: 6.0, top, right: 6.0 + rw, bottom: top + height }
}

fn card_rect(cx: f32, cw: f32, top: f32, height: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: cx, top, right: cx + cw, bottom: top + height }
}

fn combobox_rect(cx: f32, cw: f32, card_top: f32, width: f32) -> D2D_RECT_F {
    let right = cx + cw - 18.0;
    let top = card_top + (CARD_H - 32.0) * 0.5;
    D2D_RECT_F { left: right - width, top, right, bottom: top + 32.0 }
}

struct MediaExpanderGeom {
    picker_cb: D2D_RECT_F,
    picker_add: D2D_RECT_F,
    list_box: D2D_RECT_F,
    manual_label_y: f32,
    manual_input: D2D_RECT_F,
    manual_add: D2D_RECT_F,
    divider_y: f32,
    body_h: f32,
}

fn media_expander_geom(cx: f32, cw: f32, list_len: usize) -> MediaExpanderGeom {
    let pad = 16.0;
    let btn_w = 78.0;
    let right = cx + cw - pad;
    let body_top = MED_EXP_Y + MED_EXP_HEADER_H;

    let row1_y = body_top + 14.0;
    let picker_cb = D2D_RECT_F {
        left: cx + pad,
        top: row1_y,
        right: right - btn_w - 8.0,
        bottom: row1_y + 34.0,
    };
    let picker_add = D2D_RECT_F {
        left: right - btn_w,
        top: row1_y,
        right,
        bottom: row1_y + 34.0,
    };

    let list_top = row1_y + 46.0;
    let list_h = (list_len.max(1) as f32 * MED_ROW_H + 8.0).max(118.0);
    let list_box = D2D_RECT_F {
        left: cx + pad,
        top: list_top,
        right,
        bottom: list_top + list_h,
    };

    let divider_y = list_box.bottom + 14.0;
    let manual_label_y = divider_y + 10.0;
    let row3_y = manual_label_y + 22.0;
    let manual_input = D2D_RECT_F {
        left: cx + pad,
        top: row3_y,
        right: right - btn_w - 8.0,
        bottom: row3_y + 34.0,
    };
    let manual_add = D2D_RECT_F {
        left: right - btn_w,
        top: row3_y,
        right,
        bottom: row3_y + 34.0,
    };

    let body_h = (manual_input.bottom + 16.0) - body_top;
    MediaExpanderGeom {
        picker_cb,
        picker_add,
        list_box,
        manual_label_y,
        manual_input,
        manual_add,
        divider_y,
        body_h,
    }
}

fn media_remove_btn_rect(list_box: D2D_RECT_F, idx: usize) -> D2D_RECT_F {
    let ry = list_box.top + 4.0 + idx as f32 * MED_ROW_H;
    D2D_RECT_F {
        left: list_box.right - 82.0,
        top: ry + 5.0,
        right: list_box.right - 8.0,
        bottom: ry + MED_ROW_H - 5.0,
    }
}

fn clear_btn_rect(input_r: D2D_RECT_F) -> D2D_RECT_F {
    D2D_RECT_F {
        left: input_r.right - 28.0,
        top: input_r.top + 3.0,
        right: input_r.right - 4.0,
        bottom: input_r.bottom - 3.0,
    }
}

fn about_refresh_btn_rect(cx: f32) -> D2D_RECT_F {
    let top = ABOUT_STATUS_CARD_Y + 44.0 * 4.0 + 16.0;
    D2D_RECT_F { left: cx, top, right: cx + 156.0, bottom: top + 34.0 }
}

fn update_card_actions(
    cx: f32,
    cw: f32,
    top: f32,
    status: &UpdateStatus,
) -> Vec<(D2D_RECT_F, SettingsAction)> {
    let right = cx + cw - 18.0;
    let btn_top = top + (CARD_H - 32.0) * 0.5;
    let btn_bot = btn_top + 32.0;
    match status {
        UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Error(_) => vec![(
            D2D_RECT_F { left: right - 182.0, top: btn_top, right, bottom: btn_bot },
            SettingsAction::CheckForUpdates,
        )],
        UpdateStatus::Available(_) => {
            let install_r = D2D_RECT_F { left: right - 148.0, top: btn_top, right, bottom: btn_bot };
            let recheck_r = D2D_RECT_F {
                left: install_r.left - 38.0,
                top: btn_top,
                right: install_r.left - 6.0,
                bottom: btn_bot,
            };
            vec![
                (recheck_r, SettingsAction::CheckForUpdates),
                (install_r, SettingsAction::InstallUpdate),
            ]
        }
        UpdateStatus::Checking
        | UpdateStatus::Downloading { .. }
        | UpdateStatus::Installing { .. } => Vec::new(),
    }
}

fn dropdown_spec(
    which: OpenDropdown,
    cx: f32,
    cw: f32,
    scroll_y: f32,
    discovered_apps: &[String],
) -> (D2D_RECT_F, Vec<(String, SettingsAction)>) {
    let s = i18n::strings();
    match which {
        OpenDropdown::Position => {
            let mut r = combobox_rect(cx, cw, GEN_POS_Y, 152.0);
            r.top -= scroll_y;
            r.bottom -= scroll_y;
            (
                r,
                vec![
                    (s.pos_left.to_string(), SettingsAction::SetPosition(WidgetPosition::Left)),
                    (s.pos_right.to_string(), SettingsAction::SetPosition(WidgetPosition::Right)),
                ],
            )
        }
        OpenDropdown::Language => {
            let mut r = combobox_rect(cx, cw, GEN_LANG_Y, 152.0);
            r.top -= scroll_y;
            r.bottom -= scroll_y;
            (
                r,
                vec![
                    (s.lang_auto.to_string(), SettingsAction::SetLanguage(AppLanguage::Auto)),
                    ("Türkçe".to_string(), SettingsAction::SetLanguage(AppLanguage::Tr)),
                    ("English".to_string(), SettingsAction::SetLanguage(AppLanguage::En)),
                ],
            )
        }
        OpenDropdown::FilterMode => {
            let mut r = combobox_rect(cx, cw, MED_MODE_Y, 168.0);
            r.top -= scroll_y;
            r.bottom -= scroll_y;
            (
                r,
                vec![
                    (s.whitelist_label.to_string(), SettingsAction::SetFilterMode(FilterMode::Whitelist)),
                    (s.blacklist_label.to_string(), SettingsAction::SetFilterMode(FilterMode::Blacklist)),
                ],
            )
        }
        OpenDropdown::ActiveAppPicker => {
            let g = media_expander_geom(cx, cw, 0);
            let mut r = g.picker_cb;
            r.top -= scroll_y;
            r.bottom -= scroll_y;
            let items = discovered_apps
                .iter()
                .map(|tok| (display_app_name(tok), SettingsAction::SelectActiveApp(tok.clone())))
                .collect();
            (r, items)
        }
        OpenDropdown::None => (D2D_RECT_F::default(), Vec::new()),
    }
}

fn popup_rect(cb: D2D_RECT_F, count: usize, win_h: f32) -> D2D_RECT_F {
    let h = count as f32 * 34.0 + 10.0;
    let mut top = cb.bottom + 4.0;
    if top + h > win_h - 10.0 {
        top = (cb.top - h - 4.0).max(TITLEBAR_H + 4.0);
    }
    D2D_RECT_F {
        left: cb.left,
        top,
        right: cb.right,
        bottom: top + h,
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_settings(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    win: &SettingsWindow,
    theme: &Theme,
    is_max: bool,
    open_t: f32,
    tab_raw_t: f32,
    tab_t: f32,
    tab_from: SettingsTab,
    active_drop: OpenDropdown,
    drop_t: f32,
    p: &SettingsDrawParams<'_>,
) {
    let w = win.width_dip;
    let h = win.height_dip;
    let s = i18n::strings();
    let pane_w = win.current_pane_w();
    let rw = pane_w - 12.0;
    let (cx, cw) = content_bounds(w, pane_w);
    let title_alpha = lerp(0.48, 0.92, win.active_t);

    unsafe {
        rt.BeginDraw();
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        // Clear to transparent so Windows 11 DWM Mica shows behind the veil.
        rt.Clear(Some(&Rgba(0.0, 0.0, 0.0, 0.0).to_d2d()));

        // Sheer vibrant Ruby Velvet tint over Windows 11 Mica Alt backdrop
        let full_r = D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h };
        let (base_top, base_bot, ruby_glow) = if theme.is_light {
            (
                Rgba(0.995, 0.955, 0.965, 0.28),
                Rgba(0.990, 0.905, 0.930, 0.20),
                Rgba(0.882, 0.176, 0.294, 0.09),
            )
        } else {
            (
                Rgba(0.150, 0.015, 0.050, 0.24),
                Rgba(0.450, 0.035, 0.125, 0.18),
                Rgba(0.882, 0.176, 0.294, 0.15),
            )
        };
        if let Ok(bg) = vertical_gradient_brush(rt, 0.0, h, base_top, base_bot) {
            rt.FillRectangle(&full_r, &bg);
        } else if let Ok(vb) = solid_brush(rt, theme.window_veil) {
            rt.FillRectangle(&full_r, &vb);
        }
        if let Ok(rg) = radial_glow_brush(
            rt,
            w * 0.50,
            h * 0.98,
            w * 0.72,
            h * 0.58,
            ruby_glow,
            Rgba(ruby_glow.0, ruby_glow.1, ruby_glow.2, 0.0),
        ) {
            rt.FillRectangle(&full_r, &rg);
        }

        // Titlebar icon (exact 1:1 DPI Fluent app icon) + title text
        draw_app_icon_bmp(rt, win.app_icon_title_bmp.as_ref(), 25.0, 24.0, 19.0);
        draw_simple_text(
            rt,
            "Nuggetly",
            &ctx.fmt_set_titlebar,
            Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, title_alpha),
            D2D_RECT_F { left: 42.0, top: 10.0, right: (w - 148.0).max(120.0), bottom: 38.0 },
        );

        // Native 3-button Windows 11 caption bar
        draw_caption_btn(
            rt,
            ctx,
            min_rect(w),
            "\u{E921}",
            win.hover_f(&SettingsAction::Minimize),
            win.press_f(&SettingsAction::Minimize),
            false,
            theme,
            win.active_t,
        );
        draw_caption_btn(
            rt,
            ctx,
            max_rect(w),
            if is_max { "\u{E923}" } else { "\u{E922}" },
            win.hover_f(&SettingsAction::ToggleMaximize),
            win.press_f(&SettingsAction::ToggleMaximize),
            false,
            theme,
            win.active_t,
        );
        draw_caption_btn(
            rt,
            ctx,
            close_rect(w),
            "\u{E8BB}",
            win.hover_f(&SettingsAction::Close),
            win.press_f(&SettingsAction::Close),
            true,
            theme,
            win.active_t,
        );

        // NavigationView rail
        let label_alpha = ((win.pane_pos - 0.22) / 0.78).clamp(0.0, 1.0);
        draw_nav_item(
            rt,
            ctx,
            rail_rect(rw, TITLEBAR_H + 6.0, 36.0),
            "\u{E700}",
            "",
            false,
            win.hover_f(&SettingsAction::TogglePane),
            win.press_f(&SettingsAction::TogglePane),
            false,
            theme,
            0.0,
        );
        draw_nav_item(
            rt,
            ctx,
            rail_rect(rw, TITLEBAR_H + 52.0, 36.0),
            "\u{E713}",
            s.nav_general,
            win.active_tab == SettingsTab::General,
            win.hover_f(&SettingsAction::SelectTab(SettingsTab::General)),
            win.press_f(&SettingsAction::SelectTab(SettingsTab::General)),
            false,
            theme,
            label_alpha,
        );
        draw_nav_item(
            rt,
            ctx,
            rail_rect(rw, TITLEBAR_H + 92.0, 36.0),
            "\u{E8D6}",
            s.nav_media,
            win.active_tab == SettingsTab::Media,
            win.hover_f(&SettingsAction::SelectTab(SettingsTab::Media)),
            win.press_f(&SettingsAction::SelectTab(SettingsTab::Media)),
            false,
            theme,
            label_alpha,
        );
        draw_nav_item(
            rt,
            ctx,
            rail_rect(rw, TITLEBAR_H + 132.0, 36.0),
            "\u{E946}",
            s.nav_about,
            win.active_tab == SettingsTab::About,
            win.hover_f(&SettingsAction::SelectTab(SettingsTab::About)),
            win.press_f(&SettingsAction::SelectTab(SettingsTab::About)),
            false,
            theme,
            label_alpha,
        );
        if matches!(p.update_status, UpdateStatus::Available(_)) {
            let nav_r = rail_rect(rw, TITLEBAR_H + 132.0, 36.0);
            let dot = D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: (nav_r.right - 12.0).max(nav_r.left + 29.0),
                    y: nav_r.top + 18.0,
                },
                radiusX: 3.5,
                radiusY: 3.5,
            };
            if let Ok(ab) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0)) {
                rt.FillEllipse(&dot, &ab);
            }
        }

        // WinUI 3 Selection Indicator pill with vertical stretch mid-travel
        let ind_y_for = |tab: SettingsTab| -> f32 { TITLEBAR_H + 70.0 + tab.index() as f32 * 40.0 };
        let ind_y = lerp(ind_y_for(tab_from), ind_y_for(win.active_tab), ease_out_expo(tab_raw_t));
        let stretch = if tab_from != win.active_tab {
            (tab_raw_t * std::f32::consts::PI).sin() * 14.0
        } else {
            0.0
        };
        let ind_half = 8.0 + stretch * 0.5;
        let bar = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 6.0,
                top: ind_y - ind_half,
                right: 9.0,
                bottom: ind_y + ind_half,
            },
            radiusX: 1.5,
            radiusY: 1.5,
        };
        if let Ok(ab) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0)) {
            rt.FillRoundedRectangle(&bar, &ab);
        }

        // Bottom rail actions
        draw_nav_item(
            rt,
            ctx,
            rail_rect(rw, h - 88.0, 36.0),
            "\u{E72C}",
            s.refresh_position,
            false,
            win.hover_f(&SettingsAction::Refresh),
            win.press_f(&SettingsAction::Refresh),
            false,
            theme,
            label_alpha,
        );
        draw_nav_item(
            rt,
            ctx,
            rail_rect(rw, h - 48.0, 36.0),
            "\u{E7E8}",
            s.exit,
            false,
            win.hover_f(&SettingsAction::Exit),
            win.press_f(&SettingsAction::Exit),
            true,
            theme,
            label_alpha,
        );

        // Clip scrollable content viewport
        let clip_rect = D2D_RECT_F {
            left: pane_w,
            top: TITLEBAR_H,
            right: w,
            bottom: h,
        };
        rt.PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

        // Entrance + tab slide & fade
        let content_alpha = (open_t * tab_t).clamp(0.0, 1.0);
        let slide_y = (1.0 - tab_t) * 16.0 + (1.0 - open_t) * 10.0;
        let use_layer = content_alpha < 0.999;
        if use_layer {
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: clip_rect,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: content_alpha,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            rt.PushLayer(&params, None);
            let mut lp = params;
            std::mem::ManuallyDrop::drop(&mut lp.geometricMask);
            std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
        }

        rt.SetTransform(&Matrix3x2::translation(0.0, slide_y - win.scroll_y));

        match win.active_tab {
            SettingsTab::General => draw_general_tab(ctx, rt, win, theme, cx, cw, p),
            SettingsTab::Media => draw_media_tab(ctx, rt, win, theme, cx, cw, p),
            SettingsTab::About => draw_about_tab(ctx, rt, win, theme, cx, cw, p),
        }

        rt.SetTransform(&Matrix3x2::identity());
        if use_layer {
            rt.PopLayer();
        }

        // Interactive Fluent scrollbar thumb when content overflows
        if let Some((_track, thumb_r)) = win.scrollbar_geom() {
            let rad = (thumb_r.right - thumb_r.left) * 0.5;
            let thumb = D2D1_ROUNDED_RECT {
                rect: thumb_r,
                radiusX: rad,
                radiusY: rad,
            };
            let alpha = if win.scrollbar_dragging {
                0.62
            } else if win.scrollbar_hover {
                0.48
            } else {
                0.30
            };
            if let Ok(sb) = solid_brush(
                rt,
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, alpha),
            ) {
                rt.FillRoundedRectangle(&thumb, &sb);
            }
        }

        rt.PopAxisAlignedClip();

        // Topmost elevated ComboBox popup overlay
        if active_drop != OpenDropdown::None && drop_t > 0.01 {
            draw_dropdown_popup(ctx, rt, win, theme, active_drop, drop_t, cx, cw, h, p);
        }

        // Bottom-right Toast pill notification
        if let Some((msg, start)) = &win.toast {
            let el = start.elapsed().as_secs_f32();
            let alpha = if el < 0.18 {
                ease_out_cubic(el / 0.18)
            } else if el < TOAST_TOTAL_SECS - 0.32 {
                1.0
            } else {
                1.0 - ease_out_cubic((el - (TOAST_TOTAL_SECS - 0.32)) / 0.32)
            }
            .clamp(0.0, 1.0);
            if alpha > 0.01 {
                draw_toast(ctx, rt, theme, w, h, msg, alpha);
            }
        }

        // Subtle outer 1px window border matching Ruby Velvet theme
        let frame_col = if theme.is_light {
            Rgba(0.82, 0.18, 0.32, 0.22)
        } else {
            Rgba(1.0, 0.44, 0.56, 0.22)
        };
        if !is_max {
            if let Ok(fb) = solid_brush(rt, frame_col) {
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: 0.5,
                            right: w - 0.5,
                            bottom: h - 0.5,
                        },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    &fb,
                    1.0,
                    None,
                );
            }
        }

        let _ = rt.EndDraw(None, None);
    }
}

fn draw_general_tab(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    win: &SettingsWindow,
    theme: &Theme,
    cx: f32,
    cw: f32,
    p: &SettingsDrawParams<'_>,
) {
    let s = i18n::strings();
    draw_simple_text(
        rt,
        s.nav_general,
        &ctx.fmt_set_page_title,
        theme.text_primary,
        D2D_RECT_F { left: cx, top: PAGE_TITLE_Y, right: cx + cw, bottom: PAGE_TITLE_Y + 38.0 },
    );

    // Live Windows 11 Taskbar Preview Card
    draw_taskbar_preview(ctx, rt, win, theme, cx, cw, GEN_PREVIEW_Y, GEN_PREVIEW_H, p);

    // Appearance & Position section
    draw_simple_text(
        rt,
        s.section_appearance,
        &ctx.fmt_set_section,
        theme.text_primary,
        D2D_RECT_F { left: cx + 2.0, top: GEN_SEC_APP_Y, right: cx + cw, bottom: GEN_SEC_APP_Y + 22.0 },
    );

    let pos_cb = combobox_rect(cx, cw, GEN_POS_Y, 152.0);
    draw_card_shell(rt, card_rect(cx, cw, GEN_POS_Y, CARD_H), 0.0, 0.0, theme);
    draw_card_header(
        rt,
        ctx,
        cx,
        GEN_POS_Y,
        CARD_H,
        "\u{E7F4}",
        s.position,
        s.position_desc,
        theme,
        pos_cb.left - 14.0,
    );
    let pos_label = if p.position == WidgetPosition::Left {
        s.pos_left
    } else {
        s.pos_right
    };
    draw_combobox(
        rt,
        ctx,
        pos_cb,
        pos_label,
        win.open_dropdown == OpenDropdown::Position,
        win.hover_f(&SettingsAction::ToggleDropdown(OpenDropdown::Position)),
        win.press_f(&SettingsAction::ToggleDropdown(OpenDropdown::Position)),
        theme,
    );

    draw_toggle_card(
        rt,
        ctx,
        cx,
        cw,
        GEN_LYRICS_Y,
        "\u{E8D6}",
        s.show_lyrics,
        s.lyrics_desc,
        win.lyrics_pos,
        p.show_lyrics,
        win.hover_f(&SettingsAction::ToggleLyrics),
        win.press_f(&SettingsAction::ToggleLyrics),
        theme,
    );

    draw_toggle_card(
        rt,
        ctx,
        cx,
        cw,
        GEN_CONTROLS_Y,
        "\u{E768}",
        s.show_controls,
        s.controls_desc,
        win.controls_pos,
        p.show_controls,
        win.hover_f(&SettingsAction::ToggleControls),
        win.press_f(&SettingsAction::ToggleControls),
        theme,
    );

    // System section
    draw_simple_text(
        rt,
        s.section_behavior,
        &ctx.fmt_set_section,
        theme.text_primary,
        D2D_RECT_F { left: cx + 2.0, top: GEN_SEC_SYS_Y, right: cx + cw, bottom: GEN_SEC_SYS_Y + 22.0 },
    );

    draw_toggle_card(
        rt,
        ctx,
        cx,
        cw,
        GEN_STARTUP_Y,
        "\u{E7E8}",
        s.start_with_windows,
        s.startup_desc,
        win.startup_pos,
        p.startup,
        win.hover_f(&SettingsAction::ToggleStartup),
        win.press_f(&SettingsAction::ToggleStartup),
        theme,
    );

    let lang_cb = combobox_rect(cx, cw, GEN_LANG_Y, 152.0);
    draw_card_shell(rt, card_rect(cx, cw, GEN_LANG_Y, CARD_H), 0.0, 0.0, theme);
    draw_card_header(
        rt,
        ctx,
        cx,
        GEN_LANG_Y,
        CARD_H,
        "\u{E775}",
        s.language,
        s.language_desc,
        theme,
        lang_cb.left - 14.0,
    );
    let lang_label = match p.language {
        AppLanguage::Auto => s.lang_auto,
        AppLanguage::Tr => "Türkçe",
        AppLanguage::En => "English",
    };
    draw_combobox(
        rt,
        ctx,
        lang_cb,
        lang_label,
        win.open_dropdown == OpenDropdown::Language,
        win.hover_f(&SettingsAction::ToggleDropdown(OpenDropdown::Language)),
        win.press_f(&SettingsAction::ToggleDropdown(OpenDropdown::Language)),
        theme,
    );

    draw_update_card(rt, ctx, win, theme, cx, cw, GEN_UPDATE_Y, p);
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_preview(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    win: &SettingsWindow,
    theme: &Theme,
    cx: f32,
    cw: f32,
    top: f32,
    height: f32,
    p: &SettingsDrawParams<'_>,
) {
    let s = i18n::strings();
    let r = card_rect(cx, cw, top, height);
    let rr = D2D1_ROUNDED_RECT {
        rect: r,
        radiusX: CARD_RADIUS,
        radiusY: CARD_RADIUS,
    };

    // Layout geometry computed first so the dynamic spotlight tracks the widget smoothly
    let tb_h = 42.0;
    let tb_top = r.bottom - tb_h;
    let mid_y = tb_top + tb_h * 0.5;
    let center_x = (r.left + r.right) * 0.5;

    // Centered dock: Start + File Explorer + Spotify + Active Nuggetly (4 crisp icons)
    let dock_pitch = 23.0;
    let dock_half = dock_pitch * 1.95; // ~45px each side of center
    let dock_left = center_x - dock_half;
    let dock_right = center_x + dock_half;

    // Right system tray: Wi-Fi + Volume + clock
    let tray_r = r.right - 10.0;
    let tray_left = tray_r - 58.0;

    // Faithful miniature Nuggetly widget position & width (smoothly tracks Left/Right & Lyrics)
    let left_avail = (dock_left - (r.left + 8.0) - 8.0).max(120.0);
    let right_avail = (tray_left - dock_right - 10.0).max(120.0);
    let cur_avail = lerp(left_avail, right_avail, win.preview_pos_x);
    let ctrl_extra = lerp(0.0, 40.0, win.preview_controls_t);
    let desired_w = lerp(122.0, 206.0, win.preview_lyrics_t) + ctrl_extra;
    let widget_w = desired_w.min(cur_avail);
    let left_x = r.left + 8.0;
    let right_x = (tray_left - 8.0 - widget_w).max(dock_right + 8.0);
    let wx = lerp(left_x, right_x, win.preview_pos_x);
    let spot_cx = wx + widget_w * 0.5;

    unsafe {
        // 1. Concept 3 Sky: Deep obsidian-plum backdrop
        let (c_top, c_bot) = if theme.is_light {
            (
                Rgba(0.980, 0.949, 0.961, 1.0),
                Rgba(0.957, 0.898, 0.922, 1.0),
            )
        } else {
            (
                Rgba(0.043, 0.016, 0.035, 1.0), // #0B0409
                Rgba(0.086, 0.024, 0.059, 1.0), // #16060F
            )
        };
        if let Ok(bg) = vertical_gradient_brush(rt, r.top, r.bottom, c_top, c_bot) {
            rt.FillRoundedRectangle(&rr, &bg);
        }

        // Clip all artwork strictly inside the rounded preview card
        rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

        // 2. Dynamic Ruby Spotlight Halo anchored directly above the widget (glides Left <-> Right)
        let spot_col = if theme.is_light {
            Rgba(0.882, 0.176, 0.294, 0.22)
        } else {
            Rgba(0.941, 0.243, 0.369, 0.44)
        };
        if let Ok(sp) = radial_glow_brush(
            rt,
            spot_cx,
            tb_top + 4.0,
            (widget_w * 0.92).max(140.0),
            height * 0.88,
            spot_col,
            Rgba(spot_col.0, spot_col.1, spot_col.2, 0.0),
        ) {
            rt.FillRectangle(&r, &sp);
        }

        // Soft ambient plum counter-glow opposite the widget
        let counter_x = if spot_cx < center_x {
            r.left + cw * 0.78
        } else {
            r.left + cw * 0.22
        };
        let counter_col = if theme.is_light {
            Rgba(0.55, 0.12, 0.28, 0.08)
        } else {
            Rgba(0.361, 0.071, 0.204, 0.28)
        };
        if let Ok(cg) = radial_glow_brush(
            rt,
            counter_x,
            r.top + height * 0.20,
            cw * 0.44,
            height * 0.75,
            counter_col,
            Rgba(counter_col.0, counter_col.1, counter_col.2, 0.0),
        ) {
            rt.FillRectangle(&r, &cg);
        }

        // 3. Three delicate translucent soundwave Bezier arcs across the sky
        let wave_specs = if theme.is_light {
            [
                (0.46_f32, -0.26_f32, 0.28_f32, -0.14_f32, 1.2_f32, Rgba(0.88, 0.18, 0.32, 0.20)),
                (0.56_f32, 0.20_f32, -0.32_f32, -0.06_f32, 1.0_f32, Rgba(0.65, 0.16, 0.34, 0.14)),
                (0.36_f32, 0.22_f32, -0.14_f32, -0.16_f32, 1.0_f32, Rgba(0.94, 0.24, 0.37, 0.12)),
            ]
        } else {
            [
                (0.46_f32, -0.26_f32, 0.28_f32, -0.14_f32, 1.2_f32, Rgba(1.00, 0.44, 0.55, 0.24)),
                (0.56_f32, 0.20_f32, -0.32_f32, -0.06_f32, 1.0_f32, Rgba(1.00, 0.75, 0.81, 0.13)),
                (0.36_f32, 0.22_f32, -0.14_f32, -0.16_f32, 1.0_f32, Rgba(0.94, 0.24, 0.37, 0.13)),
            ]
        };
        for (y0, b1, b2, yend, sw, col) in wave_specs {
            if let Ok(wb) = solid_brush(rt, col) {
                if let Ok(geom) = ctx.d2d_factory.CreatePathGeometry() {
                    if let Ok(sink) = geom.Open() {
                        let base_y = r.top + (tb_top - r.top) * y0;
                        sink.BeginFigure(
                            D2D_POINT_2F { x: r.left - 8.0, y: base_y },
                            D2D1_FIGURE_BEGIN_HOLLOW,
                        );
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: D2D_POINT_2F { x: r.left + cw * 0.24, y: base_y + height * b1 },
                            point2: D2D_POINT_2F { x: r.left + cw * 0.58, y: base_y + height * b2 },
                            point3: D2D_POINT_2F { x: r.right + 8.0, y: base_y + height * yend },
                        });
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        if sink.Close().is_ok() {
                            rt.DrawGeometry(&geom, &wb, sw, None);
                        }
                    }
                }
            }
        }

        // 4. Unified top-right frosted capsule ("● Live · Left · Lyrics on")
        let pos_txt = if p.position == WidgetPosition::Left { s.pos_left } else { s.pos_right };
        let lyr_txt = if p.show_lyrics { s.preview_lyrics_on } else { s.preview_lyrics_off };
        let live_word = if p.language == AppLanguage::Tr || s.preview_label.starts_with("Can") {
            "Canlı"
        } else {
            "Live"
        };
        let status_txt = format!("{live_word} · {pos_txt} · {lyr_txt}");
        let status_w = (status_txt.chars().count() as f32 * 4.7 + 28.0).clamp(96.0, 148.0);
        let pill_r = D2D_RECT_F {
            left: r.right - 12.0 - status_w,
            top: r.top + 10.0,
            right: r.right - 12.0,
            bottom: r.top + 31.0,
        };
        let pill_rr = D2D1_ROUNDED_RECT { rect: pill_r, radiusX: 10.5, radiusY: 10.5 };
        let pill_bg = if theme.is_light {
            Rgba(1.0, 1.0, 1.0, 0.72)
        } else {
            Rgba(0.071, 0.020, 0.047, 0.62)
        };
        let pill_bd = if theme.is_light {
            Rgba(0.82, 0.18, 0.32, 0.18)
        } else {
            Rgba(1.0, 0.70, 0.78, 0.18)
        };
        if let Ok(pb) = solid_brush(rt, pill_bg) {
            rt.FillRoundedRectangle(&pill_rr, &pb);
        }
        if let Ok(pbd) = solid_brush(rt, pill_bd) {
            rt.DrawRoundedRectangle(&pill_rr, &pbd, 1.0, None);
        }
        let dot = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: pill_r.left + 11.0, y: (pill_r.top + pill_r.bottom) * 0.5 },
            radiusX: 2.8,
            radiusY: 2.8,
        };
        if let Ok(db) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0)) {
            rt.FillEllipse(&dot, &db);
        }
        draw_simple_text(
            rt,
            &status_txt,
            &ctx.fmt_set_preview_sub,
            theme.text_primary,
            D2D_RECT_F {
                left: pill_r.left + 19.0,
                top: pill_r.top,
                right: pill_r.right - 9.0,
                bottom: pill_r.bottom,
            },
        );

        // 5. Full-width authentic Windows 11 translucent taskbar + glowing ruby highlight above widget
        let tb_col = if theme.is_light {
            Rgba(0.955, 0.962, 0.978, 0.90)
        } else {
            Rgba(0.039, 0.024, 0.043, 0.90) // #0A060B
        };
        if let Ok(tb) = solid_brush(rt, tb_col) {
            rt.FillRectangle(
                &D2D_RECT_F { left: r.left, top: tb_top, right: r.right, bottom: r.bottom },
                &tb,
            );
        }
        let tb_line_col = if theme.is_light {
            Rgba(0.0, 0.0, 0.0, 0.12)
        } else {
            Rgba(1.0, 0.72, 0.80, 0.15)
        };
        if let Ok(sep) = solid_brush(rt, tb_line_col) {
            rt.DrawLine(
                D2D_POINT_2F { x: r.left, y: tb_top + 0.5 },
                D2D_POINT_2F { x: r.right, y: tb_top + 0.5 },
                &sep,
                1.0,
                None,
            );
        }

        // Dynamic glowing ruby line along taskbar top edge right above the widget
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 0.0).to_d2d(),
            },
            D2D1_GRADIENT_STOP {
                position: 0.5,
                color: Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 0.95).to_d2d(),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 0.0).to_d2d(),
            },
        ];
        if let Ok(stop_col) = rt.CreateGradientStopCollection(
            &stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        ) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: wx, y: tb_top + 0.5 },
                endPoint: D2D_POINT_2F { x: wx + widget_w, y: tb_top + 0.5 },
            };
            if let Ok(hgrad) = rt.CreateLinearGradientBrush(&props, None, &stop_col) {
                rt.DrawLine(
                    D2D_POINT_2F { x: wx, y: tb_top + 0.75 },
                    D2D_POINT_2F { x: wx + widget_w, y: tb_top + 0.75 },
                    &hgrad,
                    1.5,
                    None,
                );
            }
        }

        // 6. Centered Windows 11 Dock: Official Start + File Explorer + Spotify + Active Nuggetly
        let slot_cx = |idx: usize| -> f32 {
            center_x + (idx as f32 - 1.5) * dock_pitch
        };

        // 6a. Official Windows 11 Start Logo (4 crisp equal panes with Fluent blue diagonal gradient)
        let st_cx = slot_cx(0);
        let st_top = mid_y - 7.5;
        let st_left = st_cx - 7.5;
        let st_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: Rgba(0.298, 0.761, 1.0, 1.0).to_d2d(), // #4CC2FF
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: Rgba(0.0, 0.471, 0.831, 1.0).to_d2d(), // #0078D4
            },
        ];
        if let Ok(st_col) = rt.CreateGradientStopCollection(
            &st_stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        ) {
            let st_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: st_left, y: st_top },
                endPoint: D2D_POINT_2F { x: st_left + 15.0, y: st_top + 15.0 },
            };
            if let Ok(sb) = rt.CreateLinearGradientBrush(&st_props, None, &st_col) {
                for (dx, dy) in [(0.0_f32, 0.0_f32), (8.2_f32, 0.0_f32), (0.0_f32, 8.2_f32), (8.2_f32, 8.2_f32)] {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: st_left + dx,
                                top: st_top + dy,
                                right: st_left + dx + 6.8,
                                bottom: st_top + dy + 6.8,
                            },
                            radiusX: 0.9,
                            radiusY: 0.9,
                        },
                        &sb,
                    );
                }
            }
        }

        // 6b. Official Windows 11 File Explorer icon
        draw_app_icon_bmp(rt, win.dock_explorer_bmp.as_ref(), slot_cx(1), mid_y, 17.0);

        // 6c. Official Spotify icon
        draw_app_icon_bmp(rt, win.dock_spotify_bmp.as_ref(), slot_cx(2), mid_y, 16.0);

        // 6d. Active Nuggetly icon with subtle active tile + glowing ruby indicator bar
        let nug_cx = slot_cx(3);
        let nug_tile = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: nug_cx - 11.5,
                top: mid_y - 11.5,
                right: nug_cx + 11.5,
                bottom: mid_y + 11.5,
            },
            radiusX: 4.5,
            radiusY: 4.5,
        };
        if let Ok(ab) = solid_brush(
            rt,
            Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, if theme.is_light { 0.09 } else { 0.11 }),
        ) {
            rt.FillRoundedRectangle(&nug_tile, &ab);
        }
        draw_app_icon_bmp(rt, win.app_icon_title_bmp.as_ref(), nug_cx, mid_y, 16.5);
        if let Ok(ind) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0)) {
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: nug_cx - 4.5,
                        top: r.bottom - 4.0,
                        right: nug_cx + 4.5,
                        bottom: r.bottom - 1.8,
                    },
                    radiusX: 1.1,
                    radiusY: 1.1,
                },
                &ind,
            );
        }

        // 7. Right system tray: Wi-Fi + Volume + clock (18:53)
        draw_simple_text(
            rt,
            "\u{E701}",
            &ctx.fmt_set_preview_icon,
            theme.text_secondary,
            D2D_RECT_F { left: tray_left, top: tb_top, right: tray_left + 13.0, bottom: r.bottom },
        );
        draw_simple_text(
            rt,
            "\u{E767}",
            &ctx.fmt_set_preview_icon,
            theme.text_secondary,
            D2D_RECT_F { left: tray_left + 13.0, top: tb_top, right: tray_left + 26.0, bottom: r.bottom },
        );
        draw_simple_text(
            rt,
            "18:53",
            &ctx.fmt_set_preview_tray,
            theme.text_primary,
            D2D_RECT_F { left: tray_left + 26.0, top: tb_top, right: tray_r, bottom: r.bottom },
        );

        // 8. Faithful Real Nuggetly Taskbar Widget (borderless at rest, NO fake box/eq bars)
        // Always showcases W.D.Y.W.F.M? · The Neighbourhood / What do you want from me?
        let cover_sz = 26.0;
        let cover_cx = wx + 5.0 + cover_sz * 0.5;
        if let Some(bmp) = win.preview_cover_bmp.as_ref() {
            draw_app_icon_bmp(rt, Some(bmp), cover_cx, mid_y, cover_sz);
        }

        let txt_left = wx + 5.0 + cover_sz + 7.0;
        let txt_right = wx + widget_w - lerp(6.0, 42.5, win.preview_controls_t);
        let txt_w = (txt_right - txt_left).max(24.0);
        let lyrics_on = win.preview_lyrics_t > 0.35;

        // Line 1: Two-tone typography matching real widget ("W.D.Y.W.F.M? · The Neighbourhood")
        let title_main = "W.D.Y.W.F.M?";
        let line1_full = if lyrics_on {
            "W.D.Y.W.F.M? · The Neighbourhood"
        } else {
            title_main
        };
        let line1_w: Vec<u16> = line1_full.encode_utf16().collect();
        if let Ok(layout) = ctx.dwrite_factory.CreateTextLayout(
            &line1_w,
            &ctx.fmt_set_preview_title,
            txt_w,
            15.0,
        ) {
            let main_len = title_main.encode_utf16().count() as u32;
            let _ = layout.SetFontWeight(
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_RANGE { startPosition: 0, length: main_len },
            );
            let total_len = line1_w.len() as u32;
            if total_len > main_len {
                let sec_range = DWRITE_TEXT_RANGE {
                    startPosition: main_len,
                    length: total_len - main_len,
                };
                if let Ok(sec_brush) = solid_brush(
                    rt,
                    Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.58),
                ) {
                    let _ = layout.SetDrawingEffect(&sec_brush, sec_range);
                }
            }
            if let Ok(pri_brush) = solid_brush(rt, theme.text_primary) {
                rt.DrawTextLayout(
                    D2D_POINT_2F { x: txt_left, y: mid_y - 13.5 },
                    &layout,
                    &pri_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
        }

        // Line 2: Real crisp lyric line (when lyrics ON) or artist name (when compact)
        let sub_txt = if lyrics_on {
            "What do you want from me?"
        } else {
            "The Neighbourhood"
        };
        let sub_col = if lyrics_on {
            Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.90)
        } else {
            Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.62)
        };
        draw_simple_text(
            rt,
            sub_txt,
            &ctx.fmt_set_preview_sub,
            sub_col,
            D2D_RECT_F {
                left: txt_left,
                top: mid_y - 0.5,
                right: txt_right,
                bottom: mid_y + 13.5,
            },
        );

        // Clean outline Previous, Pause, and Next glyphs matching real taskbar widget
        if win.preview_controls_t > 0.05 {
            let ca = win.preview_controls_t;
            draw_simple_text(
                rt,
                "\u{E892}",
                &ctx.fmt_set_preview_icon,
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.72 * ca),
                D2D_RECT_F {
                    left: wx + widget_w - 40.5,
                    top: mid_y - 12.0,
                    right: wx + widget_w - 27.0,
                    bottom: mid_y + 12.0,
                },
            );
            draw_simple_text(
                rt,
                "\u{E769}",
                &ctx.fmt_set_preview_icon,
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.88 * ca),
                D2D_RECT_F {
                    left: wx + widget_w - 27.0,
                    top: mid_y - 12.0,
                    right: wx + widget_w - 13.5,
                    bottom: mid_y + 12.0,
                },
            );
            draw_simple_text(
                rt,
                "\u{E893}",
                &ctx.fmt_set_preview_icon,
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.72 * ca),
                D2D_RECT_F {
                    left: wx + widget_w - 13.5,
                    top: mid_y - 12.0,
                    right: wx + widget_w,
                    bottom: mid_y + 12.0,
                },
            );
        }

        rt.PopAxisAlignedClip();

        if let Ok(bd) = vertical_gradient_brush(
            rt,
            r.top,
            r.bottom,
            theme.card_border_top,
            theme.card_border_bottom,
        ) {
            rt.DrawRoundedRectangle(&rr, &bd, 1.0, None);
        }
    }
}

fn draw_media_tab(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    win: &SettingsWindow,
    theme: &Theme,
    cx: f32,
    cw: f32,
    p: &SettingsDrawParams<'_>,
) {
    let s = i18n::strings();
    draw_simple_text(
        rt,
        s.nav_media,
        &ctx.fmt_set_page_title,
        theme.text_primary,
        D2D_RECT_F { left: cx, top: PAGE_TITLE_Y, right: cx + cw, bottom: PAGE_TITLE_Y + 38.0 },
    );

    // Card 1: Enable Filtering ToggleSwitch (FluentFlyout AppFilteringPage)
    draw_toggle_card(
        rt,
        ctx,
        cx,
        cw,
        MED_ENABLE_Y,
        "\u{E71C}",
        s.enable_filtering,
        s.enable_filtering_desc,
        win.filter_enabled_pos,
        p.filter_enabled,
        win.hover_f(&SettingsAction::ToggleFilterEnabled),
        win.press_f(&SettingsAction::ToggleFilterEnabled),
        theme,
    );

    // Cards 2 & 3 smoothly dim to 40% opacity when filtering is disabled
    let body_alpha = lerp(0.40, 1.0, win.filter_enabled_pos);
    let dim_layer = body_alpha < 0.999;
    let active_list = p.active_list();
    let g = media_expander_geom(cx, cw, active_list.len());
    let exp_h = MED_EXP_HEADER_H + g.body_h * win.expander_t;

    unsafe {
        if dim_layer {
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: D2D_RECT_F {
                    left: cx - 4.0,
                    top: MED_MODE_Y - 4.0,
                    right: cx + cw + 4.0,
                    bottom: MED_EXP_Y + exp_h + 8.0,
                },
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: body_alpha,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            rt.PushLayer(&params, None);
            let mut lp = params;
            std::mem::ManuallyDrop::drop(&mut lp.geometricMask);
            std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
        }

        // Card 2: Filtering Mode ComboBox
        let mode_cb = combobox_rect(cx, cw, MED_MODE_Y, 168.0);
        draw_card_shell(rt, card_rect(cx, cw, MED_MODE_Y, CARD_H), 0.0, 0.0, theme);
        draw_card_header(
            rt,
            ctx,
            cx,
            MED_MODE_Y,
            CARD_H,
            "\u{E90F}",
            s.filter_mode,
            s.filter_mode_desc,
            theme,
            mode_cb.left - 14.0,
        );
        let mode_label = match p.filter_mode {
            FilterMode::Whitelist => s.whitelist_label,
            FilterMode::Blacklist => s.blacklist_label,
        };
        draw_combobox(
            rt,
            ctx,
            mode_cb,
            mode_label,
            win.open_dropdown == OpenDropdown::FilterMode,
            win.hover_f(&SettingsAction::ToggleDropdown(OpenDropdown::FilterMode)),
            win.press_f(&SettingsAction::ToggleDropdown(OpenDropdown::FilterMode)),
            theme,
        );

        // Card 3: FluentFlyout CardExpander (Allowed Apps or Excluded Apps)
        let exp_rect = card_rect(cx, cw, MED_EXP_Y, exp_h);
        let exp_hov = win.hover_f(&SettingsAction::ToggleFilterExpander);
        draw_card_shell(rt, exp_rect, 0.0, 0.0, theme);

        // Header hover tint
        if exp_hov > 0.01 {
            let hr = D2D1_ROUNDED_RECT {
                rect: card_rect(cx, cw, MED_EXP_Y, MED_EXP_HEADER_H),
                radiusX: CARD_RADIUS,
                radiusY: CARD_RADIUS,
            };
            if let Ok(hb) = solid_brush(
                rt,
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.04 * exp_hov),
            ) {
                rt.FillRoundedRectangle(&hr, &hb);
            }
        }

        let (exp_icon, exp_title, exp_desc, placeholder) = match p.filter_mode {
            FilterMode::Whitelist => (
                "\u{E930}",
                s.allowed_apps_title,
                s.allowed_apps_desc,
                s.placeholder_spotify,
            ),
            FilterMode::Blacklist => (
                "\u{ECE4}",
                s.blocked_apps_title,
                s.blocked_apps_desc,
                s.placeholder_chrome,
            ),
        };
        draw_card_header(
            rt,
            ctx,
            cx,
            MED_EXP_Y,
            MED_EXP_HEADER_H,
            exp_icon,
            exp_title,
            exp_desc,
            theme,
            cx + cw - 86.0,
        );

        // Item count badge + expand/collapse chevron
        let count_str = format!("{}", active_list.len());
        let badge_r = D2D_RECT_F {
            left: cx + cw - 72.0,
            top: MED_EXP_Y + (MED_EXP_HEADER_H - 22.0) * 0.5,
            right: cx + cw - 44.0,
            bottom: MED_EXP_Y + (MED_EXP_HEADER_H + 22.0) * 0.5,
        };
        if let Ok(bb) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 0.16)) {
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 11.0, radiusY: 11.0 },
                &bb,
            );
        }
        draw_simple_text(
            rt,
            &count_str,
            &ctx.fmt_fl_lyric_dim,
            Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0),
            badge_r,
        );
        draw_simple_text(
            rt,
            if win.expander_open { "\u{E70E}" } else { "\u{E70D}" },
            &ctx.fmt_set_icon_chevron,
            theme.text_secondary,
            D2D_RECT_F {
                left: cx + cw - 36.0,
                top: MED_EXP_Y,
                right: cx + cw - 12.0,
                bottom: MED_EXP_Y + MED_EXP_HEADER_H,
            },
        );

        // Clipped expandable body
        if win.expander_t > 0.02 {
            let body_clip = D2D_RECT_F {
                left: cx + 1.0,
                top: MED_EXP_Y + MED_EXP_HEADER_H,
                right: cx + cw - 1.0,
                bottom: exp_rect.bottom - 1.0,
            };
            rt.PushAxisAlignedClip(&body_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

            // Divider under header
            if let Ok(db) = solid_brush(rt, theme.divider) {
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + 1.0, y: MED_EXP_Y + MED_EXP_HEADER_H + 0.5 },
                    D2D_POINT_2F { x: cx + cw - 1.0, y: MED_EXP_Y + MED_EXP_HEADER_H + 0.5 },
                    &db,
                    1.0,
                    None,
                );
            }

            // Row 1: Active media app ComboBox + Accent Primary Add button
            let picker_label = match win.selected_active_app.as_deref() {
                Some(tok) => display_app_name(tok),
                None => s.active_app_picker_hint.to_string(),
            };
            draw_combobox(
                rt,
                ctx,
                g.picker_cb,
                &picker_label,
                win.open_dropdown == OpenDropdown::ActiveAppPicker,
                win.hover_f(&SettingsAction::ToggleDropdown(OpenDropdown::ActiveAppPicker)),
                win.press_f(&SettingsAction::ToggleDropdown(OpenDropdown::ActiveAppPicker)),
                theme,
            );
            // Primary Add button (accent when active session picked, subtle when empty)
            let can_add_picked = win.selected_active_app.is_some();
            let padd_rr = D2D1_ROUNDED_RECT { rect: g.picker_add, radiusX: 5.0, radiusY: 5.0 };
            if can_add_picked {
                let ah = win.hover_f(&SettingsAction::AddSelectedActiveApp);
                let ap = win.press_f(&SettingsAction::AddSelectedActiveApp);
                let ac = blend_rgb(blend_rgb(theme.accent, theme.accent_hover, ah), theme.accent_press, ap);
                if let Ok(ab) = solid_brush(rt, Rgba(ac.0, ac.1, ac.2, 1.0)) {
                    rt.FillRoundedRectangle(&padd_rr, &ab);
                }
                draw_simple_text(rt, s.add_btn, &ctx.fmt_set_body_center, theme.on_accent, g.picker_add);
            } else {
                if let Ok(ab) = solid_brush(rt, Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.06)) {
                    rt.FillRoundedRectangle(&padd_rr, &ab);
                }
                if let Ok(bd) = solid_brush(rt, theme.control_border_top) {
                    rt.DrawRoundedRectangle(&padd_rr, &bd, 1.0, None);
                }
                draw_simple_text(rt, s.add_btn, &ctx.fmt_set_body_center, theme.text_tertiary, g.picker_add);
            }

            // Row 2: Sunken rounded ListBox container
            let lb_rr = D2D1_ROUNDED_RECT { rect: g.list_box, radiusX: 6.0, radiusY: 6.0 };
            let lb_bg = if theme.is_light {
                Rgba(0.0, 0.0, 0.0, 0.03)
            } else {
                Rgba(0.0, 0.0, 0.0, 0.20)
            };
            if let Ok(b) = solid_brush(rt, lb_bg) {
                rt.FillRoundedRectangle(&lb_rr, &b);
            }
            if let Ok(bd) = solid_brush(rt, theme.divider) {
                rt.DrawRoundedRectangle(&lb_rr, &bd, 1.0, None);
            }

            if active_list.is_empty() {
                draw_simple_text(
                    rt,
                    s.list_empty_hint,
                    &ctx.fmt_fl_lyric_dim,
                    theme.text_tertiary,
                    g.list_box,
                );
            } else {
                for (i, tok) in active_list.iter().enumerate() {
                    let ry = g.list_box.top + 4.0 + i as f32 * MED_ROW_H;
                    if i > 0 {
                        if let Ok(db) = solid_brush(rt, theme.divider) {
                            rt.DrawLine(
                                D2D_POINT_2F { x: g.list_box.left + 12.0, y: ry + 0.5 },
                                D2D_POINT_2F { x: g.list_box.right - 12.0, y: ry + 0.5 },
                                &db,
                                1.0,
                                None,
                            );
                        }
                    }
                    let is_live = p.discovered_apps.iter().any(|d| d == tok);
                    let text_left = if is_live {
                        let dot = D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: g.list_box.left + 18.0, y: ry + MED_ROW_H * 0.5 },
                            radiusX: 3.5,
                            radiusY: 3.5,
                        };
                        if let Ok(gb) = solid_brush(rt, Rgba(0.235, 0.796, 0.353, 0.95)) {
                            rt.FillEllipse(&dot, &gb);
                        }
                        g.list_box.left + 30.0
                    } else {
                        g.list_box.left + 14.0
                    };

                    draw_simple_text(
                        rt,
                        &display_app_name(tok),
                        &ctx.fmt_set_body,
                        theme.text_primary,
                        D2D_RECT_F {
                            left: text_left,
                            top: ry,
                            right: g.list_box.right - 90.0,
                            bottom: ry + MED_ROW_H,
                        },
                    );

                    // Transparent Remove button (soft red tint on hover)
                    let rm_r = media_remove_btn_rect(g.list_box, i);
                    let rm_act = SettingsAction::RemoveFilterApp(tok.clone());
                    let rm_hov = win.hover_f(&rm_act);
                    let rm_prs = win.press_f(&rm_act);
                    if rm_hov > 0.01 {
                        if let Ok(hb) = solid_brush(
                            rt,
                            Rgba(0.86, 0.24, 0.22, (0.14 - rm_prs * 0.04) * rm_hov),
                        ) {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: rm_r, radiusX: 5.0, radiusY: 5.0 },
                                &hb,
                            );
                        }
                    }
                    let rm_col = blend_rgba(
                        theme.text_secondary,
                        Rgba(0.95, 0.38, 0.36, 0.98),
                        rm_hov,
                    );
                    draw_simple_text(rt, s.remove_btn, &ctx.fmt_fl_lyric_dim, rm_col, rm_r);
                }
            }

            // Row 3: Hairline divider + Manual entry ("Can't find your app? Type it below:")
            if let Ok(db) = solid_brush(rt, theme.divider) {
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + 16.0, y: g.divider_y + 0.5 },
                    D2D_POINT_2F { x: cx + cw - 16.0, y: g.divider_y + 0.5 },
                    &db,
                    1.0,
                    None,
                );
            }
            draw_simple_text(
                rt,
                s.add_manually_label,
                &ctx.fmt_set_caption,
                theme.text_secondary,
                D2D_RECT_F {
                    left: cx + 16.0,
                    top: g.manual_label_y,
                    right: cx + cw - 16.0,
                    bottom: g.manual_label_y + 18.0,
                },
            );

            let input_r = g.manual_input;
            let irr = D2D1_ROUNDED_RECT { rect: input_r, radiusX: 5.0, radiusY: 5.0 };
            let input_bg = if win.input_focused {
                if theme.is_light {
                    Rgba(1.0, 1.0, 1.0, 0.96)
                } else {
                    Rgba(0.11, 0.11, 0.13, 0.88)
                }
            } else {
                theme.control_bg
            };
            if let Ok(b) = solid_brush(rt, input_bg) {
                rt.FillRoundedRectangle(&irr, &b);
            }
            if let Ok(bd) = vertical_gradient_brush(
                rt,
                input_r.top,
                input_r.bottom,
                theme.control_border_top,
                theme.control_border_bottom,
            ) {
                rt.DrawRoundedRectangle(&irr, &bd, 1.0, None);
            }

            // Center-outward focus accent bar
            if win.focus_bar_t > 0.01 {
                let mid = (input_r.left + input_r.right) * 0.5;
                let half = (input_r.right - input_r.left - 4.0) * 0.5 * win.focus_bar_t;
                if let Ok(ab) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0)) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: mid - half, y: input_r.bottom - 1.0 },
                        D2D_POINT_2F { x: mid + half, y: input_r.bottom - 1.0 },
                        &ab,
                        2.0,
                        None,
                    );
                }
            }

            let show_clear = !win.custom_input.is_empty();
            let right_pad = if show_clear { 30.0 } else { 10.0 };
            let text_r = D2D_RECT_F {
                left: input_r.left + 12.0,
                top: input_r.top,
                right: input_r.right - right_pad,
                bottom: input_r.bottom,
            };
            let display_txt = if win.custom_input.is_empty() && !win.input_focused {
                placeholder.to_string()
            } else if win.input_focused && win.caret_visible {
                format!("{}|", win.custom_input)
            } else {
                win.custom_input.clone()
            };
            let txt_col = if win.custom_input.is_empty() && !win.input_focused {
                theme.text_tertiary
            } else {
                theme.text_primary
            };
            draw_simple_text(rt, &display_txt, &ctx.fmt_set_body, txt_col, text_r);

            if show_clear {
                let clr = clear_btn_rect(input_r);
                let hov = win.hover_f(&SettingsAction::ClearCustomInput);
                if hov > 0.01 {
                    if let Ok(hb) = solid_brush(
                        rt,
                        Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.09 * hov),
                    ) {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: clr, radiusX: 4.0, radiusY: 4.0 },
                            &hb,
                        );
                    }
                }
                draw_simple_text(rt, "\u{E711}", &ctx.fmt_set_icon_chevron, theme.text_secondary, clr);
            }

            // Secondary Standard Add button
            let add_hov = win.hover_f(&SettingsAction::AddCustomApp);
            let add_prs = win.press_f(&SettingsAction::AddCustomApp);
            let add_bg = blend_rgba(
                blend_rgba(theme.control_bg, theme.control_bg_hover, add_hov),
                theme.control_bg_press,
                add_prs,
            );
            let arr = D2D1_ROUNDED_RECT { rect: g.manual_add, radiusX: 5.0, radiusY: 5.0 };
            if let Ok(b) = solid_brush(rt, add_bg) {
                rt.FillRoundedRectangle(&arr, &b);
            }
            if let Ok(bd) = vertical_gradient_brush(
                rt,
                g.manual_add.top,
                g.manual_add.bottom,
                theme.control_border_top,
                theme.control_border_bottom,
            ) {
                rt.DrawRoundedRectangle(&arr, &bd, 1.0, None);
            }
            draw_simple_text(rt, s.add_btn, &ctx.fmt_set_body_center, theme.text_primary, g.manual_add);

            rt.PopAxisAlignedClip();
        }

        if dim_layer {
            rt.PopLayer();
        }
    }
}

fn draw_about_tab(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    win: &SettingsWindow,
    theme: &Theme,
    cx: f32,
    cw: f32,
    p: &SettingsDrawParams<'_>,
) {
    let s = i18n::strings();
    draw_simple_text(
        rt,
        s.nav_about,
        &ctx.fmt_set_page_title,
        theme.text_primary,
        D2D_RECT_F { left: cx, top: PAGE_TITLE_Y, right: cx + cw, bottom: PAGE_TITLE_Y + 38.0 },
    );

    // Hero identity card
    let hero_y = ABOUT_HERO_Y;
    let hero_h = ABOUT_HERO_H;
    draw_card_shell(rt, card_rect(cx, cw, hero_y, hero_h), 0.0, 0.0, theme);
    draw_app_icon_bmp(rt, win.app_icon_hero_bmp.as_ref(), cx + 40.0, hero_y + hero_h * 0.5, 44.0);
    draw_simple_text(
        rt,
        "Nuggetly",
        &ctx.fmt_set_body_strong,
        theme.text_primary,
        D2D_RECT_F { left: cx + 76.0, top: hero_y + 18.0, right: cx + 144.0, bottom: hero_y + 42.0 },
    );

    // Accent version pill badge (centered text, snug to title)
    unsafe {
        let badge_r = D2D_RECT_F { left: cx + 146.0, top: hero_y + 20.0, right: cx + 198.0, bottom: hero_y + 40.0 };
        let badge = D2D1_ROUNDED_RECT {
            rect: badge_r,
            radiusX: 10.0,
            radiusY: 10.0,
        };
        if let Ok(bb) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 0.18)) {
            rt.FillRoundedRectangle(&badge, &bb);
        }
        draw_simple_text(
            rt,
            concat!("v", env!("CARGO_PKG_VERSION")),
            &ctx.fmt_fl_time_l,
            Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0),
            D2D_RECT_F { left: badge_r.left + 10.0, top: badge_r.top, right: badge_r.right - 6.0, bottom: badge_r.bottom },
        );
    }

    draw_simple_text(
        rt,
        s.about_subtitle,
        &ctx.fmt_set_card_desc,
        theme.text_secondary,
        D2D_RECT_F { left: cx + 76.0, top: hero_y + 44.0, right: cx + cw - 18.0, bottom: hero_y + 66.0 },
    );

    // Updates section
    draw_simple_text(
        rt,
        s.section_updates,
        &ctx.fmt_set_section,
        theme.text_primary,
        D2D_RECT_F {
            left: cx + 2.0,
            top: ABOUT_SEC_UPD_Y,
            right: cx + cw,
            bottom: ABOUT_SEC_UPD_Y + 22.0,
        },
    );
    draw_update_card(rt, ctx, win, theme, cx, cw, ABOUT_UPD_CARD_Y, p);

    // System & Status section
    let sec_y = ABOUT_SEC_STATUS_Y;
    draw_simple_text(
        rt,
        s.about_status_title,
        &ctx.fmt_set_section,
        theme.text_primary,
        D2D_RECT_F { left: cx + 2.0, top: sec_y, right: cx + cw, bottom: sec_y + 22.0 },
    );

    let info_y = ABOUT_STATUS_CARD_Y;
    let row_h = 44.0;
    let theme_val = if p.is_light { s.about_theme_light } else { s.about_theme_dark };
    let filter_val = if !p.filter_enabled {
        s.state_off.to_string()
    } else {
        match p.filter_mode {
            FilterMode::Whitelist => format!("{} ({})", s.whitelist_label, p.allowed_apps.len()),
            FilterMode::Blacklist => format!("{} ({})", s.blacklist_label, p.blocked_apps.len()),
        }
    };
    let track_val = if p.track_active && !p.track_title.trim().is_empty() {
        format!("{} — {}", p.track_title, p.track_artist)
    } else {
        s.about_idle.to_string()
    };
    let rows: [(&str, String, bool); 4] = [
        (s.about_theme, theme_val.to_string(), true),
        (s.about_active_filter, filter_val, false),
        (s.about_engine, s.about_engine_val.to_string(), false),
        (s.about_active_track, track_val, false),
    ];

    draw_card_shell(rt, card_rect(cx, cw, info_y, row_h * rows.len() as f32), 0.0, 0.0, theme);
    unsafe {
        for (i, (label, val, show_swatch)) in rows.iter().enumerate() {
            let ry = info_y + i as f32 * row_h;
            if i > 0 {
                if let Ok(db) = solid_brush(rt, theme.divider) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: cx + 16.0, y: ry + 0.5 },
                        D2D_POINT_2F { x: cx + cw - 16.0, y: ry + 0.5 },
                        &db,
                        1.0,
                        None,
                    );
                }
            }
            draw_simple_text(
                rt,
                label,
                &ctx.fmt_set_body,
                theme.text_primary,
                D2D_RECT_F { left: cx + 18.0, top: ry, right: cx + 210.0, bottom: ry + row_h },
            );
            let val_right = if *show_swatch { cx + cw - 40.0 } else { cx + cw - 18.0 };
            draw_simple_text(
                rt,
                val,
                &ctx.fmt_set_caption_right,
                theme.text_secondary,
                D2D_RECT_F { left: cx + 210.0, top: ry, right: val_right, bottom: ry + row_h },
            );
            if *show_swatch {
                let sw = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx + cw - 25.0, y: ry + row_h * 0.5 },
                    radiusX: 7.0,
                    radiusY: 7.0,
                };
                if let Ok(ab) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0)) {
                    rt.FillEllipse(&sw, &ab);
                }
            }
        }
    }

    // Quick action Standard Button
    let btn_ref = about_refresh_btn_rect(cx);
    draw_standard_btn(
        rt,
        ctx,
        btn_ref,
        "\u{E72C}",
        s.refresh_position,
        win.hover_f(&SettingsAction::Refresh),
        win.press_f(&SettingsAction::Refresh),
        theme,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_dropdown_popup(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    win: &SettingsWindow,
    theme: &Theme,
    which: OpenDropdown,
    drop_t: f32,
    cx: f32,
    cw: f32,
    win_h: f32,
    p: &SettingsDrawParams<'_>,
) {
    let s = i18n::strings();
    let (cb, items) = dropdown_spec(which, cx, cw, win.scroll_y, p.discovered_apps);
    let mut pr = popup_rect(cb, items.len().max(1), win_h);
    let shift = (1.0 - drop_t) * -8.0;
    pr.top += shift;
    pr.bottom += shift;

    unsafe {
        // Multi-layer soft shadow matching WinUI 3 Flyout elevation
        for (expand, a) in [(8.0, 0.06), (4.0, 0.10), (1.5, 0.12)] {
            let sr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: pr.left - expand,
                    top: pr.top - expand * 0.4 + 3.0,
                    right: pr.right + expand,
                    bottom: pr.bottom + expand + 3.0,
                },
                radiusX: 9.0,
                radiusY: 9.0,
            };
            if let Ok(sb) = solid_brush(rt, Rgba(0.0, 0.0, 0.0, a * drop_t)) {
                rt.FillRoundedRectangle(&sr, &sb);
            }
        }

        let prr = D2D1_ROUNDED_RECT { rect: pr, radiusX: 8.0, radiusY: 8.0 };
        let mut pbg = theme.popup_bg;
        pbg.3 *= drop_t;
        if let Ok(b) = solid_brush(rt, pbg) {
            rt.FillRoundedRectangle(&prr, &b);
        }
        let mut pbd = theme.popup_border;
        pbd.3 *= drop_t;
        if let Ok(bd) = solid_brush(rt, pbd) {
            rt.DrawRoundedRectangle(&prr, &bd, 1.0, None);
        }

        if items.is_empty() {
            draw_simple_text(
                rt,
                s.no_active_sessions,
                &ctx.fmt_fl_lyric_dim,
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.52 * drop_t),
                pr,
            );
            return;
        }

        for (i, (label, act)) in items.iter().enumerate() {
            let ir = D2D_RECT_F {
                left: pr.left + 5.0,
                top: pr.top + 5.0 + i as f32 * 34.0,
                right: pr.right - 5.0,
                bottom: pr.top + 5.0 + (i + 1) as f32 * 34.0,
            };
            let is_sel = match act {
                SettingsAction::SetPosition(v) => *v == p.position,
                SettingsAction::SetLanguage(v) => *v == p.language,
                SettingsAction::SetFilterMode(v) => *v == p.filter_mode,
                SettingsAction::SelectActiveApp(tok) => {
                    win.selected_active_app.as_deref() == Some(tok.as_str())
                }
                _ => false,
            };
            let hov = win.hover_f(act);
            let bg_a = (if is_sel { 0.09 } else { 0.0 } + hov * 0.06).min(0.16) * drop_t;
            if bg_a > 0.005 {
                if let Ok(hb) = solid_brush(
                    rt,
                    Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, bg_a),
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: ir, radiusX: 5.0, radiusY: 5.0 },
                        &hb,
                    );
                }
            }
            if is_sel {
                let mid = (ir.top + ir.bottom) * 0.5;
                let pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: ir.left + 2.0,
                        top: mid - 7.5,
                        right: ir.left + 5.0,
                        bottom: mid + 7.5,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                if let Ok(ab) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, drop_t)) {
                    rt.FillRoundedRectangle(&pill, &ab);
                }
            }
            let is_live_picker = matches!(act, SettingsAction::SelectActiveApp(_));
            if is_live_picker {
                let dot = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: ir.right - 14.0, y: (ir.top + ir.bottom) * 0.5 },
                    radiusX: 3.5,
                    radiusY: 3.5,
                };
                if let Ok(gb) = solid_brush(rt, Rgba(0.235, 0.796, 0.353, 0.92 * drop_t)) {
                    rt.FillEllipse(&dot, &gb);
                }
            }
            draw_simple_text(
                rt,
                label,
                if is_sel { &ctx.fmt_set_body_strong } else { &ctx.fmt_set_body },
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, (if is_sel { 0.96 } else { 0.84 }) * drop_t),
                D2D_RECT_F {
                    left: ir.left + 12.0,
                    top: ir.top,
                    right: ir.right - if is_live_picker { 26.0 } else { 8.0 },
                    bottom: ir.bottom,
                },
            );
        }
    }
}

fn draw_toast(
    ctx: &RenderContext,
    rt: &ID2D1RenderTarget,
    theme: &Theme,
    w: f32,
    h: f32,
    msg: &str,
    alpha: f32,
) {
    let tw = 248.0_f32.min(w - 40.0);
    let th = 36.0;
    let shift = (1.0 - alpha) * 8.0;
    let rect = D2D_RECT_F {
        left: w - tw - 20.0,
        top: h - th - 18.0 + shift,
        right: w - 20.0,
        bottom: h - 18.0 + shift,
    };
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: 8.0, radiusY: 8.0 };
    unsafe {
        let mut bg = theme.popup_bg;
        bg.3 *= alpha;
        if let Ok(b) = solid_brush(rt, bg) {
            rt.FillRoundedRectangle(&rr, &b);
        }
        if let Ok(bd) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 0.55 * alpha)) {
            rt.DrawRoundedRectangle(&rr, &bd, 1.0, None);
        }
        draw_simple_text(
            rt,
            "\u{E73E}",
            &ctx.fmt_set_icon_check,
            Rgba(theme.accent.0, theme.accent.1, theme.accent.2, alpha),
            D2D_RECT_F { left: rect.left + 10.0, top: rect.top, right: rect.left + 28.0, bottom: rect.bottom },
        );
        draw_simple_text(
            rt,
            msg,
            &ctx.fmt_set_caption,
            Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.92 * alpha),
            D2D_RECT_F { left: rect.left + 32.0, top: rect.top, right: rect.right - 12.0, bottom: rect.bottom },
        );
    }
}

fn draw_app_icon_bmp(
    rt: &ID2D1RenderTarget,
    bmp: Option<&ID2D1Bitmap>,
    cx: f32,
    cy: f32,
    size: f32,
) {
    let Some(bmp) = bmp else {
        return;
    };
    let half = size * 0.5;
    let dst = D2D_RECT_F {
        left: cx - half,
        top: cy - half,
        right: cx + half,
        bottom: cy + half,
    };
    unsafe {
        rt.DrawBitmap(
            bmp,
            Some(&dst),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_caption_btn(
    rt: &ID2D1RenderTarget,
    ctx: &RenderContext,
    rect: D2D_RECT_F,
    glyph: &str,
    hov: f32,
    prs: f32,
    close: bool,
    theme: &Theme,
    active_t: f32,
) {
    unsafe {
        if close {
            let a = (hov * 0.96).max(prs);
            if a > 0.005 {
                let col = blend_rgb((0.769, 0.169, 0.110), (0.698, 0.141, 0.086), prs);
                if let Ok(b) = solid_brush(rt, Rgba(col.0, col.1, col.2, a)) {
                    rt.FillRectangle(&rect, &b);
                }
            }
        } else {
            let a = (hov * 0.08 - prs * 0.03).max(0.0);
            if a > 0.005 {
                if let Ok(b) = solid_brush(
                    rt,
                    Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, a),
                ) {
                    rt.FillRectangle(&rect, &b);
                }
            }
        }
        let base_a = lerp(0.45, 0.90, active_t);
        let col = if close && (hov > 0.25 || prs > 0.1) {
            Rgba(1.0, 1.0, 1.0, 1.0)
        } else {
            Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, base_a)
        };
        draw_simple_text(rt, glyph, &ctx.fmt_set_icon_caption, col, rect);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_nav_item(
    rt: &ID2D1RenderTarget,
    ctx: &RenderContext,
    rect: D2D_RECT_F,
    glyph: &str,
    label: &str,
    active: bool,
    hov: f32,
    prs: f32,
    danger: bool,
    theme: &Theme,
    label_alpha: f32,
) {
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: 6.0, radiusY: 6.0 };
    unsafe {
        if active {
            if let Ok(b) = solid_brush(rt, theme.nav_active) {
                rt.FillRoundedRectangle(&rr, &b);
            }
        } else if danger && hov > 0.01 {
            if let Ok(b) = solid_brush(rt, Rgba(0.82, 0.20, 0.18, 0.22 * hov)) {
                rt.FillRoundedRectangle(&rr, &b);
            }
        } else if hov > 0.01 {
            let mut bg = theme.nav_hover;
            bg.3 *= hov * (1.0 - prs * 0.3);
            if let Ok(b) = solid_brush(rt, bg) {
                rt.FillRoundedRectangle(&rr, &b);
            }
        }

        let icon_r = D2D_RECT_F { left: rect.left, top: rect.top, right: rect.left + 40.0, bottom: rect.bottom };
        let icon_a = if active { 0.98 } else { lerp(0.76, 0.94, hov) };
        let icon_col = if danger && hov > 0.3 {
            Rgba(0.98, 0.44, 0.42, 0.96)
        } else {
            Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, icon_a)
        };
        draw_simple_text(rt, glyph, &ctx.fmt_set_icon_nav, icon_col, icon_r);

        if label_alpha > 0.01 && !label.is_empty() {
            let txt_col = if active {
                theme.text_primary
            } else {
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, lerp(0.76, 0.94, hov) * label_alpha)
            };
            draw_simple_text(
                rt,
                label,
                if active { &ctx.fmt_set_body_strong } else { &ctx.fmt_set_body },
                txt_col,
                D2D_RECT_F { left: rect.left + 42.0, top: rect.top, right: rect.right - 8.0, bottom: rect.bottom },
            );
        }
    }
}

fn draw_card_shell(rt: &ID2D1RenderTarget, rect: D2D_RECT_F, hov: f32, prs: f32, theme: &Theme) {
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: CARD_RADIUS, radiusY: CARD_RADIUS };
    let bg = blend_rgba(blend_rgba(theme.card_bg, theme.card_bg_hover, hov), theme.card_bg_press, prs);
    unsafe {
        if let Ok(b) = solid_brush(rt, bg) {
            rt.FillRoundedRectangle(&rr, &b);
        }
        if let Ok(bd) = vertical_gradient_brush(
            rt,
            rect.top,
            rect.bottom,
            theme.card_border_top,
            theme.card_border_bottom,
        ) {
            rt.DrawRoundedRectangle(&rr, &bd, 1.0, None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_card_header(
    rt: &ID2D1RenderTarget,
    ctx: &RenderContext,
    cx: f32,
    top: f32,
    height: f32,
    icon: &str,
    title: &str,
    desc: &str,
    theme: &Theme,
    right: f32,
) {
    draw_simple_text(
        rt,
        icon,
        &ctx.fmt_set_icon_card,
        Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.88),
        D2D_RECT_F { left: cx + 16.0, top, right: cx + 48.0, bottom: top + height },
    );
    draw_simple_text(
        rt,
        title,
        &ctx.fmt_set_card_title,
        theme.text_primary,
        D2D_RECT_F { left: cx + 56.0, top: top + 9.0, right, bottom: top + 31.0 },
    );
    draw_simple_text(
        rt,
        desc,
        &ctx.fmt_set_card_desc,
        theme.text_secondary,
        D2D_RECT_F { left: cx + 56.0, top: top + 31.0, right, bottom: top + 51.0 },
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_combobox(
    rt: &ID2D1RenderTarget,
    ctx: &RenderContext,
    rect: D2D_RECT_F,
    text: &str,
    open: bool,
    hov: f32,
    prs: f32,
    theme: &Theme,
) {
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: 5.0, radiusY: 5.0 };
    let fill = blend_rgba(
        blend_rgba(theme.control_bg, theme.control_bg_hover, if open { 1.0 } else { hov }),
        theme.control_bg_press,
        prs,
    );
    unsafe {
        if let Ok(b) = solid_brush(rt, fill) {
            rt.FillRoundedRectangle(&rr, &b);
        }
        if let Ok(bd) = vertical_gradient_brush(
            rt,
            rect.top,
            rect.bottom,
            theme.control_border_top,
            theme.control_border_bottom,
        ) {
            rt.DrawRoundedRectangle(&rr, &bd, 1.0, None);
        }
        draw_simple_text(
            rt,
            text,
            &ctx.fmt_set_body,
            theme.text_primary,
            D2D_RECT_F { left: rect.left + 12.0, top: rect.top, right: rect.right - 28.0, bottom: rect.bottom },
        );
        let chev_shift = if open { 1.5 } else { prs * 1.2 };
        draw_simple_text(
            rt,
            "\u{E70D}",
            &ctx.fmt_set_icon_chevron,
            theme.text_secondary,
            D2D_RECT_F {
                left: rect.right - 28.0,
                top: rect.top + chev_shift,
                right: rect.right - 8.0,
                bottom: rect.bottom + chev_shift,
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_toggle_card(
    rt: &ID2D1RenderTarget,
    ctx: &RenderContext,
    cx: f32,
    cw: f32,
    top: f32,
    icon: &str,
    title: &str,
    desc: &str,
    pos: f32,
    is_on: bool,
    hov: f32,
    prs: f32,
    theme: &Theme,
) {
    let s = i18n::strings();
    let tx = cx + cw - 18.0 - 44.0;
    draw_card_shell(rt, card_rect(cx, cw, top, CARD_H), hov, prs, theme);
    draw_card_header(rt, ctx, cx, top, CARD_H, icon, title, desc, theme, tx - 64.0);

    // Authentic WinUI 3 state label ("Açık" / "Kapalı" or "On" / "Off")
    draw_simple_text(
        rt,
        if is_on { s.state_on } else { s.state_off },
        &ctx.fmt_set_caption_right,
        theme.text_secondary,
        D2D_RECT_F { left: tx - 62.0, top, right: tx - 12.0, bottom: top + CARD_H },
    );

    let ty = top + (CARD_H - 22.0) * 0.5;
    let track = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: tx, top: ty, right: tx + 44.0, bottom: ty + 22.0 },
        radiusX: 11.0,
        radiusY: 11.0,
    };
    unsafe {
        if pos > 0.01 {
            let ac = blend_rgb(theme.accent, theme.accent_hover, hov);
            if let Ok(tb) = solid_brush(rt, Rgba(ac.0, ac.1, ac.2, pos)) {
                rt.FillRoundedRectangle(&track, &tb);
            }
        }
        if pos < 0.99 {
            if let Ok(bd) = solid_brush(
                rt,
                Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.56 * (1.0 - pos)),
            ) {
                rt.DrawRoundedRectangle(&track, &bd, 1.25, None);
            }
        }

        // Knob with WinUI 3 hover enlarge + press horizontal pill stretch
        let kx = lerp(tx + 11.0, tx + 33.0, pos);
        let base_r = lerp(6.0, 6.5, pos) + hov * 1.0;
        let rx = base_r + prs * 2.2;
        let ry = base_r - prs * 0.3;
        let knob = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: kx, y: ty + 11.0 },
            radiusX: rx,
            radiusY: ry,
        };
        let off_col = if theme.is_light {
            Rgba(0.08, 0.08, 0.09, 0.68)
        } else {
            Rgba(0.84, 0.86, 0.90, 0.88)
        };
        let knob_col = blend_rgba(off_col, theme.on_accent, pos);
        if let Ok(kb) = solid_brush(rt, knob_col) {
            rt.FillEllipse(&knob, &kb);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_standard_btn(
    rt: &ID2D1RenderTarget,
    ctx: &RenderContext,
    rect: D2D_RECT_F,
    glyph: &str,
    label: &str,
    hov: f32,
    prs: f32,
    theme: &Theme,
) {
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: 5.0, radiusY: 5.0 };
    let bg = blend_rgba(blend_rgba(theme.control_bg, theme.control_bg_hover, hov), theme.control_bg_press, prs);
    unsafe {
        if let Ok(b) = solid_brush(rt, bg) {
            rt.FillRoundedRectangle(&rr, &b);
        }
        if let Ok(bd) = vertical_gradient_brush(
            rt,
            rect.top,
            rect.bottom,
            theme.control_border_top,
            theme.control_border_bottom,
        ) {
            rt.DrawRoundedRectangle(&rr, &bd, 1.0, None);
        }
        draw_simple_text(
            rt,
            glyph,
            &ctx.fmt_set_icon_check,
            theme.text_primary,
            D2D_RECT_F { left: rect.left + 12.0, top: rect.top, right: rect.left + 28.0, bottom: rect.bottom },
        );
        draw_simple_text(
            rt,
            label,
            &ctx.fmt_set_body,
            theme.text_primary,
            D2D_RECT_F { left: rect.left + 32.0, top: rect.top, right: rect.right - 10.0, bottom: rect.bottom },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_accent_btn(
    rt: &ID2D1RenderTarget,
    ctx: &RenderContext,
    rect: D2D_RECT_F,
    glyph: &str,
    label: &str,
    hov: f32,
    prs: f32,
    theme: &Theme,
) {
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: 5.0, radiusY: 5.0 };
    let base = blend_rgb(theme.accent, theme.accent_hover, hov);
    let rgb = blend_rgb(base, theme.accent_press, prs);
    unsafe {
        if let Ok(b) = solid_brush(rt, Rgba(rgb.0, rgb.1, rgb.2, 0.96)) {
            rt.FillRoundedRectangle(&rr, &b);
        }
        if let Ok(bd) = solid_brush(rt, Rgba(1.0, 1.0, 1.0, 0.16)) {
            rt.DrawRoundedRectangle(&rr, &bd, 1.0, None);
        }
        draw_simple_text(
            rt,
            glyph,
            &ctx.fmt_set_icon_check,
            theme.on_accent,
            D2D_RECT_F { left: rect.left + 12.0, top: rect.top, right: rect.left + 28.0, bottom: rect.bottom },
        );
        draw_simple_text(
            rt,
            label,
            &ctx.fmt_set_body_strong,
            theme.on_accent,
            D2D_RECT_F { left: rect.left + 32.0, top: rect.top, right: rect.right - 10.0, bottom: rect.bottom },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_update_card(
    rt: &ID2D1RenderTarget,
    ctx: &RenderContext,
    win: &SettingsWindow,
    theme: &Theme,
    cx: f32,
    cw: f32,
    top: f32,
    p: &SettingsDrawParams<'_>,
) {
    let s = i18n::strings();
    let is_tr = i18n::is_turkish();
    let current_ver = env!("CARGO_PKG_VERSION");
    let last_str = p
        .last_update_check
        .map(|ts| {
            format!(
                " · {}: {}",
                s.update_last_checked,
                updater::format_last_checked(ts, updater::now_unix_secs(), is_tr)
            )
        })
        .unwrap_or_default();

    let (icon, title, desc, progress_frac): (&str, String, String, Option<f32>) =
        match p.update_status {
            UpdateStatus::Idle => (
                "\u{E895}",
                s.update_title_idle.to_string(),
                if last_str.is_empty() {
                    format!("v{current_ver} · {}", s.update_desc_daily)
                } else {
                    format!("v{current_ver}{last_str}")
                },
                None,
            ),
            UpdateStatus::Checking => (
                "\u{E895}",
                s.update_title_checking.to_string(),
                s.update_desc_checking.to_string(),
                None,
            ),
            UpdateStatus::UpToDate => (
                "\u{E930}",
                s.update_title_uptodate.to_string(),
                if last_str.is_empty() {
                    format!("v{current_ver} · {}", s.update_desc_uptodate)
                } else {
                    format!("v{current_ver}{last_str}")
                },
                None,
            ),
            UpdateStatus::Available(info) => (
                "\u{E896}",
                format!("{}: v{}", s.update_title_available, info.version),
                format!("v{current_ver} → v{} · {}", info.version, s.update_desc_available),
                None,
            ),
            UpdateStatus::Downloading { version, percent } => (
                "\u{E896}",
                format!("{} v{version}", s.update_title_downloading),
                format!("{percent}%"),
                Some((*percent as f32 / 100.0).clamp(0.0, 1.0)),
            ),
            UpdateStatus::Installing { version } => (
                "\u{E72C}",
                format!("{} (v{version})", s.update_title_installing),
                s.update_desc_installing.to_string(),
                Some(1.0),
            ),
            UpdateStatus::Error(err) => {
                let msg = match err {
                    UpdateErrorKind::Network => s.update_err_network.to_string(),
                    UpdateErrorKind::HttpStatus(code) => format!("{} ({code})", s.update_err_http),
                    UpdateErrorKind::InvalidResponse
                    | UpdateErrorKind::AssetNotFound
                    | UpdateErrorKind::UntrustedUrl
                    | UpdateErrorKind::InvalidBinary => s.update_err_invalid.to_string(),
                    UpdateErrorKind::IoFailed => s.update_err_io.to_string(),
                };
                ("\u{EA39}", s.update_title_error.to_string(), msg, None)
            }
        };

    let right = cx + cw - 18.0;
    let btn_top = top + (CARD_H - 32.0) * 0.5;
    let btn_bot = btn_top + 32.0;
    let text_right = match p.update_status {
        UpdateStatus::Available(_) => right - 200.0,
        UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Error(_) => right - 196.0,
        UpdateStatus::Checking => right - 166.0,
        UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. } => right - 84.0,
    };

    draw_card_shell(rt, card_rect(cx, cw, top, CARD_H), 0.0, 0.0, theme);
    draw_card_header(rt, ctx, cx, top, CARD_H, icon, &title, &desc, theme, text_right);

    match p.update_status {
        UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Error(_) => {
            let btn_r = D2D_RECT_F { left: right - 182.0, top: btn_top, right, bottom: btn_bot };
            draw_standard_btn(
                rt,
                ctx,
                btn_r,
                "\u{E895}",
                s.update_btn_check,
                win.hover_f(&SettingsAction::CheckForUpdates),
                win.press_f(&SettingsAction::CheckForUpdates),
                theme,
            );
        }
        UpdateStatus::Available(_) => {
            let install_r = D2D_RECT_F { left: right - 148.0, top: btn_top, right, bottom: btn_bot };
            let recheck_r = D2D_RECT_F {
                left: install_r.left - 38.0,
                top: btn_top,
                right: install_r.left - 6.0,
                bottom: btn_bot,
            };
            // Icon-only recheck button
            let rr = D2D1_ROUNDED_RECT { rect: recheck_r, radiusX: 5.0, radiusY: 5.0 };
            let hov = win.hover_f(&SettingsAction::CheckForUpdates);
            let prs = win.press_f(&SettingsAction::CheckForUpdates);
            let bg = blend_rgba(
                blend_rgba(theme.control_bg, theme.control_bg_hover, hov),
                theme.control_bg_press,
                prs,
            );
            unsafe {
                if let Ok(b) = solid_brush(rt, bg) {
                    rt.FillRoundedRectangle(&rr, &b);
                }
                if let Ok(bd) = vertical_gradient_brush(
                    rt,
                    recheck_r.top,
                    recheck_r.bottom,
                    theme.control_border_top,
                    theme.control_border_bottom,
                ) {
                    rt.DrawRoundedRectangle(&rr, &bd, 1.0, None);
                }
                draw_simple_text(rt, "\u{E72C}", &ctx.fmt_set_icon_check, theme.text_primary, recheck_r);
            }
            draw_accent_btn(
                rt,
                ctx,
                install_r,
                "\u{E896}",
                s.update_btn_install,
                win.hover_f(&SettingsAction::InstallUpdate),
                win.press_f(&SettingsAction::InstallUpdate),
                theme,
            );
        }
        UpdateStatus::Checking => {
            let btn_r = D2D_RECT_F { left: right - 152.0, top: btn_top, right, bottom: btn_bot };
            draw_standard_btn(rt, ctx, btn_r, "\u{E72C}", s.update_btn_checking, 0.0, 0.0, theme);
        }
        UpdateStatus::Downloading { percent, .. } => {
            let pill_r = D2D_RECT_F { left: right - 68.0, top: btn_top + 4.0, right, bottom: btn_bot - 4.0 };
            let rr = D2D1_ROUNDED_RECT { rect: pill_r, radiusX: 12.0, radiusY: 12.0 };
            unsafe {
                if let Ok(b) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 0.18)) {
                    rt.FillRoundedRectangle(&rr, &b);
                }
                draw_simple_text(
                    rt,
                    &format!("{percent}%"),
                    &ctx.fmt_fl_lyric_dim,
                    Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0),
                    pill_r,
                );
            }
        }
        UpdateStatus::Installing { .. } => {
            let pill_r = D2D_RECT_F { left: right - 54.0, top: btn_top + 4.0, right, bottom: btn_bot - 4.0 };
            let rr = D2D1_ROUNDED_RECT { rect: pill_r, radiusX: 12.0, radiusY: 12.0 };
            unsafe {
                if let Ok(b) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 0.18)) {
                    rt.FillRoundedRectangle(&rr, &b);
                }
                draw_simple_text(
                    rt,
                    "...",
                    &ctx.fmt_fl_lyric_dim,
                    Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0),
                    pill_r,
                );
            }
        }
    }

    if let Some(frac) = progress_frac {
        let bar_l = cx + 14.0;
        let bar_r = cx + cw - 14.0;
        let bar_y = top + CARD_H - 6.0;
        let track = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: bar_l, top: bar_y, right: bar_r, bottom: bar_y + 3.0 },
            radiusX: 1.5,
            radiusY: 1.5,
        };
        let fill_r = bar_l + (bar_r - bar_l) * frac;
        let fill = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: bar_l, top: bar_y, right: fill_r.max(bar_l + 3.0), bottom: bar_y + 3.0 },
            radiusX: 1.5,
            radiusY: 1.5,
        };
        unsafe {
            if let Ok(tb) = solid_brush(rt, Rgba(theme.ink_primary, theme.ink_primary, theme.ink_primary, 0.14)) {
                rt.FillRoundedRectangle(&track, &tb);
            }
            if let Ok(fb) = solid_brush(rt, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, 1.0)) {
                rt.FillRoundedRectangle(&fill, &fb);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Easing, math, and Win32 helpers
// ---------------------------------------------------------------------------

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_out_quint(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(5)
}

pub fn ease_out_expo(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 { 1.0 } else { 1.0 - 2.0_f32.powf(-10.0 * t) }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smooth_step(cur: f32, target: f32, rate: f32, dt: f32, anim: &mut bool) -> f32 {
    let diff = (target - cur).abs();
    if diff < 0.002 {
        target
    } else {
        *anim = true;
        let k = 1.0 - (-rate * dt).exp();
        cur + (target - cur) * k
    }
}

fn blend_rgb(a: (f32, f32, f32), b: (f32, f32, f32), t: f32) -> (f32, f32, f32) {
    (lerp(a.0, b.0, t), lerp(a.1, b.1, t), lerp(a.2, b.2, t))
}

fn blend_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba(lerp(a.0, b.0, t), lerp(a.1, b.1, t), lerp(a.2, b.2, t), lerp(a.3, b.3, t))
}

fn poll_anim<T: Copy>(slot: &mut Option<(Instant, T)>, secs: f32, active: &mut bool) -> Option<(f32, T)> {
    let (start, payload) = (*slot)?;
    let t = (start.elapsed().as_secs_f32() / secs).clamp(0.0, 1.0);
    if t < 1.0 {
        *active = true;
        Some((t, payload))
    } else {
        *slot = None;
        None
    }
}

fn poll_bool_anim(
    slot: &mut Option<(Instant, bool)>,
    secs: f32,
    target: bool,
    ease: fn(f32) -> f32,
    active: &mut bool,
) -> f32 {
    let target_f = if target { 1.0 } else { 0.0 };
    if let Some((t, from)) = poll_anim(slot, secs, active) {
        let from_f = if from { 1.0 } else { 0.0 };
        lerp(from_f, target_f, ease(t))
    } else {
        target_f
    }
}

fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return None;
        }
        let mut out = None;
        if let Ok(handle) = GetClipboardData(CF_UNICODETEXT_FMT) {
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while len < 128 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                out = Some(String::from_utf16_lossy(slice));
                let _ = GlobalUnlock(hglobal);
            }
        }
        let _ = CloseClipboard();
        out
    }
}

pub(crate) fn disable_nc_theme_drawing(hwnd: HWND) {
    #[repr(C)]
    struct WtaOptions {
        flags: u32,
        mask: u32,
    }
    type SetWtaFn = unsafe extern "system" fn(HWND, u32, *const WtaOptions, u32) -> i32;
    const WTA_NONCLIENT: u32 = 1;
    // WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON | WTNCA_NOSYSMENU | WTNCA_NOMIRRORHELP
    const WTNCA_ALL: u32 = 0x0F;

    unsafe {
        let uxtheme = to_wide_null("uxtheme.dll");
        let Ok(hmod) = LoadLibraryW(PCWSTR(uxtheme.as_ptr())) else {
            return;
        };
        if let Some(proc_fn) = GetProcAddress(hmod, s!("SetWindowThemeAttribute")) {
            let func: SetWtaFn = std::mem::transmute(proc_fn);
            let opts = WtaOptions {
                flags: WTNCA_ALL,
                mask: WTNCA_ALL,
            };
            let _ = func(
                hwnd,
                WTA_NONCLIENT,
                &opts,
                std::mem::size_of::<WtaOptions>() as u32,
            );
        }
    }
}

pub fn nc_hit_test_geom(x: f32, y: f32, w: f32, h: f32, maximized: bool) -> isize {
    if !maximized {
        let edge = 6.0;
        let left = x < edge;
        let right = x >= w - edge;
        let top = y < edge;
        let bottom = y >= h - edge;
        if top && left {
            return HTTOPLEFT as isize;
        }
        if top && right {
            return HTTOPRIGHT as isize;
        }
        if bottom && left {
            return HTBOTTOMLEFT as isize;
        }
        if bottom && right {
            return HTBOTTOMRIGHT as isize;
        }
        if left {
            return HTLEFT as isize;
        }
        if right {
            return HTRIGHT as isize;
        }
        if top {
            return HTTOP as isize;
        }
        if bottom {
            return HTBOTTOM as isize;
        }
    }
    if y >= 0.0 && y < 44.0 && x >= 0.0 && x < w - 138.0 {
        return HTCAPTION as isize;
    }
    HTCLIENT as isize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_and_lerp_bounds() {
        assert!((ease_out_cubic(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-6);
        assert!(ease_out_cubic(0.5) > 0.8);
        assert!((ease_out_quint(1.0) - 1.0).abs() < 1e-6);
        assert!((ease_out_expo(1.0) - 1.0).abs() < 1e-6);
        assert!((lerp(10.0, 30.0, 0.25) - 15.0).abs() < 1e-6);
    }

    #[test]
    fn nc_hit_test_edges_and_titlebar() {
        assert_eq!(nc_hit_test_geom(2.0, 2.0, 840.0, 580.0, false), HTTOPLEFT as isize);
        assert_eq!(nc_hit_test_geom(838.0, 578.0, 840.0, 580.0, false), HTBOTTOMRIGHT as isize);
        assert_eq!(nc_hit_test_geom(2.0, 200.0, 840.0, 580.0, false), HTLEFT as isize);
        assert_eq!(nc_hit_test_geom(200.0, 20.0, 840.0, 580.0, false), HTCAPTION as isize);
        assert_eq!(nc_hit_test_geom(800.0, 16.0, 840.0, 580.0, false), HTCLIENT as isize);
        assert_eq!(nc_hit_test_geom(2.0, 200.0, 840.0, 580.0, true), HTCLIENT as isize);
        assert_eq!(nc_hit_test_geom(2.0, 2.0, 1920.0, 1032.0, true), HTCAPTION as isize);
        assert_eq!(nc_hit_test_geom(1850.0, 16.0, 1920.0, 1032.0, true), HTCLIENT as isize);
        assert_eq!(nc_hit_test_geom(200.0, 20.0, 1920.0, 1032.0, true), HTCAPTION as isize);
    }

    #[test]
    fn content_bounds_normal_and_maximized() {
        let (left_norm, cw_norm) = content_bounds(840.0, PANE_EXPANDED_W);
        assert!((left_norm - (PANE_EXPANDED_W + 20.0)).abs() < 1e-4);
        assert!((cw_norm - (840.0 - PANE_EXPANDED_W - 46.0)).abs() < 1e-4);

        let (left_max, cw_max) = content_bounds(1920.0, PANE_EXPANDED_W);
        assert!((cw_max - CONTENT_MAX_W).abs() < 1e-4);
        let avail = 1920.0 - PANE_EXPANDED_W - 46.0;
        let expected_left = PANE_EXPANDED_W + 20.0 + (avail - CONTENT_MAX_W) * 0.5;
        assert!((left_max - expected_left).abs() < 1e-4);
    }
}
