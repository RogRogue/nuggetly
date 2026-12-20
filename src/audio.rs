use windows::core::Interface;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

/// Adjusts the WASAPI session volume of all active `spotify.exe` audio sessions
/// by `delta_percent` (e.g. `+5` or `-5`). Returns the resulting percentage (0..=100)
/// if at least one Spotify session was found.
pub fn adjust_spotify_volume(delta_percent: i32) -> Option<u32> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .ok()?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).ok()?;
        let sessions = manager.GetSessionEnumerator().ok()?;
        let count = sessions.GetCount().ok()?;

        let mut updated_pct: Option<u32> = None;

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

            if !id_str.contains("spotify.exe") {
                continue;
            }

            let Ok(vol): windows::core::Result<ISimpleAudioVolume> = ctrl.cast() else {
                continue;
            };
            let Ok(cur) = vol.GetMasterVolume() else {
                continue;
            };
            let next = (cur + delta_percent as f32 / 100.0).clamp(0.0, 1.0);
            if vol.SetMasterVolume(next, std::ptr::null()).is_ok() {
                if delta_percent > 0 {
                    let _ = vol.SetMute(false, std::ptr::null());
                }
                updated_pct = Some((next * 100.0).round() as u32);
            }
        }

        updated_pct
    }
}
