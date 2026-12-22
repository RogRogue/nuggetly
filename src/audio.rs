use windows::core::Interface;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

fn matches_audio_session(session_id_lower: &str, app_token: &str) -> bool {
    let tok = app_token.trim().to_ascii_lowercase();
    if tok.is_empty() {
        return session_id_lower.contains("spotify.exe");
    }
    match tok.as_str() {
        "spotify" => session_id_lower.contains("spotify.exe"),
        "chrome" => session_id_lower.contains("chrome.exe"),
        "msedge" => session_id_lower.contains("msedge.exe"),
        "firefox" => session_id_lower.contains("firefox.exe"),
        "brave" => session_id_lower.contains("brave.exe"),
        "opera" => session_id_lower.contains("opera.exe"),
        "vlc" => session_id_lower.contains("vlc.exe"),
        "applemusic" => {
            session_id_lower.contains("applemusic.exe")
                || session_id_lower.contains("appleinc.applemusic")
        }
        other => {
            session_id_lower.contains(&format!("{other}.exe")) || session_id_lower.contains(other)
        }
    }
}

/// Enumerates WASAPI render sessions matching `app_token` (falling back to
/// `spotify.exe` when empty) and invokes `f` for each matching session volume.
/// Returns `true` if at least one matching session was found.
unsafe fn for_each_matching_session<F: FnMut(&ISimpleAudioVolume)>(app_token: &str, mut f: F) -> bool {
    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    else {
        return false;
    };
    let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) else {
        return false;
    };
    let Ok(manager): windows::core::Result<IAudioSessionManager2> =
        device.Activate(CLSCTX_ALL, None)
    else {
        return false;
    };
    let Ok(sessions) = manager.GetSessionEnumerator() else {
        return false;
    };
    let Ok(count) = sessions.GetCount() else {
        return false;
    };

    let mut found = false;

    for i in 0..count {
        let Ok(ctrl) = sessions.GetSession(i) else {
            continue;
        };
        let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else {
            continue;
        };
        let Ok(id_pwstr) = ctrl2.GetSessionIdentifier() else {
            continue;
        };
        let id_str = id_pwstr.to_string().unwrap_or_default().to_lowercase();
        CoTaskMemFree(Some(id_pwstr.0 as *const _));

        if !matches_audio_session(&id_str, app_token) {
            continue;
        }

        let Ok(vol): windows::core::Result<ISimpleAudioVolume> = ctrl.cast() else {
            continue;
        };
        found = true;
        f(&vol);
    }

    found
}

/// Reads the WASAPI session volume and mute state of the active media app.
/// Returns `(percentage 0..=100, muted)` if a matching session was found.
pub fn get_app_volume(app_token: &str) -> Option<(u32, bool)> {
    let mut result: Option<(u32, bool)> = None;
    unsafe {
        for_each_matching_session(app_token, |vol| {
            if result.is_some() {
                return;
            }
            let Ok(cur) = vol.GetMasterVolume() else {
                return;
            };
            let Ok(muted) = vol.GetMute() else {
                return;
            };
            result = Some((
                (cur.clamp(0.0, 1.0) * 100.0).round() as u32,
                muted.as_bool(),
            ));
        });
    }
    result
}

/// Sets the WASAPI session volume of the active media app to `pct` (0..=100).
/// Returns `true` if at least one matching session was updated.
#[allow(dead_code)]
pub fn set_app_volume(app_token: &str, pct: u32) -> bool {
    let volume = (pct.min(100) as f32) / 100.0;
    let mut updated = false;
    unsafe {
        for_each_matching_session(app_token, |vol| {
            if vol.SetMasterVolume(volume, std::ptr::null()).is_ok() {
                updated = true;
            }
        });
    }
    updated
}

/// Sets the WASAPI session mute state of the active media app.
/// Returns `true` if at least one matching session was updated.
pub fn set_app_muted(app_token: &str, muted: bool) -> bool {
    let mut updated = false;
    unsafe {
        for_each_matching_session(app_token, |vol| {
            if vol.SetMute(muted, std::ptr::null()).is_ok() {
                updated = true;
            }
        });
    }
    updated
}

/// Adjusts the WASAPI session volume of the active media app (matched by `app_token`,
/// falling back to `spotify.exe` when empty) by `delta_percent` (e.g. `+5` or `-5`).
/// Returns the resulting percentage (0..=100) if at least one matching session was found.
pub fn adjust_app_volume(app_token: &str, delta_percent: i32) -> Option<u32> {
    let mut updated_pct: Option<u32> = None;
    unsafe {
        for_each_matching_session(app_token, |vol| {
            let Ok(cur) = vol.GetMasterVolume() else {
                return;
            };
            let next = (cur + delta_percent as f32 / 100.0).clamp(0.0, 1.0);
            if vol.SetMasterVolume(next, std::ptr::null()).is_ok() {
                if delta_percent > 0 {
                    let _ = vol.SetMute(false, std::ptr::null());
                }
                updated_pct = Some((next * 100.0).round() as u32);
            }
        });
    }
    updated_pct
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_expected_audio_sessions() {
        assert!(matches_audio_session(
            r"{0.0.0.00000000}\device\harddiskvolume3\users\u\appdata\roaming\spotify\spotify.exe%b",
            "spotify"
        ));
        assert!(matches_audio_session(
            r"{0.0.0.00000000}\program files\google\chrome\application\chrome.exe%b",
            "chrome"
        ));
        assert!(matches_audio_session(
            r"{0.0.0.00000000}\program files\windowsapps\appleinc.applemusicwin_1.0\applemusic.exe%b",
            "applemusic"
        ));
        assert!(!matches_audio_session(
            r"{0.0.0.00000000}\program files\google\chrome\application\chrome.exe%b",
            "spotify"
        ));
    }
}
