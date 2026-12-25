use crate::i18n;
use crate::settings::{
    colorref_to_hex, display_app_name, parse_hex_color_to_colorref, AccentSource, AppLanguage,
    CompactTaskbarMode, FilterMode, TaskbarTarget, WidgetPosition,
};
use crate::state::{to_wide_null, WM_APP_SETTINGS_IPC};
use crate::updater::{self, UpdateErrorKind, UpdateStatus};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, PostMessageW, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW,
    WS_OVERLAPPED,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SETTINGS_EXE_NAME: &str = "nuggety-settings.exe";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsTab {
    General,
    Appearance,
    Media,
    About,
}

impl SettingsTab {
    fn as_str(self) -> &'static str {
        match self {
            SettingsTab::General => "general",
            SettingsTab::Appearance => "appearance",
            SettingsTab::Media => "media",
            SettingsTab::About => "about",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        match s {
            "general" => Some(SettingsTab::General),
            "appearance" => Some(SettingsTab::Appearance),
            "media" => Some(SettingsTab::Media),
            "about" => Some(SettingsTab::About),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsAction {
    Ready,
    Close,
    SelectTab(SettingsTab),
    ToggleLyrics,
    ToggleControls,
    ToggleVisualizer,
    ToggleShowCover,
    ToggleShowProgressBar,
    ToggleReducedMotion,
    SetBackgroundOpacity(u32),
    SetAccentSource(AccentSource),
    SetAccentColor(u32),
    SetPosition(WidgetPosition),
    SetTaskbarTarget(TaskbarTarget),
    SetCompactTaskbar(CompactTaskbarMode),
    ToggleCompactSingleLine,
    ToggleHideFullscreen,
    SetLanguage(AppLanguage),
    ToggleStartup,
    ToggleFilterEnabled,
    SetFilterMode(FilterMode),
    AddActiveApp(String),
    AddCustomApp(String),
    RemoveFilterApp(String),
    CheckForUpdates,
    InstallUpdate,
    OpenLogsFolder,
    ResetSettings,
    Refresh,
    Exit,
}

#[derive(Deserialize)]
struct JsMessage {
    #[serde(rename = "type")]
    kind: String,
    tab: Option<String>,
    position: Option<String>,
    target: Option<String>,
    language: Option<String>,
    mode: Option<String>,
    source: Option<String>,
    color: Option<String>,
    value: Option<i64>,
    token: Option<String>,
    text: Option<String>,
}

pub fn parse_settings_action(raw: &str) -> Option<SettingsAction> {
    let msg: JsMessage = serde_json::from_str(raw).ok()?;
    match msg.kind.as_str() {
        "ready" => Some(SettingsAction::Ready),
        "close" => Some(SettingsAction::Close),
        "setTab" => SettingsTab::from_str(msg.tab.as_deref()?).map(SettingsAction::SelectTab),
        "toggleLyrics" => Some(SettingsAction::ToggleLyrics),
        "toggleControls" => Some(SettingsAction::ToggleControls),
        "toggleVisualizer" => Some(SettingsAction::ToggleVisualizer),
        "toggleShowCover" => Some(SettingsAction::ToggleShowCover),
        "toggleShowProgressBar" => Some(SettingsAction::ToggleShowProgressBar),
        "toggleReducedMotion" => Some(SettingsAction::ToggleReducedMotion),
        "setBackgroundOpacity" => match msg.value {
            Some(v) if (0..=100).contains(&v) => {
                Some(SettingsAction::SetBackgroundOpacity(v as u32))
            }
            _ => None,
        },
        "setAccentSource" => {
            AccentSource::from_str(msg.source.as_deref()?).map(SettingsAction::SetAccentSource)
        }
        "setAccentColor" => {
            parse_hex_color_to_colorref(msg.color.as_deref()?).map(SettingsAction::SetAccentColor)
        }
        "setPosition" => match msg.position.as_deref()? {
            "left" => Some(SettingsAction::SetPosition(WidgetPosition::Left)),
            "right" => Some(SettingsAction::SetPosition(WidgetPosition::Right)),
            _ => None,
        },
        "setTaskbarTarget" => match msg.target.as_deref()? {
            "primary" => Some(SettingsAction::SetTaskbarTarget(TaskbarTarget::Primary)),
            "secondary" => Some(SettingsAction::SetTaskbarTarget(TaskbarTarget::Secondary)),
            "all" => Some(SettingsAction::SetTaskbarTarget(TaskbarTarget::All)),
            _ => None,
        },
        "setCompactTaskbar" => match msg.mode.as_deref()? {
            "auto" => Some(SettingsAction::SetCompactTaskbar(CompactTaskbarMode::Auto)),
            "always" => Some(SettingsAction::SetCompactTaskbar(
                CompactTaskbarMode::Always,
            )),
            "never" => Some(SettingsAction::SetCompactTaskbar(CompactTaskbarMode::Never)),
            _ => None,
        },
        "toggleCompactSingleLine" => Some(SettingsAction::ToggleCompactSingleLine),
        "toggleHideFullscreen" => Some(SettingsAction::ToggleHideFullscreen),
        "setLanguage" => match msg.language.as_deref()? {
            "auto" => Some(SettingsAction::SetLanguage(AppLanguage::Auto)),
            "tr" => Some(SettingsAction::SetLanguage(AppLanguage::Tr)),
            "en" => Some(SettingsAction::SetLanguage(AppLanguage::En)),
            _ => None,
        },
        "toggleStartup" => Some(SettingsAction::ToggleStartup),
        "toggleFilterEnabled" => Some(SettingsAction::ToggleFilterEnabled),
        "setFilterMode" => match msg.mode.as_deref()? {
            "whitelist" => Some(SettingsAction::SetFilterMode(FilterMode::Whitelist)),
            "blacklist" => Some(SettingsAction::SetFilterMode(FilterMode::Blacklist)),
            _ => None,
        },
        "addActiveApp" => msg
            .token
            .filter(|t| !t.trim().is_empty())
            .map(SettingsAction::AddActiveApp),
        "addCustomApp" => msg
            .text
            .filter(|t| !t.trim().is_empty())
            .map(SettingsAction::AddCustomApp),
        "removeFilterApp" => msg
            .token
            .filter(|t| !t.trim().is_empty())
            .map(SettingsAction::RemoveFilterApp),
        "checkForUpdates" => Some(SettingsAction::CheckForUpdates),
        "installUpdate" => Some(SettingsAction::InstallUpdate),
        "openLogsFolder" => Some(SettingsAction::OpenLogsFolder),
        "resetSettings" => Some(SettingsAction::ResetSettings),
        "refresh" => Some(SettingsAction::Refresh),
        "exit" => Some(SettingsAction::Exit),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TaskbarStatusSnapshot {
    pub tray_height_dip: u32,
    pub small_detected: bool,
    pub compact_active: bool,
    pub widget_count: usize,
}

fn rgb_to_hex(rgb: (f32, f32, f32)) -> String {
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02X}{:02X}{:02X}",
        channel(rgb.0),
        channel(rgb.1),
        channel(rgb.2)
    )
}

pub fn format_taskbar_status_text(status: TaskbarStatusSnapshot, s: &i18n::Strings) -> String {
    if status.widget_count == 0 {
        return s.taskbar_status_none.to_string();
    }
    let size_label = if status.small_detected {
        s.taskbar_status_small
    } else {
        s.taskbar_status_normal
    };
    let compact_label = if status.compact_active {
        s.taskbar_status_compact_on
    } else {
        s.taskbar_status_compact_off
    };
    let monitor_label = if status.widget_count == 1 {
        s.taskbar_status_monitor
    } else {
        s.taskbar_status_monitors
    };
    format!(
        "{}: {} px ({}) · {} · {} {}",
        s.taskbar_status_prefix,
        status.tray_height_dip,
        size_label,
        compact_label,
        status.widget_count,
        monitor_label
    )
}

pub struct SettingsDrawParams<'a> {
    pub show_lyrics: bool,
    pub show_controls: bool,
    pub show_visualizer: bool,
    pub show_cover: bool,
    pub show_progress_bar: bool,
    pub reduced_motion: bool,
    pub background_opacity: u32,
    pub accent_source: AccentSource,
    pub custom_accent_color: u32,
    pub position: WidgetPosition,
    pub taskbar_target: TaskbarTarget,
    pub compact_taskbar: CompactTaskbarMode,
    pub compact_single_line: bool,
    pub hide_fullscreen: bool,
    pub taskbar_status: TaskbarStatusSnapshot,
    pub language: AppLanguage,
    pub startup: bool,
    pub filter_enabled: bool,
    pub filter_mode: FilterMode,
    pub allowed_apps: &'a [String],
    pub blocked_apps: &'a [String],
    pub discovered_apps: &'a [String],
    pub is_light: bool,
    pub accent_rgb: Option<(f32, f32, f32)>,
    pub track_title: &'a str,
    pub track_artist: &'a str,
    pub track_active: bool,
    pub update_status: &'a UpdateStatus,
    pub last_update_check: Option<u64>,
}

pub enum SettingsProcessEvent {
    Action(String),
    Exited,
}

pub struct SettingsWindow {
    /// Hidden message-only IPC window keeping class `"NuggetySettings"` for single-instance launches.
    pub hwnd: HWND,
    pub visible: bool,
    pub active_tab: SettingsTab,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    ready: bool,
    last_strings_is_tr: Option<bool>,
    msg_tx: Sender<SettingsProcessEvent>,
    msg_rx: Receiver<SettingsProcessEvent>,
    pending_toast: Option<String>,
}

impl SettingsWindow {
    pub fn new(
        wndproc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    ) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class_name = to_wide_null("NuggetySettings");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                log::debug!(
                    target: "settings",
                    "RegisterClassW (settings IPC) failed (last error {})",
                    windows::Win32::Foundation::GetLastError().0
                );
            }

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(to_wide_null("Nuggety").as_ptr()),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                HWND::default(),
                None,
                hinst,
                None,
            )?;

            let (msg_tx, msg_rx) = mpsc::channel();
            Ok(Self {
                hwnd,
                visible: false,
                active_tab: SettingsTab::General,
                child: None,
                stdin: None,
                ready: false,
                last_strings_is_tr: None,
                msg_tx,
                msg_rx,
                pending_toast: None,
            })
        }
    }

    pub fn set_light_theme(&self, _is_light: bool) {
        // Theme is synced via push_state JSON to WPF-UI ApplicationThemeManager.
    }

    /// Spawns `nuggety-settings.exe` lazily or brings the existing window to front.
    /// Returns `true` if already running and caller should push fresh state immediately.
    pub fn request_open(&mut self) -> bool {
        if let Some(ref mut child) = self.child {
            match child.try_wait() {
                Ok(None) => {
                    self.visible = true;
                    self.send_json(&json!({ "type": "show" }));
                    log::debug!(target: "settings", "settings UI already running; showing window");
                    return self.ready;
                }
                _ => {
                    self.mark_exited();
                }
            }
        }

        let Some(exe) = locate_settings_exe() else {
            log::error!(target: "settings", "settings UI executable not found");
            return false;
        };

        let mut child = match Command::new(&exe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(child) => child,
            Err(err) => {
                log::error!(
                    target: "settings",
                    "failed to spawn settings UI at {}: {err}",
                    exe.display()
                );
                return false;
            }
        };
        log::info!(
            target: "settings",
            "settings UI spawned (pid={}) from {}",
            child.id(),
            exe.display()
        );

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        self.child = Some(child);
        self.stdin = stdin;
        self.visible = true;
        self.ready = false;
        self.last_strings_is_tr = None;

        if let Some(stdout) = stdout {
            let tx = self.msg_tx.clone();
            let hwnd_bits = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    match line {
                        Ok(text) if !text.trim().is_empty() => {
                            if tx
                                .send(SettingsProcessEvent::Action(text))
                                .is_err()
                            {
                                log::debug!(target: "settings", "settings IPC event receiver dropped; stopping reader");
                                break;
                            }
                            unsafe {
                                if let Err(err) = PostMessageW(
                                    HWND(hwnd_bits as *mut _),
                                    WM_APP_SETTINGS_IPC,
                                    WPARAM(0),
                                    LPARAM(0),
                                ) {
                                    log::debug!(target: "settings", "failed to notify UI of settings IPC action: {err}");
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(err) => {
                            log::warn!(target: "settings", "settings UI stdout read error: {err}");
                            break;
                        }
                    }
                }
                let _ = tx.send(SettingsProcessEvent::Exited);
                unsafe {
                    if let Err(err) = PostMessageW(
                        HWND(hwnd_bits as *mut _),
                        WM_APP_SETTINGS_IPC,
                        WPARAM(0),
                        LPARAM(0),
                    ) {
                        log::debug!(target: "settings", "failed to notify UI of settings exit: {err}");
                    }
                }
            });
        }

        false
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn mark_ready(&mut self) {
        self.ready = true;
        self.visible = true;
    }

    pub fn mark_exited(&mut self) {
        self.stdin = None;
        if let Some(mut child) = self.child.take() {
            if let Err(err) = child.try_wait() {
                log::debug!(target: "settings", "settings UI try_wait failed: {err}");
            }
        }
        self.ready = false;
        self.visible = false;
        self.last_strings_is_tr = None;
    }

    pub fn close_and_destroy(&mut self) {
        self.send_json(&json!({ "type": "quit" }));
        self.stdin = None;
        if let Some(mut child) = self.child.take() {
            if let Err(err) = child.kill() {
                log::debug!(target: "settings", "settings UI kill failed: {err}");
            }
            if let Err(err) = child.wait() {
                log::debug!(target: "settings", "settings UI wait failed: {err}");
            }
        }
        self.ready = false;
        self.visible = false;
        self.last_strings_is_tr = None;
    }

    pub fn drain_events(&mut self) -> Vec<SettingsProcessEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.msg_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn show_toast(&mut self, msg: &str) {
        self.pending_toast = Some(msg.to_string());
    }

    fn send_json(&mut self, payload: &Value) {
        let Some(ref mut stdin) = self.stdin else {
            return;
        };
        let line = format!("{}\n", payload);
        if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
            log::warn!(target: "settings", "failed to write to settings UI stdin; marking exited");
            self.mark_exited();
        }
    }

    pub fn push_state(&mut self, p: SettingsDrawParams<'_>) {
        if !self.ready || self.stdin.is_none() {
            return;
        }

        let is_tr = i18n::is_turkish();
        let s = i18n::strings();
        let toast = self.pending_toast.take();
        let update_json = serialize_update_status(p.update_status, p.last_update_check, s);

        let discovered: Vec<Value> = p
            .discovered_apps
            .iter()
            .map(|t| json!({ "token": t, "label": display_app_name(t) }))
            .collect();
        let allowed: Vec<Value> = p
            .allowed_apps
            .iter()
            .map(|t| json!({ "token": t, "label": display_app_name(t) }))
            .collect();
        let blocked: Vec<Value> = p
            .blocked_apps
            .iter()
            .map(|t| json!({ "token": t, "label": display_app_name(t) }))
            .collect();

        let include_strings = should_include_strings(self.last_strings_is_tr, is_tr);
        let strings_value = if include_strings {
            self.last_strings_is_tr = Some(is_tr);
            Some(build_strings_map(s))
        } else {
            None
        };

        let status_text = format_taskbar_status_text(p.taskbar_status, s);
        let accent_hex = p.accent_rgb.map(rgb_to_hex);
        let mut payload = json!({
            "type": "state",
            "tab": self.active_tab.as_str(),
            "isLight": p.is_light,
            "version": env!("CARGO_PKG_VERSION"),
            "showLyrics": p.show_lyrics,
            "showControls": p.show_controls,
            "showVisualizer": p.show_visualizer,
            "showCover": p.show_cover,
            "showProgressBar": p.show_progress_bar,
            "reducedMotion": p.reduced_motion,
            "backgroundOpacity": p.background_opacity.min(100),
            "accentSource": p.accent_source.as_str(),
            "accentColor": colorref_to_hex(p.custom_accent_color),
            "accentHex": accent_hex,
            "position": match p.position { WidgetPosition::Left => "left", WidgetPosition::Right => "right" },
            "taskbarTarget": match p.taskbar_target {
                TaskbarTarget::Primary => "primary",
                TaskbarTarget::Secondary => "secondary",
                TaskbarTarget::All => "all",
            },
            "compactTaskbar": match p.compact_taskbar {
                CompactTaskbarMode::Auto => "auto",
                CompactTaskbarMode::Always => "always",
                CompactTaskbarMode::Never => "never",
            },
            "compactSingleLine": p.compact_single_line,
            "hideFullscreen": p.hide_fullscreen,
            "taskbarStatus": {
                "trayHeightDip": p.taskbar_status.tray_height_dip,
                "smallDetected": p.taskbar_status.small_detected,
                "compactActive": p.taskbar_status.compact_active,
                "widgetCount": p.taskbar_status.widget_count,
            },
            "taskbarStatusText": status_text,
            "language": match p.language { AppLanguage::Auto => "auto", AppLanguage::Tr => "tr", AppLanguage::En => "en" },
            "startup": p.startup,
            "filterEnabled": p.filter_enabled,
            "filterMode": match p.filter_mode { FilterMode::Whitelist => "whitelist", FilterMode::Blacklist => "blacklist" },
            "discoveredApps": discovered,
            "allowedApps": allowed,
            "blockedApps": blocked,
            "trackTitle": p.track_title,
            "trackArtist": p.track_artist,
            "trackActive": p.track_active,
            "update": update_json,
            "toast": toast,
        });
        if let (Some(strings), Some(obj)) = (strings_value, payload.as_object_mut()) {
            obj.insert("strings".to_string(), strings);
        }

        self.send_json(&payload);
    }
}

fn should_include_strings(last_sent_is_tr: Option<bool>, current_is_tr: bool) -> bool {
    last_sent_is_tr != Some(current_is_tr)
}

fn build_strings_map(s: &i18n::Strings) -> Value {
    let mut strings_map = serde_json::Map::new();
    for (k, v) in [
        ("show_lyrics", s.show_lyrics),
        ("show_controls", s.show_controls),
        ("show_visualizer", s.show_visualizer),
        ("show_visualizer_desc", s.show_visualizer_desc),
        ("show_cover", s.show_cover),
        ("show_cover_desc", s.show_cover_desc),
        ("show_progress_bar", s.show_progress_bar),
        ("show_progress_bar_desc", s.show_progress_bar_desc),
        ("reduced_motion", s.reduced_motion),
        ("reduced_motion_desc", s.reduced_motion_desc),
        ("background_opacity", s.background_opacity),
        ("background_opacity_desc", s.background_opacity_desc),
        ("accent_color", s.accent_color),
        ("accent_color_desc", s.accent_color_desc),
        ("accent_from_cover", s.accent_from_cover),
        ("accent_windows", s.accent_windows),
        ("accent_custom", s.accent_custom),
        ("reset_settings", s.reset_settings),
        ("reset_settings_desc", s.reset_settings_desc),
        ("reset_btn", s.reset_btn),
        ("reset_confirm_title", s.reset_confirm_title),
        ("reset_confirm_msg", s.reset_confirm_msg),
        ("controls_desc", s.controls_desc),
        ("position", s.position),
        ("pos_left", s.pos_left),
        ("pos_right", s.pos_right),
        ("taskbar_target", s.taskbar_target),
        ("taskbar_target_desc", s.taskbar_target_desc),
        ("target_primary", s.target_primary),
        ("target_secondary", s.target_secondary),
        ("target_all", s.target_all),
        ("compact_taskbar", s.compact_taskbar),
        ("compact_taskbar_desc", s.compact_taskbar_desc),
        ("compact_auto", s.compact_auto),
        ("compact_always", s.compact_always),
        ("compact_never", s.compact_never),
        ("compact_single_line", s.compact_single_line),
        ("compact_single_line_desc", s.compact_single_line_desc),
        ("hide_fullscreen", s.hide_fullscreen),
        ("hide_fullscreen_desc", s.hide_fullscreen_desc),
        ("start_with_windows", s.start_with_windows),
        ("refresh_position", s.refresh_position),
        ("exit", s.exit),
        ("nav_general", s.nav_general),
        ("nav_appearance", s.nav_appearance),
        ("nav_media", s.nav_media),
        ("nav_about", s.nav_about),
        ("state_on", s.state_on),
        ("state_off", s.state_off),
        ("section_appearance", s.section_appearance),
        ("section_taskbar", s.section_taskbar),
        ("section_content", s.section_content),
        ("section_style", s.section_style),
        ("accent_presets", s.accent_presets),
        ("section_behavior", s.section_behavior),
        ("preview_label", s.preview_label),
        ("preview_lyrics_on", s.preview_lyrics_on),
        ("preview_lyrics_off", s.preview_lyrics_off),
        ("preview_sample_title", s.preview_sample_title),
        ("preview_sample_artist", s.preview_sample_artist),
        ("preview_sample_lyric", s.preview_sample_lyric),
        ("enable_filtering", s.enable_filtering),
        ("enable_filtering_desc", s.enable_filtering_desc),
        ("filter_mode", s.filter_mode),
        ("filter_mode_desc", s.filter_mode_desc),
        ("whitelist_label", s.whitelist_label),
        ("blacklist_label", s.blacklist_label),
        ("allowed_apps_title", s.allowed_apps_title),
        ("allowed_apps_desc", s.allowed_apps_desc),
        ("blocked_apps_title", s.blocked_apps_title),
        ("blocked_apps_desc", s.blocked_apps_desc),
        ("no_active_sessions", s.no_active_sessions),
        ("list_empty_hint", s.list_empty_hint),
        ("add_manually_label", s.add_manually_label),
        ("placeholder_spotify", s.placeholder_spotify),
        ("placeholder_chrome", s.placeholder_chrome),
        ("remove_btn", s.remove_btn),
        ("about_subtitle", s.about_subtitle),
        ("about_status_title", s.about_status_title),
        ("about_theme", s.about_theme),
        ("about_theme_dark", s.about_theme_dark),
        ("about_theme_light", s.about_theme_light),
        ("about_active_filter", s.about_active_filter),
        ("about_engine", s.about_engine),
        ("about_engine_val", s.about_engine_val),
        ("about_active_track", s.about_active_track),
        ("about_idle", s.about_idle),
        ("lyrics_desc", s.lyrics_desc),
        ("position_desc", s.position_desc),
        ("startup_desc", s.startup_desc),
        ("language", s.language),
        ("language_desc", s.language_desc),
        ("lang_auto", s.lang_auto),
        ("add_btn", s.add_btn),
        ("section_updates", s.section_updates),
        ("update_title_idle", s.update_title_idle),
        ("update_title_checking", s.update_title_checking),
        ("update_title_uptodate", s.update_title_uptodate),
        ("update_title_available", s.update_title_available),
        ("update_title_downloading", s.update_title_downloading),
        ("update_title_installing", s.update_title_installing),
        ("update_title_error", s.update_title_error),
        ("update_desc_daily", s.update_desc_daily),
        ("update_desc_checking", s.update_desc_checking),
        ("update_desc_uptodate", s.update_desc_uptodate),
        ("update_desc_available", s.update_desc_available),
        ("update_desc_installing", s.update_desc_installing),
        ("update_btn_check", s.update_btn_check),
        ("update_btn_checking", s.update_btn_checking),
        ("update_btn_install", s.update_btn_install),
        ("toast_update_error", s.toast_update_error),
        ("update_release_notes", s.update_release_notes),
        ("update_view_on_github", s.update_view_on_github),
        ("open_logs_title", s.open_logs_title),
        ("open_logs_desc", s.open_logs_desc),
    ] {
        strings_map.insert(k.to_string(), Value::String(v.to_string()));
    }
    Value::Object(strings_map)
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.close_and_destroy();
        unsafe {
            if !self.hwnd.0.is_null() {
                if let Err(err) = DestroyWindow(self.hwnd) {
                    log::debug!(target: "settings", "DestroyWindow (settings IPC) failed: {err}");
                }
            }
        }
    }
}

fn locate_settings_exe() -> Option<PathBuf> {
    if let Ok(curr) = std::env::current_exe() {
        if let Some(dir) = curr.parent() {
            let beside = dir.join(SETTINGS_EXE_NAME);
            if beside.exists() {
                return Some(beside);
            }
        }
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for cfg in ["Release", "Debug"] {
        let candidate = manifest
            .join("settings-ui")
            .join("bin")
            .join(cfg)
            .join("net8.0-windows10.0.22000.0")
            .join(SETTINGS_EXE_NAME);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn serialize_update_status(
    status: &UpdateStatus,
    last_check: Option<u64>,
    s: &i18n::Strings,
) -> Value {
    let last_str = last_check
        .map(|ts| updater::format_last_checked(ts, updater::now_unix_secs(), i18n::is_turkish()))
        .unwrap_or_default();

    match status {
        UpdateStatus::Idle => json!({ "kind": "idle", "lastChecked": last_str }),
        UpdateStatus::Checking => json!({ "kind": "checking" }),
        UpdateStatus::UpToDate => json!({ "kind": "upToDate", "lastChecked": last_str }),
        UpdateStatus::Available(info) => json!({
            "kind": "available",
            "version": info.version,
            "releaseNotes": info.release_notes,
            "htmlUrl": info.html_url,
        }),
        UpdateStatus::Downloading { version, percent } => {
            json!({ "kind": "downloading", "version": version, "percent": percent })
        }
        UpdateStatus::Installing { version } => json!({ "kind": "installing", "version": version }),
        UpdateStatus::Error(kind) => {
            let msg = match kind {
                UpdateErrorKind::Network => s.update_err_network.to_string(),
                UpdateErrorKind::HttpStatus(code) => format!("{} ({code})", s.update_err_http),
                UpdateErrorKind::InvalidResponse
                | UpdateErrorKind::AssetNotFound
                | UpdateErrorKind::UntrustedUrl
                | UpdateErrorKind::InvalidBinary => s.update_err_invalid.to_string(),
                UpdateErrorKind::IoFailed => s.update_err_io.to_string(),
            };
            json!({ "kind": "error", "message": msg })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_settings_action_variants() {
        assert_eq!(
            parse_settings_action(r#"{"type":"ready"}"#),
            Some(SettingsAction::Ready)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"close"}"#),
            Some(SettingsAction::Close)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setTab","tab":"media"}"#),
            Some(SettingsAction::SelectTab(SettingsTab::Media))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setTab","tab":"appearance"}"#),
            Some(SettingsAction::SelectTab(SettingsTab::Appearance))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setPosition","position":"right"}"#),
            Some(SettingsAction::SetPosition(WidgetPosition::Right))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setTaskbarTarget","target":"secondary"}"#),
            Some(SettingsAction::SetTaskbarTarget(TaskbarTarget::Secondary))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setTaskbarTarget","target":"all"}"#),
            Some(SettingsAction::SetTaskbarTarget(TaskbarTarget::All))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setTaskbarTarget","target":"primary"}"#),
            Some(SettingsAction::SetTaskbarTarget(TaskbarTarget::Primary))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setTaskbarTarget","target":"bogus"}"#),
            None
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setCompactTaskbar","mode":"always"}"#),
            Some(SettingsAction::SetCompactTaskbar(
                CompactTaskbarMode::Always
            ))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setCompactTaskbar","mode":"never"}"#),
            Some(SettingsAction::SetCompactTaskbar(CompactTaskbarMode::Never))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setCompactTaskbar","mode":"auto"}"#),
            Some(SettingsAction::SetCompactTaskbar(CompactTaskbarMode::Auto))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setCompactTaskbar","mode":"bogus"}"#),
            None
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"toggleCompactSingleLine"}"#),
            Some(SettingsAction::ToggleCompactSingleLine)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"toggleHideFullscreen"}"#),
            Some(SettingsAction::ToggleHideFullscreen)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"toggleShowCover"}"#),
            Some(SettingsAction::ToggleShowCover)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"toggleVisualizer"}"#),
            Some(SettingsAction::ToggleVisualizer)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"toggleShowProgressBar"}"#),
            Some(SettingsAction::ToggleShowProgressBar)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"toggleReducedMotion"}"#),
            Some(SettingsAction::ToggleReducedMotion)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setBackgroundOpacity","value":0}"#),
            Some(SettingsAction::SetBackgroundOpacity(0))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setBackgroundOpacity","value":55}"#),
            Some(SettingsAction::SetBackgroundOpacity(55))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setBackgroundOpacity","value":100}"#),
            Some(SettingsAction::SetBackgroundOpacity(100))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setBackgroundOpacity","value":-1}"#),
            None
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setBackgroundOpacity","value":101}"#),
            None
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setBackgroundOpacity"}"#),
            None
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setAccentSource","source":"cover"}"#),
            Some(SettingsAction::SetAccentSource(AccentSource::Cover))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setAccentSource","source":"windows"}"#),
            Some(SettingsAction::SetAccentSource(AccentSource::Windows))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setAccentSource","source":"custom"}"#),
            Some(SettingsAction::SetAccentSource(AccentSource::Custom))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setAccentSource","source":"bogus"}"#),
            None
        );
        assert_eq!(
            parse_settings_action(r##"{"type":"setAccentColor","color":"#14B8A6"}"##),
            Some(SettingsAction::SetAccentColor(0x00A6_B814))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setAccentColor","color":"invalid"}"#),
            None
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"openLogsFolder"}"#),
            Some(SettingsAction::OpenLogsFolder)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"resetSettings"}"#),
            Some(SettingsAction::ResetSettings)
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setLanguage","language":"tr"}"#),
            Some(SettingsAction::SetLanguage(AppLanguage::Tr))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"setFilterMode","mode":"blacklist"}"#),
            Some(SettingsAction::SetFilterMode(FilterMode::Blacklist))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"addCustomApp","text":"Spotify.exe"}"#),
            Some(SettingsAction::AddCustomApp("Spotify.exe".into()))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"removeFilterApp","token":"chrome"}"#),
            Some(SettingsAction::RemoveFilterApp("chrome".into()))
        );
        assert_eq!(
            parse_settings_action(r#"{"type":"addCustomApp","text":"   "}"#),
            None
        );
        assert_eq!(parse_settings_action(r#"{"type":"drag"}"#), None);
        assert_eq!(parse_settings_action(r#"{"type":"unknown"}"#), None);
        assert_eq!(parse_settings_action("not json"), None);
    }

    #[test]
    fn rgb_hex_formatting() {
        assert_eq!(rgb_to_hex((1.0, 0.0, 0.5)), "#FF0080");
        assert_eq!(rgb_to_hex((-0.2, 1.4, 0.0)), "#00FF00");
    }

    #[test]
    fn strings_included_only_on_initial_or_language_change() {
        assert!(should_include_strings(None, false));
        assert!(should_include_strings(None, true));
        assert!(!should_include_strings(Some(false), false));
        assert!(!should_include_strings(Some(true), true));
        assert!(should_include_strings(Some(false), true));
        assert!(should_include_strings(Some(true), false));
    }
}
