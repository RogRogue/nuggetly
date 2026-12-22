#![windows_subsystem = "windows"]

mod audio;
mod flyout;
mod i18n;
mod icon;
mod lyrics;
mod renderer;
mod settings;
mod settings_window;
mod smtc;
mod state;
mod taskbar_widget;
mod tray;
mod updater;

use flyout::{FlyoutDrag, FlyoutWindow, FLYOUT_WIDTH_DIP};
use lyrics::{start_lyrics_service, LyricsHandle};
use renderer::{point_in_rect, RenderContext};
use settings::{
    AccentSource, AppLanguage, AppearanceSettings, CompactTaskbarMode, FilterMode, TaskbarTarget,
    WidgetPosition,
};
use settings_window::{
    parse_js_action, SettingsAction, SettingsDrawParams, SettingsProcessEvent, SettingsTab,
    SettingsWindow, TaskbarStatusSnapshot,
};
use smtc::{start_smtc_service, SmtcCommand, SmtcHandle};
use state::{
    create_preview_album_art, to_wide_null, AppEvent, LyricLine, SyncedLyrics, TrackInfo,
    WM_APP_LYRICS_UPDATED, WM_APP_SHOW_SETTINGS, WM_APP_TIMELINE_UPDATED, WM_APP_TRACK_UPDATED,
    WM_APP_UPDATE_CHANGED, WM_APP_WEBVIEW_MSG, WM_TRAY_ICON,
};
use updater::{start_updater_service, UpdateInfo, UpdateStatus, UpdaterHandle};
use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Instant;
use taskbar_widget::{
    find_taskbars, pick_target_trays, TaskbarHost, TaskbarWidget, COMPACT_MINIMAL_WIDTH_DIP,
    COMPACT_WIDTH_DIP, EXPANDED_MINIMAL_WIDTH_DIP, EXPANDED_WIDTH_DIP,
    SMALL_COMPACT_MINIMAL_WIDTH_DIP, SMALL_COMPACT_WIDTH_DIP, SMALL_EXPANDED_MINIMAL_WIDTH_DIP,
    SMALL_EXPANDED_WIDTH_DIP, SMALL_SINGLE_MINIMAL_WIDTH_DIP, SMALL_SINGLE_WIDTH_DIP,
    SMALL_TASKBAR_THRESHOLD_DIP,
};
use tray::{
    default_wndproc, show_context_menu, TrayIcon, CMD_CONTROLS, CMD_EXIT, CMD_LYRICS,
    CMD_POS_LEFT, CMD_POS_RIGHT, CMD_REFRESH, CMD_SETTINGS, CMD_STARTUP, CMD_UPDATE,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    BOOL, CloseHandle, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows::Win32::UI::Accessibility::{HIGHCONTRASTW, HCF_HIGHCONTRASTON};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, GetClassNameW, GetCursorPos, GetForegroundWindow, GetMessageW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, KillTimer, LoadCursorW,
    PostMessageW, PostQuitMessage, SetCursor, SetTimer, SystemParametersInfoW, TranslateMessage,
    HTCLIENT, IDC_ARROW, IDC_HAND, MA_NOACTIVATE, MSG, SPI_GETCLIENTAREAANIMATION,
    SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WA_INACTIVE, WM_ACTIVATE,
    WM_CAPTURECHANGED, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DPICHANGED_AFTERPARENT, WM_GETOBJECT,
    WM_IME_NOTIFY, WM_IME_SETCONTEXT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_TIMER, WM_WINDOWPOSCHANGING,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

const TIMER_ANIM: usize = 1;
const TIMER_LYRICS: usize = 2;
const TIMER_ANCHOR: usize = 3;
const TIMER_PROGRESS: usize = 4;
const TIMER_UPDATE_CHECK: usize = 6;
const UPDATE_POLL_INTERVAL_MS: u32 = 3_600_000;

const LYRIC_LEAD_MS: i64 = 150;

struct AppState {
    ctx: RenderContext,
    host: TaskbarHost,
    widgets: Vec<TaskbarWidget>,
    flyout: FlyoutWindow,
    flyout_tray: HWND,
    settings_win: SettingsWindow,
    tray: Option<TrayIcon>,
    event_rx: Receiver<AppEvent>,
    smtc: Option<SmtcHandle>,
    lyrics_svc: Option<LyricsHandle>,
    updater: Option<UpdaterHandle>,
    update_status: UpdateStatus,
    last_update_check: Option<u64>,
    pending_restart: Option<(std::path::PathBuf, Vec<String>)>,

    preview_mode: bool,
    preview_flyout: bool,
    preview_start: Instant,

    track: TrackInfo,
    last_thumb_ptr: usize,
    last_lyrics_key: String,
    lyrics: Option<Arc<SyncedLyrics>>,
    lyrics_enabled: bool,
    controls_enabled: bool,
    last_lyric_index: i32,
    bottom_text: String,
    bottom_is_instrumental: bool,
    bottom_timed_ms: Option<i64>,

    anim_timer_on: bool,
    lyrics_timer_on: bool,
    progress_timer_on: bool,
    flyout_tracking_mouse: bool,
    filter_enabled: bool,
    filter_mode: FilterMode,
    taskbar_target: TaskbarTarget,
    compact_taskbar_mode: CompactTaskbarMode,
    compact_single_line: bool,
    hide_fullscreen: bool,
    animations_enabled: bool,
    reduced_motion: bool,
    high_contrast: bool,
    position: WidgetPosition,
    allowed_apps: Vec<String>,
    blocked_apps: Vec<String>,
    discovered_apps: Vec<String>,
    language: AppLanguage,
    is_light_theme: bool,
    appearance: AppearanceSettings,
    cover_accent_rgb: Option<(f32, f32, f32)>,
    accent_rgb: Option<(f32, f32, f32)>,
    last_pushed_taskbar_status: Option<(TaskbarStatusSnapshot, bool)>,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

impl AppState {
    fn widget_index(&self, hwnd: HWND) -> Option<usize> {
        self.widgets.iter().position(|w| w.hwnd == hwnd)
    }

    fn current_position_ms(&self) -> i64 {
        if self.preview_mode {
            let offset = if self.preview_flyout { 75_000 } else { 0 };
            self.preview_start.elapsed().as_millis() as i64 + offset
        } else {
            self.track.interpolated_position_ms()
        }
    }

    fn is_lyrics_mode(&self) -> bool {
        self.lyrics_enabled
            && self
                .lyrics
                .as_ref()
                .map(|l| !l.lines.is_empty())
                .unwrap_or(false)
    }

    fn set_anim_timer(&mut self, enable: bool) {
        if enable == self.anim_timer_on {
            return;
        }
        self.anim_timer_on = enable;
        unsafe {
            if enable {
                // 10ms hits every 15.6ms Windows tick (~64fps); 16ms rounds up to 31.25ms (~32fps)
                let _ = SetTimer(self.host.hwnd, TIMER_ANIM, 10, None);
            } else {
                let _ = KillTimer(self.host.hwnd, TIMER_ANIM);
            }
        }
    }

    fn set_lyrics_timer(&mut self, enable: bool) {
        if enable == self.lyrics_timer_on {
            return;
        }
        self.lyrics_timer_on = enable;
        unsafe {
            if enable {
                let _ = SetTimer(self.host.hwnd, TIMER_LYRICS, 100, None);
            } else {
                let _ = KillTimer(self.host.hwnd, TIMER_LYRICS);
            }
        }
    }

    fn set_progress_timer(&mut self, enable: bool) {
        if enable == self.progress_timer_on {
            return;
        }
        self.progress_timer_on = enable;
        unsafe {
            if enable {
                let _ = SetTimer(self.flyout.hwnd, TIMER_PROGRESS, 250, None);
            } else {
                let _ = KillTimer(self.flyout.hwnd, TIMER_PROGRESS);
            }
        }
    }

    fn apply_cover_if_changed(&mut self) {
        let ptr = self
            .track
            .thumbnail_bytes
            .as_ref()
            .map(|a| Arc::as_ptr(a) as usize)
            .unwrap_or(0);
        if ptr != self.last_thumb_ptr {
            self.last_thumb_ptr = ptr;
            let bytes = self.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
            for widget in self.widgets.iter_mut() {
                widget.surface.set_cover(&self.ctx, bytes, 64);
            }
            self.flyout.surface.set_cover(&self.ctx, bytes, 192);
            self.cover_accent_rgb = bytes.and_then(|b| self.ctx.extract_accent_color(b));
            self.recompute_accent();
        }
    }

    fn recompute_accent(&mut self) {
        self.accent_rgb = resolve_accent(
            self.appearance.accent_source,
            self.appearance.custom_accent_color,
            self.cover_accent_rgb,
            self.is_light_theme,
        );
    }

    fn sync_widget_appearance(&mut self) {
        for widget in self.widgets.iter_mut() {
            widget.position = self.position;
            widget.show_cover = self.appearance.show_cover;
            widget.background_opacity = self.appearance.background_opacity;
        }
    }

    fn current_taskbar_status(&self) -> TaskbarStatusSnapshot {
        let widget_count = self.widgets.len();
        if widget_count == 0 {
            return TaskbarStatusSnapshot::default();
        }
        let tray_h = self
            .widgets
            .first()
            .and_then(|w| w.tray_height_dip())
            .unwrap_or(0.0);
        let small_detected = tray_h > 0.0 && tray_h < SMALL_TASKBAR_THRESHOLD_DIP;
        let compact_active = self.widgets.iter().any(|w| w.compact);
        TaskbarStatusSnapshot {
            tray_height_dip: tray_h.round() as u32,
            small_detected,
            compact_active,
            widget_count,
        }
    }

    fn push_settings_state_if_status_changed(&mut self) {
        if !self.settings_win.is_ready() {
            return;
        }
        let cur = (self.current_taskbar_status(), i18n::is_turkish());
        if self.last_pushed_taskbar_status != Some(cur) {
            self.push_settings_state();
        }
    }

    fn update_active_lyric(&mut self, animate: bool) -> bool {
        if !self.is_lyrics_mode() {
            return false;
        }
        let Some(lyrics) = self.lyrics.clone() else {
            return false;
        };
        let pos = self.current_position_ms() + LYRIC_LEAD_MS;
        let lines = &lyrics.lines;

        let mut active_idx: i32 = -1;
        for (i, line) in lines.iter().enumerate() {
            if line.time_ms <= pos {
                active_idx = i as i32;
            } else {
                break;
            }
        }
        if active_idx == self.last_lyric_index {
            return false;
        }

        let prev_idx = self.last_lyric_index;
        let is_first = prev_idx == -2;
        self.last_lyric_index = active_idx;

        let cur_text = if active_idx >= 0 {
            lines[active_idx as usize].text.as_str()
        } else {
            ""
        };
        let line_dur_ms = if active_idx >= 0 && (active_idx as usize + 1) < lines.len() {
            lines[active_idx as usize + 1].time_ms - lines[active_idx as usize].time_ms
        } else if active_idx >= 0 && self.track.duration_ms > lines[active_idx as usize].time_ms {
            self.track.duration_ms - lines[active_idx as usize].time_ms
        } else {
            4000
        };

        if cur_text.trim().is_empty() {
            let next_text = find_next_non_empty(lines, (active_idx + 1).max(0) as usize);
            self.bottom_is_instrumental = true;
            self.bottom_text = if next_text.is_empty() {
                "♪".to_string()
            } else {
                format!("♪  {next_text}")
            };
        } else {
            self.bottom_is_instrumental = false;
            self.bottom_text = cur_text.to_string();
        }
        self.bottom_timed_ms = Some(line_dur_ms);

        if animate && !is_first && !self.reduced_motion {
            let now = Instant::now();
            for widget in self.widgets.iter_mut() {
                widget.slide_anim_start = Some(now);
            }
            if self.flyout.visible {
                let dir = if active_idx >= prev_idx { 1.0 } else { -1.0 };
                self.flyout.lyric_anim = Some((Instant::now(), dir));
            }
        }
        true
    }

    /// Re-evaluates small-taskbar compact mode on every widget; returns true when any layout changed.
    fn refresh_taskbar_mode(&mut self) -> bool {
        let cover = self.track.thumbnail_bytes.clone();
        let cover_bytes = cover.as_ref().map(|a| a.as_slice());
        let mut changed = false;
        for widget in self.widgets.iter_mut() {
            changed |= widget.apply_compact_mode(&self.ctx, self.compact_taskbar_mode, cover_bytes);
        }
        changed
    }

    fn apply_layout_mode(&mut self, animate_lyric: bool) {
        let cover = self.track.thumbnail_bytes.clone();
        let cover_bytes = cover.as_ref().map(|a| a.as_slice());
        let lyrics = self.is_lyrics_mode();
        let single_line = self.compact_single_line;
        for widget in self.widgets.iter_mut() {
            widget.compact_single_line = single_line;
            widget.apply_compact_mode(&self.ctx, self.compact_taskbar_mode, cover_bytes);
        }
        self.refresh_widget_widths();
        if lyrics {
            self.update_active_lyric(animate_lyric);
        } else {
            self.bottom_is_instrumental = false;
            self.bottom_text = self.track.artist.clone();
            self.bottom_timed_ms = None;
        }
    }

    /// Recomputes each widget's width from its compact/single-line mode and whether
    /// controls are currently shown (enabled globally or temporarily revealed on hover).
    fn refresh_widget_widths(&mut self) {
        let cover = self.track.thumbnail_bytes.clone();
        let cover_bytes = cover.as_ref().map(|a| a.as_slice());
        let lyrics = self.is_lyrics_mode();
        let show_controls = self.controls_enabled;
        let show_cover = self.appearance.show_cover;
        for widget in self.widgets.iter_mut() {
            let effective_controls = widget.effective_show_controls(show_controls);
            let width = widget_width_dip(
                widget.compact,
                lyrics,
                widget.single_line(),
                effective_controls,
                show_cover,
            );
            // Keep the surface/window wide enough for the controls-visible layout so
            // hovering the empty area where the buttons appear still hits the widget.
            let hit_width = widget_width_dip(
                widget.compact,
                lyrics,
                widget.single_line(),
                true,
                show_cover,
            );
            widget.set_widths(&self.ctx, width, hit_width, cover_bytes);
        }
    }

    /// Hides widgets on monitors currently covered by a fullscreen foreground window
    /// (and restores them when fullscreen ends or the setting is turned off).
    fn update_fullscreen_hiding(&mut self) {
        if self.preview_mode {
            return;
        }
        let fullscreen_monitor = if self.hide_fullscreen {
            unsafe { detect_fullscreen_monitor() }
        } else {
            None
        };
        let mut restored = false;
        let mut hidden_tray: Option<HWND> = None;
        for widget in self.widgets.iter_mut() {
            let should_hide = match fullscreen_monitor {
                Some(mon) => unsafe { monitor_rect_for_hwnd(widget.tray_hwnd) }
                    .map(|r| rects_equal(r, mon))
                    .unwrap_or(false),
                None => false,
            };
            if should_hide {
                if !widget.hidden_for_fullscreen {
                    widget.hide_for_fullscreen();
                    if self.flyout.visible && self.flyout_tray == widget.tray_hwnd {
                        hidden_tray = Some(widget.tray_hwnd);
                    }
                }
            } else if widget.hidden_for_fullscreen {
                widget.restore_from_fullscreen();
                restored = true;
            }
        }
        if let Some(tray) = hidden_tray {
            if self.flyout.visible && self.flyout_tray == tray {
                self.flyout.hide();
                self.set_progress_timer(false);
            }
        }
        if restored {
            self.refresh_widget_widths();
            self.sync_widget_layout();
            self.render_all();
        }
    }

    /// Rebuilds the widget list when the taskbar topology or target setting changed.
    /// Returns true when the list of widget/taskbar pairs changed.
    fn reconcile_widgets(&mut self) -> bool {
        let trays = find_taskbars();
        let desired = pick_target_trays(&trays, self.taskbar_target);
        let unchanged = desired.len() == self.widgets.len()
            && desired
                .iter()
                .zip(self.widgets.iter())
                .all(|(tray, widget)| *tray == widget.tray_hwnd);
        if unchanged {
            return false;
        }

        let cover = self.track.thumbnail_bytes.clone();
        let cover_bytes = cover.as_ref().map(|a| a.as_slice());
        let mut old = std::mem::take(&mut self.widgets);
        let mut next = Vec::with_capacity(desired.len());
        for tray in desired {
            if let Some(pos) = old.iter().position(|w| w.tray_hwnd == tray) {
                next.push(old.remove(pos));
            } else if let Some(mut reused) = old.pop() {
                reused.retarget(&self.ctx, tray, cover_bytes);
                next.push(reused);
            } else if let Ok(created) = TaskbarWidget::new(&self.ctx, widget_wndproc, tray) {
                next.push(created);
            }
        }
        drop(old);
        self.widgets = next;
        self.sync_widget_appearance();

        if !self.widgets.iter().any(|w| w.tray_hwnd == self.flyout_tray) {
            if let Some(first) = self.widgets.first() {
                self.flyout_tray = first.tray_hwnd;
            } else if self.flyout.visible {
                self.flyout.hide();
                self.set_progress_timer(false);
            }
        }
        true
    }

    /// Re-discovers taskbars after a topology change and re-lays out every widget.
    fn refresh_taskbars(&mut self) {
        let list_changed = self.reconcile_widgets();
        let mode_changed = self.refresh_taskbar_mode();
        if list_changed || mode_changed {
            self.apply_layout_mode(false);
        }
        self.sync_widget_layout();
        if list_changed || mode_changed {
            self.render_all();
        }
    }

    fn sync_widget_layout(&mut self) {
        let cover = self.track.thumbnail_bytes.clone();
        let cover_bytes = cover.as_ref().map(|a| a.as_slice());
        let active = self.track.is_active;
        for widget in self.widgets.iter_mut() {
            widget.sync_parent_and_position(&self.ctx, active, cover_bytes);
        }
    }

    fn sync_flyout_position(&mut self) {
        if !self.flyout.visible {
            return;
        }
        let cover = self.track.thumbnail_bytes.clone();
        let cover_bytes = cover.as_ref().map(|a| a.as_slice());
        let anchor = self
            .widgets
            .iter()
            .find(|w| w.tray_hwnd == self.flyout_tray)
            .or_else(|| self.widgets.first())
            .map(|w| (w.tray_hwnd, w.visible_client_x()));
        let Some((tray, anchor_x)) = anchor else {
            self.flyout.hide();
            self.set_progress_timer(false);
            return;
        };
        if tray != self.flyout_tray {
            self.flyout_tray = tray;
        }
        let has_strip = self.is_lyrics_mode();
        self.flyout
            .update_position(&self.ctx, cover_bytes, tray, anchor_x, has_strip);
    }

    fn render_all(&mut self) {
        self.render_inner(true);
    }

    fn render_inner(&mut self, sync_layout: bool) {
        let mut need_anim = false;
        if sync_layout {
            self.sync_widget_layout();
        }
        let lyrics = self.is_lyrics_mode();
        let show_controls = self.controls_enabled;
        for widget in self.widgets.iter_mut() {
            need_anim |= widget.render(
                &self.ctx,
                &self.track.title,
                &self.track.artist,
                lyrics,
                show_controls,
                &self.bottom_text,
                self.bottom_is_instrumental,
                self.track.is_playing,
                self.bottom_timed_ms,
                self.is_light_theme,
                self.accent_rgb,
                self.reduced_motion,
                self.high_contrast,
            );
        }
        if self.flyout.visible {
            if sync_layout {
                self.sync_flyout_position();
            }
            let pos = self.current_position_ms();
            let targets = self.current_flyout_lyric_targets();
            if self.flyout.hover_lyric.is_some_and(|s| targets[s].is_none()) {
                self.flyout.hover_lyric = None;
            }
            let triplet = flyout_lyric_lines(
                self.lyrics_enabled,
                self.lyrics.as_deref(),
                self.last_lyric_index,
            );
            need_anim |= self.flyout.render(
                &self.ctx,
                &self.track.title,
                &self.track.artist,
                &self.track.album,
                self.track.is_playing,
                pos,
                self.track.duration_ms,
                self.is_light_theme,
                self.accent_rgb,
                triplet,
                self.reduced_motion,
                self.high_contrast,
            );
        }
        self.set_anim_timer(need_anim);
    }

    fn active_filter_apps(&self) -> &[String] {
        match self.filter_mode {
            FilterMode::Whitelist => &self.allowed_apps,
            FilterMode::Blacklist => &self.blocked_apps,
        }
    }

    fn push_filter_to_smtc(&self) {
        if let Some(ref s) = self.smtc {
            s.send(SmtcCommand::UpdateFilter {
                enabled: self.filter_enabled,
                mode: self.filter_mode,
                apps: self.active_filter_apps().to_vec(),
            });
        }
    }

    fn push_settings_state(&mut self) {
        if !self.settings_win.is_ready() {
            return;
        }
        let taskbar_status = self.current_taskbar_status();
        self.last_pushed_taskbar_status = Some((taskbar_status, i18n::is_turkish()));
        self.settings_win.push_state(SettingsDrawParams {
            show_lyrics: self.lyrics_enabled,
            show_controls: self.controls_enabled,
            show_cover: self.appearance.show_cover,
            background_opacity: self.appearance.background_opacity,
            accent_source: self.appearance.accent_source,
            custom_accent_color: self.appearance.custom_accent_color,
            position: self.position,
            taskbar_target: self.taskbar_target,
            language: self.language,
            startup: settings::is_startup_enabled(),
            filter_enabled: self.filter_enabled,
            filter_mode: self.filter_mode,
            compact_taskbar: self.compact_taskbar_mode,
            compact_single_line: self.compact_single_line,
            hide_fullscreen: self.hide_fullscreen,
            taskbar_status,
            allowed_apps: &self.allowed_apps,
            blocked_apps: &self.blocked_apps,
            discovered_apps: &self.discovered_apps,
            is_light: self.is_light_theme,
            track_title: &self.track.title,
            track_artist: &self.track.artist,
            track_active: self.track.is_active,
            update_status: &self.update_status,
            last_update_check: self.last_update_check,
        });
    }

    fn prepare_open_settings_window(&mut self) {
        if self.flyout.visible {
            self.flyout.hide();
            self.set_progress_timer(false);
        }
        if self.settings_win.request_open() {
            self.push_settings_state();
        }
    }

    fn handle_settings_action(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::Ready => {
                self.settings_win.mark_ready();
                self.push_settings_state();
            }
            SettingsAction::Close => {
                self.settings_win.close_and_destroy();
            }
            SettingsAction::SelectTab(tab) => {
                self.settings_win.active_tab = tab;
                self.push_settings_state();
            }
            SettingsAction::ToggleLyrics => {
                self.handle_menu_cmd(CMD_LYRICS);
                self.push_settings_state();
            }
            SettingsAction::ToggleControls => {
                self.handle_menu_cmd(CMD_CONTROLS);
                self.push_settings_state();
            }
            SettingsAction::ToggleShowCover => {
                self.appearance.show_cover = !self.appearance.show_cover;
                settings::set_show_cover(self.appearance.show_cover);
                self.sync_widget_appearance();
                self.refresh_widget_widths();
                self.sync_widget_layout();
                self.render_all();
                self.push_settings_state();
            }
            SettingsAction::SetBackgroundOpacity(val) => {
                let clamped = val.min(100);
                if self.appearance.background_opacity != clamped {
                    self.appearance.background_opacity = clamped;
                    settings::set_background_opacity(clamped);
                    self.sync_widget_appearance();
                    self.render_all();
                }
                self.push_settings_state();
            }
            SettingsAction::SetAccentSource(source) => {
                if self.appearance.accent_source != source {
                    self.appearance.accent_source = source;
                    settings::set_accent_source(source);
                    self.recompute_accent();
                    self.render_all();
                }
                self.push_settings_state();
            }
            SettingsAction::SetAccentColor(colorref) => {
                let masked = colorref & 0x00FF_FFFF;
                self.appearance.custom_accent_color = masked;
                settings::set_custom_accent_color(masked);
                if self.appearance.accent_source == AccentSource::Custom {
                    self.recompute_accent();
                    self.render_all();
                }
                self.push_settings_state();
            }
            SettingsAction::ResetSettings => {
                settings::reset_all_settings();
                self.lyrics_enabled = true;
                self.controls_enabled = true;
                self.position = WidgetPosition::Left;
                self.taskbar_target = TaskbarTarget::Primary;
                self.compact_taskbar_mode = CompactTaskbarMode::Auto;
                self.compact_single_line = false;
                self.hide_fullscreen = true;
                self.language = AppLanguage::Auto;
                i18n::set_language_cache(self.language);
                self.filter_enabled = true;
                self.filter_mode = FilterMode::Whitelist;
                self.allowed_apps = vec!["spotify".to_string()];
                self.blocked_apps.clear();
                self.appearance = AppearanceSettings::default();
                self.sync_widget_appearance();
                self.reconcile_widgets();
                self.refresh_taskbar_mode();
                self.apply_layout_mode(false);
                self.sync_widget_layout();
                self.push_filter_to_smtc();
                self.recompute_accent();
                self.render_all();
                self.settings_win.show_toast(i18n::strings().toast_reset);
                self.push_settings_state();
            }
            SettingsAction::SetPosition(pos) => {
                if self.position != pos {
                    let cmd = match pos {
                        WidgetPosition::Left => CMD_POS_LEFT,
                        WidgetPosition::Right => CMD_POS_RIGHT,
                    };
                    self.handle_menu_cmd(cmd);
                }
                self.push_settings_state();
            }
            SettingsAction::SetTaskbarTarget(target) => {
                if self.taskbar_target != target {
                    self.taskbar_target = target;
                    settings::set_taskbar_target(target);
                    self.reconcile_widgets();
                    self.refresh_taskbar_mode();
                    self.apply_layout_mode(false);
                    self.sync_widget_layout();
                    self.render_all();
                }
                self.push_settings_state();
            }
            SettingsAction::SetLanguage(lang) => {
                if self.language != lang {
                    self.language = lang;
                    settings::set_language(lang);
                    i18n::set_language_cache(lang);
                }
                self.push_settings_state();
            }
            SettingsAction::ToggleStartup => {
                self.handle_menu_cmd(CMD_STARTUP);
                self.push_settings_state();
            }
            SettingsAction::SetCompactTaskbar(mode) => {
                if self.compact_taskbar_mode != mode {
                    self.compact_taskbar_mode = mode;
                    settings::set_compact_taskbar_mode(mode);
                    self.apply_layout_mode(false);
                    self.sync_widget_layout();
                    self.render_all();
                }
                self.push_settings_state();
            }
            SettingsAction::ToggleCompactSingleLine => {
                self.compact_single_line = !self.compact_single_line;
                settings::set_compact_single_line(self.compact_single_line);
                self.apply_layout_mode(false);
                self.sync_widget_layout();
                self.render_all();
                self.push_settings_state();
            }
            SettingsAction::ToggleHideFullscreen => {
                self.hide_fullscreen = !self.hide_fullscreen;
                settings::set_hide_fullscreen(self.hide_fullscreen);
                self.update_fullscreen_hiding();
                self.push_settings_state();
            }
            SettingsAction::ToggleFilterEnabled => {
                self.filter_enabled = !self.filter_enabled;
                settings::set_filter_enabled(self.filter_enabled);
                self.push_filter_to_smtc();
                self.push_settings_state();
            }
            SettingsAction::SetFilterMode(mode) => {
                if self.filter_mode != mode {
                    self.filter_mode = mode;
                    settings::set_filter_mode(mode);
                    self.push_filter_to_smtc();
                }
                self.push_settings_state();
            }
            SettingsAction::AddActiveApp(tok) => {
                if self.add_filter_app(tok) {
                    self.push_filter_to_smtc();
                    self.settings_win.show_toast(i18n::strings().toast_app_added);
                }
                self.push_settings_state();
            }
            SettingsAction::AddCustomApp(raw) => {
                let tok = settings::normalize_manual_app(&raw, &self.discovered_apps);
                if !tok.is_empty() && self.add_filter_app(tok) {
                    self.push_filter_to_smtc();
                    self.settings_win.show_toast(i18n::strings().toast_app_added);
                }
                self.push_settings_state();
            }
            SettingsAction::RemoveFilterApp(token) => {
                let removed = match self.filter_mode {
                    FilterMode::Whitelist => {
                        if let Some(pos) = self.allowed_apps.iter().position(|a| a == &token) {
                            self.allowed_apps.remove(pos);
                            settings::set_filter_apps(&self.allowed_apps);
                            true
                        } else {
                            false
                        }
                    }
                    FilterMode::Blacklist => {
                        if let Some(pos) = self.blocked_apps.iter().position(|a| a == &token) {
                            self.blocked_apps.remove(pos);
                            settings::set_blocked_apps(&self.blocked_apps);
                            true
                        } else {
                            false
                        }
                    }
                };
                if removed {
                    self.push_filter_to_smtc();
                    self.settings_win.show_toast(i18n::strings().toast_app_removed);
                }
                self.push_settings_state();
            }
            SettingsAction::CheckForUpdates => {
                if self.preview_mode {
                    self.settings_win.show_toast(i18n::strings().toast_update_uptodate);
                } else if let Some(ref u) = self.updater {
                    u.check(true);
                }
                self.push_settings_state();
            }
            SettingsAction::InstallUpdate => {
                if let UpdateStatus::Available(info) = self.update_status.clone() {
                    if !self.preview_mode {
                        if let Some(ref u) = self.updater {
                            u.download_and_install(info);
                        }
                    }
                }
                self.push_settings_state();
            }
            SettingsAction::Refresh => {
                self.handle_menu_cmd(CMD_REFRESH);
                self.settings_win.show_toast(i18n::strings().toast_refreshed);
                self.push_settings_state();
            }
            SettingsAction::Exit => {
                self.settings_win.close_and_destroy();
                self.handle_menu_cmd(CMD_EXIT);
            }
        }
    }

    fn add_filter_app(&mut self, tok: String) -> bool {
        match self.filter_mode {
            FilterMode::Whitelist => {
                if !self.allowed_apps.contains(&tok) {
                    self.allowed_apps.push(tok);
                    settings::set_filter_apps(&self.allowed_apps);
                    true
                } else {
                    false
                }
            }
            FilterMode::Blacklist => {
                if !self.blocked_apps.contains(&tok) {
                    self.blocked_apps.push(tok);
                    settings::set_blocked_apps(&self.blocked_apps);
                    true
                } else {
                    false
                }
            }
        }
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.event_rx.try_recv() {
            match ev {
                AppEvent::TrackChanged(info) => {
                    if !info.is_active {
                        self.track = TrackInfo::inactive();
                        self.last_lyrics_key.clear();
                        self.lyrics = None;
                        self.last_lyric_index = -2;
                        if let Some(ref svc) = self.lyrics_svc {
                            svc.cancel();
                        }
                        self.set_lyrics_timer(false);
                        self.set_progress_timer(false);
                        self.flyout.hide();
                        for widget in self.widgets.iter_mut() {
                            widget.hide();
                        }
                        self.set_anim_timer(false);
                        self.push_settings_state();
                        continue;
                    }

                    let key = info.track_key();
                    let track_changed = key != self.last_lyrics_key;
                    self.track = info;
                    self.apply_cover_if_changed();

                    if track_changed {
                        self.last_lyrics_key = key.clone();
                        self.lyrics = None;
                        self.last_lyric_index = -2;
                        if let Some(ref svc) = self.lyrics_svc {
                            svc.request(
                                self.track.title.clone(),
                                self.track.artist.clone(),
                                self.track.album.clone(),
                                self.track.duration_ms,
                                key,
                            );
                        }
                    }

                    self.apply_layout_mode(false);
                    self.sync_widget_layout();

                    self.set_lyrics_timer(self.is_lyrics_mode() && self.track.is_playing);
                    self.set_progress_timer(self.flyout.visible && self.track.is_playing);
                    self.push_settings_state();
                    self.render_all();
                }
                AppEvent::TimelineChanged {
                    position_ms,
                    duration_ms,
                    is_playing,
                    at,
                } => {
                    self.track.position_ms = position_ms;
                    self.track.duration_ms = duration_ms;
                    self.track.is_playing = is_playing;
                    self.track.last_updated = at;
                    if self.is_lyrics_mode() {
                        self.update_active_lyric(true);
                    }
                    self.render_all();
                }
                AppEvent::LyricsLoaded { track_key, lyrics } => {
                    if track_key != self.last_lyrics_key {
                        continue;
                    }
                    self.lyrics = lyrics;
                    self.last_lyric_index = -2;
                    self.apply_layout_mode(false);
                    self.set_lyrics_timer(self.is_lyrics_mode() && self.track.is_playing);
                    self.render_all();
                }
                AppEvent::SessionsDiscovered(tokens) => {
                    self.discovered_apps = tokens;
                    self.push_settings_state();
                }
                AppEvent::UpdateStatusChanged {
                    status,
                    last_check_unix,
                    manual,
                } => {
                    if let Some(ts) = last_check_unix {
                        self.last_update_check = Some(ts);
                    }
                    if manual {
                        let s = i18n::strings();
                        match &status {
                            UpdateStatus::UpToDate => self.settings_win.show_toast(s.toast_update_uptodate),
                            UpdateStatus::Available(_) => {
                                self.settings_win.show_toast(s.toast_update_available);
                            }
                            UpdateStatus::Error(_) => self.settings_win.show_toast(s.toast_update_error),
                            _ => {}
                        }
                    }
                    self.update_status = status;
                    self.push_settings_state();
                }
                AppEvent::UpdateReadyToRestart { exe_path, args } => {
                    self.pending_restart = Some((exe_path, args));
                    unsafe {
                        PostQuitMessage(0);
                    }
                }
            }
        }
    }

    fn handle_context_cmd(&mut self, cmd: u32) {
        match cmd {
            CMD_SETTINGS => self.prepare_open_settings_window(),
            CMD_UPDATE => {
                self.settings_win.active_tab = SettingsTab::About;
                if let UpdateStatus::Available(info) = self.update_status.clone() {
                    if !self.preview_mode {
                        if let Some(ref u) = self.updater {
                            u.download_and_install(info);
                        }
                    }
                } else if !self.preview_mode {
                    if let Some(ref u) = self.updater {
                        u.check(true);
                    }
                }
                self.prepare_open_settings_window();
            }
            _ => {
                self.handle_menu_cmd(cmd);
            }
        }
    }

    fn handle_menu_cmd(&mut self, cmd: u32) {
        match cmd {
            CMD_LYRICS => {
                self.lyrics_enabled = settings::toggle_show_lyrics();
                self.last_lyric_index = -2;
                self.apply_layout_mode(false);
                self.set_lyrics_timer(self.is_lyrics_mode() && self.track.is_playing);
                self.render_all();
            }
            CMD_CONTROLS => {
                self.controls_enabled = settings::toggle_show_controls();
                if !self.controls_enabled {
                    for widget in self.widgets.iter_mut() {
                        widget.hover_prev = false;
                        widget.press_prev = false;
                        widget.hover_play = false;
                        widget.press_play = false;
                        widget.hover_next = false;
                        widget.press_next = false;
                    }
                }
                self.apply_layout_mode(false);
                self.sync_widget_layout();
                self.sync_flyout_position();
                self.render_all();
            }
            CMD_POS_LEFT | CMD_POS_RIGHT => {
                let next = if cmd == CMD_POS_RIGHT {
                    WidgetPosition::Right
                } else {
                    WidgetPosition::Left
                };
                settings::set_widget_position(next);
                self.position = next;
                for widget in self.widgets.iter_mut() {
                    widget.position = next;
                }
                self.sync_widget_layout();
                self.sync_flyout_position();
                self.render_all();
            }
            CMD_STARTUP => {
                settings::toggle_startup();
            }
            CMD_REFRESH => {
                let cover = self.track.thumbnail_bytes.clone();
                let cover_bytes = cover.as_ref().map(|a| a.as_slice());
                for widget in self.widgets.iter_mut() {
                    widget.force_refresh(&self.ctx, cover_bytes);
                }
                self.reconcile_widgets();
                self.refresh_taskbar_mode();
                self.apply_layout_mode(false);
                self.sync_widget_layout();
                self.render_all();
            }
            CMD_EXIT => unsafe {
                PostQuitMessage(0);
            },
            _ => {}
        }
    }

    fn current_flyout_lyric_targets(&self) -> [Option<i64>; 5] {
        flyout_lyric_targets(
            self.lyrics_enabled,
            self.lyrics.as_deref(),
            self.last_lyric_index,
        )
    }

    fn seek_to_ms(&self, target_ms: i64) {
        let clamped = if self.track.duration_ms > 0 {
            target_ms.clamp(0, self.track.duration_ms)
        } else {
            target_ms.max(0)
        };
        if let Some(ref s) = self.smtc {
            s.send(SmtcCommand::SeekMs(clamped));
        }
    }

    fn toggle_flyout_mute(&mut self) {
        self.flyout.volume_muted = !self.flyout.volume_muted;
        if !self.preview_mode {
            let _ = audio::set_app_muted(
                &self.track.source_app_token,
                self.flyout.volume_muted,
            );
        }
    }

    fn sync_flyout_volume(&mut self) {
        if self.preview_mode {
            return;
        }
        match audio::get_app_volume(&self.track.source_app_token) {
            Some((_, muted)) => {
                self.flyout.volume_muted = muted;
            }
            None => {
                self.flyout.volume_muted = false;
            }
        }
    }

    fn toggle_flyout(&mut self, widget_idx: usize) {
        if self.flyout.visible {
            self.flyout.hide();
            self.set_progress_timer(false);
        } else if self.flyout.can_toggle_open() && self.track.is_active {
            let Some(widget) = self.widgets.get(widget_idx) else {
                return;
            };
            let tray = widget.tray_hwnd;
            let anchor_x = widget.visible_client_x();
            self.flyout_tray = tray;
            let cover = self.track.thumbnail_bytes.clone();
            let cover_bytes = cover.as_ref().map(|a| a.as_slice());
            let has_strip = self.is_lyrics_mode();
            self.sync_flyout_volume();
            self.flyout.show(
                &self.ctx,
                cover_bytes,
                tray,
                anchor_x,
                has_strip,
                !self.reduced_motion,
            );
            self.set_progress_timer(self.track.is_playing);
            self.render_all();
        }
    }
}

fn resolve_accent(
    source: AccentSource,
    custom_colorref: u32,
    cover_accent: Option<(f32, f32, f32)>,
    is_light: bool,
) -> Option<(f32, f32, f32)> {
    match source {
        AccentSource::Cover => cover_accent,
        AccentSource::Windows => Some(settings::get_windows_accent_color(is_light)),
        AccentSource::Custom => Some(settings::colorref_to_srgb_f32(custom_colorref)),
    }
}

fn widget_width_dip(
    compact: bool,
    lyrics_mode: bool,
    single_line: bool,
    show_controls: bool,
    show_cover: bool,
) -> f32 {
    let base = if compact && single_line {
        if show_controls {
            SMALL_SINGLE_WIDTH_DIP
        } else {
            SMALL_SINGLE_MINIMAL_WIDTH_DIP
        }
    } else {
        match (compact, lyrics_mode, show_controls) {
            (false, true, true) => EXPANDED_WIDTH_DIP,
            (false, true, false) => EXPANDED_MINIMAL_WIDTH_DIP,
            (false, false, true) => COMPACT_WIDTH_DIP,
            (false, false, false) => COMPACT_MINIMAL_WIDTH_DIP,
            (true, true, true) => SMALL_EXPANDED_WIDTH_DIP,
            (true, true, false) => SMALL_EXPANDED_MINIMAL_WIDTH_DIP,
            (true, false, true) => SMALL_COMPACT_WIDTH_DIP,
            (true, false, false) => SMALL_COMPACT_MINIMAL_WIDTH_DIP,
        }
    };
    if show_cover {
        base
    } else {
        // Subtract cover+gap delta: standard (49 - 12 = 37), compact (30 - 8 = 22)
        base - if compact { 22.0 } else { 37.0 }
    }
}

/// Reads Windows animation and high-contrast accessibility settings.
/// Failures fall back to animations enabled and high contrast off.
fn read_system_accessibility() -> (bool, bool) {
    unsafe {
        let mut anim = BOOL(1);
        let animations_enabled = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut anim as *mut BOOL as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .map(|_| anim.as_bool())
        .unwrap_or(true);

        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let high_contrast = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut HIGHCONTRASTW as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .map(|_| (hc.dwFlags.0 & HCF_HIGHCONTRASTON.0) != 0)
        .unwrap_or(false);
        (animations_enabled, high_contrast)
    }
}

const FULLSCREEN_TOLERANCE_PX: i32 = 2;

/// Pure check: does a window rect cover its monitor (within a small border tolerance)?
fn rect_covers_monitor(window: RECT, monitor: RECT) -> bool {
    if window.right <= window.left || window.bottom <= window.top {
        return false;
    }
    let tol = FULLSCREEN_TOLERANCE_PX;
    (window.left - monitor.left).abs() <= tol
        && (window.top - monitor.top).abs() <= tol
        && (window.right - monitor.right).abs() <= tol
        && (window.bottom - monitor.bottom).abs() <= tol
}

fn rects_equal(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Returns the monitor rect of the foreground window if it covers that monitor fully.
unsafe fn detect_fullscreen_monitor() -> Option<RECT> {
    let hwnd = GetForegroundWindow();
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == GetCurrentProcessId() {
        return None;
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return None;
    }

    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
    {
        return None;
    }

    let mut buf = [0u16; 64];
    let len = GetClassNameW(hwnd, &mut buf);
    if len > 0 {
        let class = String::from_utf16_lossy(&buf[..len as usize]);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return None;
        }
    }

    let mut rect = RECT::default();
    let got = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &mut rect as *mut RECT as *mut std::ffi::c_void,
        std::mem::size_of::<RECT>() as u32,
    )
    .is_ok();
    if !got && GetWindowRect(hwnd, &mut rect).is_err() {
        return None;
    }

    let monitor = monitor_rect_for_hwnd(hwnd)?;
    if rect_covers_monitor(rect, monitor) {
        Some(monitor)
    } else {
        None
    }
}

unsafe fn monitor_rect_for_hwnd(hwnd: HWND) -> Option<RECT> {
    if hwnd.0.is_null() {
        return None;
    }
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    if mon.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(mon, &mut info).as_bool() {
        Some(info.rcMonitor)
    } else {
        None
    }
}

fn flyout_lyric_lines<'a>(
    enabled: bool,
    lyrics: Option<&'a SyncedLyrics>,
    idx: i32,
) -> Option<[&'a str; 5]> {
    if !enabled {
        return None;
    }
    let lines = &lyrics?.lines;
    if lines.is_empty() {
        return None;
    }
    let line_at = |i: i32| -> &'a str {
        if i >= 0 && (i as usize) < lines.len() {
            lines[i as usize].text.as_str()
        } else {
            ""
        }
    };
    let cur = if idx >= 0 && (idx as usize) < lines.len() {
        lines[idx as usize].text.as_str()
    } else {
        "♪"
    };
    Some([
        line_at(idx - 2),
        line_at(idx - 1),
        cur,
        line_at(idx + 1),
        line_at(idx + 2),
    ])
}

fn flyout_lyric_targets(
    enabled: bool,
    lyrics: Option<&SyncedLyrics>,
    idx: i32,
) -> [Option<i64>; 5] {
    if !enabled {
        return [None; 5];
    }
    let Some(lines) = lyrics.map(|l| &l.lines) else {
        return [None; 5];
    };
    if lines.is_empty() {
        return [None; 5];
    }
    std::array::from_fn(|slot| {
        let line_idx = idx + (slot as i32 - 2);
        if line_idx >= 0 && (line_idx as usize) < lines.len() {
            let line = &lines[line_idx as usize];
            if !line.text.trim().is_empty() {
                return Some(line.time_ms);
            }
        }
        None
    })
}

fn find_next_non_empty(lines: &[LyricLine], start: usize) -> &str {
    let end = lines.len().min(start + 3);
    for line in &lines[start..end] {
        if !line.text.trim().is_empty() {
            return &line.text;
        }
    }
    ""
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(first) = args.get(1) {
        let lower = first.to_ascii_lowercase();
        if lower == "--veloapp-uninstall" {
            settings::set_startup_enabled(false);
            return;
        }
        if lower.starts_with("--veloapp-") {
            return;
        }
    }
    let preview_flyout = args.iter().any(|a| a.eq_ignore_ascii_case("--preview-flyout"));
    let preview_settings_media = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-settings-media"));
    let preview_settings_blacklist = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-blacklist"));
    let preview_settings_about = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-settings-about"));
    let preview_light = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-light"));
    let preview_dropdown = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-dropdown"));
    let preview_right = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-right"));
    let preview_update = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-update"));
    let preview_no_controls = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-no-controls"));
    let preview_single_line = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-single-line"));
    let preview_reduced_motion = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-reduced-motion"));
    let preview_high_contrast = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-high-contrast"));
    let preview_no_cover = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-no-cover"));
    let after_update = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--after-update"));
    let start_background = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--background"));
    let preview_settings = preview_settings_media
        || preview_settings_about
        || args.iter().any(|a| a.eq_ignore_ascii_case("--preview-settings"));
    let preview_mode = preview_flyout
        || preview_settings
        || args.iter().any(|a| a.eq_ignore_ascii_case("--preview"));

    let mutex_name = if preview_mode {
        "Global\\Nuggetly_Preview"
    } else {
        "Global\\Nuggetly_SingleInstance"
    };

    unsafe {
        let mutex_wide = to_wide_null(mutex_name);
        let mut mutex_handle = None;
        let max_attempts = if after_update { 50 } else { 1 };
        for i in 0..max_attempts {
            let h = CreateMutexW(None, true, PCWSTR(mutex_wide.as_ptr()));
            if windows::Win32::Foundation::GetLastError() != ERROR_ALREADY_EXISTS {
                mutex_handle = h.ok();
                break;
            }
            if let Ok(existing) = h {
                let _ = CloseHandle(existing);
            }
            if i + 1 < max_attempts {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        if mutex_handle.is_none() {
            if !after_update && !start_background && !preview_mode {
                let cls = to_wide_null("NuggetlySettings");
                if let Ok(existing) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
                    if !existing.0.is_null() {
                        let _ = PostMessageW(existing, WM_APP_SHOW_SETTINGS, WPARAM(0), LPARAM(0));
                    }
                }
            }
            return;
        }
        if !preview_mode {
            let bootstrapped = updater::run_velopack_bootstrap_if_needed(after_update, || {
                if let Some(h) = mutex_handle.take() {
                    let _ = CloseHandle(h);
                }
            });
            if bootstrapped {
                if let Some(h) = mutex_handle.take() {
                    let _ = CloseHandle(h);
                }
                return;
            }
            updater::cleanup_old_binary(after_update);
        }

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        tray::enable_dark_menus();

        let Ok(ctx) = RenderContext::new() else {
            CoUninitialize();
            return;
        };
        let Ok(host) = TaskbarHost::new(host_wndproc) else {
            drop(ctx);
            CoUninitialize();
            return;
        };
        let Ok(flyout) = FlyoutWindow::new(&ctx, flyout_wndproc, preview_flyout) else {
            drop(host);
            drop(ctx);
            CoUninitialize();
            return;
        };
        let Ok(settings_win) = SettingsWindow::new(settings_wndproc) else {
            drop(flyout);
            drop(host);
            drop(ctx);
            CoUninitialize();
            return;
        };
        let tray = if preview_mode {
            None
        } else {
            TrayIcon::new(tray_wndproc).ok()
        };

        let (event_tx, event_rx) = mpsc::channel();
        let lyrics_enabled = if preview_mode {
            true
        } else {
            settings::get_show_lyrics()
        };
        let controls_enabled = if preview_mode {
            !preview_no_controls
        } else {
            settings::get_show_controls()
        };
        let filter_enabled = settings::get_filter_enabled();
        let filter_mode = settings::get_filter_mode();
        let allowed_apps = settings::get_filter_apps();
        let blocked_apps = settings::get_blocked_apps();
        let initial_apps = match filter_mode {
            FilterMode::Whitelist => allowed_apps.clone(),
            FilterMode::Blacklist => blocked_apps.clone(),
        };
        let language = settings::get_language();
        i18n::set_language_cache(language);

        let (smtc, lyrics_svc, updater) = if preview_mode {
            (None, None, None)
        } else {
            (
                Some(start_smtc_service(
                    host.hwnd,
                    event_tx.clone(),
                    filter_enabled,
                    filter_mode,
                    initial_apps,
                )),
                Some(start_lyrics_service(host.hwnd, event_tx.clone())),
                Some(start_updater_service(host.hwnd, event_tx)),
            )
        };
        let last_update_check = if preview_mode {
            Some(updater::now_unix_secs())
        } else {
            settings::get_last_update_check()
        };
        let initial_update_status = if preview_mode && preview_update {
            UpdateStatus::Available(UpdateInfo {
                version: "1.1.0".into(),
                tag_name: "v1.1.0".into(),
                download_url: "https://github.com/RogRogue/nuggetly/releases/download/v1.1.0/nuggetly.exe".into(),
                asset_size: 925_000,
                html_url: "https://github.com/RogRogue/nuggetly/releases/tag/v1.1.0".into(),
            })
        } else if preview_mode {
            UpdateStatus::UpToDate
        } else {
            UpdateStatus::Idle
        };

        let is_light_theme = if preview_light {
            true
        } else {
            settings::is_system_light_theme()
        };
        flyout.set_light_theme(is_light_theme);
        settings_win.set_light_theme(is_light_theme);
        let position = settings::get_widget_position();
        let taskbar_target = settings::get_taskbar_target();
        let compact_single_line = if preview_single_line {
            true
        } else {
            settings::get_compact_single_line()
        };
        let hide_fullscreen = settings::get_hide_fullscreen();
        let mut appearance = settings::get_appearance_settings();
        if preview_mode && preview_no_cover {
            appearance.show_cover = false;
        }
        let (sys_animations, sys_high_contrast) = read_system_accessibility();
        let animations_enabled = if preview_reduced_motion {
            false
        } else {
            sys_animations
        };
        let reduced_motion = !animations_enabled;
        let high_contrast = preview_high_contrast || sys_high_contrast;

        let mut state = AppState {
            ctx,
            host,
            widgets: Vec::new(),
            flyout,
            flyout_tray: HWND::default(),
            settings_win,
            tray,
            event_rx,
            smtc,
            lyrics_svc,
            updater,
            update_status: initial_update_status,
            last_update_check,
            pending_restart: None,
            preview_mode,
            preview_flyout,
            preview_start: Instant::now(),
            track: TrackInfo::inactive(),
            last_thumb_ptr: 0,
            last_lyrics_key: String::new(),
            lyrics: None,
            lyrics_enabled,
            controls_enabled,
            last_lyric_index: -2,
            bottom_text: String::new(),
            bottom_is_instrumental: false,
            bottom_timed_ms: None,
            anim_timer_on: false,
            lyrics_timer_on: false,
            progress_timer_on: false,
            flyout_tracking_mouse: false,
            filter_enabled,
            filter_mode,
            taskbar_target,
            compact_taskbar_mode: settings::get_compact_taskbar_mode(),
            compact_single_line,
            hide_fullscreen,
            animations_enabled,
            reduced_motion,
            high_contrast,
            position,
            allowed_apps,
            blocked_apps,
            discovered_apps: Vec::new(),
            language,
            is_light_theme,
            appearance,
            cover_accent_rgb: None,
            accent_rgb: None,
            last_pushed_taskbar_status: None,
        };
        state.recompute_accent();

        state.reconcile_widgets();
        state.refresh_taskbar_mode();

        if preview_mode {
            let sample_art = create_preview_album_art();
            let sample_lyrics = Arc::new(SyncedLyrics {
                lines: vec![
                    LyricLine {
                        time_ms: 0,
                        text: "The shade always comes at the worst times, you ask me what I'm thinking about".into(),
                    },
                    LyricLine {
                        time_ms: 4500,
                        text: "I tell you that I'm fine, yeah, it's alright".into(),
                    },
                    LyricLine {
                        time_ms: 9000,
                        text: "And I'm leaving tonight".into(),
                    },
                ],
            });
            state.track = TrackInfo {
                title: "Daddy Issues".into(),
                artist: "The Neighbourhood".into(),
                album: "Wiped Out!".into(),
                is_playing: true,
                duration_ms: 258_000,
                position_ms: if preview_flyout { 75_000 } else { 0 },
                last_updated: Instant::now(),
                thumbnail_bytes: Some(sample_art),
                is_active: true,
                source_app_token: "spotify".into(),
            };
            state.lyrics = Some(sample_lyrics);
            state.flyout.volume_muted = false;
            state.apply_cover_if_changed();
            state.apply_layout_mode(false);
            state.sync_widget_layout();
            if preview_flyout {
                if let Some((tray, anchor_x)) =
                    state.widgets.first().map(|w| (w.tray_hwnd, w.visible_client_x()))
                {
                    state.flyout_tray = tray;
                    let cover = state.track.thumbnail_bytes.clone();
                    let cover_bytes = cover.as_ref().map(|a| a.as_slice());
                    let has_strip = state.is_lyrics_mode();
                    state
                        .flyout
                        .show(&state.ctx, cover_bytes, tray, anchor_x, has_strip, false);
                }
            }
            if preview_settings {
                state.settings_win.active_tab = if preview_settings_media {
                    SettingsTab::Media
                } else if preview_settings_about {
                    SettingsTab::About
                } else {
                    SettingsTab::General
                };
                if preview_settings_media {
                    state.filter_enabled = true;
                    state.discovered_apps = vec!["chrome".into(), "msedge".into(), "spotify".into()];
                    state.allowed_apps = vec!["spotify".into(), "applemusic".into()];
                    state.blocked_apps = vec!["chrome".into(), "msedge".into()];
                    state.filter_mode = if preview_settings_blacklist {
                        FilterMode::Blacklist
                    } else {
                        FilterMode::Whitelist
                    };
                }
                if preview_right {
                    state.position = WidgetPosition::Right;
                    for widget in state.widgets.iter_mut() {
                        widget.position = WidgetPosition::Right;
                    }
                    state.sync_widget_layout();
                    state.sync_flyout_position();
                }
                let _ = preview_dropdown;
                let _ = state.settings_win.request_open();
            }
            state.set_lyrics_timer(true);
            state.render_all();
        }

        let _ = SetTimer(state.host.hwnd, TIMER_ANCHOR, 500, None);
        if !preview_mode {
            let _ = SetTimer(state.host.hwnd, TIMER_UPDATE_CHECK, UPDATE_POLL_INTERVAL_MS, None);
            if updater::should_auto_check(state.last_update_check, updater::now_unix_secs()) {
                if let Some(ref u) = state.updater {
                    u.check(false);
                }
            }
        }

        APP.with(|cell| {
            *cell.borrow_mut() = Some(state);
        });

        if !preview_mode && !start_background && !after_update {
            APP.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(s) = b.as_mut() {
                        s.prepare_open_settings_window();
                    }
                }
            });
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let restart_cmd = APP.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let cmd = borrow.as_mut().and_then(|s| s.pending_restart.take());
            *borrow = None;
            cmd
        });

        if let Some(h) = mutex_handle {
            let _ = CloseHandle(h);
        }
        CoUninitialize();

        if let Some((exe, args)) = restart_cmd {
            let _ = std::process::Command::new(exe).args(args).spawn();
        }
    }
}

fn mouse_xy_dip(lparam: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

unsafe fn cursor_inside_hwnd(hwnd: HWND) -> bool {
    let mut pt = POINT::default();
    let mut rc = RECT::default();
    if GetCursorPos(&mut pt).is_ok() && GetWindowRect(hwnd, &mut rc).is_ok() {
        pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
    } else {
        false
    }
}

unsafe extern "system" fn widget_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // FluentFlyout Explorer freeze protection messages
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_GETOBJECT | WM_SHOWWINDOW | WM_WINDOWPOSCHANGING | WM_NCCALCSIZE | WM_IME_SETCONTEXT
        | WM_IME_NOTIFY => return LRESULT(0),
        _ => {}
    }

    // Open the modal context menu outside APP's RefCell borrow so re-entrant
    // WM_MOUSELEAVE and timer messages are processed instead of dropped.
    if msg == WM_RBUTTONUP {
        let status = APP.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|b| b.as_ref().map(|a| a.update_status.clone()))
                .unwrap_or(UpdateStatus::Idle)
        });
        let cmd = show_context_menu(hwnd, &status);
        APP.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(app) = borrow.as_mut() {
                    let mut changed = false;
                    if let Some(idx) = app.widget_index(hwnd) {
                        app.widgets[idx].tracking_mouse = false;
                        if !cursor_inside_hwnd(hwnd) {
                            changed = app.widgets[idx].set_hovered(false);
                        }
                    }
                    if changed {
                        app.refresh_widget_widths();
                        app.render_all();
                    }
                    app.handle_context_cmd(cmd);
                }
            }
        });
        return LRESULT(0);
    }

    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };
        let Some(idx) = app.widget_index(hwnd) else {
            return None;
        };
        if app.widgets[idx].hidden_for_fullscreen {
            return Some(LRESULT(0));
        }

        match msg {
            WM_MBUTTONUP => {
                if app.preview_mode {
                    app.track.is_playing = !app.track.is_playing;
                } else if let Some(ref s) = app.smtc {
                    s.send(SmtcCommand::TogglePlayPause);
                }
                app.render_all();
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                let step = if delta > 0 { 5 } else { -5 };
                if let Some(pct) = audio::adjust_app_volume(&app.track.source_app_token, step) {
                    app.widgets[idx].volume_hud = Some((pct, Instant::now()));
                    if app.flyout.visible && step > 0 {
                        app.flyout.volume_muted = false;
                    }
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_DPICHANGED | WM_DPICHANGED_AFTERPARENT => {
                let cover = app.track.thumbnail_bytes.clone();
                let cover_bytes = cover.as_ref().map(|a| a.as_slice());
                app.widgets[idx].force_refresh(&app.ctx, cover_bytes);
                app.widgets[idx].sync_parent_and_position(
                    &app.ctx,
                    app.track.is_active,
                    cover_bytes,
                );
                app.render_all();
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if !app.widgets[idx].tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.widgets[idx].tracking_mouse = true;
                }
                let (x, y) = mouse_xy_dip(lparam, app.widgets[idx].scale);
                let c1 = app.widgets[idx].set_hovered(true);
                if c1 {
                    app.refresh_widget_widths();
                }
                let effective_controls =
                    app.widgets[idx].effective_show_controls(app.controls_enabled);
                let c2 = app.widgets[idx].update_button_hover(x, y, effective_controls);
                if c1 || c2 {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                app.widgets[idx].tracking_mouse = false;
                if app.widgets[idx].set_hovered(false) {
                    app.refresh_widget_widths();
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy_dip(lparam, app.widgets[idx].scale);
                let effective_controls =
                    app.widgets[idx].effective_show_controls(app.controls_enabled);
                if effective_controls {
                    let m = app.widgets[idx].metrics();
                    let prev_r = m.prev_rect();
                    let play_r = m.play_rect();
                    let next_r = m.next_rect();
                    app.widgets[idx].press_prev = point_in_rect(x, y, prev_r);
                    app.widgets[idx].press_play = point_in_rect(x, y, play_r);
                    app.widgets[idx].press_next = point_in_rect(x, y, next_r);
                    app.widgets[idx].press_body = !app.widgets[idx].press_prev
                        && !app.widgets[idx].press_play
                        && !app.widgets[idx].press_next;
                } else {
                    app.widgets[idx].press_prev = false;
                    app.widgets[idx].press_play = false;
                    app.widgets[idx].press_next = false;
                    app.widgets[idx].press_body = true;
                }
                app.render_all();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy_dip(lparam, app.widgets[idx].scale);
                let m = app.widgets[idx].metrics();
                let prev_r = m.prev_rect();
                let play_r = m.play_rect();
                let next_r = m.next_rect();
                let effective_controls =
                    app.widgets[idx].effective_show_controls(app.controls_enabled);
                let was_prev = app.widgets[idx].press_prev;
                let was_play = app.widgets[idx].press_play;
                let was_next = app.widgets[idx].press_next;
                let was_body = app.widgets[idx].press_body;
                app.widgets[idx].press_prev = false;
                app.widgets[idx].press_play = false;
                app.widgets[idx].press_next = false;
                app.widgets[idx].press_body = false;

                if was_prev && effective_controls && point_in_rect(x, y, prev_r) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipPrevious);
                    }
                } else if was_play && effective_controls && point_in_rect(x, y, play_r) {
                    if app.preview_mode {
                        app.track.is_playing = !app.track.is_playing;
                    } else if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::TogglePlayPause);
                    }
                } else if was_next && effective_controls && point_in_rect(x, y, next_r) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipNext);
                    }
                } else if was_body
                    && (!effective_controls
                        || (!point_in_rect(x, y, prev_r)
                            && !point_in_rect(x, y, play_r)
                            && !point_in_rect(x, y, next_r)))
                {
                    app.toggle_flyout(idx);
                }
                app.render_all();
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };

        if app.host.taskbar_created_msg != 0 && msg == app.host.taskbar_created_msg {
            let cover = app.track.thumbnail_bytes.clone();
            let cover_bytes = cover.as_ref().map(|a| a.as_slice());
            for widget in app.widgets.iter_mut() {
                widget.force_refresh(&app.ctx, cover_bytes);
            }
            app.refresh_taskbars();
            return Some(LRESULT(0));
        }

        match msg {
            WM_APP_TRACK_UPDATED | WM_APP_TIMELINE_UPDATED | WM_APP_LYRICS_UPDATED
            | WM_APP_UPDATE_CHANGED => {
                app.drain_events();
                Some(LRESULT(0))
            }
            WM_SETTINGCHANGE => {
                app.is_light_theme = settings::is_system_light_theme();
                app.flyout.set_light_theme(app.is_light_theme);
                app.settings_win.set_light_theme(app.is_light_theme);
                let (animations_enabled, high_contrast) = read_system_accessibility();
                app.animations_enabled = animations_enabled;
                app.reduced_motion = !animations_enabled;
                app.high_contrast = high_contrast;
                app.recompute_accent();
                if app.refresh_taskbar_mode() {
                    app.apply_layout_mode(false);
                }
                app.sync_widget_layout();
                app.push_settings_state();
                app.render_all();
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE => {
                app.refresh_taskbars();
                app.update_fullscreen_hiding();
                app.push_settings_state_if_status_changed();
                Some(LRESULT(0))
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_ANIM => {
                        app.render_inner(false);
                    }
                    TIMER_LYRICS => {
                        if app.update_active_lyric(true) {
                            app.render_all();
                        }
                    }
                    TIMER_ANCHOR => {
                        app.refresh_taskbars();
                        app.update_fullscreen_hiding();
                        app.push_settings_state_if_status_changed();
                        let mut hover_changed = false;
                        for widget in app.widgets.iter_mut() {
                            if widget.hidden_for_fullscreen {
                                continue;
                            }
                            if widget.is_hovered && !cursor_inside_hwnd(widget.hwnd) {
                                widget.tracking_mouse = false;
                                hover_changed |= widget.set_hovered(false);
                            }
                        }
                        if hover_changed {
                            app.refresh_widget_widths();
                            app.render_all();
                        }
                    }
                    TIMER_UPDATE_CHECK => {
                        if !app.preview_mode
                            && updater::should_auto_check(
                                app.last_update_check,
                                updater::now_unix_secs(),
                            )
                        {
                            if let Some(ref u) = app.updater {
                                if !u.is_busy() {
                                    u.check(false);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

unsafe extern "system" fn flyout_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };

        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    app.flyout.cancel_drag();
                    if !app.flyout.keep_open_preview {
                        app.flyout.last_deactivated = Some(Instant::now());
                        app.flyout_tracking_mouse = false;
                        app.flyout.hide();
                        app.set_progress_timer(false);
                    }
                }
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                if app.flyout.drag.take().is_some() {
                    app.flyout.press_prev = false;
                    app.flyout.press_play = false;
                    app.flyout.press_next = false;
                    app.flyout.press_mute = false;
                    app.flyout.press_lyric = None;
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                if wparam.0 as u16 == VK_ESCAPE.0 {
                    app.flyout.hide();
                    app.set_progress_timer(false);
                    return Some(LRESULT(0));
                }
                None
            }
            WM_TIMER => {
                if wparam.0 == TIMER_PROGRESS {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if !app.flyout_tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.flyout_tracking_mouse = true;
                }
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);
                let targets = app.current_flyout_lyric_targets();
                let hover_changed = app.flyout.update_hover(x, y, &targets);
                let drag_changed = match app.flyout.drag {
                    Some(FlyoutDrag::Progress(_)) => {
                        let ratio = FlyoutWindow::progress_ratio_at(x);
                        app.flyout.drag = Some(FlyoutDrag::Progress(ratio));
                        true
                    }
                    None => false,
                };
                if hover_changed || drag_changed {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                    let cursor_id = if app.flyout.is_cursor_interactive() {
                        IDC_HAND
                    } else {
                        IDC_ARROW
                    };
                    if let Ok(hcur) = LoadCursorW(None, cursor_id) {
                        let _ = SetCursor(hcur);
                    }
                    return Some(LRESULT(1));
                }
                None
            }
            WM_MOUSELEAVE => {
                app.flyout_tracking_mouse = false;
                if app.flyout.clear_hover() {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                let step = if delta > 0 { 5 } else { -5 };
                if let Some(pct) = audio::adjust_app_volume(&app.track.source_app_token, step) {
                    let now = Instant::now();
                    for widget in app.widgets.iter_mut() {
                        widget.volume_hud = Some((pct, now));
                    }
                    if step > 0 {
                        app.flyout.volume_muted = false;
                    }
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);
                app.flyout.press_prev = false;
                app.flyout.press_play = false;
                app.flyout.press_next = false;
                app.flyout.press_lyric = None;
                app.flyout.press_mute = FlyoutWindow::hit_mute(x, y);

                if let Some(ratio) = FlyoutWindow::hit_progress(x, y) {
                    app.flyout.start_drag(FlyoutDrag::Progress(ratio));
                } else {
                    app.flyout.press_prev =
                        point_in_rect(x, y, renderer::flyout_prev_rect(FLYOUT_WIDTH_DIP));
                    app.flyout.press_play =
                        point_in_rect(x, y, renderer::flyout_play_rect(FLYOUT_WIDTH_DIP));
                    app.flyout.press_next =
                        point_in_rect(x, y, renderer::flyout_next_rect(FLYOUT_WIDTH_DIP));
                    let targets = app.current_flyout_lyric_targets();
                    app.flyout.press_lyric = app
                        .flyout
                        .hit_lyric_slot(x, y, &targets)
                        .and_then(|slot| targets[slot].map(|ms| (slot, ms)));
                }
                app.render_all();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);

                if let Some(drag) = app.flyout.drag.take() {
                    app.flyout.cancel_drag();
                    match drag {
                        FlyoutDrag::Progress(_) => {
                            let ratio = FlyoutWindow::progress_ratio_at(x);
                            if app.track.duration_ms > 0 {
                                let target_ms =
                                    (app.track.duration_ms as f64 * ratio as f64).round() as i64;
                                app.seek_to_ms(target_ms);
                            }
                        }
                    }
                    app.render_all();
                    return Some(LRESULT(0));
                }

                let wp = app.flyout.press_prev;
                let wpl = app.flyout.press_play;
                let wn = app.flyout.press_next;
                let wmute = app.flyout.press_mute;
                let wlyric = app.flyout.press_lyric.take();
                app.flyout.press_prev = false;
                app.flyout.press_play = false;
                app.flyout.press_next = false;
                app.flyout.press_mute = false;

                if wp && point_in_rect(x, y, renderer::flyout_prev_rect(FLYOUT_WIDTH_DIP)) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipPrevious);
                    }
                } else if wpl && point_in_rect(x, y, renderer::flyout_play_rect(FLYOUT_WIDTH_DIP)) {
                    if app.preview_mode {
                        app.track.is_playing = !app.track.is_playing;
                    } else if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::TogglePlayPause);
                    }
                } else if wn && point_in_rect(x, y, renderer::flyout_next_rect(FLYOUT_WIDTH_DIP)) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipNext);
                    }
                } else if wmute && FlyoutWindow::hit_mute(x, y) {
                    app.toggle_flyout_mute();
                } else if FlyoutWindow::hit_cover(x, y) {
                    app.flyout.hide();
                    app.set_progress_timer(false);
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::FocusActiveApp);
                    }
                } else if let Some((slot, target_ms)) = wlyric {
                    if point_in_rect(x, y, renderer::flyout_lyric_row_rect(FLYOUT_WIDTH_DIP, slot))
                    {
                        app.seek_to_ms(target_ms);
                    }
                }
                app.render_all();
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Open the modal context menu outside APP's RefCell borrow so re-entrant
    // messages (timers, updates, WM_NULL) are processed cleanly.
    if msg == WM_TRAY_ICON && TrayIcon::is_context_click(lparam) {
        let status = APP.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|b| b.as_ref().map(|a| a.update_status.clone()))
                .unwrap_or(UpdateStatus::Idle)
        });
        let cmd = show_context_menu(hwnd, &status);
        APP.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(app) = borrow.as_mut() {
                    app.handle_context_cmd(cmd);
                }
            }
        });
        return LRESULT(0);
    }

    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };

        if msg == WM_TRAY_ICON {
            if TrayIcon::is_left_click(lparam) {
                app.prepare_open_settings_window();
            }
            return Some(LRESULT(0));
        } else if let Some(ref t) = app.tray {
            if t.taskbar_created_msg != 0 && msg == t.taskbar_created_msg {
                t.re_add();
                return Some(LRESULT(0));
            }
        }
        None
    });

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_SHOW_SETTINGS => {
            APP.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(a) = b.as_mut() {
                        a.prepare_open_settings_window();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_WEBVIEW_MSG => {
            let events = APP.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut b| b.as_mut().map(|a| a.settings_win.drain_events()))
                    .unwrap_or_default()
            });
            for ev in events {
                match ev {
                    SettingsProcessEvent::Exited => {
                        APP.with(|cell| {
                            if let Ok(mut b) = cell.try_borrow_mut() {
                                if let Some(app) = b.as_mut() {
                                    app.settings_win.mark_exited();
                                }
                            }
                        });
                    }
                    SettingsProcessEvent::Action(raw) => {
                        let Some(action) = parse_js_action(&raw) else {
                            continue;
                        };
                        APP.with(|cell| {
                            if let Ok(mut b) = cell.try_borrow_mut() {
                                if let Some(app) = b.as_mut() {
                                    app.handle_settings_action(action);
                                }
                            }
                        });
                    }
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }

    default_wndproc(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_lyrics() -> SyncedLyrics {
        SyncedLyrics {
            lines: ["a", "b", "c", "d", "e"]
                .into_iter()
                .enumerate()
                .map(|(i, text)| LyricLine {
                    time_ms: i as i64 * 1000,
                    text: text.to_string(),
                })
                .collect(),
        }
    }

    #[test]
    fn flyout_lyric_lines_windows() {
        let lyrics = sample_lyrics();
        assert_eq!(flyout_lyric_lines(false, Some(&lyrics), 2), None);
        assert_eq!(
            flyout_lyric_lines(true, Some(&lyrics), 0),
            Some(["", "", "a", "b", "c"])
        );
        assert_eq!(
            flyout_lyric_lines(true, Some(&lyrics), 2),
            Some(["a", "b", "c", "d", "e"])
        );
        assert_eq!(
            flyout_lyric_lines(true, Some(&lyrics), 4),
            Some(["c", "d", "e", "", ""])
        );
        assert_eq!(
            flyout_lyric_lines(true, Some(&lyrics), -1),
            Some(["", "", "♪", "a", "b"])
        );
    }

    #[test]
    fn flyout_lyric_targets_windows() {
        let lyrics = sample_lyrics();
        assert_eq!(flyout_lyric_targets(false, Some(&lyrics), 2), [None; 5]);
        assert_eq!(flyout_lyric_targets(true, None, 2), [None; 5]);
        assert_eq!(
            flyout_lyric_targets(true, Some(&lyrics), -1),
            [None, None, None, Some(0), Some(1000)]
        );
        assert_eq!(
            flyout_lyric_targets(true, Some(&lyrics), 0),
            [None, None, Some(0), Some(1000), Some(2000)]
        );
        assert_eq!(
            flyout_lyric_targets(true, Some(&lyrics), 2),
            [Some(0), Some(1000), Some(2000), Some(3000), Some(4000)]
        );
        assert_eq!(
            flyout_lyric_targets(true, Some(&lyrics), 4),
            [Some(2000), Some(3000), Some(4000), None, None]
        );

        let with_blank = SyncedLyrics {
            lines: vec![
                LyricLine {
                    time_ms: 0,
                    text: "first".into(),
                },
                LyricLine {
                    time_ms: 1500,
                    text: "   ".into(),
                },
                LyricLine {
                    time_ms: 3000,
                    text: "third".into(),
                },
            ],
        };
        assert_eq!(
            flyout_lyric_targets(true, Some(&with_blank), 1),
            [None, Some(0), None, Some(3000), None]
        );
    }

    #[test]
    fn widget_width_matches_compact_variants() {
        assert_eq!(widget_width_dip(false, true, false, true, true), EXPANDED_WIDTH_DIP);
        assert_eq!(
            widget_width_dip(false, true, false, false, true),
            EXPANDED_MINIMAL_WIDTH_DIP
        );
        assert_eq!(widget_width_dip(false, false, false, true, true), COMPACT_WIDTH_DIP);
        assert_eq!(
            widget_width_dip(false, false, false, false, true),
            COMPACT_MINIMAL_WIDTH_DIP
        );
        assert_eq!(widget_width_dip(true, true, false, true, true), SMALL_EXPANDED_WIDTH_DIP);
        assert_eq!(
            widget_width_dip(true, true, false, false, true),
            SMALL_EXPANDED_MINIMAL_WIDTH_DIP
        );
        assert_eq!(
            widget_width_dip(true, false, false, true, true),
            SMALL_COMPACT_WIDTH_DIP
        );
        assert_eq!(
            widget_width_dip(true, false, false, false, true),
            SMALL_COMPACT_MINIMAL_WIDTH_DIP
        );
        // Single-line width ignores lyrics mode and only applies in compact mode.
        assert_eq!(widget_width_dip(true, true, true, true, true), SMALL_SINGLE_WIDTH_DIP);
        assert_eq!(widget_width_dip(true, false, true, true, true), SMALL_SINGLE_WIDTH_DIP);
        assert_eq!(
            widget_width_dip(true, true, true, false, true),
            SMALL_SINGLE_MINIMAL_WIDTH_DIP
        );
        assert_eq!(
            widget_width_dip(true, false, true, false, true),
            SMALL_SINGLE_MINIMAL_WIDTH_DIP
        );
        assert_eq!(
            widget_width_dip(false, false, true, true, true),
            COMPACT_WIDTH_DIP
        );
        assert_eq!(
            widget_width_dip(false, true, true, false, true),
            EXPANDED_MINIMAL_WIDTH_DIP
        );

        // No-cover shrinks by 37 dip in standard mode and 22 dip in compact mode.
        assert_eq!(
            widget_width_dip(false, true, false, true, false),
            EXPANDED_WIDTH_DIP - 37.0
        );
        assert_eq!(
            widget_width_dip(false, false, false, false, false),
            COMPACT_MINIMAL_WIDTH_DIP - 37.0
        );
        assert_eq!(
            widget_width_dip(true, true, false, true, false),
            SMALL_EXPANDED_WIDTH_DIP - 22.0
        );
        assert_eq!(
            widget_width_dip(true, false, true, false, false),
            SMALL_SINGLE_MINIMAL_WIDTH_DIP - 22.0
        );
    }

    #[test]
    fn resolve_accent_respects_source() {
        let cover = Some((0.9, 0.2, 0.1));
        let custom = 0x00A6_B814; // #14B8A6
        assert_eq!(resolve_accent(AccentSource::Cover, custom, cover, false), cover);
        assert_eq!(resolve_accent(AccentSource::Cover, custom, None, false), None);

        let c = resolve_accent(AccentSource::Custom, custom, cover, false).unwrap();
        assert!((c.0 - 0x14 as f32 / 255.0).abs() < 1e-5);
        assert!((c.1 - 0xB8 as f32 / 255.0).abs() < 1e-5);
        assert!((c.2 - 0xA6 as f32 / 255.0).abs() < 1e-5);

        assert!(resolve_accent(AccentSource::Windows, custom, cover, false).is_some());
        assert!(resolve_accent(AccentSource::Windows, custom, None, true).is_some());
    }

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
    }

    #[test]
    fn fullscreen_bounds_detection() {
        let monitor = rect(0, 0, 1920, 1080);
        assert!(rect_covers_monitor(monitor, monitor));
        // 2px over (borderless fullscreen overflow) and 2px under are within tolerance.
        assert!(rect_covers_monitor(rect(-2, -2, 1922, 1082), monitor));
        assert!(rect_covers_monitor(rect(2, 2, 1918, 1078), monitor));
        // 3px off is not fullscreen.
        assert!(!rect_covers_monitor(rect(-3, 0, 1920, 1080), monitor));
        // Maximized regular window only covers the work area (taskbar reserves ~40px).
        assert!(!rect_covers_monitor(rect(0, 0, 1920, 1040), monitor));
        // Small window is not fullscreen.
        assert!(!rect_covers_monitor(rect(100, 100, 800, 600), monitor));
        // Monitor on the right side of a multi-monitor setup.
        let right_monitor = rect(1920, 0, 3840, 1080);
        assert!(rect_covers_monitor(rect(1920, 0, 3840, 1080), right_monitor));
        assert!(!rect_covers_monitor(rect(1920, 0, 3840, 1040), right_monitor));
        // Degenerate/empty rects never count.
        assert!(!rect_covers_monitor(rect(0, 0, 0, 0), monitor));
    }

    #[test]
    fn flyout_lyric_transition_endpoints() {
        let approx = |a: [f32; 5], b: [f32; 5]| {
            a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-6)
        };
        let (y0, a0) = renderer::flyout_lyric_transition(0.0, 1.0);
        assert!((y0 - 24.0).abs() < 1e-4);
        assert!(approx(a0, [0.46, 1.0, 0.46, 0.20, 0.0]));

        let (y1, a1) = renderer::flyout_lyric_transition(1.0, 1.0);
        assert!(y1.abs() < 1e-4);
        assert!(approx(a1, [0.20, 0.46, 1.0, 0.46, 0.20]));

        let (yb, ab) = renderer::flyout_lyric_transition(0.0, -1.0);
        assert!((yb + 24.0).abs() < 1e-4);
        assert!(approx(ab, [0.0, 0.20, 0.46, 1.0, 0.46]));
    }
}
