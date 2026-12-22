use crate::state::to_wide_null;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};

const SETTINGS_KEY: &str = "Software\\Nuggetly";
const SHOW_LYRICS_VALUE: &str = "ShowLyrics";
const SHOW_CONTROLS_VALUE: &str = "ShowControls";
const SHOW_COVER_VALUE: &str = "ShowCover";
const BACKGROUND_OPACITY_VALUE: &str = "BackgroundOpacity";
const ACCENT_SOURCE_VALUE: &str = "AccentSource";
const CUSTOM_ACCENT_COLOR_VALUE: &str = "CustomAccentColor";
const POSITION_VALUE: &str = "Position";
const TASKBAR_TARGET_VALUE: &str = "TaskbarTarget";
const COMPACT_TASKBAR_VALUE: &str = "CompactTaskbarMode";
const COMPACT_SINGLE_LINE_VALUE: &str = "CompactSingleLine";
const HIDE_FULLSCREEN_VALUE: &str = "HideFullscreen";
const LANGUAGE_VALUE: &str = "Language";
const FILTER_ENABLED_VALUE: &str = "FilterEnabled";
const FILTER_MODE_VALUE: &str = "FilterMode";
const FILTER_APPS_VALUE: &str = "FilterApps";
const BLOCKED_APPS_VALUE: &str = "BlockedApps";
const LAST_UPDATE_CHECK_VALUE: &str = "LastUpdateCheck";
const PERSONALIZE_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const SYSTEM_LIGHT_THEME_VALUE: &str = "SystemUsesLightTheme";
#[allow(dead_code)]
const ACCENT_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent";
#[allow(dead_code)]
const ACCENT_PALETTE_VALUE: &str = "AccentPalette";
#[allow(dead_code)]
const DWM_KEY: &str = "Software\\Microsoft\\Windows\\DWM";
#[allow(dead_code)]
const DWM_ACCENT_VALUE: &str = "AccentColor";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Nuggetly";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AppLanguage {
    Auto,
    Tr,
    En,
}

pub fn get_language() -> AppLanguage {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return AppLanguage::Auto;
        }
        let name = to_wide_null(LANGUAGE_VALUE);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD {
            match val {
                1 => AppLanguage::Tr,
                2 => AppLanguage::En,
                _ => AppLanguage::Auto,
            }
        } else {
            AppLanguage::Auto
        }
    }
}

pub fn set_language(lang: AppLanguage) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(LANGUAGE_VALUE);
        let val: u32 = match lang {
            AppLanguage::Auto => 0,
            AppLanguage::Tr => 1,
            AppLanguage::En => 2,
        };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FilterMode {
    Whitelist,
    Blacklist,
}

pub fn aumid_to_token(aumid: &str) -> String {
    let lower = aumid.trim().to_lowercase();
    for (needle, token) in [
        ("spotify", "spotify"),
        ("msedge", "msedge"),
        ("chrome", "chrome"),
        ("firefox", "firefox"),
        ("brave", "brave"),
        ("applemusic", "applemusic"),
        ("apple.music", "applemusic"),
        ("vlc", "vlc"),
        ("opera", "opera"),
    ] {
        if lower.contains(needle) {
            return token.to_string();
        }
    }
    let tail = lower.rsplit(['\\', '!']).next().unwrap_or(&lower);
    tail.strip_suffix(".exe").unwrap_or(tail).to_string()
}

pub fn display_app_name(token: &str) -> String {
    match token.trim().to_lowercase().as_str() {
        "spotify" => "Spotify".to_string(),
        "chrome" => "Google Chrome".to_string(),
        "msedge" => "Microsoft Edge".to_string(),
        "firefox" => "Firefox".to_string(),
        "brave" => "Brave".to_string(),
        "applemusic" => "Apple Music".to_string(),
        "vlc" => "VLC".to_string(),
        "opera" => "Opera".to_string(),
        other if !other.is_empty() => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
        _ => String::new(),
    }
}

pub fn normalize_manual_app(raw: &str, discovered: &[String]) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let stripped = trimmed
        .strip_suffix(".exe")
        .or_else(|| trimmed.strip_suffix(".EXE"))
        .unwrap_or(trimmed);
    let tok = aumid_to_token(stripped);
    if tok.is_empty() {
        return String::new();
    }
    // Mirror FluentFlyout's NormalizeAppName: prefer matching an active session token
    for d in discovered {
        if d.eq_ignore_ascii_case(&tok)
            || d.to_lowercase().contains(&tok)
            || tok.contains(d.to_lowercase().as_str())
        {
            return d.clone();
        }
    }
    tok
}

pub fn matches_filter(aumid: &str, enabled: bool, mode: FilterMode, apps: &[String]) -> bool {
    if !enabled {
        return true;
    }
    let a = aumid.to_lowercase();
    let tok = aumid_to_token(aumid);
    let matched = apps
        .iter()
        .any(|e| !e.is_empty() && (a.contains(e.as_str()) || tok == *e));
    match mode {
        FilterMode::Whitelist => matched,
        FilterMode::Blacklist => !matched,
    }
}

pub fn get_filter_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return true;
        }
        let name = to_wide_null(FILTER_ENABLED_VALUE);
        let mut val: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD {
            val != 0
        } else {
            true
        }
    }
}

pub fn set_filter_enabled(enabled: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(FILTER_ENABLED_VALUE);
        let val: u32 = if enabled { 1 } else { 0 };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn get_blocked_apps() -> Vec<String> {
    read_app_list_value(BLOCKED_APPS_VALUE, Vec::new)
}

pub fn set_blocked_apps(apps: &[String]) {
    write_app_list_value(BLOCKED_APPS_VALUE, apps);
}

fn read_app_list_value(value_name: &str, default_fn: fn() -> Vec<String>) -> Vec<String> {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return default_fn();
        }
        let name = to_wide_null(value_name);
        let mut size: u32 = 0;
        let mut kind = REG_VALUE_TYPE::default();
        let probe = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        );
        if probe.is_err() || kind != REG_SZ {
            let _ = RegCloseKey(hkey);
            return default_fn();
        }
        if size <= 2 {
            let _ = RegCloseKey(hkey);
            return Vec::new();
        }
        let mut buf = vec![0u8; size as usize];
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok {
            return default_fn();
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        let raw = String::from_utf16_lossy(&u16s);
        raw.split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }
}

fn write_app_list_value(value_name: &str, apps: &[String]) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(value_name);
        let joined = apps.join(",");
        let wide = to_wide_null(&joined);
        let bytes = std::slice::from_raw_parts(
            wide.as_ptr() as *const u8,
            wide.len() * std::mem::size_of::<u16>(),
        );
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn get_filter_mode() -> FilterMode {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return FilterMode::Whitelist;
        }
        let name = to_wide_null(FILTER_MODE_VALUE);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD && val == 1 {
            FilterMode::Blacklist
        } else {
            FilterMode::Whitelist
        }
    }
}

pub fn set_filter_mode(mode: FilterMode) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(FILTER_MODE_VALUE);
        let val: u32 = match mode {
            FilterMode::Whitelist => 0,
            FilterMode::Blacklist => 1,
        };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn get_filter_apps() -> Vec<String> {
    read_app_list_value(FILTER_APPS_VALUE, || vec!["spotify".to_string()])
}

pub fn set_filter_apps(apps: &[String]) {
    write_app_list_value(FILTER_APPS_VALUE, apps);
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CompactTaskbarMode {
    Auto,
    Always,
    Never,
}

pub fn get_compact_taskbar_mode() -> CompactTaskbarMode {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return CompactTaskbarMode::Auto;
        }
        let name = to_wide_null(COMPACT_TASKBAR_VALUE);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD {
            match val {
                1 => CompactTaskbarMode::Always,
                2 => CompactTaskbarMode::Never,
                _ => CompactTaskbarMode::Auto,
            }
        } else {
            CompactTaskbarMode::Auto
        }
    }
}

pub fn set_compact_taskbar_mode(mode: CompactTaskbarMode) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(COMPACT_TASKBAR_VALUE);
        let val: u32 = match mode {
            CompactTaskbarMode::Auto => 0,
            CompactTaskbarMode::Always => 1,
            CompactTaskbarMode::Never => 2,
        };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn get_compact_single_line() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return false;
        }
        let name = to_wide_null(COMPACT_SINGLE_LINE_VALUE);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD {
            val != 0
        } else {
            false
        }
    }
}

pub fn set_compact_single_line(enabled: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(COMPACT_SINGLE_LINE_VALUE);
        let val: u32 = if enabled { 1 } else { 0 };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn get_hide_fullscreen() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return true;
        }
        let name = to_wide_null(HIDE_FULLSCREEN_VALUE);
        let mut val: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD {
            val != 0
        } else {
            true
        }
    }
}

pub fn set_hide_fullscreen(enabled: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(HIDE_FULLSCREEN_VALUE);
        let val: u32 = if enabled { 1 } else { 0 };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum WidgetPosition {
    Left,
    Right,
}

pub fn get_widget_position() -> WidgetPosition {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return WidgetPosition::Left;
        }
        let name = to_wide_null(POSITION_VALUE);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD && val == 1 {
            WidgetPosition::Right
        } else {
            WidgetPosition::Left
        }
    }
}

pub fn set_widget_position(pos: WidgetPosition) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(POSITION_VALUE);
        let val: u32 = match pos {
            WidgetPosition::Left => 0,
            WidgetPosition::Right => 1,
        };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

/// Which taskbars host a widget when more than one monitor is connected.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TaskbarTarget {
    /// Only the primary monitor's taskbar (`Shell_TrayWnd`).
    Primary,
    /// Only the secondary monitors' taskbars (`Shell_SecondaryTrayWnd`).
    Secondary,
    /// Every taskbar, primary and secondary.
    All,
}

pub fn get_taskbar_target() -> TaskbarTarget {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return TaskbarTarget::Primary;
        }
        let name = to_wide_null(TASKBAR_TARGET_VALUE);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD {
            match val {
                1 => TaskbarTarget::Secondary,
                2 => TaskbarTarget::All,
                _ => TaskbarTarget::Primary,
            }
        } else {
            TaskbarTarget::Primary
        }
    }
}

pub fn set_taskbar_target(target: TaskbarTarget) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(TASKBAR_TARGET_VALUE);
        let val: u32 = match target {
            TaskbarTarget::Primary => 0,
            TaskbarTarget::Secondary => 1,
            TaskbarTarget::All => 2,
        };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn parse_accent_palette(bytes: &[u8], is_light: bool) -> Option<(f32, f32, f32)> {
    // Windows 11 AccentPalette is 8 RGBA entries (32 bytes).
    // Entry 1 (bytes 4..7) = SystemAccentColorLight2 (best for Dark Mode).
    // Entry 4 (bytes 16..19) = SystemAccentColorDark1 (best for Light Mode).
    let idx = if is_light { 4 } else { 1 };
    let off = idx * 4;
    if bytes.len() < off + 3 {
        return None;
    }
    let r = bytes[off] as f32 / 255.0;
    let g = bytes[off + 1] as f32 / 255.0;
    let b = bytes[off + 2] as f32 / 255.0;
    Some((r, g, b))
}

#[allow(dead_code)]
fn parse_dwm_accent_dword(val: u32, is_light: bool) -> (f32, f32, f32) {
    // DWM AccentColor is ABGR
    let mut r = (val & 0xFF) as f32 / 255.0;
    let mut g = ((val >> 8) & 0xFF) as f32 / 255.0;
    let mut b = ((val >> 16) & 0xFF) as f32 / 255.0;
    if !is_light {
        let max_c = r.max(g).max(b);
        if max_c < 0.72 {
            let lift = (0.85 - max_c).clamp(0.0, 0.35);
            r = (r + lift).min(1.0);
            g = (g + lift).min(1.0);
            b = (b + lift).min(1.0);
        }
    }
    (r, g, b)
}

#[allow(dead_code)]
pub fn get_windows_accent_color(is_light: bool) -> (f32, f32, f32) {
    let fallback = if is_light {
        (0.0, 0.373, 0.722) // #005FB8
    } else {
        (0.376, 0.804, 1.0) // #60CDFF
    };
    unsafe {
        // 1. Primary: Explorer\Accent\AccentPalette (REG_BINARY, 32 bytes)
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(ACCENT_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_ok()
        {
            let name = to_wide_null(ACCENT_PALETTE_VALUE);
            let mut buf = [0u8; 32];
            let mut size = buf.len() as u32;
            let mut kind = REG_VALUE_TYPE::default();
            let ok = RegQueryValueExW(
                hkey,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if ok && size >= 20 {
                if let Some(rgb) = parse_accent_palette(&buf[..size as usize], is_light) {
                    return rgb;
                }
            }
        }

        // 2. Fallback: DWM\AccentColor (REG_DWORD, ABGR)
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(DWM_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_ok()
        {
            let name = to_wide_null(DWM_ACCENT_VALUE);
            let mut val: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut kind = REG_VALUE_TYPE::default();
            let ok = RegQueryValueExW(
                hkey,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(&mut val as *mut u32 as *mut u8),
                Some(&mut size),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if ok && kind == REG_DWORD && val != 0 {
                return parse_dwm_accent_dword(val, is_light);
            }
        }
    }
    fallback
}

pub fn is_system_light_theme() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(PERSONALIZE_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return false;
        }
        let name = to_wide_null(SYSTEM_LIGHT_THEME_VALUE);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        ok && kind == REG_DWORD && val != 0
    }
}

pub fn get_show_lyrics() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return true;
        }

        let name = to_wide_null(SHOW_LYRICS_VALUE);
        let mut val: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD {
            val != 0
        } else {
            true
        }
    }
}

pub fn set_show_lyrics(enabled: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }

        let name = to_wide_null(SHOW_LYRICS_VALUE);
        let val: u32 = if enabled { 1 } else { 0 };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn toggle_show_lyrics() -> bool {
    let next = !get_show_lyrics();
    set_show_lyrics(next);
    next
}

pub fn get_show_controls() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return true;
        }

        let name = to_wide_null(SHOW_CONTROLS_VALUE);
        let mut val: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && kind == REG_DWORD {
            val != 0
        } else {
            true
        }
    }
}

pub fn set_show_controls(enabled: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }

        let name = to_wide_null(SHOW_CONTROLS_VALUE);
        let val: u32 = if enabled { 1 } else { 0 };
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

/// Default custom accent color: Windows blue RGB(0, 120, 215) -> COLORREF 0x00BBGGRR.
pub const DEFAULT_CUSTOM_ACCENT_COLORREF: u32 = 0x00D7_7800;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum AccentSource {
    #[default]
    Cover,
    Windows,
    Custom,
}

impl AccentSource {
    pub fn as_str(self) -> &'static str {
        match self {
            AccentSource::Cover => "cover",
            AccentSource::Windows => "windows",
            AccentSource::Custom => "custom",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "cover" => Some(AccentSource::Cover),
            "windows" => Some(AccentSource::Windows),
            "custom" => Some(AccentSource::Custom),
            _ => None,
        }
    }

    pub fn from_u32(val: u32) -> Self {
        match val {
            1 => AccentSource::Windows,
            2 => AccentSource::Custom,
            _ => AccentSource::Cover,
        }
    }

    pub fn to_u32(self) -> u32 {
        match self {
            AccentSource::Cover => 0,
            AccentSource::Windows => 1,
            AccentSource::Custom => 2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AppearanceSettings {
    pub show_cover: bool,
    pub background_opacity: u32,
    pub accent_source: AccentSource,
    pub custom_accent_color: u32,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            show_cover: true,
            background_opacity: 0,
            accent_source: AccentSource::Cover,
            custom_accent_color: DEFAULT_CUSTOM_ACCENT_COLORREF,
        }
    }
}

/// Parses strict `#RRGGBB` into a Win32 COLORREF (`0x00BBGGRR`).
pub fn parse_hex_color_to_colorref(hex: &str) -> Option<u32> {
    let s = hex.trim();
    if s.len() != 7 || !s.starts_with('#') {
        return None;
    }
    let digits = &s[1..];
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u32::from_str_radix(&digits[0..2], 16).ok()?;
    let g = u32::from_str_radix(&digits[2..4], 16).ok()?;
    let b = u32::from_str_radix(&digits[4..6], 16).ok()?;
    Some((b << 16) | (g << 8) | r)
}

/// Formats a Win32 COLORREF (`0x00BBGGRR`) as uppercase `#RRGGBB`.
pub fn colorref_to_hex(colorref: u32) -> String {
    let r = colorref & 0xFF;
    let g = (colorref >> 8) & 0xFF;
    let b = (colorref >> 16) & 0xFF;
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Converts a Win32 COLORREF (`0x00BBGGRR`) to normalized sRGB float RGB.
pub fn colorref_to_srgb_f32(colorref: u32) -> (f32, f32, f32) {
    let r = (colorref & 0xFF) as f32 / 255.0;
    let g = ((colorref >> 8) & 0xFF) as f32 / 255.0;
    let b = ((colorref >> 16) & 0xFF) as f32 / 255.0;
    (r, g, b)
}

fn read_dword(value_name: &str) -> Option<u32> {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return None;
        }
        let name = to_wide_null(value_name);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok && kind == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }
}

fn write_dword(value_name: &str, val: u32) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(value_name);
        let bytes = val.to_le_bytes();
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn get_show_cover() -> bool {
    read_dword(SHOW_COVER_VALUE).map(|v| v != 0).unwrap_or(true)
}

pub fn set_show_cover(enabled: bool) {
    write_dword(SHOW_COVER_VALUE, if enabled { 1 } else { 0 });
}

pub fn get_background_opacity() -> u32 {
    read_dword(BACKGROUND_OPACITY_VALUE).map(|v| v.min(100)).unwrap_or(0)
}

pub fn set_background_opacity(opacity: u32) {
    write_dword(BACKGROUND_OPACITY_VALUE, opacity.min(100));
}

pub fn get_accent_source() -> AccentSource {
    read_dword(ACCENT_SOURCE_VALUE)
        .map(AccentSource::from_u32)
        .unwrap_or_default()
}

pub fn set_accent_source(source: AccentSource) {
    write_dword(ACCENT_SOURCE_VALUE, source.to_u32());
}

pub fn get_custom_accent_color() -> u32 {
    read_dword(CUSTOM_ACCENT_COLOR_VALUE)
        .map(|v| v & 0x00FF_FFFF)
        .unwrap_or(DEFAULT_CUSTOM_ACCENT_COLORREF)
}

pub fn set_custom_accent_color(colorref: u32) {
    write_dword(CUSTOM_ACCENT_COLOR_VALUE, colorref & 0x00FF_FFFF);
}

pub fn get_appearance_settings() -> AppearanceSettings {
    AppearanceSettings {
        show_cover: get_show_cover(),
        background_opacity: get_background_opacity(),
        accent_source: get_accent_source(),
        custom_accent_color: get_custom_accent_color(),
    }
}

/// Deletes all values under `HKCU\Software\Nuggetly` except `LastUpdateCheck`.
/// Does not delete the key itself and never touches the Windows startup entry.
pub fn reset_all_settings() {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ | KEY_SET_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return;
        }

        let mut names: Vec<Vec<u16>> = Vec::new();
        let mut index: u32 = 0;
        loop {
            let mut buf = vec![0u16; 256];
            let mut len = buf.len() as u32;
            let status = RegEnumValueW(
                hkey,
                index,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                None,
                None,
                None,
            );
            if status.is_err() {
                // Handle rare value names longer than 255 UTF-16 code units.
                if status == windows::Win32::Foundation::ERROR_MORE_DATA {
                    buf.resize(len as usize + 16, 0);
                    let mut retry_len = buf.len() as u32;
                    if RegEnumValueW(
                        hkey,
                        index,
                        windows::core::PWSTR(buf.as_mut_ptr()),
                        &mut retry_len,
                        None,
                        None,
                        None,
                        None,
                    )
                    .is_err()
                    {
                        break;
                    }
                    len = retry_len;
                } else {
                    break;
                }
            }
            let name_str = String::from_utf16_lossy(&buf[..len as usize]);
            if !name_str.eq_ignore_ascii_case(LAST_UPDATE_CHECK_VALUE) {
                let mut wide = buf[..len as usize].to_vec();
                wide.push(0);
                names.push(wide);
            }
            index += 1;
        }

        for name in names {
            let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
        }
        let _ = RegCloseKey(hkey);
    }
}

pub fn toggle_show_controls() -> bool {
    let next = !get_show_controls();
    set_show_controls(next);
    next
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return false;
        }

        let name = to_wide_null(RUN_VALUE);
        let mut size: u32 = 0;
        let ok = RegQueryValueExW(hkey, PCWSTR(name.as_ptr()), None, None, None, Some(&mut size))
            .is_ok();
        let _ = RegCloseKey(hkey);
        ok && size > 2
    }
}

pub fn set_startup_enabled(enabled: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(RUN_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }

        let name = to_wide_null(RUN_VALUE);
        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\" --background", exe.to_string_lossy());
                let wide = to_wide_null(&cmd);
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * std::mem::size_of::<u16>(),
                );
                let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
        }

        let _ = RegCloseKey(hkey);
    }
}

pub fn set_startup_path(exe_path: &std::path::Path) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(RUN_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(RUN_VALUE);
        let cmd = format!("\"{}\" --background", exe_path.to_string_lossy());
        let wide = to_wide_null(&cmd);
        let bytes = std::slice::from_raw_parts(
            wide.as_ptr() as *const u8,
            wide.len() * std::mem::size_of::<u16>(),
        );
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
    }
}

pub fn toggle_startup() -> bool {
    let next = !is_startup_enabled();
    set_startup_enabled(next);
    is_startup_enabled()
}

pub fn get_last_update_check() -> Option<u64> {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err()
        {
            return None;
        }
        let name = to_wide_null(LAST_UPDATE_CHECK_VALUE);
        let mut size: u32 = 0;
        let mut kind = REG_VALUE_TYPE::default();
        let probe = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        );
        if probe.is_err() || kind != REG_SZ || size <= 2 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok {
            return None;
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        String::from_utf16_lossy(&u16s).trim().parse::<u64>().ok()
    }
}

pub fn set_last_update_check(unix_secs: u64) {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(SETTINGS_KEY);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        let name = to_wide_null(LAST_UPDATE_CHECK_VALUE);
        let val = unix_secs.to_string();
        let wide = to_wide_null(&val);
        let bytes = std::slice::from_raw_parts(
            wide.as_ptr() as *const u8,
            wide.len() * std::mem::size_of::<u16>(),
        );
        let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aumid_normalization() {
        assert_eq!(aumid_to_token("Spotify.exe"), "spotify");
        assert_eq!(aumid_to_token("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "spotify");
        assert_eq!(aumid_to_token("Chrome"), "chrome");
        assert_eq!(aumid_to_token("MSEdge"), "msedge");
        assert_eq!(aumid_to_token("C:\\Apps\\CustomPlayer.exe"), "customplayer");
    }

    #[test]
    fn filter_matching() {
        let only_spotify = vec!["spotify".to_string()];
        assert!(matches_filter("Spotify.exe", true, FilterMode::Whitelist, &only_spotify));
        assert!(!matches_filter("Chrome", true, FilterMode::Whitelist, &only_spotify));
        assert!(!matches_filter("Spotify.exe", true, FilterMode::Whitelist, &[]));
        // When filtering is disabled, every app is allowed regardless of mode/list.
        assert!(matches_filter("Chrome", false, FilterMode::Whitelist, &only_spotify));
        assert!(matches_filter("Chrome", false, FilterMode::Blacklist, &["chrome".to_string()]));

        let block_chrome = vec!["chrome".to_string()];
        assert!(matches_filter("Spotify.exe", true, FilterMode::Blacklist, &block_chrome));
        assert!(!matches_filter("Chrome", true, FilterMode::Blacklist, &block_chrome));
        assert!(matches_filter("Chrome", true, FilterMode::Blacklist, &[]));
    }

    #[test]
    fn app_display_and_normalization() {
        assert_eq!(display_app_name("spotify"), "Spotify");
        assert_eq!(display_app_name("chrome"), "Google Chrome");
        assert_eq!(display_app_name("msedge"), "Microsoft Edge");
        assert_eq!(display_app_name("tidal"), "Tidal");

        let active = vec!["spotify".to_string(), "chrome".to_string()];
        assert_eq!(normalize_manual_app("Spotify.exe", &active), "spotify");
        assert_eq!(normalize_manual_app("  CHROME.EXE ", &active), "chrome");
        assert_eq!(normalize_manual_app("Discord.exe", &active), "discord");
        assert_eq!(normalize_manual_app("   ", &active), "");
    }

    #[test]
    fn accent_palette_parsing() {
        let mut palette = [0u8; 32];
        // Entry 1 (dark mode): (96, 205, 255)
        palette[4] = 96;
        palette[5] = 205;
        palette[6] = 255;
        // Entry 4 (light mode): (0, 95, 184)
        palette[16] = 0;
        palette[17] = 95;
        palette[18] = 184;

        let dark = parse_accent_palette(&palette, false).unwrap();
        assert!((dark.0 - 96.0 / 255.0).abs() < 1e-4);
        assert!((dark.1 - 205.0 / 255.0).abs() < 1e-4);
        assert!((dark.2 - 1.0).abs() < 1e-4);

        let light = parse_accent_palette(&palette, true).unwrap();
        assert!(light.0.abs() < 1e-4);
        assert!((light.1 - 95.0 / 255.0).abs() < 1e-4);
        assert!((light.2 - 184.0 / 255.0).abs() < 1e-4);

        assert!(parse_accent_palette(&[0u8; 10], true).is_none());
    }

    #[test]
    fn hex_color_and_colorref_roundtrip() {
        assert_eq!(DEFAULT_CUSTOM_ACCENT_COLORREF, 0x00D7_7800);
        assert_eq!(colorref_to_hex(DEFAULT_CUSTOM_ACCENT_COLORREF), "#0078D7");
        assert_eq!(parse_hex_color_to_colorref("#0078D7"), Some(0x00D7_7800));
        assert_eq!(parse_hex_color_to_colorref("#0078d7"), Some(0x00D7_7800));
        assert_eq!(parse_hex_color_to_colorref("  #14B8A6  "), Some(0x00A6_B814));
        assert_eq!(colorref_to_hex(0x00A6_B814), "#14B8A6");

        let (r, g, b) = colorref_to_srgb_f32(DEFAULT_CUSTOM_ACCENT_COLORREF);
        assert!(r.abs() < 1e-6);
        assert!((g - 120.0 / 255.0).abs() < 1e-5);
        assert!((b - 215.0 / 255.0).abs() < 1e-5);

        assert_eq!(parse_hex_color_to_colorref("0078D7"), None);
        assert_eq!(parse_hex_color_to_colorref("#07D"), None);
        assert_eq!(parse_hex_color_to_colorref("#0078D7FF"), None);
        assert_eq!(parse_hex_color_to_colorref("#GGGGGG"), None);
        assert_eq!(parse_hex_color_to_colorref(""), None);
    }

    #[test]
    fn appearance_defaults_and_accent_source() {
        let def = AppearanceSettings::default();
        assert!(def.show_cover);
        assert_eq!(def.background_opacity, 0);
        assert_eq!(def.accent_source, AccentSource::Cover);
        assert_eq!(def.custom_accent_color, DEFAULT_CUSTOM_ACCENT_COLORREF);

        assert_eq!(AccentSource::from_u32(0), AccentSource::Cover);
        assert_eq!(AccentSource::from_u32(1), AccentSource::Windows);
        assert_eq!(AccentSource::from_u32(2), AccentSource::Custom);
        assert_eq!(AccentSource::from_u32(99), AccentSource::Cover);
        assert_eq!(AccentSource::from_str("cover"), Some(AccentSource::Cover));
        assert_eq!(AccentSource::from_str("windows"), Some(AccentSource::Windows));
        assert_eq!(AccentSource::from_str("custom"), Some(AccentSource::Custom));
        assert_eq!(AccentSource::from_str("invalid"), None);
    }
}
