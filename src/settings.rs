use crate::state::to_wide_null;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};

const SETTINGS_KEY: &str = "Software\\SpotifyTaskbarWidget";
const SHOW_LYRICS_VALUE: &str = "ShowLyrics";
const POSITION_VALUE: &str = "Position";
const PERSONALIZE_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const SYSTEM_LIGHT_THEME_VALUE: &str = "SystemUsesLightTheme";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "SpotifyTaskbarWidget";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
                let cmd = format!("\"{}\"", exe.to_string_lossy());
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

pub fn toggle_startup() -> bool {
    let next = !is_startup_enabled();
    set_startup_enabled(next);
    is_startup_enabled()
}
