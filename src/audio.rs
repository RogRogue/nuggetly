use crate::app_catalog;
use windows::core::Interface;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
    IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

fn matches_audio_session(session_id_lower: &str, app_token: &str) -> bool {
    app_catalog::matches_audio_session(session_id_lower, app_token)
}

unsafe fn for_each_matching_session_on_device<F: FnMut(&ISimpleAudioVolume, bool)>(
    device: &IMMDevice,
    app_token: &str,
    f: &mut F,
) -> bool {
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

        let is_active = ctrl
            .GetState()
            .map(|state| state == AudioSessionStateActive)
            .unwrap_or(false);

        let Ok(vol): windows::core::Result<ISimpleAudioVolume> = ctrl.cast() else {
            continue;
        };
        found = true;
        f(&vol, is_active);
    }

    found
}

/// Enumerates WASAPI render sessions matching `app_token` (falling back to
/// `spotify.exe` when empty) across all active render endpoints so per-app
/// output routing (e.g. headphones, Sonar virtual sinks) works identically to
/// the default device. Invokes `f` with `(volume, is_active)` for each match.
unsafe fn for_each_matching_session<F: FnMut(&ISimpleAudioVolume, bool)>(
    app_token: &str,
    mut f: F,
) -> bool {
    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    else {
        log::debug!(target: "audio", "WASAPI device enumerator unavailable");
        return false;
    };

    let mut found = false;
    if let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
        if let Ok(count) = collection.GetCount() {
            for i in 0..count {
                if let Ok(device) = collection.Item(i) {
                    if for_each_matching_session_on_device(&device, app_token, &mut f) {
                        found = true;
                    }
                }
            }
            return found;
        }
    }

    if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
        found = for_each_matching_session_on_device(&device, app_token, &mut f);
    } else {
        log::debug!(target: "audio", "no default render audio endpoint");
    }

    found
}

/// Reads the WASAPI session volume and mute state of the active media app.
/// Prefers an actively playing session when the app has sessions on multiple
/// endpoints. Returns `(percentage 0..=100, muted)` if a matching session was found.
pub fn get_app_volume(app_token: &str) -> Option<(u32, bool)> {
    let mut active_result: Option<(u32, bool)> = None;
    let mut fallback_result: Option<(u32, bool)> = None;
    unsafe {
        for_each_matching_session(app_token, |vol, is_active| {
            if active_result.is_some() {
                return;
            }
            if !is_active && fallback_result.is_some() {
                return;
            }
            let Ok(cur) = vol.GetMasterVolume() else {
                return;
            };
            let Ok(muted) = vol.GetMute() else {
                return;
            };
            let reading = (
                (cur.clamp(0.0, 1.0) * 100.0).round() as u32,
                muted.as_bool(),
            );
            if is_active {
                active_result = Some(reading);
            } else {
                fallback_result = Some(reading);
            }
        });
    }
    active_result.or(fallback_result)
}

/// Sets the WASAPI session mute state of the active media app.
/// Returns `true` if at least one matching session was updated.
pub fn set_app_muted(app_token: &str, muted: bool) -> bool {
    let mut updated = false;
    unsafe {
        for_each_matching_session(app_token, |vol, _is_active| {
            if vol.SetMute(muted, std::ptr::null()).is_ok() {
                updated = true;
            }
        });
    }
    updated
}

/// Sets the WASAPI session volume of the active media app to an exact percentage (0..=100).
/// Automatically unmutes when setting a non-zero volume.
/// Returns the resulting percentage if at least one matching session was updated.
pub fn set_app_volume(app_token: &str, percent: u32) -> Option<u32> {
    let clamped = percent.min(100);
    let level = clamped as f32 / 100.0;
    let mut updated = false;
    unsafe {
        for_each_matching_session(app_token, |vol, _is_active| {
            if vol.SetMasterVolume(level, std::ptr::null()).is_ok() {
                if clamped > 0 {
                    if let Err(err) = vol.SetMute(false, std::ptr::null()) {
                        log::debug!(target: "audio", "unmute after volume set failed: {err}");
                    }
                }
                updated = true;
            }
        });
    }
    updated.then_some(clamped)
}

/// Adjusts the WASAPI session volume of the active media app (matched by `app_token`,
/// falling back to `spotify.exe` when empty) by `delta_percent` (e.g. `+5` or `-5`).
/// Returns the resulting percentage (0..=100) if at least one matching session was found.
pub fn adjust_app_volume(app_token: &str, delta_percent: i32) -> Option<u32> {
    let mut active_pct: Option<u32> = None;
    let mut fallback_pct: Option<u32> = None;
    unsafe {
        for_each_matching_session(app_token, |vol, is_active| {
            let Ok(cur) = vol.GetMasterVolume() else {
                return;
            };
            let next = (cur + delta_percent as f32 / 100.0).clamp(0.0, 1.0);
            if vol.SetMasterVolume(next, std::ptr::null()).is_ok() {
                if delta_percent > 0 {
                    if let Err(err) = vol.SetMute(false, std::ptr::null()) {
                        log::debug!(target: "audio", "unmute after volume raise failed: {err}");
                    }
                }
                let pct = (next * 100.0).round() as u32;
                if is_active {
                    active_pct = Some(pct);
                } else {
                    fallback_pct = Some(pct);
                }
            }
        });
    }
    active_pct.or(fallback_pct)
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
