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

use flyout::{FlyoutWindow, FLYOUT_WIDTH_DIP};
use lyrics::{start_lyrics_service, LyricsHandle};
use renderer::{
    point_in_rect, taskbar_next_rect, taskbar_play_rect, taskbar_prev_rect, RenderContext,
};
use settings::{AppLanguage, FilterMode, WidgetPosition};
use settings_window::{parse_js_action, SettingsAction, SettingsDrawParams, SettingsProcessEvent, SettingsTab, SettingsWindow};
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
    TaskbarWidget, COMPACT_MINIMAL_WIDTH_DIP, COMPACT_WIDTH_DIP, EXPANDED_MINIMAL_WIDTH_DIP,
    EXPANDED_WIDTH_DIP, WIDGET_HEIGHT_DIP,
};
use tray::{
    default_wndproc, show_context_menu, TrayIcon, CMD_CONTROLS, CMD_EXIT, CMD_LYRICS,
    CMD_POS_LEFT, CMD_POS_RIGHT, CMD_REFRESH, CMD_SETTINGS, CMD_STARTUP, CMD_UPDATE,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetWindowRect, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, SetCursor, SetTimer, TranslateMessage, HTCLIENT,
    IDC_ARROW, IDC_HAND, MA_NOACTIVATE, MSG, WA_INACTIVE, WM_ACTIVATE, WM_DPICHANGED,
    WM_DPICHANGED_AFTERPARENT, WM_GETOBJECT, WM_IME_NOTIFY, WM_IME_SETCONTEXT, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCALCSIZE, WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_TIMER,
    WM_WINDOWPOSCHANGING,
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
    widget: TaskbarWidget,
    flyout: FlyoutWindow,
    settings_win: SettingsWindow,
    tray: Option<TrayIcon>,
    event_rx: Receiver<AppEvent>,
    smtc: Option<SmtcHandle>,
    lyrics_svc: Option<LyricsHandle>,
    updater: Option<UpdaterHandle>,
    update_status: UpdateStatus,
    last_update_check: Option<u64>,
    pending_restart_exe: Option<std::path::PathBuf>,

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
    widget_tracking_mouse: bool,
    flyout_tracking_mouse: bool,
    filter_enabled: bool,
    filter_mode: FilterMode,
    allowed_apps: Vec<String>,
    blocked_apps: Vec<String>,
    discovered_apps: Vec<String>,
    language: AppLanguage,
    is_light_theme: bool,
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
        let width = match (self.is_lyrics_mode(), self.controls_enabled) {
            (true, true) => EXPANDED_WIDTH_DIP,
            (true, false) => EXPANDED_MINIMAL_WIDTH_DIP,
            (false, true) => COMPACT_WIDTH_DIP,
            (false, false) => COMPACT_MINIMAL_WIDTH_DIP,
        };
        self.widget.set_width_dip(&self.ctx, width, cover_bytes);
        if self.is_lyrics_mode() {
            self.update_active_lyric(animate_lyric);
        } else {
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
                self.controls_enabled,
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
        self.settings_win.push_state(SettingsDrawParams {
            show_lyrics: self.lyrics_enabled,
            show_controls: self.controls_enabled,
            position: self.widget.position,
            language: self.language,
            startup: settings::is_startup_enabled(),
            filter_enabled: self.filter_enabled,
            filter_mode: self.filter_mode,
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
            SettingsAction::SetPosition(pos) => {
                if self.widget.position != pos {
                    let cmd = match pos {
                        WidgetPosition::Left => CMD_POS_LEFT,
                        WidgetPosition::Right => CMD_POS_RIGHT,
                    };
                    self.handle_menu_cmd(cmd);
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
                AppEvent::UpdateReadyToRestart { exe_path } => {
                    self.pending_restart_exe = Some(exe_path);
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
                    self.widget.hover_prev = false;
                    self.widget.press_prev = false;
                    self.widget.hover_play = false;
                    self.widget.press_play = false;
                    self.widget.hover_next = false;
                    self.widget.press_next = false;
                }
                self.apply_layout_mode(false);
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

    if !preview_mode && updater::run_velopack_bootstrap_if_needed(after_update) {
        return;
    }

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
            updater::cleanup_old_binary(after_update);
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
        let Ok(settings_win) = SettingsWindow::new(settings_wndproc) else {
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
                    widget.hwnd,
                    event_tx.clone(),
                    filter_enabled,
                    filter_mode,
                    initial_apps,
                )),
                Some(start_lyrics_service(widget.hwnd, event_tx.clone())),
                Some(start_updater_service(widget.hwnd, event_tx)),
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

        let mut state = AppState {
            ctx,
            widget,
            flyout,
            settings_win,
            tray,
            event_rx,
            smtc,
            lyrics_svc,
            updater,
            update_status: initial_update_status,
            last_update_check,
            pending_restart_exe: None,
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
            widget_tracking_mouse: false,
            flyout_tracking_mouse: false,
            filter_enabled,
            filter_mode,
            allowed_apps,
            blocked_apps,
            discovered_apps: Vec::new(),
            language,
            is_light_theme,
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
                let _ = preview_dropdown;
                let _ = state.settings_win.request_open();
            }
            state.set_lyrics_timer(true);
            state.render_all();
        }

        let _ = SetTimer(state.widget.hwnd, TIMER_ANCHOR, 500, None);
        if !preview_mode {
            let _ = SetTimer(state.widget.hwnd, TIMER_UPDATE_CHECK, UPDATE_POLL_INTERVAL_MS, None);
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

        let restart_exe = APP.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let exe = borrow.as_mut().and_then(|s| s.pending_restart_exe.take());
            *borrow = None;
            exe
        });

        if let Some(h) = mutex_handle {
            let _ = CloseHandle(h);
        }
        CoUninitialize();

        if let Some(exe) = restart_exe {
            let _ = std::process::Command::new(exe).arg("--after-update").spawn();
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
                    app.widget_tracking_mouse = false;
                    if !cursor_inside_hwnd(hwnd) && app.widget.set_hovered(false) {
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

        if app.widget.taskbar_created_msg != 0 && msg == app.widget.taskbar_created_msg {
            let cover_bytes = app.track.thumbnail_bytes.as_ref().map(|a| a.as_slice());
            app.widget.force_refresh(&app.ctx, cover_bytes);
            app.widget
                .sync_parent_and_position(&app.ctx, app.track.is_active, cover_bytes);
            app.render_all();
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
                app.push_settings_state();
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
                let c2 = app.widget.update_button_hover(x, y, app.controls_enabled);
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
                if app.controls_enabled {
                    let prev_r = taskbar_prev_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                    let play_r = taskbar_play_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                    let next_r = taskbar_next_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                    app.widget.press_prev = point_in_rect(x, y, prev_r);
                    app.widget.press_play = point_in_rect(x, y, play_r);
                    app.widget.press_next = point_in_rect(x, y, next_r);
                    app.widget.press_body =
                        !app.widget.press_prev && !app.widget.press_play && !app.widget.press_next;
                } else {
                    app.widget.press_prev = false;
                    app.widget.press_play = false;
                    app.widget.press_next = false;
                    app.widget.press_body = true;
                }
                app.render_all();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy_dip(lparam, app.widget.scale);
                let prev_r = taskbar_prev_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                let play_r = taskbar_play_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                let next_r = taskbar_next_rect(app.widget.width_dip, WIDGET_HEIGHT_DIP);
                let was_prev = app.widget.press_prev;
                let was_play = app.widget.press_play;
                let was_next = app.widget.press_next;
                let was_body = app.widget.press_body;
                app.widget.press_prev = false;
                app.widget.press_play = false;
                app.widget.press_next = false;
                app.widget.press_body = false;

                if was_prev && app.controls_enabled && point_in_rect(x, y, prev_r) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipPrevious);
                    }
                } else if was_play && app.controls_enabled && point_in_rect(x, y, play_r) {
                    if app.preview_mode {
                        app.track.is_playing = !app.track.is_playing;
                    } else if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::TogglePlayPause);
                    }
                } else if was_next && app.controls_enabled && point_in_rect(x, y, next_r) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipNext);
                    }
                } else if was_body
                    && (!app.controls_enabled
                        || (!point_in_rect(x, y, prev_r)
                            && !point_in_rect(x, y, play_r)
                            && !point_in_rect(x, y, next_r)))
                {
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
                let targets = app.current_flyout_lyric_targets();
                if app.flyout.update_hover(x, y, &targets) {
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
                let targets = app.current_flyout_lyric_targets();
                app.flyout.press_lyric = app
                    .flyout
                    .hit_lyric_slot(x, y, &targets)
                    .and_then(|slot| targets[slot].map(|ms| (slot, ms)));
                app.render_all();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);
                let wp = app.flyout.press_prev;
                let wpl = app.flyout.press_play;
                let wn = app.flyout.press_next;
                let wlyric = app.flyout.press_lyric.take();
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
                        app.seek_to_ms(target_ms);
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
