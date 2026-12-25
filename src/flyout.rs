use crate::renderer::{
    draw_flyout, flyout_copy_rect, flyout_cover_rect, flyout_lyric_row_rect, flyout_mute_rect,
    flyout_next_rect, flyout_play_rect, flyout_prev_rect, flyout_progress_hit_rect,
    flyout_repeat_rect, flyout_shuffle_rect, flyout_volume_hit_rect, flyout_volume_pill_rect,
    point_in_rect, FlyoutDrawParams, LayeredSurface, MarqueeState, RenderContext,
};
use crate::state::{to_wide_null, RepeatMode};
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{s, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, FindWindowW, GetWindowRect, LoadCursorW, RegisterClassW,
    SetForegroundWindow, ShowWindow, IDC_ARROW, SW_HIDE, SW_SHOW, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const FLYOUT_WIDTH_DIP: f32 = 364.0;
pub const FLYOUT_HEIGHT_DIP: f32 = 182.0;
pub const FLYOUT_HEIGHT_LYRICS_DIP: f32 = 318.0;

#[derive(Clone, Copy, Debug)]
pub enum FlyoutDrag {
    Progress(f32),
    Volume(f32),
}

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttributeData {
    attribute: u32,
    data: *mut c_void,
    size_of_data: usize,
}

type SetWcaFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttributeData) -> i32;

const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
const WCA_ACCENT_POLICY: u32 = 19;

pub struct FlyoutWindow {
    pub hwnd: HWND,
    pub surface: LayeredSurface,
    pub scale: f32,
    pub height_dip: f32,
    pub screen_x: i32,
    pub screen_y: i32,
    pub visible: bool,
    pub open_anim_start: Option<Instant>,
    pub lyric_anim: Option<(Instant, f32)>,
    pub last_deactivated: Option<Instant>,
    pub hover_progress: bool,
    pub hover_cover: bool,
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
    pub hover_lyric: Option<usize>,
    pub press_lyric: Option<(usize, i64)>,
    pub hover_mute: bool,
    pub press_mute: bool,
    pub hover_volume: bool,
    pub volume_expanded: bool,
    pub volume_pill_t: f32,
    pub volume_pill_anim: Option<(Instant, f32, f32)>,
    pub volume_wheel_until: Option<Instant>,
    pub volume_percent: u32,
    pub volume_muted: bool,
    pub hover_copy: bool,
    pub press_copy: bool,
    pub copied_at: Option<Instant>,
    pub drag: Option<FlyoutDrag>,
    pub title_marquee: MarqueeState,
    pub keep_open_preview: bool,
}

impl FlyoutWindow {
    pub fn new(
        ctx: &RenderContext,
        wndproc: unsafe extern "system" fn(
            HWND,
            u32,
            WPARAM,
            LPARAM,
        ) -> windows::Win32::Foundation::LRESULT,
        keep_open_preview: bool,
    ) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class_name = to_wide_null("NuggetyFlyout");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                log::debug!(
                    target: "flyout",
                    "RegisterClassW (flyout) failed (last error {})",
                    windows::Win32::Foundation::GetLastError().0
                );
            }

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(to_wide_null("Nuggety Flyout").as_ptr()),
                WS_POPUP,
                0,
                0,
                FLYOUT_WIDTH_DIP as i32,
                FLYOUT_HEIGHT_DIP as i32,
                HWND::default(),
                None,
                hinst,
                None,
            )?;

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
            enable_blur_behind(hwnd);

            let dpi = get_taskbar_dpi();
            let scale = dpi / 96.0;
            let w_px = (FLYOUT_WIDTH_DIP * scale).round() as i32;
            let h_px = (FLYOUT_HEIGHT_DIP * scale).round() as i32;
            let surface = LayeredSurface::new(ctx, w_px, h_px, dpi)?;

            Ok(Self {
                hwnd,
                surface,
                scale,
                height_dip: FLYOUT_HEIGHT_DIP,
                screen_x: 0,
                screen_y: 0,
                visible: false,
                open_anim_start: None,
                lyric_anim: None,
                last_deactivated: None,
                hover_progress: false,
                hover_cover: false,
                hover_prev: false,
                press_prev: false,
                hover_play: false,
                press_play: false,
                hover_next: false,
                press_next: false,
                hover_shuffle: false,
                press_shuffle: false,
                hover_repeat: false,
                press_repeat: false,
                hover_lyric: None,
                press_lyric: None,
                hover_mute: false,
                press_mute: false,
                hover_volume: false,
                volume_expanded: false,
                volume_pill_t: 0.0,
                volume_pill_anim: None,
                volume_wheel_until: None,
                volume_percent: 100,
                volume_muted: false,
                hover_copy: false,
                press_copy: false,
                copied_at: None,
                drag: None,
                title_marquee: MarqueeState::default(),
                keep_open_preview,
            })
        }
    }

    pub fn set_light_theme(&self, is_light: bool) {
        let dark: i32 = if is_light { 0 } else { 1 };
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }

    pub fn update_position(
        &mut self,
        ctx: &RenderContext,
        cover_bytes: Option<&[u8]>,
        tray: HWND,
        anchor_client_x: i32,
        has_lyrics_strip: bool,
    ) {
        if tray.0.is_null() {
            return;
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(tray, &mut rect) }.is_err() {
            return;
        }
        let dpi = unsafe { GetDpiForWindow(tray) } as f32;
        let dpi = if dpi > 0.0 { dpi } else { 96.0 };
        let scale = dpi / 96.0;
        self.height_dip = if has_lyrics_strip {
            FLYOUT_HEIGHT_LYRICS_DIP
        } else {
            FLYOUT_HEIGHT_DIP
        };
        let w_px = (FLYOUT_WIDTH_DIP * scale).round() as i32;
        let h_px = (self.height_dip * scale).round() as i32;

        if (scale - self.scale).abs() > 0.01
            || self.surface.width != w_px
            || self.surface.height != h_px
        {
            if let Ok(mut new_surface) = LayeredSurface::new(ctx, w_px, h_px, dpi) {
                new_surface.set_cover(ctx, cover_bytes, 192);
                self.surface = new_surface;
                self.scale = scale;
            }
        }

        let pad = (8.0 * scale).round() as i32;
        let desired_x = rect.left + anchor_client_x;
        let max_x = (rect.right - w_px - pad).max(rect.left + pad);
        self.screen_x = desired_x.clamp(rect.left + pad, max_x);
        self.screen_y = rect.top - h_px - (10.0 * scale).round() as i32;
    }

    pub fn show(
        &mut self,
        ctx: &RenderContext,
        cover_bytes: Option<&[u8]>,
        tray: HWND,
        anchor_client_x: i32,
        has_lyrics_strip: bool,
        animate: bool,
    ) {
        self.update_position(ctx, cover_bytes, tray, anchor_client_x, has_lyrics_strip);
        enable_blur_behind(self.hwnd);
        self.visible = true;
        self.open_anim_start = if animate { Some(Instant::now()) } else { None };
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn hide(&mut self) {
        self.cancel_drag();
        self.visible = false;
        self.open_anim_start = None;
        self.lyric_anim = None;
        self.hover_progress = false;
        self.hover_cover = false;
        self.hover_prev = false;
        self.press_prev = false;
        self.hover_play = false;
        self.press_play = false;
        self.hover_next = false;
        self.press_next = false;
        self.hover_shuffle = false;
        self.press_shuffle = false;
        self.hover_repeat = false;
        self.press_repeat = false;
        self.hover_lyric = None;
        self.press_lyric = None;
        self.hover_mute = false;
        self.press_mute = false;
        self.hover_volume = false;
        self.volume_expanded = false;
        self.volume_pill_t = 0.0;
        self.volume_pill_anim = None;
        self.volume_wheel_until = None;
        self.hover_copy = false;
        self.press_copy = false;
        self.copied_at = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn start_drag(&mut self, drag: FlyoutDrag) {
        self.drag = Some(drag);
        unsafe {
            SetCapture(self.hwnd);
        }
    }

    pub fn cancel_drag(&mut self) {
        self.drag = None;
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }

    pub fn dragging_progress(&self) -> Option<f32> {
        match self.drag {
            Some(FlyoutDrag::Progress(r)) => Some(r.clamp(0.0, 1.0)),
            _ => None,
        }
    }

    pub fn dragging_volume(&self) -> Option<f32> {
        match self.drag {
            Some(FlyoutDrag::Volume(r)) => Some(r.clamp(0.0, 1.0)),
            _ => None,
        }
    }

    pub fn is_volume_pill_interactive(&self) -> bool {
        self.volume_expanded || self.dragging_volume().is_some() || self.volume_pill_t > 0.45
    }

    pub fn pulse_volume_pill(&mut self) {
        self.volume_wheel_until = Some(Instant::now() + Duration::from_millis(1300));
        self.set_volume_pill_target(1.0);
    }

    fn set_volume_pill_target(&mut self, target: f32) {
        let already_targeting = self
            .volume_pill_anim
            .map(|(_, _, dst)| (dst - target).abs() < 0.01)
            .unwrap_or((self.volume_pill_t - target).abs() < 0.01);
        if !already_targeting {
            self.volume_pill_anim = Some((Instant::now(), self.volume_pill_t, target));
        }
    }

    pub fn can_toggle_open(&self) -> bool {
        if self.visible {
            return false;
        }
        match self.last_deactivated {
            Some(at) => at.elapsed().as_millis() >= 260,
            None => true,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        ctx: &RenderContext,
        title: &str,
        artist: &str,
        album: &str,
        is_playing: bool,
        pos_ms: i64,
        dur_ms: i64,
        is_light: bool,
        accent_rgb: Option<(f32, f32, f32)>,
        flyout_lyrics: Option<[&str; 5]>,
        shuffle_active: bool,
        shuffle_enabled: bool,
        repeat_mode: RepeatMode,
        repeat_enabled: bool,
        reduced_motion: bool,
        high_contrast: bool,
    ) -> bool {
        if !self.visible {
            return false;
        }

        let mut lyric_anim_active = false;
        let lyric_transition = if reduced_motion {
            self.lyric_anim = None;
            None
        } else if let Some((start, dir)) = self.lyric_anim {
            let t = (start.elapsed().as_secs_f32() / 0.30).clamp(0.0, 1.0);
            if t < 1.0 {
                lyric_anim_active = true;
                Some((t, dir))
            } else {
                self.lyric_anim = None;
                None
            }
        } else {
            None
        };

        let dragging_progress = self.dragging_progress();
        let dragging_volume = self.dragging_volume();
        let effective_pos_ms = match dragging_progress {
            Some(r) if dur_ms > 0 => (dur_ms as f64 * r as f64).round() as i64,
            _ => pos_ms,
        };

        let copied_feedback = match self.copied_at {
            Some(at) if at.elapsed().as_secs_f32() < 1.2 => true,
            Some(_) => {
                self.copied_at = None;
                false
            }
            None => false,
        };

        let wheel_active = match self.volume_wheel_until {
            Some(until) if Instant::now() < until => true,
            Some(_) => {
                self.volume_wheel_until = None;
                false
            }
            None => false,
        };
        let want_pill = self.volume_expanded || dragging_volume.is_some() || wheel_active;
        let pill_target = if want_pill { 1.0 } else { 0.0 };
        let mut pill_anim_active = wheel_active;
        if reduced_motion {
            self.volume_pill_t = pill_target;
            self.volume_pill_anim = None;
        } else {
            self.set_volume_pill_target(pill_target);
            if let Some((start, from, dst)) = self.volume_pill_anim {
                let raw = (start.elapsed().as_secs_f32() / 0.13).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - raw).powi(3);
                self.volume_pill_t = from + (dst - from) * ease;
                if raw < 1.0 {
                    pill_anim_active = true;
                } else {
                    self.volume_pill_t = dst;
                    self.volume_pill_anim = None;
                }
            }
        }

        let mut anim = draw_flyout(
            ctx,
            &self.surface,
            FlyoutDrawParams {
                width_dip: FLYOUT_WIDTH_DIP,
                height_dip: self.height_dip,
                title,
                artist,
                album,
                is_playing,
                pos_ms: effective_pos_ms,
                dur_ms,
                dragging_progress,
                hover_progress: self.hover_progress,
                hover_prev: self.hover_prev,
                press_prev: self.press_prev,
                hover_play: self.hover_play,
                press_play: self.press_play,
                hover_next: self.hover_next,
                press_next: self.press_next,
                hover_shuffle: self.hover_shuffle,
                press_shuffle: self.press_shuffle,
                hover_repeat: self.hover_repeat,
                press_repeat: self.press_repeat,
                shuffle_active,
                shuffle_enabled,
                repeat_mode,
                repeat_enabled,
                volume_percent: self.volume_percent,
                volume_muted: self.volume_muted,
                volume_pill_t: self.volume_pill_t,
                dragging_volume,
                hover_volume: self.hover_volume,
                hover_mute: self.hover_mute,
                press_mute: self.press_mute,
                hover_copy: self.hover_copy,
                press_copy: self.press_copy,
                copied_feedback,
                title_marquee: &mut self.title_marquee,
                is_light,
                accent_rgb,
                flyout_lyrics,
                lyric_transition,
                hover_lyric: self.hover_lyric,
                press_lyric: self.press_lyric.map(|(slot, _)| slot),
                reduced_motion,
                high_contrast,
            },
        );
        anim |= lyric_anim_active || copied_feedback || pill_anim_active;

        let mut y_offset = 0i32;
        let mut alpha = 255u8;
        if reduced_motion {
            self.open_anim_start = None;
        } else if let Some(start) = self.open_anim_start {
            let t = (start.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            y_offset = ((1.0 - ease) * 12.0 * self.scale).round() as i32;
            alpha = (ease * 255.0).round().clamp(0.0, 255.0) as u8;
            if t < 1.0 {
                anim = true;
            } else {
                self.open_anim_start = None;
            }
        }

        self.surface.present(
            self.hwnd,
            POINT {
                x: self.screen_x,
                y: self.screen_y + y_offset,
            },
            alpha,
        );

        anim
    }

    pub fn hit_lyric_slot(
        &self,
        x_dip: f32,
        y_dip: f32,
        lyric_targets: &[Option<i64>; 5],
    ) -> Option<usize> {
        if self.height_dip <= FLYOUT_HEIGHT_DIP {
            return None;
        }
        for (slot, target) in lyric_targets.iter().enumerate() {
            if target.is_some()
                && point_in_rect(x_dip, y_dip, flyout_lyric_row_rect(FLYOUT_WIDTH_DIP, slot))
            {
                return Some(slot);
            }
        }
        None
    }

    pub fn update_hover(
        &mut self,
        x_dip: f32,
        y_dip: f32,
        lyric_targets: &[Option<i64>; 5],
        shuffle_enabled: bool,
        repeat_enabled: bool,
    ) -> bool {
        let hp = point_in_rect(x_dip, y_dip, flyout_progress_hit_rect(FLYOUT_WIDTH_DIP));
        let hprev = point_in_rect(x_dip, y_dip, flyout_prev_rect(FLYOUT_WIDTH_DIP));
        let hplay = point_in_rect(x_dip, y_dip, flyout_play_rect(FLYOUT_WIDTH_DIP));
        let hshuffle = shuffle_enabled
            && point_in_rect(x_dip, y_dip, flyout_shuffle_rect(FLYOUT_WIDTH_DIP));
        let hmute = point_in_rect(x_dip, y_dip, flyout_mute_rect());
        let in_pill = point_in_rect(x_dip, y_dip, flyout_volume_pill_rect(FLYOUT_WIDTH_DIP));
        let was_open = self.volume_expanded || self.volume_pill_t > 0.35;
        let next_expanded = hmute || (was_open && in_pill);
        let hvol = next_expanded
            && point_in_rect(x_dip, y_dip, flyout_volume_hit_rect(FLYOUT_WIDTH_DIP));
        let hnext = !next_expanded && point_in_rect(x_dip, y_dip, flyout_next_rect(FLYOUT_WIDTH_DIP));
        let hrepeat = !next_expanded
            && repeat_enabled
            && point_in_rect(x_dip, y_dip, flyout_repeat_rect(FLYOUT_WIDTH_DIP));
        let hcopy = point_in_rect(x_dip, y_dip, flyout_copy_rect(FLYOUT_WIDTH_DIP));
        let hlyric = self.hit_lyric_slot(x_dip, y_dip, lyric_targets);

        let changed = hp != self.hover_progress
            || hprev != self.hover_prev
            || hplay != self.hover_play
            || hnext != self.hover_next
            || hshuffle != self.hover_shuffle
            || hrepeat != self.hover_repeat
            || hmute != self.hover_mute
            || hvol != self.hover_volume
            || next_expanded != self.volume_expanded
            || hcopy != self.hover_copy
            || hlyric != self.hover_lyric;

        self.hover_progress = hp;
        self.hover_cover = Self::hit_cover(x_dip, y_dip);
        self.hover_prev = hprev;
        self.hover_play = hplay;
        self.hover_next = hnext;
        self.hover_shuffle = hshuffle;
        self.hover_repeat = hrepeat;
        self.hover_mute = hmute;
        self.hover_volume = hvol;
        self.volume_expanded = next_expanded;
        self.hover_copy = hcopy;
        self.hover_lyric = hlyric;
        changed
    }

    pub fn is_cursor_interactive(&self) -> bool {
        self.hover_cover
            || self.hover_progress
            || self.hover_prev
            || self.hover_play
            || self.hover_next
            || self.hover_shuffle
            || self.hover_repeat
            || self.hover_mute
            || self.hover_volume
            || self.hover_copy
            || self.hover_lyric.is_some()
            || self.drag.is_some()
    }

    pub fn clear_hover(&mut self) -> bool {
        let changed = self.hover_progress
            || self.hover_prev
            || self.press_prev
            || self.hover_play
            || self.press_play
            || self.hover_next
            || self.press_next
            || self.hover_shuffle
            || self.press_shuffle
            || self.hover_repeat
            || self.press_repeat
            || self.hover_mute
            || self.press_mute
            || self.hover_volume
            || self.volume_expanded
            || self.hover_copy
            || self.press_copy
            || self.hover_lyric.is_some()
            || self.press_lyric.is_some();
        self.hover_progress = false;
        self.hover_cover = false;
        self.hover_prev = false;
        self.press_prev = false;
        self.hover_play = false;
        self.press_play = false;
        self.hover_next = false;
        self.press_next = false;
        self.hover_shuffle = false;
        self.press_shuffle = false;
        self.hover_repeat = false;
        self.press_repeat = false;
        self.hover_mute = false;
        self.press_mute = false;
        self.hover_volume = false;
        self.volume_expanded = false;
        self.hover_copy = false;
        self.press_copy = false;
        self.hover_lyric = None;
        self.press_lyric = None;
        changed
    }

    pub fn hit_cover(x_dip: f32, y_dip: f32) -> bool {
        point_in_rect(x_dip, y_dip, flyout_cover_rect())
    }

    pub fn hit_copy(x_dip: f32, y_dip: f32) -> bool {
        point_in_rect(x_dip, y_dip, flyout_copy_rect(FLYOUT_WIDTH_DIP))
    }

    pub fn hit_progress(x_dip: f32, y_dip: f32) -> Option<f32> {
        let r = flyout_progress_hit_rect(FLYOUT_WIDTH_DIP);
        if point_in_rect(x_dip, y_dip, r) {
            Some(Self::progress_ratio_at(x_dip))
        } else {
            None
        }
    }

    pub fn hit_volume(x_dip: f32, y_dip: f32) -> Option<f32> {
        let r = flyout_volume_hit_rect(FLYOUT_WIDTH_DIP);
        if point_in_rect(x_dip, y_dip, r) {
            Some(Self::volume_ratio_at(x_dip))
        } else {
            None
        }
    }

    pub fn hit_mute(x_dip: f32, y_dip: f32) -> bool {
        point_in_rect(x_dip, y_dip, flyout_mute_rect())
    }

    pub fn progress_ratio_at(x_dip: f32) -> f32 {
        let r = flyout_progress_hit_rect(FLYOUT_WIDTH_DIP);
        ((x_dip - r.left) / (r.right - r.left)).clamp(0.0, 1.0)
    }

    pub fn volume_ratio_at(x_dip: f32) -> f32 {
        let r = flyout_volume_hit_rect(FLYOUT_WIDTH_DIP);
        ((x_dip - r.left) / (r.right - r.left)).clamp(0.0, 1.0)
    }
}

impl Drop for FlyoutWindow {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

pub(crate) fn enable_blur_behind(hwnd: HWND) {
    let mut accent = AccentPolicy {
        accent_state: ACCENT_ENABLE_BLURBEHIND,
        accent_flags: 0,
        gradient_color: 0,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttributeData {
        attribute: WCA_ACCENT_POLICY,
        data: &mut accent as *mut AccentPolicy as *mut c_void,
        size_of_data: std::mem::size_of::<AccentPolicy>(),
    };
    unsafe {
        if let Ok(hmod) = GetModuleHandleW(PCWSTR(to_wide_null("user32.dll").as_ptr())) {
            if let Some(proc_fn) = GetProcAddress(hmod, s!("SetWindowCompositionAttribute")) {
                let func: SetWcaFn = std::mem::transmute(proc_fn);
                let _ = func(hwnd, &mut data);
            }
        }
    }
}

pub(crate) fn get_taskbar_dpi() -> f32 {
    unsafe {
        let tray = FindWindowW(
            PCWSTR(to_wide_null("Shell_TrayWnd").as_ptr()),
            PCWSTR::null(),
        )
        .unwrap_or_default();
        if !tray.0.is_null() {
            let dpi = GetDpiForWindow(tray) as f32;
            if dpi > 0.0 {
                return dpi;
            }
        }
        96.0
    }
}
