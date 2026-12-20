use crate::renderer::{
    draw_taskbar_widget, point_in_rect, taskbar_next_rect, taskbar_play_rect, taskbar_prev_rect,
    LayeredSurface, MarqueeState, RenderContext, TaskbarDrawParams,
};
use crate::settings::{self, WidgetPosition};
use crate::state::to_wide_null;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, FindWindowExW, FindWindowW, GetParent, GetWindow,
    GetWindowRect, IsWindow, IsWindowVisible, LoadCursorW, RegisterClassW, RegisterWindowMessageW,
    SetParent, SetWindowPos, ShowWindow, GW_HWNDPREV, HWND_TOP, IDC_HAND, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

pub const COMPACT_WIDTH_DIP: f32 = 316.0;
pub const EXPANDED_WIDTH_DIP: f32 = 374.0;
pub const COMPACT_MINIMAL_WIDTH_DIP: f32 = 228.0;
pub const EXPANDED_MINIMAL_WIDTH_DIP: f32 = 286.0;
pub const WIDGET_HEIGHT_DIP: f32 = 40.0;
pub const LEFT_MARGIN_DIP: f32 = 12.0;

pub struct TaskbarWidget {
    pub hwnd: HWND,
    pub tray_hwnd: HWND,
    pub taskbar_created_msg: u32,
    pub surface: LayeredSurface,
    pub scale: f32,
    pub width_dip: f32,
    pub position: WidgetPosition,
    pub volume_hud: Option<(u32, Instant)>,
    pub client_x: i32,
    pub client_y: i32,
    pub visible: bool,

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
        wndproc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT,
    ) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class_name = to_wide_null("NuggetlyBar");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let tray_hwnd = find_tray();
            let dpi = get_dpi(tray_hwnd);
            let scale = dpi / 96.0;
            let w_px = (COMPACT_WIDTH_DIP * scale).round() as i32;
            let h_px = (WIDGET_HEIGHT_DIP * scale).round() as i32;

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(to_wide_null("Nuggetly").as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::WS_POPUP,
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
            let new_style = (style & !(windows::Win32::UI::WindowsAndMessaging::WS_POPUP.0 as isize))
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
            let tb_msg = RegisterWindowMessageW(PCWSTR(to_wide_null("TaskbarCreated").as_ptr()));

            Ok(Self {
                hwnd,
                tray_hwnd,
                taskbar_created_msg: tb_msg,
                surface,
                scale,
                width_dip: COMPACT_WIDTH_DIP,
                position: settings::get_widget_position(),
                volume_hud: None,
                client_x: 0,
                client_y: 0,
                visible: false,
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

    pub fn set_width_dip(&mut self, ctx: &RenderContext, width_dip: f32, cover_bytes: Option<&[u8]>) {
        if (self.width_dip - width_dip).abs() < 0.5 {
            return;
        }
        self.width_dip = width_dip;
        self.ensure_surface(ctx, cover_bytes);
        self.last_w_px = i32::MIN; // force SetWindowPos
    }

    pub fn ensure_surface(&mut self, ctx: &RenderContext, cover_bytes: Option<&[u8]>) {
        let dpi = get_dpi(self.tray_hwnd);
        let scale = dpi / 96.0;
        let w_px = (self.width_dip * scale).round() as i32;
        let h_px = (WIDGET_HEIGHT_DIP * scale).round() as i32;
        if (scale - self.scale).abs() > 0.01 || self.surface.width != w_px || self.surface.height != h_px {
            if let Ok(mut ns) = LayeredSurface::new(ctx, w_px, h_px, dpi) {
                ns.set_cover(ctx, cover_bytes, 64);
                self.surface = ns;
                self.scale = scale;
                self.last_w_px = i32::MIN;
            }
        }
    }

    pub fn sync_parent_and_position(&mut self, ctx: &RenderContext, has_active_track: bool, cover_bytes: Option<&[u8]>) -> bool {
        unsafe {
            if self.tray_hwnd.0.is_null() || !IsWindow(self.tray_hwnd).as_bool() {
                self.tray_hwnd = find_tray();
            }
            if self.tray_hwnd.0.is_null() || !IsWindow(self.tray_hwnd).as_bool() {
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

            let w_px = self.surface.width;
            let h_px = self.surface.height;
            let tray_w = tray_rect.right - tray_rect.left;
            let left_px = match self.position {
                WidgetPosition::Left => (LEFT_MARGIN_DIP * self.scale).round() as i32,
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
                    (anchor_right - w_px - gap).max((LEFT_MARGIN_DIP * self.scale).round() as i32)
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
                && GetWindow(self.hwnd, GW_HWNDPREV).unwrap_or_default().0.is_null();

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
        if self.visible {
            self.visible = false;
            self.fade_in_start = None;
            self.is_hovered = false;
            self.hover_alpha = 0.0;
            self.hover_anim_start = None;
            self.hover_prev = false;
            self.press_prev = false;
            self.hover_play = false;
            self.press_play = false;
            self.hover_next = false;
            self.press_next = false;
            self.press_body = false;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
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
        let (hr, hp, hn) = if show_controls {
            (
                point_in_rect(x_dip, y_dip, taskbar_prev_rect(self.width_dip, WIDGET_HEIGHT_DIP)),
                point_in_rect(x_dip, y_dip, taskbar_play_rect(self.width_dip, WIDGET_HEIGHT_DIP)),
                point_in_rect(x_dip, y_dip, taskbar_next_rect(self.width_dip, WIDGET_HEIGHT_DIP)),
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
        timed_lyric_ms: Option<i64>,
        is_light: bool,
        accent_rgb: Option<(f32, f32, f32)>,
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

        // Smooth hover capsule fade (120ms in, 160ms out)
        if let Some(start) = self.hover_anim_start {
            let dur = if self.hover_anim_target > self.hover_anim_from {
                0.12
            } else {
                0.16
            };
            let t = (start.elapsed().as_secs_f32() / dur).clamp(0.0, 1.0);
            self.hover_alpha = self.hover_anim_from + (self.hover_anim_target - self.hover_anim_from) * t;
            if t < 1.0 {
                needs_anim = true;
            } else {
                self.hover_anim_start = None;
            }
        }

        // Smooth lyric line transition slide+fade (140ms)
        let (slide_y, bottom_alpha) = if let Some(start) = self.slide_anim_start {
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

        // Fade-in alpha on show (150ms)
        let win_alpha = if let Some(start) = self.fade_in_start {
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

        needs_anim |= draw_taskbar_widget(
            ctx,
            &self.surface,
            TaskbarDrawParams {
                width_dip: self.width_dip,
                height_dip: WIDGET_HEIGHT_DIP,
                title,
                artist,
                lyrics_mode,
                bottom_text,
                bottom_is_instrumental,
                is_playing,
                hover_alpha: self.hover_alpha,
                show_controls,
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
        self.tray_hwnd = find_tray();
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

fn find_tray() -> HWND {
    unsafe {
        FindWindowW(PCWSTR(to_wide_null("Shell_TrayWnd").as_ptr()), PCWSTR::null())
            .unwrap_or_default()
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
