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

use flyout::{FlyoutWindow, FLYOUT_WIDTH_DIP};
use lyrics::{start_lyrics_service, LyricsHandle};
use renderer::{point_in_rect, taskbar_next_rect, taskbar_play_rect, RenderContext};
use settings::{AppLanguage, FilterMode, WidgetPosition};
use settings_window::{OpenDropdown, SettingsAction, SettingsDrawParams, SettingsTab, SettingsWindow};
use smtc::{start_smtc_service, SmtcCommand, SmtcHandle};
use state::{
    create_preview_album_art, to_wide_null, AppEvent, LyricLine, SyncedLyrics, TrackInfo,
    WM_APP_LYRICS_UPDATED, WM_APP_TIMELINE_UPDATED, WM_APP_TRACK_UPDATED, WM_TRAY_ICON,
};
use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Instant;
use taskbar_widget::{TaskbarWidget, COMPACT_WIDTH_DIP, EXPANDED_WIDTH_DIP, WIDGET_HEIGHT_DIP};
use tray::{
    default_wndproc, show_context_menu, TrayIcon, CMD_EXIT, CMD_LYRICS, CMD_OPEN_SPOTIFY,
    CMD_POS_LEFT, CMD_POS_RIGHT, CMD_REFRESH, CMD_STARTUP,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, ScreenToClient,
    HDC, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETSTATE, ABM_GETTASKBARPOS,
    ABS_AUTOHIDE, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetWindowRect, IsIconic, IsZoomed,
    KillTimer, LoadCursorW, PostQuitMessage, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowPos, ShowWindow, TranslateMessage, HTCLIENT, IDC_ARROW, IDC_HAND, IDC_IBEAM,
    MA_NOACTIVATE, MINMAXINFO, MSG, NCCALCSIZE_PARAMS, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE,
    SW_RESTORE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_CLOSE, WM_DPICHANGED,
    WM_DPICHANGED_AFTERPARENT, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_GETOBJECT, WM_IME_NOTIFY,
    WM_IME_SETCONTEXT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCPAINT, WM_PAINT,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE, WM_TIMER,
    WM_WINDOWPOSCHANGING,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

const TIMER_ANIM: usize = 1;
const TIMER_LYRICS: usize = 2;
const TIMER_ANCHOR: usize = 3;
const TIMER_PROGRESS: usize = 4;
const TIMER_CARET: usize = 5;

const LYRIC_LEAD_MS: i64 = 150;

struct AppState {
    ctx: RenderContext,
    widget: TaskbarWidget,
    flyout: FlyoutWindow,
    settings_win: SettingsWindow,
    tray: Option<TrayIcon>,
    event_rx: Receiver<AppEvent>,
    smtc: Option<SmtcHandle>,
    lyrics_svc: Option<LyricsHandle>,

    preview_mode: bool,
    preview_flyout: bool,
    preview_start: Instant,

    track: TrackInfo,
    last_thumb_ptr: usize,
    last_lyrics_key: String,
    lyrics: Option<Arc<SyncedLyrics>>,
    lyrics_enabled: bool,
    last_lyric_index: i32,
    bottom_text: String,
    bottom_is_instrumental: bool,
    bottom_timed_ms: Option<i64>,

    anim_timer_on: bool,
    lyrics_timer_on: bool,
    progress_timer_on: bool,
    caret_timer_on: bool,
    widget_tracking_mouse: bool,
    flyout_tracking_mouse: bool,
    settings_tracking_mouse: bool,
    filter_enabled: bool,
    filter_mode: FilterMode,
    allowed_apps: Vec<String>,
    blocked_apps: Vec<String>,
    discovered_apps: Vec<String>,
    language: AppLanguage,
    is_light_theme: bool,
    win_accent_rgb: (f32, f32, f32),
    accent_rgb: Option<(f32, f32, f32)>,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

impl AppState {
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
                let _ = SetTimer(self.widget.hwnd, TIMER_ANIM, 10, None);
            } else {
                let _ = KillTimer(self.widget.hwnd, TIMER_ANIM);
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
                let _ = SetTimer(self.widget.hwnd, TIMER_LYRICS, 100, None);
            } else {
                let _ = KillTimer(self.widget.hwnd, TIMER_LYRICS);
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
            self.widget.surface.set_cover(&self.ctx, bytes, 64);
            self.flyout.surface.set_cover(&self.ctx, bytes, 192);
            self.accent_rgb = bytes.and_then(|b| self.ctx.extract_accent_color(b));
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

        if animate && !is_first {
            self.widget.slide_anim_start = Some(Instant::now());
            if self.flyout.visible {
                let dir = if active_idx >= prev_idx { 1.0 } else { -1.0 };
                self.flyout.lyric_anim = Some((Instant::now(), dir));
            }
        }
        true
    }

    fn apply_layout_mode(&mut self, animate_lyric: bool) {
        let cover_bytes = self.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
        if self.is_lyrics_mode() {
            self.widget
                .set_width_dip(&self.ctx, EXPANDED_WIDTH_DIP, cover_bytes);
            self.update_active_lyric(animate_lyric);
        } else {
            self.widget
                .set_width_dip(&self.ctx, COMPACT_WIDTH_DIP, cover_bytes);
            self.bottom_is_instrumental = false;
            self.bottom_text = self.track.artist.clone();
            self.bottom_timed_ms = None;
        }
    }

    fn render_all(&mut self) {
        self.render_inner(true);
    }

    fn render_inner(&mut self, sync_layout: bool) {
        let mut need_anim = false;
        if self.widget.visible {
            if sync_layout {
                let cover_bytes = self.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
                self.widget
                    .sync_parent_and_position(&self.ctx, self.track.is_active, cover_bytes);
            }
            need_anim |= self.widget.render(
                &self.ctx,
                &self.track.title,
                &self.track.artist,
                self.is_lyrics_mode(),
                &self.bottom_text,
                self.bottom_is_instrumental,
                self.track.is_playing,
                self.bottom_timed_ms,
                self.is_light_theme,
                self.accent_rgb,
            );
        }
        if self.flyout.visible {
            if sync_layout {
                let cover_bytes = self.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
                let has_strip = self.is_lyrics_mode();
                self.flyout
                    .update_position(&self.ctx, cover_bytes, self.widget.client_x, has_strip);
            }
            let pos = self.current_position_ms();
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
            );
        }
        if self.settings_win.visible && (sync_layout || self.settings_win.is_animating()) {
            need_anim |= self.render_settings(None);
        }
        self.set_anim_timer(need_anim);
    }

    fn sync_caret_timer(&mut self) {
        let enable = self.settings_win.visible
            && self.settings_win.input_focused
            && self.settings_win.window_active;
        if enable == self.caret_timer_on {
            return;
        }
        self.caret_timer_on = enable;
        unsafe {
            if enable {
                self.settings_win.caret_visible = true;
                let _ = SetTimer(self.settings_win.hwnd, TIMER_CARET, 530, None);
            } else {
                let _ = KillTimer(self.settings_win.hwnd, TIMER_CARET);
            }
        }
    }

    fn redraw_settings(&mut self) {
        if self.render_settings(None) {
            self.set_anim_timer(true);
        }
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

    fn render_settings(&mut self, hdc: Option<HDC>) -> bool {
        if !self.settings_win.visible {
            return false;
        }
        self.settings_win.render(
            &self.ctx,
            SettingsDrawParams {
                show_lyrics: self.lyrics_enabled,
                position: self.widget.position,
                language: self.language,
                startup: settings::is_startup_enabled(),
                filter_enabled: self.filter_enabled,
                filter_mode: self.filter_mode,
                allowed_apps: &self.allowed_apps,
                blocked_apps: &self.blocked_apps,
                discovered_apps: &self.discovered_apps,
                is_light: self.is_light_theme,
                accent_rgb: self.win_accent_rgb,
                track_title: &self.track.title,
                track_artist: &self.track.artist,
                track_active: self.track.is_active,
            },
            hdc,
        )
    }

    fn prepare_open_settings_window(&mut self) -> HWND {
        if self.flyout.visible {
            self.flyout.hide();
            self.set_progress_timer(false);
        }
        self.settings_win.sync_initial_state(
            self.lyrics_enabled,
            settings::is_startup_enabled(),
            self.widget.position,
            self.filter_enabled,
        );
        self.settings_win.prepare_show_or_restore(true)
    }

    fn handle_settings_action(&mut self, action: SettingsAction) -> Option<HWND> {
        match action {
            SettingsAction::Minimize => {
                self.settings_win.minimize();
            }
            SettingsAction::ToggleMaximize => {
                self.settings_win.toggle_maximize();
            }
            SettingsAction::Close => {
                let hwnd = self.settings_win.prepare_hide();
                self.sync_caret_timer();
                return Some(hwnd);
            }
            SettingsAction::TogglePane => {
                self.settings_win.toggle_pane();
                self.redraw_settings();
            }
            SettingsAction::SelectTab(tab) => {
                self.settings_win.trigger_tab(tab);
                self.sync_caret_timer();
                self.redraw_settings();
            }
            SettingsAction::ToggleDropdown(which) => {
                self.settings_win.toggle_dropdown(which);
                self.sync_caret_timer();
                self.redraw_settings();
            }
            SettingsAction::ToggleLyrics => {
                let prev = self.lyrics_enabled;
                self.settings_win.trigger_lyrics(prev);
                self.handle_menu_cmd(CMD_LYRICS);
                self.redraw_settings();
            }
            SettingsAction::SetPosition(pos) => {
                self.settings_win.close_dropdown();
                if self.widget.position != pos {
                    let prev_right = self.widget.position == WidgetPosition::Right;
                    self.settings_win.trigger_position(prev_right);
                    let cmd = match pos {
                        WidgetPosition::Left => CMD_POS_LEFT,
                        WidgetPosition::Right => CMD_POS_RIGHT,
                    };
                    self.handle_menu_cmd(cmd);
                }
                self.redraw_settings();
            }
            SettingsAction::SetLanguage(lang) => {
                self.settings_win.close_dropdown();
                if self.language != lang {
                    self.language = lang;
                    settings::set_language(lang);
                    i18n::set_language_cache(lang);
                }
                self.redraw_settings();
            }
            SettingsAction::ToggleStartup => {
                let prev = settings::is_startup_enabled();
                self.settings_win.trigger_startup(prev);
                self.handle_menu_cmd(CMD_STARTUP);
                self.redraw_settings();
            }
            SettingsAction::ToggleFilterEnabled => {
                let prev = self.filter_enabled;
                self.filter_enabled = !prev;
                settings::set_filter_enabled(self.filter_enabled);
                self.settings_win.trigger_filter_enabled(prev);
                self.settings_win.close_dropdown();
                self.push_filter_to_smtc();
                self.redraw_settings();
            }
            SettingsAction::ToggleFilterExpander => {
                self.settings_win.close_dropdown();
                self.settings_win.toggle_filter_expander();
                self.redraw_settings();
            }
            SettingsAction::SetFilterMode(mode) => {
                self.settings_win.close_dropdown();
                if self.filter_mode != mode {
                    self.filter_mode = mode;
                    self.settings_win.selected_active_app = None;
                    settings::set_filter_mode(mode);
                    self.push_filter_to_smtc();
                }
                self.redraw_settings();
            }
            SettingsAction::SelectActiveApp(token) => {
                self.settings_win.close_dropdown();
                self.settings_win.selected_active_app = Some(token);
                self.redraw_settings();
            }
            SettingsAction::AddSelectedActiveApp => {
                if let Some(tok) = self.settings_win.selected_active_app.take() {
                    let added = match self.filter_mode {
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
                    };
                    if added {
                        self.push_filter_to_smtc();
                        self.settings_win.show_toast(i18n::strings().toast_app_added);
                    }
                }
                self.redraw_settings();
            }
            SettingsAction::RemoveFilterApp(token) => {
                self.settings_win.input_focused = false;
                self.sync_caret_timer();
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
                self.redraw_settings();
            }
            SettingsAction::FocusCustomInput => {
                self.settings_win.input_focused = true;
                self.sync_caret_timer();
                self.redraw_settings();
            }
            SettingsAction::ClearCustomInput => {
                self.settings_win.custom_input.clear();
                self.settings_win.input_focused = true;
                self.sync_caret_timer();
                self.redraw_settings();
            }
            SettingsAction::AddCustomApp => {
                let raw = self.settings_win.custom_input.trim().to_string();
                let tok = settings::normalize_manual_app(&raw, &self.discovered_apps);
                if !tok.is_empty() {
                    let added = match self.filter_mode {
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
                    };
                    if added {
                        self.push_filter_to_smtc();
                        self.settings_win.show_toast(i18n::strings().toast_app_added);
                    }
                }
                self.settings_win.custom_input.clear();
                self.redraw_settings();
            }
            SettingsAction::Refresh => {
                self.handle_menu_cmd(CMD_REFRESH);
                self.settings_win.show_toast(i18n::strings().toast_refreshed);
                self.redraw_settings();
            }
            SettingsAction::OpenSpotify => {
                let hwnd = self.settings_win.prepare_hide();
                self.sync_caret_timer();
                self.handle_menu_cmd(CMD_OPEN_SPOTIFY);
                return Some(hwnd);
            }
            SettingsAction::Exit => {
                let hwnd = self.settings_win.prepare_hide();
                self.sync_caret_timer();
                self.handle_menu_cmd(CMD_EXIT);
                return Some(hwnd);
            }
        }
        None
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
                        self.widget.hide();
                        self.set_anim_timer(false);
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
                    let cover_bytes = self.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
                    self.widget
                        .sync_parent_and_position(&self.ctx, true, cover_bytes);

                    self.set_lyrics_timer(self.is_lyrics_mode() && self.track.is_playing);
                    self.set_progress_timer(self.flyout.visible && self.track.is_playing);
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
                    if self.settings_win.visible {
                        self.render_settings(None);
                    }
                }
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
            CMD_POS_LEFT | CMD_POS_RIGHT => {
                let next = if cmd == CMD_POS_RIGHT {
                    WidgetPosition::Right
                } else {
                    WidgetPosition::Left
                };
                settings::set_widget_position(next);
                self.widget.position = next;
                let cover_bytes = self.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
                self.widget
                    .sync_parent_and_position(&self.ctx, self.track.is_active, cover_bytes);
                if self.flyout.visible {
                    self.flyout.update_position(
                        &self.ctx,
                        cover_bytes,
                        self.widget.client_x,
                        self.is_lyrics_mode(),
                    );
                }
                self.render_all();
            }
            CMD_STARTUP => {
                settings::toggle_startup();
            }
            CMD_OPEN_SPOTIFY => {
                if let Some(ref s) = self.smtc {
                    s.send(SmtcCommand::FocusSpotify);
                }
            }
            CMD_REFRESH => {
                let cover_bytes = self.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
                self.widget.force_refresh(&self.ctx, cover_bytes);
                self.widget
                    .sync_parent_and_position(&self.ctx, self.track.is_active, cover_bytes);
                self.render_all();
            }
            CMD_EXIT => unsafe {
                PostQuitMessage(0);
            },
            _ => {}
        }
    }

    fn toggle_flyout(&mut self) {
        if self.flyout.visible {
            self.flyout.hide();
            self.set_progress_timer(false);
        } else if self.flyout.can_toggle_open() && self.track.is_active {
            let cover_bytes = self.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
            self.flyout.show(
                &self.ctx,
                cover_bytes,
                self.widget.client_x,
                self.is_lyrics_mode(),
                true,
            );
            self.set_progress_timer(self.track.is_playing);
            self.render_all();
        }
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
        let _mutex = CreateMutexW(None, true, PCWSTR(to_wide_null(mutex_name).as_ptr()));
        if windows::Win32::Foundation::GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        tray::enable_dark_menus();

        let Ok(ctx) = RenderContext::new() else {
            CoUninitialize();
            return;
        };
        let Ok(widget) = TaskbarWidget::new(&ctx, widget_wndproc) else {
            drop(ctx);
            CoUninitialize();
            return;
        };
        let Ok(flyout) = FlyoutWindow::new(&ctx, flyout_wndproc, preview_flyout) else {
            drop(widget);
            drop(ctx);
            CoUninitialize();
            return;
        };
        let Ok(settings_win) = SettingsWindow::new(&ctx, settings_wndproc) else {
            drop(flyout);
            drop(widget);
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

        let (smtc, lyrics_svc) = if preview_mode {
            (None, None)
        } else {
            (
                Some(start_smtc_service(
                    widget.hwnd,
                    event_tx.clone(),
                    filter_enabled,
                    filter_mode,
                    initial_apps,
                )),
                Some(start_lyrics_service(widget.hwnd, event_tx)),
            )
        };

        let is_light_theme = if preview_light {
            true
        } else {
            settings::is_system_light_theme()
        };
        let win_accent_rgb = settings::get_windows_accent_color(is_light_theme);
        flyout.set_light_theme(is_light_theme);
        settings_win.set_light_theme(is_light_theme);

        let mut state = AppState {
            ctx,
            widget,
            flyout,
            settings_win,
            tray,
            event_rx,
            smtc,
            lyrics_svc,
            preview_mode,
            preview_flyout,
            preview_start: Instant::now(),
            track: TrackInfo::inactive(),
            last_thumb_ptr: 0,
            last_lyrics_key: String::new(),
            lyrics: None,
            lyrics_enabled,
            last_lyric_index: -2,
            bottom_text: String::new(),
            bottom_is_instrumental: false,
            bottom_timed_ms: None,
            anim_timer_on: false,
            lyrics_timer_on: false,
            progress_timer_on: false,
            caret_timer_on: false,
            widget_tracking_mouse: false,
            flyout_tracking_mouse: false,
            settings_tracking_mouse: false,
            filter_enabled,
            filter_mode,
            allowed_apps,
            blocked_apps,
            discovered_apps: Vec::new(),
            language,
            is_light_theme,
            win_accent_rgb,
            accent_rgb: None,
        };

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
            };
            state.lyrics = Some(sample_lyrics);
            state.apply_cover_if_changed();
            state.apply_layout_mode(false);
            let cover_bytes = state.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
            state
                .widget
                .sync_parent_and_position(&state.ctx, true, cover_bytes);
            if preview_flyout {
                state.flyout.show(
                    &state.ctx,
                    cover_bytes,
                    state.widget.client_x,
                    state.is_lyrics_mode(),
                    false,
                );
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
                    state.widget.position = WidgetPosition::Right;
                }
                state.settings_win.sync_initial_state(
                    state.lyrics_enabled,
                    settings::is_startup_enabled(),
                    state.widget.position,
                    state.filter_enabled,
                );
                if preview_dropdown {
                    state.settings_win.open_dropdown = if preview_settings_media {
                        OpenDropdown::ActiveAppPicker
                    } else {
                        OpenDropdown::Position
                    };
                }
                state.settings_win.show_or_restore(false);
                state.render_settings(None);
            }
            state.set_lyrics_timer(true);
            state.render_all();
        }

        let _ = SetTimer(state.widget.hwnd, TIMER_ANCHOR, 500, None);

        APP.with(|cell| {
            *cell.borrow_mut() = Some(state);
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });

        CoUninitialize();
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
        let cmd = show_context_menu(hwnd);
        APP.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(app) = borrow.as_mut() {
                    app.widget_tracking_mouse = false;
                    if !cursor_inside_hwnd(hwnd) && app.widget.set_hovered(false) {
                        app.render_all();
                    }
                    app.handle_menu_cmd(cmd);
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

        if app.widget.taskbar_created_msg != 0 && msg == app.widget.taskbar_created_msg {
            let cover_bytes = app.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
            app.widget.force_refresh(&app.ctx, cover_bytes);
            app.widget
                .sync_parent_and_position(&app.ctx, app.track.is_active, cover_bytes);
            app.render_all();
            return Some(LRESULT(0));
        }

        match msg {
            WM_APP_TRACK_UPDATED | WM_APP_TIMELINE_UPDATED | WM_APP_LYRICS_UPDATED => {
                app.drain_events();
                Some(LRESULT(0))
            }
            WM_SETTINGCHANGE => {
                app.is_light_theme = settings::is_system_light_theme();
                app.win_accent_rgb = settings::get_windows_accent_color(app.is_light_theme);
                app.flyout.set_light_theme(app.is_light_theme);
                app.settings_win.set_light_theme(app.is_light_theme);
                app.render_all();
                Some(LRESULT(0))
            }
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
                if let Some(pct) = audio::adjust_spotify_volume(step) {
                    app.widget.volume_hud = Some((pct, Instant::now()));
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_DPICHANGED | WM_DPICHANGED_AFTERPARENT => {
                let cover_bytes = app.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
                app.widget.force_refresh(&app.ctx, cover_bytes);
                app.widget
                    .sync_parent_and_position(&app.ctx, app.track.is_active, cover_bytes);
                app.render_all();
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
                        let cover_bytes = app.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
                        app.widget
                            .sync_parent_and_position(&app.ctx, app.track.is_active, cover_bytes);
                        if app.widget.is_hovered && !cursor_inside_hwnd(hwnd) {
                            app.widget_tracking_mouse = false;
                            if app.widget.set_hovered(false) {
                                app.render_all();
                            }
                        }
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if !app.widget_tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.widget_tracking_mouse = true;
                }
                let (x, y) = mouse_xy_dip(lparam, app.widget.scale);
                let c1 = app.widget.set_hovered(true);
                let c2 = app.widget.update_button_hover(x, y);
                if c1 || c2 {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                app.widget_tracking_mouse = false;
                if app.widget.set_hovered(false) {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy_dip(lparam, app.widget.scale);
                let play_r = taskbar_play_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                let next_r = taskbar_next_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                app.widget.press_play = point_in_rect(x, y, play_r);
                app.widget.press_next = point_in_rect(x, y, next_r);
                app.widget.press_body = !app.widget.press_play && !app.widget.press_next;
                app.render_all();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy_dip(lparam, app.widget.scale);
                let play_r = taskbar_play_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                let next_r = taskbar_next_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                let was_play = app.widget.press_play;
                let was_next = app.widget.press_next;
                let was_body = app.widget.press_body;
                app.widget.press_play = false;
                app.widget.press_next = false;
                app.widget.press_body = false;

                if was_play && point_in_rect(x, y, play_r) {
                    if app.preview_mode {
                        app.track.is_playing = !app.track.is_playing;
                    } else if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::TogglePlayPause);
                    }
                } else if was_next && point_in_rect(x, y, next_r) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipNext);
                    }
                } else if was_body && !point_in_rect(x, y, play_r) && !point_in_rect(x, y, next_r) {
                    app.toggle_flyout();
                }
                app.render_all();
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
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE && !app.flyout.keep_open_preview {
                    app.flyout.last_deactivated = Some(Instant::now());
                    app.flyout_tracking_mouse = false;
                    app.flyout.hide();
                    app.set_progress_timer(false);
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
                if app.flyout.update_hover(x, y) {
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
                if let Some(pct) = audio::adjust_spotify_volume(step) {
                    app.widget.volume_hud = Some((pct, Instant::now()));
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);
                app.flyout.press_prev =
                    point_in_rect(x, y, renderer::flyout_prev_rect(FLYOUT_WIDTH_DIP));
                app.flyout.press_play =
                    point_in_rect(x, y, renderer::flyout_play_rect(FLYOUT_WIDTH_DIP));
                app.flyout.press_next =
                    point_in_rect(x, y, renderer::flyout_next_rect(FLYOUT_WIDTH_DIP));
                app.render_all();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);
                let wp = app.flyout.press_prev;
                let wpl = app.flyout.press_play;
                let wn = app.flyout.press_next;
                app.flyout.press_prev = false;
                app.flyout.press_play = false;
                app.flyout.press_next = false;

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
                } else if FlyoutWindow::hit_cover(x, y) {
                    app.flyout.hide();
                    app.set_progress_timer(false);
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::FocusSpotify);
                    }
                } else if let Some(ratio) = FlyoutWindow::hit_progress(x, y) {
                    if app.track.duration_ms > 0 {
                        let target_ms = (app.track.duration_ms as f64 * ratio as f64).round() as i64;
                        if let Some(ref s) = app.smtc {
                            s.send(SmtcCommand::SeekMs(target_ms));
                        }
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

unsafe fn maximized_work_area(hwnd: HWND, proposed: &RECT) -> Option<RECT> {
    let mut mon = MonitorFromRect(proposed, MONITOR_DEFAULTTONEAREST);
    if mon.is_invalid() {
        mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(mon, &mut mi).as_bool() {
        return None;
    }
    let mut work = mi.rcWork;
    if work == mi.rcMonitor {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        let state = SHAppBarMessage(ABM_GETSTATE, &mut abd);
        if (state & (ABS_AUTOHIDE as usize)) != 0
            && SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) != 0
        {
            let tb_mon = MonitorFromRect(&abd.rc, MONITOR_DEFAULTTONEAREST);
            if tb_mon == mon {
                match abd.uEdge {
                    ABE_TOP => work.top += 2,
                    ABE_BOTTOM => work.bottom -= 2,
                    ABE_LEFT => work.left += 2,
                    ABE_RIGHT => work.right -= 2,
                    _ => {}
                }
            }
        }
    }
    Some(work)
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let mut show_settings: Option<HWND> = None;
    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };

        if msg == WM_TRAY_ICON {
            if TrayIcon::is_left_click(lparam) || TrayIcon::is_context_click(lparam) {
                show_settings = Some(app.prepare_open_settings_window());
                return Some(LRESULT(0));
            }
            if TrayIcon::is_dblclick(lparam) {
                if let Some(ref s) = app.smtc {
                    s.send(SmtcCommand::FocusSpotify);
                }
                return Some(LRESULT(0));
            }
        } else if let Some(ref t) = app.tray {
            if t.taskbar_created_msg != 0 && msg == t.taskbar_created_msg {
                t.re_add();
                return Some(LRESULT(0));
            }
        }
        None
    });

    if let Some(shwnd) = show_settings {
        if IsIconic(shwnd).as_bool() {
            let _ = ShowWindow(shwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(shwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(shwnd);
        APP.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(app) = borrow.as_mut() {
                    let mut cr = RECT::default();
                    if GetClientRect(shwnd, &mut cr).is_ok() {
                        let w = cr.right - cr.left;
                        let h = cr.bottom - cr.top;
                        if w > 0 && h > 0 {
                            let dpi = GetDpiForWindow(shwnd) as f32;
                            app.settings_win.resize(&app.ctx, w, h, dpi);
                        }
                    }
                    app.sync_caret_timer();
                    app.redraw_settings();
                }
            }
        });
    }

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if wparam.0 != 0 && IsZoomed(hwnd).as_bool() {
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                if let Some(work) = maximized_work_area(hwnd, &params.rgrc[0]) {
                    params.rgrc[0] = work;
                }
            }
            return LRESULT(0);
        }
        WM_NCPAINT => return LRESULT(0),
        WM_NCACTIVATE => return LRESULT(1),
        WM_ERASEBKGND => return LRESULT(1),
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(hwnd);
            let s = (if dpi > 0 { dpi as f32 } else { 96.0 } / 96.0).max(0.5);
            mmi.ptMinTrackSize.x = (settings_window::SETTINGS_MIN_W_DIP * s).round() as i32;
            mmi.ptMinTrackSize.y = (settings_window::SETTINGS_MIN_H_DIP * s).round() as i32;
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            let suggested = &*(lparam.0 as *const RECT);
            let w = suggested.right - suggested.left;
            let h = suggested.bottom - suggested.top;
            let _ = SetWindowPos(
                hwnd,
                None,
                suggested.left,
                suggested.top,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            APP.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(app) = borrow.as_mut() {
                        let mut cr = RECT::default();
                        let (cw, ch) = if GetClientRect(hwnd, &mut cr).is_ok() {
                            (cr.right - cr.left, cr.bottom - cr.top)
                        } else {
                            (w, h)
                        };
                        app.settings_win.resize(&app.ctx, cw, ch, new_dpi);
                        app.redraw_settings();
                    }
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }

    let mut hide_hwnd: Option<HWND> = None;
    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };

        match msg {
            WM_CLOSE => {
                hide_hwnd = Some(app.settings_win.prepare_hide());
                app.sync_caret_timer();
                Some(LRESULT(0))
            }
            WM_ACTIVATE => {
                let active = (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE;
                app.settings_win.set_active(active);
                app.sync_caret_timer();
                app.redraw_settings();
                Some(LRESULT(0))
            }
            WM_TIMER => {
                if wparam.0 == TIMER_CARET {
                    app.settings_win.caret_visible = !app.settings_win.caret_visible;
                    app.redraw_settings();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                app.settings_win.handle_wheel(delta);
                app.redraw_settings();
                Some(LRESULT(0))
            }
            WM_SHOWWINDOW => {
                if wparam.0 != 0 {
                    app.settings_win.apply_backdrop(app.is_light_theme);
                }
                None
            }
            WM_SIZE => {
                let w = (lparam.0 & 0xFFFF) as i32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as i32;
                if w > 0 && h > 0 {
                    let dpi = GetDpiForWindow(hwnd) as f32;
                    app.settings_win.resize(&app.ctx, w, h, dpi);
                    if wparam.0 == 0 || wparam.0 == 2 {
                        app.settings_win.apply_backdrop(app.is_light_theme);
                    }
                    if app.render_settings(None) {
                        app.set_anim_timer(true);
                    }
                }
                Some(LRESULT(0))
            }
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: ((lparam.0 & 0xFFFF) as i16) as i32,
                    y: (((lparam.0 >> 16) & 0xFFFF) as i16) as i32,
                };
                let _ = ScreenToClient(hwnd, &mut pt);
                let x = pt.x as f32 / app.settings_win.scale;
                let y = pt.y as f32 / app.settings_win.scale;
                Some(LRESULT(app.settings_win.nc_hit_test(x, y)))
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let anim = app.render_settings(Some(hdc));
                let _ = EndPaint(hwnd, &ps);
                if anim {
                    app.set_anim_timer(true);
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    if app.settings_win.handle_char(ch) {
                        app.render_settings(None);
                        return Some(LRESULT(0));
                    }
                }
                None
            }
            WM_KEYDOWN => {
                if let Some(action) = app.settings_win.handle_key(wparam.0 as u16) {
                    hide_hwnd = app.handle_settings_action(action);
                    return Some(LRESULT(0));
                }
                app.render_settings(None);
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if !app.settings_tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.settings_tracking_mouse = true;
                }
                let x = ((lparam.0 & 0xFFFF) as i16) as f32 / app.settings_win.scale;
                let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / app.settings_win.scale;
                if app.settings_win.update_hover(
                    x,
                    y,
                    app.filter_enabled,
                    app.filter_mode,
                    &app.discovered_apps,
                    &app.allowed_apps,
                    &app.blocked_apps,
                ) {
                    app.redraw_settings();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                app.settings_tracking_mouse = false;
                if app.settings_win.clear_hover() {
                    app.redraw_settings();
                }
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                    let id = match app.settings_win.hover_action.as_ref() {
                        Some(SettingsAction::FocusCustomInput) => IDC_IBEAM,
                        Some(a) if !a.is_caption_button() => IDC_HAND,
                        _ => IDC_ARROW,
                    };
                    if let Ok(cur) = LoadCursorW(None, id) {
                        let _ = SetCursor(cur);
                        return Some(LRESULT(1));
                    }
                }
                None
            }
            WM_LBUTTONDOWN => {
                let x = ((lparam.0 & 0xFFFF) as i16) as f32 / app.settings_win.scale;
                let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / app.settings_win.scale;
                let hit = app.settings_win.hit_test(
                    x,
                    y,
                    app.filter_enabled,
                    app.filter_mode,
                    &app.discovered_apps,
                    &app.allowed_apps,
                    &app.blocked_apps,
                );
                if hit != Some(SettingsAction::FocusCustomInput)
                    && hit != Some(SettingsAction::ClearCustomInput)
                    && hit != Some(SettingsAction::AddCustomApp)
                {
                    app.settings_win.input_focused = false;
                    app.sync_caret_timer();
                }
                app.settings_win.pressed_action = hit;
                app.redraw_settings();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let x = ((lparam.0 & 0xFFFF) as i16) as f32 / app.settings_win.scale;
                let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / app.settings_win.scale;
                let pressed = app.settings_win.pressed_action.take();
                if let Some(action) = app.settings_win.hit_test(
                    x,
                    y,
                    app.filter_enabled,
                    app.filter_mode,
                    &app.discovered_apps,
                    &app.allowed_apps,
                    &app.blocked_apps,
                ) {
                    if pressed.as_ref() == Some(&action) {
                        hide_hwnd = app.handle_settings_action(action);
                    }
                }
                if hide_hwnd.is_none() {
                    app.redraw_settings();
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    if let Some(hhwnd) = hide_hwnd {
        let _ = ShowWindow(hhwnd, SW_HIDE);
    }

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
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
    fn flyout_lyric_transition_endpoints() {
        let (y0, a0) = renderer::flyout_lyric_transition(0.0, 1.0);
        assert!((y0 - 24.0).abs() < 1e-4);
        assert_eq!(a0, [0.52, 0.98, 0.52, 0.26, 0.0]);

        let (y1, a1) = renderer::flyout_lyric_transition(1.0, 1.0);
        assert!(y1.abs() < 1e-4);
        assert_eq!(a1, [0.26, 0.52, 0.98, 0.52, 0.26]);

        let (yb, ab) = renderer::flyout_lyric_transition(0.0, -1.0);
        assert!((yb + 24.0).abs() < 1e-4);
        assert_eq!(ab, [0.0, 0.26, 0.52, 0.98, 0.52]);
    }
}
