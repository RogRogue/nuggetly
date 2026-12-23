use crate::renderer::{
    draw_taskbar_widget, point_in_rect, LayeredSurface, MarqueeState, RenderContext,
    TaskbarDrawParams, TaskbarMetrics,
};
use crate::settings::{self, CompactTaskbarMode, TaskbarTarget, WidgetPosition};
use crate::state::to_wide_null;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, FindWindowExW, FindWindowW, GetClassNameW,
    GetParent, GetWindow, GetWindowRect, IsWindow, IsWindowVisible, LoadCursorW, RegisterClassW,
    RegisterWindowMessageW, SetParent, SetWindowPos, ShowWindow, GW_HWNDPREV, HWND_TOP, IDC_HAND,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WNDCLASSW, WS_CHILD,
    WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

pub const COMPACT_WIDTH_DIP: f32 = 316.0;
pub const EXPANDED_WIDTH_DIP: f32 = 374.0;
pub const COMPACT_MINIMAL_WIDTH_DIP: f32 = 228.0;
pub const EXPANDED_MINIMAL_WIDTH_DIP: f32 = 286.0;
/// Small-taskbar variants: narrower because controls, cover and text are denser.
pub const SMALL_COMPACT_WIDTH_DIP: f32 = 240.0;
pub const SMALL_EXPANDED_WIDTH_DIP: f32 = 296.0;
pub const SMALL_COMPACT_MINIMAL_WIDTH_DIP: f32 = 174.0;
pub const SMALL_EXPANDED_MINIMAL_WIDTH_DIP: f32 = 220.0;
/// Single-line small-taskbar variants: title only, no second row.
pub const SMALL_SINGLE_WIDTH_DIP: f32 = 212.0;
pub const SMALL_SINGLE_MINIMAL_WIDTH_DIP: f32 = 148.0;
pub const WIDGET_HEIGHT_DIP: f32 = 40.0;
pub const SMALL_WIDGET_HEIGHT_DIP: f32 = 32.0;
pub const SMALL_MIN_HEIGHT_DIP: f32 = 24.0;
pub const SMALL_MAX_HEIGHT_DIP: f32 = 32.0;
/// A Windows 11 taskbar shorter than this (in DIPs) is treated as small mode
/// (default is 48 dip; small taskbar is 32 dip at 100% scale).
pub const SMALL_TASKBAR_THRESHOLD_DIP: f32 = 44.0;
pub const LEFT_MARGIN_DIP: f32 = 12.0;
pub const SMALL_LEFT_MARGIN_DIP: f32 = 8.0;

const PRIMARY_TASKBAR_CLASS: &str = "Shell_TrayWnd";
const SECONDARY_TASKBAR_CLASS: &str = "Shell_SecondaryTrayWnd";

pub struct TaskbarWidget {
    pub hwnd: HWND,
    pub tray_hwnd: HWND,
    pub surface: LayeredSurface,
    pub scale: f32,
    /// Width used for layout/rendering (shrinks when controls are hidden).
    pub width_dip: f32,
    /// Width of the window/surface (stays at the controls-visible width so the
    /// empty area where controls appear still receives mouse hover/click input).
    pub hit_width_dip: f32,
    pub height_dip: f32,
    pub compact: bool,
    pub compact_single_line: bool,
    pub show_cover: bool,
    pub show_progress_bar: bool,
    pub show_visualizer: bool,
    pub background_opacity: u32,
    pub hidden_for_fullscreen: bool,
    pub position: WidgetPosition,
    pub volume_hud: Option<(u32, Instant)>,
    pub client_x: i32,
    pub client_y: i32,
    pub visible: bool,
    pub tracking_mouse: bool,

    pub is_hovered: bool,
    pub hover_alpha: f32,
    pub hover_anim_target: f32,
    pub hover_anim_start: Option<Instant>,
    pub hover_anim_from: f32,
    pub hover_prev: bool,
    pub press_prev: bool,
    pub hover_play: bool,
    pub press_play: bool,
    pub hover_next: bool,
    pub press_next: bool,
    pub press_body: bool,

    pub fade_in_start: Option<Instant>,
    pub slide_anim_start: Option<Instant>,
    pub top_marquee: MarqueeState,
    pub bottom_marquee: MarqueeState,

    last_left_px: i32,
    last_top_px: i32,
    last_w_px: i32,
    last_h_px: i32,
}

impl TaskbarWidget {
    pub fn new(
        ctx: &RenderContext,
        wndproc: unsafe extern "system" fn(
            HWND,
            u32,
            WPARAM,
            LPARAM,
        ) -> windows::Win32::Foundation::LRESULT,
        tray_hwnd: HWND,
    ) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class_name = to_wide_null("NuggetyBar");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                log::debug!(
                    target: "taskbar",
                    "RegisterClassW (widget) failed (last error {})",
                    windows::Win32::Foundation::GetLastError().0
                );
            }

            let dpi = get_dpi(tray_hwnd);
            let scale = dpi / 96.0;
            let w_px = (COMPACT_WIDTH_DIP * scale).round() as i32;
            let h_px = (WIDGET_HEIGHT_DIP * scale).round() as i32;

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(to_wide_null("Nuggety").as_ptr()),
                WS_POPUP,
                0,
                0,
                w_px,
                h_px,
                HWND::default(),
                None,
                hinst,
                None,
            )?;

            // Switch WS_POPUP -> WS_CHILD before parenting to Shell_TrayWnd (FluentFlyout model).
            let style = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWL_STYLE,
            );
            let new_style = (style & !(WS_POPUP.0 as isize))
                | (WS_CHILD.0 as isize)
                | (WS_CLIPSIBLINGS.0 as isize);
            windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWL_STYLE,
                new_style,
            );

            if !tray_hwnd.0.is_null() && IsWindow(tray_hwnd).as_bool() {
                let _ = SetParent(hwnd, tray_hwnd);
            }
            let _ = ShowWindow(hwnd, SW_HIDE);

            let surface = LayeredSurface::new(ctx, w_px, h_px, dpi)?;

            Ok(Self {
                hwnd,
                tray_hwnd,
                surface,
                scale,
                width_dip: COMPACT_WIDTH_DIP,
                hit_width_dip: COMPACT_WIDTH_DIP,
                height_dip: WIDGET_HEIGHT_DIP,
                compact: false,
                compact_single_line: false,
                show_cover: true,
                show_progress_bar: false,
                show_visualizer: false,
                background_opacity: 0,
                hidden_for_fullscreen: false,
                position: settings::get_widget_position(),
                volume_hud: None,
                client_x: 0,
                client_y: 0,
                visible: false,
                tracking_mouse: false,
                is_hovered: false,
                hover_alpha: 0.0,
                hover_anim_target: 0.0,
                hover_anim_start: None,
                hover_anim_from: 0.0,
                hover_prev: false,
                press_prev: false,
                hover_play: false,
                press_play: false,
                hover_next: false,
                press_next: false,
                press_body: false,
                fade_in_start: None,
                slide_anim_start: None,
                top_marquee: MarqueeState::default(),
                bottom_marquee: MarqueeState::default(),
                last_left_px: i32::MIN,
                last_top_px: i32::MIN,
                last_w_px: i32::MIN,
                last_h_px: i32::MIN,
            })
        }
    }

    /// Re-points an existing widget window at another taskbar (topology changed).
    pub fn retarget(&mut self, ctx: &RenderContext, tray_hwnd: HWND, cover_bytes: Option<&[u8]>) {
        self.tray_hwnd = tray_hwnd;
        unsafe {
            if !tray_hwnd.0.is_null() && IsWindow(tray_hwnd).as_bool() {
                let _ = SetParent(self.hwnd, tray_hwnd);
            }
        }
        self.visible = false;
        self.is_hovered = false;
        self.hover_alpha = 0.0;
        self.hover_anim_start = None;
        self.last_w_px = i32::MIN;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.ensure_surface(ctx, cover_bytes);
    }

    pub fn tray_alive(&self) -> bool {
        !self.tray_hwnd.0.is_null() && unsafe { IsWindow(self.tray_hwnd).as_bool() }
    }

    pub fn metrics(&self) -> TaskbarMetrics {
        TaskbarMetrics::new(self.width_dip, self.height_dip, self.compact)
            .with_single_line(self.single_line())
            .with_show_cover(self.show_cover)
    }

    /// Single-line layout is active only in compact/small mode when requested.
    pub fn single_line(&self) -> bool {
        self.compact && self.compact_single_line
    }

    /// Controls are shown when enabled globally, or temporarily revealed while hovered.
    /// When the visualizer is enabled, playback controls are hidden at rest and
    /// revealed only on hover (the visualizer takes their slot at rest).
    pub fn effective_show_controls(&self, controls_enabled: bool, show_visualizer: bool) -> bool {
        effective_show_controls_for(controls_enabled, show_visualizer, self.is_hovered)
    }

    /// Horizontal offset of the rendered layout inside the wider hit surface.
    /// Right-positioned widgets grow leftward, so the minimal layout stays
    /// right-aligned until controls are revealed.
    pub fn layout_offset_x_dip(&self) -> f32 {
        match self.position {
            WidgetPosition::Right => (self.hit_width_dip - self.width_dip).max(0.0),
            WidgetPosition::Left => 0.0,
        }
    }

    /// Left edge of the visible layout in parent-client coordinates, used to anchor the flyout.
    pub fn visible_client_x(&self) -> i32 {
        self.client_x + (self.layout_offset_x_dip() * self.scale).round() as i32
    }

    /// Re-evaluates the compact layout from the user setting and the live taskbar height.
    /// Returns true if the effective layout (compact flag or height) changed.
    pub fn apply_compact_mode(
        &mut self,
        ctx: &RenderContext,
        mode: CompactTaskbarMode,
        cover_bytes: Option<&[u8]>,
    ) -> bool {
        if !self.tray_alive() {
            return false;
        }
        let tray_dip = self.tray_height_dip();
        let small_detected = tray_dip
            .map(|h| h < SMALL_TASKBAR_THRESHOLD_DIP)
            .unwrap_or(false);
        let compact = match mode {
            CompactTaskbarMode::Auto => small_detected,
            CompactTaskbarMode::Always => true,
            CompactTaskbarMode::Never => false,
        };
        let height_dip = if compact {
            match tray_dip {
                Some(h) if small_detected => {
                    (h - 4.0).clamp(SMALL_MIN_HEIGHT_DIP, SMALL_MAX_HEIGHT_DIP)
                }
                _ => SMALL_WIDGET_HEIGHT_DIP,
            }
        } else {
            WIDGET_HEIGHT_DIP
        };
        let changed = compact != self.compact || (height_dip - self.height_dip).abs() > 0.2;
        if changed {
            self.compact = compact;
            self.height_dip = height_dip;
            self.hover_prev = false;
            self.press_prev = false;
            self.hover_play = false;
            self.press_play = false;
            self.hover_next = false;
            self.press_next = false;
            self.press_body = false;
            self.ensure_surface(ctx, cover_bytes);
            self.last_w_px = i32::MIN;
        }
        changed
    }

    pub(crate) fn tray_height_dip(&self) -> Option<f32> {
        if self.tray_hwnd.0.is_null() || unsafe { !IsWindow(self.tray_hwnd).as_bool() } {
            return None;
        }
        let scale = get_dpi(self.tray_hwnd) / 96.0;
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.tray_hwnd, &mut rect) }.is_err() {
            return None;
        }
        let h = rect.bottom - rect.top;
        if h <= 0 {
            None
        } else {
            Some(h as f32 / scale)
        }
    }

    /// Sets the layout width and the (larger or equal) hit/surface width.
    /// The surface only resizes when the hit width changes; layout width changes
    /// just re-render the existing surface.
    pub fn set_widths(
        &mut self,
        ctx: &RenderContext,
        width_dip: f32,
        hit_width_dip: f32,
        cover_bytes: Option<&[u8]>,
    ) {
        let hit_width_dip = hit_width_dip.max(width_dip);
        let layout_changed = (self.width_dip - width_dip).abs() >= 0.5;
        let hit_changed = (self.hit_width_dip - hit_width_dip).abs() >= 0.5;
        if !layout_changed && !hit_changed {
            return;
        }
        if layout_changed {
            self.width_dip = width_dip;
        }
        if hit_changed {
            self.hit_width_dip = hit_width_dip;
            self.last_w_px = i32::MIN; // force SetWindowPos
        }
        self.ensure_surface(ctx, cover_bytes);
    }

    pub fn ensure_surface(&mut self, ctx: &RenderContext, cover_bytes: Option<&[u8]>) {
        let dpi = get_dpi(self.tray_hwnd);
        let scale = dpi / 96.0;
        let w_px = (self.hit_width_dip * scale).round() as i32;
        let h_px = (self.height_dip * scale).round() as i32;
        if (scale - self.scale).abs() > 0.01
            || self.surface.width != w_px
            || self.surface.height != h_px
        {
            if let Ok(mut ns) = LayeredSurface::new(ctx, w_px, h_px, dpi) {
                ns.set_cover(ctx, cover_bytes, 64);
                self.surface = ns;
                self.scale = scale;
                self.last_w_px = i32::MIN;
            }
        }
    }

    pub fn sync_parent_and_position(
        &mut self,
        ctx: &RenderContext,
        has_active_track: bool,
        cover_bytes: Option<&[u8]>,
    ) -> bool {
        if self.hidden_for_fullscreen {
            self.hide();
            return false;
        }
        unsafe {
            if !self.tray_alive() {
                self.hide();
                return false;
            }

            if GetParent(self.hwnd).unwrap_or_default() != self.tray_hwnd {
                let _ = SetParent(self.hwnd, self.tray_hwnd);
                self.last_w_px = i32::MIN;
            }

            if !has_active_track {
                self.hide();
                return true;
            }

            self.ensure_surface(ctx, cover_bytes);

            let mut tray_rect = RECT::default();
            if GetWindowRect(self.tray_hwnd, &mut tray_rect).is_err() {
                return false;
            }
            let tray_h = tray_rect.bottom - tray_rect.top;
            if tray_h <= 0 {
                return false;
            }

            let margin_dip = if self.compact {
                SMALL_LEFT_MARGIN_DIP
            } else {
                LEFT_MARGIN_DIP
            };
            let w_px = self.surface.width;
            let h_px = self.surface.height;
            let tray_w = tray_rect.right - tray_rect.left;
            let left_px = match self.position {
                WidgetPosition::Left => (margin_dip * self.scale).round() as i32,
                WidgetPosition::Right => {
                    let notify = FindWindowExW(
                        self.tray_hwnd,
                        HWND::default(),
                        PCWSTR(to_wide_null("TrayNotifyWnd").as_ptr()),
                        PCWSTR::null(),
                    )
                    .unwrap_or_default();
                    let mut nrect = RECT::default();
                    let gap = (10.0 * self.scale).round() as i32;
                    let anchor_right = if !notify.0.is_null()
                        && GetWindowRect(notify, &mut nrect).is_ok()
                        && nrect.left > tray_rect.left
                    {
                        nrect.left - tray_rect.left
                    } else {
                        (tray_w - (240.0 * self.scale).round() as i32).max(w_px + gap)
                    };
                    (anchor_right - w_px - gap).max((margin_dip * self.scale).round() as i32)
                }
            };
            let top_px = ((tray_h - h_px) / 2).max(0);
            self.client_x = left_px;
            self.client_y = top_px;

            let rect_unchanged = left_px == self.last_left_px
                && top_px == self.last_top_px
                && w_px == self.last_w_px
                && h_px == self.last_h_px;
            let already_top_vis = IsWindowVisible(self.hwnd).as_bool()
                && GetWindow(self.hwnd, GW_HWNDPREV)
                    .unwrap_or_default()
                    .0
                    .is_null();

            if !rect_unchanged || !already_top_vis {
                self.last_left_px = left_px;
                self.last_top_px = top_px;
                self.last_w_px = w_px;
                self.last_h_px = h_px;
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOP,
                    left_px,
                    top_px,
                    w_px,
                    h_px,
                    SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_SHOWWINDOW,
                );
            }

            if !self.visible {
                self.visible = true;
                self.fade_in_start = Some(Instant::now());
            }

            true
        }
    }

    pub fn hide(&mut self) {
        let was_visible = self.visible;
        self.visible = false;
        self.fade_in_start = None;
        self.is_hovered = false;
        self.hover_alpha = 0.0;
        self.hover_anim_start = None;
        self.hover_anim_target = 0.0;
        self.tracking_mouse = false;
        self.volume_hud = None;
        self.hover_prev = false;
        self.press_prev = false;
        self.hover_play = false;
        self.press_play = false;
        self.hover_next = false;
        self.press_next = false;
        self.press_body = false;
        if was_visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn hide_for_fullscreen(&mut self) {
        self.hidden_for_fullscreen = true;
        self.hide();
    }

    pub fn restore_from_fullscreen(&mut self) {
        self.hidden_for_fullscreen = false;
    }

    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        if self.is_hovered == hovered {
            return false;
        }
        self.is_hovered = hovered;
        self.hover_anim_from = self.hover_alpha;
        self.hover_anim_target = if hovered { 1.0 } else { 0.0 };
        self.hover_anim_start = Some(Instant::now());
        if !hovered {
            self.hover_prev = false;
            self.press_prev = false;
            self.hover_play = false;
            self.press_play = false;
            self.hover_next = false;
            self.press_next = false;
            self.press_body = false;
        }
        true
    }

    pub fn update_button_hover(&mut self, x_dip: f32, y_dip: f32, show_controls: bool) -> bool {
        let m = self.metrics();
        let (hr, hp, hn) = if show_controls {
            (
                point_in_rect(x_dip, y_dip, m.prev_rect()),
                point_in_rect(x_dip, y_dip, m.play_rect()),
                point_in_rect(x_dip, y_dip, m.next_rect()),
            )
        } else {
            (false, false, false)
        };
        let changed = hr != self.hover_prev || hp != self.hover_play || hn != self.hover_next;
        self.hover_prev = hr;
        self.hover_play = hp;
        self.hover_next = hn;
        changed
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        ctx: &RenderContext,
        title: &str,
        artist: &str,
        lyrics_mode: bool,
        show_controls: bool,
        bottom_text: &str,
        bottom_is_instrumental: bool,
        is_playing: bool,
        position_ms: i64,
        duration_ms: i64,
        timed_lyric_ms: Option<i64>,
        is_light: bool,
        accent_rgb: Option<(f32, f32, f32)>,
        visualizer_levels: [f32; crate::visualizer::BAR_COUNT],
        reduced_motion: bool,
        high_contrast: bool,
    ) -> bool {
        if !self.visible {
            return false;
        }

        let mut needs_anim = false;

        // Volume HUD fade lifecycle: hold 1.0s, fade out over 0.25s, then clear
        let volume_hud = if let Some((pct, at)) = self.volume_hud {
            let e = at.elapsed().as_secs_f32();
            if e < 1.0 {
                needs_anim = true;
                Some((pct, 1.0))
            } else if e < 1.25 {
                needs_anim = true;
                Some((pct, 1.0 - (e - 1.0) / 0.25))
            } else {
                self.volume_hud = None;
                None
            }
        } else {
            None
        };

        // Smooth hover capsule fade (120ms in, 160ms out); instant with reduced motion.
        // When controls are disabled, hovering temporarily reveals them and expands the
        // widget, so the capsule must appear/vanish in the same frame as the buttons
        // and width change instead of fading in late.
        let reveal_mode = !show_controls || self.show_visualizer;
        if reduced_motion || reveal_mode {
            self.hover_alpha = if self.is_hovered { 1.0 } else { 0.0 };
            self.hover_anim_start = None;
            self.hover_anim_target = self.hover_alpha;
            self.hover_anim_from = self.hover_alpha;
        } else if let Some(start) = self.hover_anim_start {
            let dur = if self.hover_anim_target > self.hover_anim_from {
                0.12
            } else {
                0.16
            };
            let t = (start.elapsed().as_secs_f32() / dur).clamp(0.0, 1.0);
            self.hover_alpha =
                self.hover_anim_from + (self.hover_anim_target - self.hover_anim_from) * t;
            if t < 1.0 {
                needs_anim = true;
            } else {
                self.hover_anim_start = None;
            }
        }

        // Smooth lyric line transition slide+fade (140ms); instant with reduced motion.
        let (slide_y, bottom_alpha) = if reduced_motion {
            self.slide_anim_start = None;
            (0.0, 1.0)
        } else if let Some(start) = self.slide_anim_start {
            let t = (start.elapsed().as_secs_f32() / 0.14).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            if t < 1.0 {
                needs_anim = true;
            } else {
                self.slide_anim_start = None;
            }
            ((1.0 - ease) * 3.0, 0.5 + 0.5 * ease)
        } else {
            (0.0, 1.0)
        };

        // Fade-in alpha on show (150ms); instant with reduced motion.
        let win_alpha = if reduced_motion {
            self.fade_in_start = None;
            255
        } else if let Some(start) = self.fade_in_start {
            let t = (start.elapsed().as_secs_f32() / 0.15).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            if t < 1.0 {
                needs_anim = true;
            } else {
                self.fade_in_start = None;
            }
            (ease * 255.0).round().clamp(0.0, 255.0) as u8
        } else {
            255
        };

        let effective_controls = self.effective_show_controls(show_controls, self.show_visualizer);
        let show_visualizer = self.show_visualizer && !effective_controls;
        let single_line = self.single_line();
        let visualizer_levels = if reduced_motion {
            crate::visualizer::static_levels()
        } else {
            visualizer_levels
        };

        needs_anim |= draw_taskbar_widget(
            ctx,
            &self.surface,
            TaskbarDrawParams {
                width_dip: self.width_dip,
                offset_x_dip: self.layout_offset_x_dip(),
                height_dip: self.height_dip,
                compact: self.compact,
                title,
                artist,
                lyrics_mode,
                bottom_text,
                bottom_is_instrumental,
                is_playing,
                position_ms,
                duration_ms,
                hover_alpha: self.hover_alpha,
                show_controls: effective_controls,
                show_visualizer,
                visualizer_levels,
                hover_prev: self.hover_prev,
                press_prev: self.press_prev,
                hover_play: self.hover_play,
                press_play: self.press_play,
                hover_next: self.hover_next,
                press_next: self.press_next,
                bottom_slide_y: slide_y,
                bottom_alpha,
                top_marquee: &mut self.top_marquee,
                bottom_marquee: &mut self.bottom_marquee,
                timed_lyric_ms,
                is_light,
                accent_rgb,
                volume_hud,
                single_line,
                show_cover: self.show_cover,
                show_progress_bar: self.show_progress_bar,
                background_opacity: self.background_opacity,
                reduced_motion,
                high_contrast,
            },
        );

        // Child layered window: UpdateLayeredWindow uses parent-client coords.
        self.surface.present(
            self.hwnd,
            POINT {
                x: self.client_x,
                y: self.client_y,
            },
            win_alpha,
        );

        needs_anim
    }

    pub fn force_refresh(&mut self, ctx: &RenderContext, cover_bytes: Option<&[u8]>) {
        self.last_w_px = i32::MIN;
        self.ensure_surface(ctx, cover_bytes);
    }
}

impl Drop for TaskbarWidget {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

pub fn effective_show_controls_for(
    controls_enabled: bool,
    show_visualizer: bool,
    is_hovered: bool,
) -> bool {
    if show_visualizer {
        is_hovered
    } else {
        controls_enabled || is_hovered
    }
}

fn find_tray() -> HWND {
    unsafe {
        FindWindowW(
            PCWSTR(to_wide_null(PRIMARY_TASKBAR_CLASS).as_ptr()),
            PCWSTR::null(),
        )
        .unwrap_or_default()
    }
}

/// Hidden top-level window that owns timers and receives broadcast messages
/// (`TaskbarCreated`, `WM_DISPLAYCHANGE`) so worker notifications survive widget rebuilds.
pub struct TaskbarHost {
    pub hwnd: HWND,
    pub taskbar_created_msg: u32,
}

impl TaskbarHost {
    pub fn new(
        wndproc: unsafe extern "system" fn(
            HWND,
            u32,
            WPARAM,
            LPARAM,
        ) -> windows::Win32::Foundation::LRESULT,
    ) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class_name = to_wide_null("NuggetyHost");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                log::debug!(
                    target: "taskbar",
                    "RegisterClassW (host) failed (last error {})",
                    windows::Win32::Foundation::GetLastError().0
                );
            }

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(to_wide_null("Nuggety").as_ptr()),
                WS_POPUP,
                0,
                0,
                0,
                0,
                HWND::default(),
                None,
                hinst,
                None,
            )?;
            let tb_msg = RegisterWindowMessageW(PCWSTR(to_wide_null("TaskbarCreated").as_ptr()));
            Ok(Self {
                hwnd,
                taskbar_created_msg: tb_msg,
            })
        }
    }
}

impl Drop for TaskbarHost {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

/// Enumerates every taskbar: the primary `Shell_TrayWnd` first, then all visible
/// `Shell_SecondaryTrayWnd` windows ordered left-to-right by monitor position.
pub fn find_taskbars() -> Vec<HWND> {
    let mut trays = Vec::new();
    let primary = find_tray();
    if !primary.0.is_null() {
        trays.push(primary);
    }

    let mut secondaries: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_secondary_tray),
            LPARAM(&mut secondaries as *mut Vec<HWND> as isize),
        );
    }
    secondaries.sort_by_key(|h| {
        let r = monitor_rect(*h);
        (r.left, r.top)
    });
    for h in secondaries {
        if !trays.contains(&h) {
            trays.push(h);
        }
    }
    trays
}

/// Picks the taskbar HWNDs for a target from an ordered list whose first entry is the primary taskbar.
pub fn pick_target_trays(all: &[HWND], target: TaskbarTarget) -> Vec<HWND> {
    match target {
        TaskbarTarget::Primary => all.iter().take(1).copied().collect(),
        TaskbarTarget::Secondary => all.iter().skip(1).copied().collect(),
        TaskbarTarget::All => all.to_vec(),
    }
}

unsafe extern "system" fn enum_secondary_tray(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<HWND>);
    let mut buf = [0u16; 64];
    let len = GetClassNameW(hwnd, &mut buf);
    if len > 0 && IsWindowVisible(hwnd).as_bool() {
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if name == SECONDARY_TASKBAR_CLASS {
            out.push(hwnd);
        }
    }
    BOOL(1)
}

fn monitor_rect(hwnd: HWND) -> RECT {
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT::default()
        }
    }
}

fn get_dpi(tray: HWND) -> f32 {
    if !tray.0.is_null() {
        let dpi = unsafe { GetDpiForWindow(tray) } as f32;
        if dpi > 0.0 {
            return dpi;
        }
    }
    96.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_hwnd(id: usize) -> HWND {
        HWND(id as *mut std::ffi::c_void)
    }

    #[test]
    fn effective_show_controls_respects_visualizer_and_hover() {
        // Visualizer OFF keeps the existing behavior unchanged.
        assert!(effective_show_controls_for(true, false, false));
        assert!(effective_show_controls_for(true, false, true));
        assert!(!effective_show_controls_for(false, false, false));
        assert!(effective_show_controls_for(false, false, true));

        // Visualizer ON: controls hidden at rest, revealed only on hover.
        assert!(!effective_show_controls_for(true, true, false));
        assert!(!effective_show_controls_for(false, true, false));
        assert!(effective_show_controls_for(true, true, true));
        assert!(effective_show_controls_for(false, true, true));
    }

    #[test]
    fn pick_target_trays_by_target() {
        let primary = fake_hwnd(1);
        let secondary_a = fake_hwnd(2);
        let secondary_b = fake_hwnd(3);
        let all = [primary, secondary_a, secondary_b];

        assert_eq!(
            pick_target_trays(&all, TaskbarTarget::Primary),
            vec![primary]
        );
        assert_eq!(
            pick_target_trays(&all, TaskbarTarget::Secondary),
            vec![secondary_a, secondary_b]
        );
        assert_eq!(pick_target_trays(&all, TaskbarTarget::All), all.to_vec());

        // No secondary taskbars: secondary target yields nothing, primary/all keep the primary.
        let only_primary = [primary];
        assert!(pick_target_trays(&only_primary, TaskbarTarget::Secondary).is_empty());
        assert_eq!(
            pick_target_trays(&only_primary, TaskbarTarget::All),
            vec![primary]
        );
        assert!(pick_target_trays(&[], TaskbarTarget::All).is_empty());
    }
}
