#![windows_subsystem = "windows"]

mod app;
mod app_catalog;
mod audio;
mod flyout;
mod fullscreen;
mod http;
mod i18n;
mod icon;
mod logging;
mod lyrics;
mod renderer;
mod settings;
mod settings_window;
mod smtc;
mod state;
mod taskbar_widget;
mod tray;
mod updater;
mod visualizer;
mod wndprocs;

use app::{read_system_high_contrast, AppState};
use flyout::{FlyoutDrag, FlyoutWindow, FLYOUT_WIDTH_DIP};
use lyrics::start_lyrics_service;
use renderer::{point_in_rect, RenderContext};
use settings::{FilterMode, WidgetPosition};
use settings_window::{
    parse_settings_action, SettingsProcessEvent, SettingsTab, SettingsWindow,
};
use smtc::{start_smtc_service, SmtcCommand};
use state::{
    create_preview_album_art, to_wide_null, LyricLine, RepeatMode, SyncedLyrics, TrackInfo,
    WM_APP_LYRICS_UPDATED, WM_APP_SETTINGS_IPC, WM_APP_SHOW_SETTINGS, WM_APP_TIMELINE_UPDATED,
    WM_APP_TRACK_UPDATED, WM_APP_UPDATE_CHANGED, WM_APP_VISUALIZER_UPDATED, WM_TRAY_ICON,
};
use std::cell::RefCell;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Instant;
use taskbar_widget::TaskbarHost;
use tray::{default_wndproc, show_context_menu, TrayIcon};
use updater::{start_updater_service, UpdateInfo, UpdateStatus};
use visualizer::start_visualizer_service;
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
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetWindowRect, LoadCursorW,
    PostMessageW, SetCursor, SetTimer, TranslateMessage, HTCLIENT, IDC_ARROW, IDC_HAND,
    MA_NOACTIVATE, MSG, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_DPICHANGED_AFTERPARENT, WM_GETOBJECT, WM_IME_NOTIFY, WM_IME_SETCONTEXT,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_SHOWWINDOW,
    WM_TIMER, WM_WINDOWPOSCHANGING,
};
use wndprocs::{flyout_wndproc, host_wndproc, settings_wndproc, tray_wndproc};

const WM_MOUSELEAVE: u32 = 0x02A3;

pub(crate) const TIMER_ANIM: usize = 1;
pub(crate) const TIMER_LYRICS: usize = 2;
pub(crate) const TIMER_ANCHOR: usize = 3;
pub(crate) const TIMER_PROGRESS: usize = 4;
pub(crate) const TIMER_TB_PROGRESS: usize = 5;
pub(crate) const TIMER_UPDATE_CHECK: usize = 6;
pub(crate) const ANCHOR_ACTIVE_INTERVAL_MS: u32 = 500;
pub(crate) const ANCHOR_IDLE_INTERVAL_MS: u32 = 2_500;
const UPDATE_POLL_INTERVAL_MS: u32 = 3_600_000;

pub(crate) const LYRIC_LEAD_MS: i64 = 150;

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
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
    let preview_flyout = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-flyout"));
    let preview_settings_media = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-settings-media"));
    let preview_settings_blacklist = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-blacklist"));
    let preview_settings_about = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-settings-about"));
    let preview_settings_appearance = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-settings-appearance"));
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
    let preview_visualizer = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--preview-visualizer"));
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
    let start_background = args.iter().any(|a| a.eq_ignore_ascii_case("--background"));
    let preview_settings = preview_settings_media
        || preview_settings_about
        || preview_settings_appearance
        || args
            .iter()
            .any(|a| a.eq_ignore_ascii_case("--preview-settings"));
    let preview_mode = preview_flyout
        || preview_settings
        || args.iter().any(|a| a.eq_ignore_ascii_case("--preview"));

    logging::init(preview_mode, start_background);

    let mutex_name = if preview_mode {
        "Global\\Nuggety_Preview"
    } else {
        "Global\\Nuggety_SingleInstance"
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
            log::info!(target: "app", "another instance is already running; exiting");
            if !after_update && !start_background && !preview_mode {
                let cls = to_wide_null("NuggetySettings");
                if let Ok(existing) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
                    if !existing.0.is_null() {
                        if let Err(err) =
                            PostMessageW(existing, WM_APP_SHOW_SETTINGS, WPARAM(0), LPARAM(0))
                        {
                            log::debug!(target: "app", "failed to notify existing settings window: {err}");
                        }
                    }
                }
            }
            return;
        }
        if !preview_mode {
            updater::cleanup_old_binary(after_update);
        }

        if let Err(err) = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) {
            log::debug!(target: "app", "SetProcessDpiAwarenessContext failed: {err}");
        }
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            log::warn!(target: "app", "UI thread CoInitializeEx failed");
        }
        tray::enable_dark_menus();

        let Ok(ctx) = RenderContext::new() else {
            log::error!(target: "app", "failed to create Direct2D render context");
            CoUninitialize();
            return;
        };
        let Ok(host) = TaskbarHost::new(host_wndproc) else {
            log::error!(target: "app", "failed to create taskbar host window");
            drop(ctx);
            CoUninitialize();
            return;
        };
        let Ok(flyout) = FlyoutWindow::new(&ctx, flyout_wndproc, preview_flyout) else {
            log::error!(target: "app", "failed to create flyout window");
            drop(host);
            drop(ctx);
            CoUninitialize();
            return;
        };
        let Ok(settings_win) = SettingsWindow::new(settings_wndproc) else {
            log::error!(target: "app", "failed to create settings IPC window");
            drop(flyout);
            drop(host);
            drop(ctx);
            CoUninitialize();
            return;
        };
        let tray = if preview_mode {
            None
        } else {
            match TrayIcon::new(tray_wndproc) {
                Ok(tray) => Some(tray),
                Err(err) => {
                    log::warn!(target: "tray", "failed to create tray icon: {err}");
                    None
                }
            }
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
        let show_visualizer = if preview_mode {
            preview_visualizer || settings::get_show_visualizer()
        } else {
            settings::get_show_visualizer()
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

        let visualizer_event_tx = event_tx.clone();
        let visualizer_svc = Some(start_visualizer_service(host.hwnd, visualizer_event_tx));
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
                asset_name: "nuggety.exe".into(),
                download_url:
                    "https://github.com/raizelkisuke/nuggety/releases/download/v1.1.0/nuggety.exe"
                        .into(),
                asset_size: 925_000,
                checksums_url: None,
                release_notes: "• Added in-flyout volume slider & percentage\n• Expanded supported media apps\n• SHA-256 verification for updates".into(),
                html_url: "https://github.com/raizelkisuke/nuggety/releases/tag/v1.1.0".into(),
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
        if preview_reduced_motion {
            appearance.reduced_motion = true;
        }
        let high_contrast = preview_high_contrast || read_system_high_contrast();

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
            visualizer_svc,
            visualizer_levels: [0.0; visualizer::BAR_COUNT],
            visualizer_active: false,
            update_status: initial_update_status,
            last_update_check,
            pending_restart: None,
            preview_mode,
            preview_flyout,
            preview_start: Instant::now(),
            track: TrackInfo::inactive(),
            last_thumb_ptr: 0,
            last_flyout_thumb_ptr: 0,
            last_lyrics_key: String::new(),
            lyrics: None,
            lyrics_enabled,
            controls_enabled,
            show_visualizer,
            last_lyric_index: -2,
            bottom_text: String::new(),
            bottom_is_instrumental: false,
            bottom_timed_ms: None,
            anim_timer_on: false,
            lyrics_timer_on: false,
            progress_timer_on: false,
            tb_progress_timer_on: false,
            anchor_fast: false,
            flyout_tracking_mouse: false,
            filter_enabled,
            filter_mode,
            taskbar_target,
            compact_taskbar_mode: settings::get_compact_taskbar_mode(),
            compact_single_line,
            hide_fullscreen,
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
                shuffle_active: false,
                shuffle_enabled: true,
                repeat_mode: RepeatMode::Track,
                repeat_enabled: true,
            };
            state.lyrics = Some(sample_lyrics);
            state.flyout.volume_muted = false;
            state.apply_cover_if_changed();
            state.apply_layout_mode(false);
            state.sync_widget_layout();
            if preview_flyout {
                if let Some((tray, anchor_x)) = state
                    .widgets
                    .first()
                    .map(|w| (w.tray_hwnd, w.visible_client_x()))
                {
                    state.flyout_tray = tray;
                    state.ensure_flyout_cover();
                    let cover = state.track.thumbnail_bytes.clone();
                    let cover_bytes = cover.as_ref().map(|a| a.as_slice());
                    let has_strip = state.is_lyrics_mode();
                    state
                        .flyout
                        .show(&state.ctx, cover_bytes, tray, anchor_x, has_strip, false);
                }
            }
            if preview_settings {
                state.settings_win.active_tab = if preview_settings_appearance {
                    SettingsTab::Appearance
                } else if preview_settings_media {
                    SettingsTab::Media
                } else if preview_settings_about {
                    SettingsTab::About
                } else {
                    SettingsTab::General
                };
                if preview_settings_media {
                    state.filter_enabled = true;
                    state.discovered_apps =
                        vec!["chrome".into(), "msedge".into(), "spotify".into()];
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
            state.update_visualizer_state();
            state.render_all();
        }

        let initial_anchor_ms = if state.track.is_active {
            state.anchor_fast = true;
            ANCHOR_ACTIVE_INTERVAL_MS
        } else {
            state.anchor_fast = false;
            ANCHOR_IDLE_INTERVAL_MS
        };
        if SetTimer(state.host.hwnd, TIMER_ANCHOR, initial_anchor_ms, None) == 0 {
            log::warn!(target: "app", "failed to start taskbar anchor timer");
        }
        if !preview_mode {
            if SetTimer(
                state.host.hwnd,
                TIMER_UPDATE_CHECK,
                UPDATE_POLL_INTERVAL_MS,
                None,
            ) == 0
            {
                log::warn!(target: "app", "failed to start update check timer");
            }
            if updater::should_auto_check(state.last_update_check, updater::now_unix_secs()) {
                if let Some(ref u) = state.updater {
                    u.check(false);
                }
            }
        }

        APP.with(|cell| {
            *cell.borrow_mut() = Some(state);
        });

        if !preview_mode {
            settings::ensure_startup_has_background_flag();
        }
        if !preview_mode && !start_background && !after_update && !settings::is_startup_enabled() {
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

        log::info!(target: "app", "message loop exited; shutting down");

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
            updater::launch_restart_command(&exe, &args);
        }
    }
}

