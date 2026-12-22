use crate::settings;
use crate::state::{to_wide_null, AppEvent, WM_APP_UPDATE_CHANGED};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const GITHUB_API_HOST: &str = "api.github.com";
const GITHUB_LATEST_RELEASE_PATH: &str = "/repos/RogRogue/nuggety/releases/latest";
pub const UPDATE_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const MIN_BINARY_SIZE: u64 = 100_000;
const MAX_BINARY_SIZE: u64 = 100 * 1024 * 1024;
const MAX_JSON_SIZE: usize = 2 * 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

/// Returns true when the pending restart executable is a Velopack Setup installer
/// rather than the updated `nuggety.exe` itself.
pub fn is_setup_installer(exe_path: &Path) -> bool {
    exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|name| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with("-setup.exe") || lower.ends_with("-update.exe")
        })
        .unwrap_or(false)
}

/// Returns true when the pending restart executable is Velopack's `Update.exe`
/// (which natively applies `.nupkg` updates with `--waitPid` and relaunches the app).
pub fn is_velopack_updater(exe_path: &Path) -> bool {
    exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|name| name.eq_ignore_ascii_case("update.exe"))
        .unwrap_or(false)
}

/// Resolves the installed `nuggety.exe` path to relaunch after Setup completes.
pub fn resolve_relaunch_exe() -> Option<PathBuf> {
    if let Ok(curr) = std::env::current_exe() {
        return Some(curr);
    }
    std::env::var_os("LOCALAPPDATA").map(|la| {
        PathBuf::from(la)
            .join("Nuggety")
            .join("current")
            .join("nuggety.exe")
    })
}

/// Builds the raw `cmd.exe` argument string that waits briefly for the old process to exit,
/// runs Setup silently to completion, cleans up the temp installer, and relaunches Nuggety.
pub fn build_setup_relaunch_raw_arg(
    setup_exe: &Path,
    args: &[String],
    relaunch_exe: &Path,
) -> String {
    let args_str = args.join(" ");
    let setup = setup_exe.display();
    let relaunch = relaunch_exe.display();
    if args_str.is_empty() {
        format!(
            "/C \"ping -n 2 127.0.0.1 >nul & \"{setup}\" & del /f /q \"{setup}\" >nul 2>&1 & start \"\" \"{relaunch}\" --after-update\""
        )
    } else {
        format!(
            "/C \"ping -n 2 127.0.0.1 >nul & \"{setup}\" {args_str} & del /f /q \"{setup}\" >nul 2>&1 & start \"\" \"{relaunch}\" --after-update\""
        )
    }
}

/// Executes the post-update restart after the UI thread has dropped the tray icon,
/// settings window, and single-instance mutex.
pub fn launch_restart_command(exe_path: &Path, args: &[String]) {
    if is_velopack_updater(exe_path) {
        let mut cmd = std::process::Command::new(exe_path);
        cmd.args(args)
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        let _ = cmd.spawn();
        return;
    }
    if is_setup_installer(exe_path) {
        if let Some(relaunch_exe) = resolve_relaunch_exe() {
            let raw = build_setup_relaunch_raw_arg(exe_path, args, &relaunch_exe);
            let mut cmd = std::process::Command::new("cmd.exe");
            cmd.raw_arg(raw)
                .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
            if cmd.spawn().is_ok() {
                return;
            }
        }
    }
    let _ = std::process::Command::new(exe_path).args(args).spawn();
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub download_url: String,
    pub asset_size: u64,
    pub html_url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateErrorKind {
    Network,
    HttpStatus(u32),
    InvalidResponse,
    AssetNotFound,
    UntrustedUrl,
    InvalidBinary,
    IoFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading { version: String, percent: u8 },
    Installing { version: String },
    Error(UpdateErrorKind),
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn should_auto_check(last_check_unix: Option<u64>, now_unix: u64) -> bool {
    match last_check_unix {
        None => true,
        Some(last) => {
            now_unix >= last && now_unix.saturating_sub(last) >= UPDATE_CHECK_INTERVAL_SECS
        }
    }
}

pub fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let trimmed = s.trim();
    let no_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = no_v.split(['-', '+']).next().unwrap_or(no_v).trim();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = match parts.next() {
        Some(p) => p.parse::<u64>().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

pub fn split_https_url(url: &str) -> Option<(String, u16, String)> {
    let rest = url.trim().strip_prefix("https://")?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.rfind(':') {
        Some(idx) => {
            let h = &authority[..idx];
            let p_str = &authority[idx + 1..];
            let p = p_str.parse::<u16>().ok()?;
            (h, p)
        }
        None => (authority, 443u16),
    };
    if host.is_empty() {
        return None;
    }
    Some((host.to_string(), port, path.to_string()))
}

pub fn is_trusted_download_host(host: &str) -> bool {
    matches!(
        host.trim().to_ascii_lowercase().as_str(),
        "github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "github-releases.githubusercontent.com"
    )
}

pub fn validate_downloaded_artifact(
    header: &[u8],
    total_len: u64,
    expected_size: u64,
    is_zip: bool,
) -> Result<(), UpdateErrorKind> {
    let magic = if is_zip { b"PK" } else { b"MZ" };
    if !header.starts_with(magic) {
        return Err(UpdateErrorKind::InvalidBinary);
    }
    if !(MIN_BINARY_SIZE..=MAX_BINARY_SIZE).contains(&total_len) {
        return Err(UpdateErrorKind::InvalidBinary);
    }
    if expected_size > 0 && total_len != expected_size {
        return Err(UpdateErrorKind::InvalidBinary);
    }
    Ok(())
}

#[cfg(test)]
pub fn validate_downloaded_binary(
    header: &[u8],
    total_len: u64,
    expected_size: u64,
) -> Result<(), UpdateErrorKind> {
    validate_downloaded_artifact(header, total_len, expected_size, false)
}

pub fn format_last_checked(last_unix: u64, now_unix: u64, is_tr: bool) -> String {
    let diff = now_unix.saturating_sub(last_unix);
    if diff < 60 {
        return if is_tr {
            "az önce".to_string()
        } else {
            "just now".to_string()
        };
    }
    if diff < 3600 {
        let m = diff / 60;
        return if is_tr {
            format!("{m} dk önce")
        } else {
            format!("{m}m ago")
        };
    }
    if diff < 86_400 {
        let h = diff / 3600;
        return if is_tr {
            format!("{h} sa önce")
        } else {
            format!("{h}h ago")
        };
    }
    let d = diff / 86_400;
    if is_tr {
        format!("{d} gün önce")
    } else {
        format!("{d}d ago")
    }
}

fn old_exe_path(exe_path: &Path) -> PathBuf {
    let mut name = exe_path.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

fn temp_exe_path(exe_path: &Path) -> PathBuf {
    let mut name = exe_path.as_os_str().to_os_string();
    name.push(".update.tmp");
    PathBuf::from(name)
}

fn cleanup_one_old_file(path: &Path, attempts: usize) {
    if !path.exists() {
        return;
    }
    for i in 0..attempts {
        if fs::remove_file(path).is_ok() || !path.exists() {
            break;
        }
        if i + 1 < attempts {
            thread::sleep(Duration::from_millis(100));
        }
    }
}

pub fn cleanup_old_binary(after_update: bool) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let attempts = if after_update { 15 } else { 1 };
    cleanup_one_old_file(&old_exe_path(&exe), attempts);
    if let Some(dir) = exe.parent() {
        let settings_old = old_exe_path(&dir.join("nuggety-settings.exe"));
        cleanup_one_old_file(&settings_old, attempts);
    }
}

fn winhttp_get_github_json(host: &str, path: &str) -> Result<String, UpdateErrorKind> {
    unsafe {
        let ua = to_wide_null(concat!("Nuggety/", env!("CARGO_PKG_VERSION")));
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return Err(UpdateErrorKind::Network);
        }
        let _ = WinHttpSetTimeouts(h_session, 10_000, 10_000, 15_000, 20_000);

        let host_w = to_wide_null(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), 443, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return Err(UpdateErrorKind::Network);
        }

        let verb_w = to_wide_null("GET");
        let path_w = to_wide_null(path);
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return Err(UpdateErrorKind::Network);
        }

        let hdrs_w = to_wide_null(
            "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n",
        );
        let _ = WinHttpAddRequestHeaders(
            h_request,
            &hdrs_w[..hdrs_w.len() - 1],
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        );

        let ok = WinHttpSendRequest(h_request, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok();

        let result = if !ok {
            Err(UpdateErrorKind::Network)
        } else {
            let mut status_code: u32 = 0;
            let mut status_size = std::mem::size_of::<u32>() as u32;
            let status_ok = WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status_code as *mut u32 as *mut _),
                &mut status_size,
                std::ptr::null_mut(),
            )
            .is_ok();

            if !status_ok {
                Err(UpdateErrorKind::Network)
            } else if status_code != 200 {
                Err(UpdateErrorKind::HttpStatus(status_code))
            } else {
                let mut bytes = Vec::with_capacity(4096);
                let mut read_err = false;
                loop {
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() {
                        read_err = true;
                        break;
                    }
                    if avail == 0 {
                        break;
                    }
                    if bytes.len().saturating_add(avail as usize) > MAX_JSON_SIZE {
                        read_err = true;
                        break;
                    }
                    let start = bytes.len();
                    bytes.resize(start + avail as usize, 0);
                    let mut read: u32 = 0;
                    if WinHttpReadData(
                        h_request,
                        bytes[start..].as_mut_ptr() as *mut _,
                        avail,
                        &mut read,
                    )
                    .is_err()
                    {
                        read_err = true;
                        break;
                    }
                    bytes.truncate(start + read as usize);
                    if read == 0 {
                        break;
                    }
                }
                if read_err {
                    Err(UpdateErrorKind::Network)
                } else {
                    String::from_utf8(bytes).map_err(|_| UpdateErrorKind::InvalidResponse)
                }
            }
        };

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);
        result
    }
}

fn fetch_latest_release() -> (UpdateStatus, Option<u64>) {
    let body = match winhttp_get_github_json(GITHUB_API_HOST, GITHUB_LATEST_RELEASE_PATH) {
        Ok(b) => b,
        Err(e) => return (UpdateStatus::Error(e), None),
    };
    let release: GithubRelease = match serde_json::from_str(&body) {
        Ok(r) => r,
        Err(_) => return (UpdateStatus::Error(UpdateErrorKind::InvalidResponse), None),
    };

    let checked_at = now_unix_secs();
    settings::set_last_update_check(checked_at);

    if release.draft || release.prerelease {
        return (UpdateStatus::UpToDate, Some(checked_at));
    }

    let current = env!("CARGO_PKG_VERSION");
    if !is_newer_version(&release.tag_name, current) {
        return (UpdateStatus::UpToDate, Some(checked_at));
    }

    let is_velo = is_velopack_installed();
    let is_portable = is_velopack_portable() || has_sidecar_settings();
    let asset = if is_velo {
        release
            .assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with("-full.nupkg"))
            .or_else(|| {
                release
                    .assets
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("Nuggety-win-Setup.exe"))
            })
            .or_else(|| {
                release
                    .assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
            })
            .or_else(|| {
                release
                    .assets
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("nuggety.exe"))
            })
    } else if is_portable {
        release
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("Nuggety-win-Portable.zip"))
            .or_else(|| {
                release
                    .assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with("-portable.zip"))
            })
            .or_else(|| {
                release
                    .assets
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("nuggety.exe"))
            })
    } else {
        release
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("nuggety.exe"))
            .or_else(|| {
                release
                    .assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
            })
    };

    let Some(asset) = asset else {
        return (
            UpdateStatus::Error(UpdateErrorKind::AssetNotFound),
            Some(checked_at),
        );
    };

    let Some((host, _, _)) = split_https_url(&asset.browser_download_url) else {
        return (
            UpdateStatus::Error(UpdateErrorKind::UntrustedUrl),
            Some(checked_at),
        );
    };
    if !is_trusted_download_host(&host) {
        return (
            UpdateStatus::Error(UpdateErrorKind::UntrustedUrl),
            Some(checked_at),
        );
    }

    let clean_ver = release
        .tag_name
        .trim()
        .strip_prefix('v')
        .or_else(|| release.tag_name.trim().strip_prefix('V'))
        .unwrap_or(release.tag_name.trim())
        .to_string();

    (
        UpdateStatus::Available(UpdateInfo {
            version: clean_ver,
            tag_name: release.tag_name,
            download_url: asset.browser_download_url.clone(),
            asset_size: asset.size,
            html_url: release.html_url,
        }),
        Some(checked_at),
    )
}

fn winhttp_download_to_file<F>(
    url: &str,
    dest_path: &Path,
    expected_size: u64,
    mut on_progress: F,
) -> Result<(), UpdateErrorKind>
where
    F: FnMut(u8),
{
    let (host, port, path) = split_https_url(url).ok_or(UpdateErrorKind::UntrustedUrl)?;
    if !is_trusted_download_host(&host) {
        return Err(UpdateErrorKind::UntrustedUrl);
    }

    unsafe {
        let ua = to_wide_null(concat!("Nuggety/", env!("CARGO_PKG_VERSION")));
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return Err(UpdateErrorKind::Network);
        }
        let _ = WinHttpSetTimeouts(h_session, 10_000, 10_000, 15_000, 60_000);

        let host_w = to_wide_null(&host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), port, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return Err(UpdateErrorKind::Network);
        }

        let verb_w = to_wide_null("GET");
        let path_w = to_wide_null(&path);
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return Err(UpdateErrorKind::Network);
        }

        let res = (|| -> Result<(), UpdateErrorKind> {
            let ok = WinHttpSendRequest(h_request, None, None, 0, 0, 0).is_ok()
                && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok();
            if !ok {
                return Err(UpdateErrorKind::Network);
            }

            let mut status_code: u32 = 0;
            let mut status_size = std::mem::size_of::<u32>() as u32;
            let status_ok = WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status_code as *mut u32 as *mut _),
                &mut status_size,
                std::ptr::null_mut(),
            )
            .is_ok();
            if !status_ok {
                return Err(UpdateErrorKind::Network);
            }
            if status_code != 200 {
                return Err(UpdateErrorKind::HttpStatus(status_code));
            }

            let mut content_len: u32 = 0;
            let mut cl_size = std::mem::size_of::<u32>() as u32;
            let total_expected = if WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut content_len as *mut u32 as *mut _),
                &mut cl_size,
                std::ptr::null_mut(),
            )
            .is_ok()
                && content_len > 0
            {
                content_len as u64
            } else {
                expected_size
            };

            let lower_url = url.to_ascii_lowercase();
            let is_zip = lower_url.ends_with(".zip") || lower_url.ends_with(".nupkg");
            let expected_magic: &[u8; 2] = if is_zip { b"PK" } else { b"MZ" };
            let mut file = File::create(dest_path).map_err(|_| UpdateErrorKind::IoFailed)?;
            let mut buf = vec![0u8; 32 * 1024];
            let mut header = [0u8; 2];
            let mut header_len = 0usize;
            let mut total_written = 0u64;
            let mut last_pct = 0u8;
            let mut last_emit = Instant::now();

            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() {
                    return Err(UpdateErrorKind::Network);
                }
                if avail == 0 {
                    break;
                }
                let to_read = (avail as usize).min(buf.len()) as u32;
                let mut read: u32 = 0;
                if WinHttpReadData(h_request, buf.as_mut_ptr() as *mut _, to_read, &mut read)
                    .is_err()
                {
                    return Err(UpdateErrorKind::Network);
                }
                if read == 0 {
                    break;
                }
                let chunk = &buf[..read as usize];
                if header_len < 2 {
                    let take = (2 - header_len).min(chunk.len());
                    header[header_len..header_len + take].copy_from_slice(&chunk[..take]);
                    header_len += take;
                    if header_len == 2 && &header != expected_magic {
                        return Err(UpdateErrorKind::InvalidBinary);
                    }
                }
                total_written = total_written.saturating_add(chunk.len() as u64);
                if total_written > MAX_BINARY_SIZE {
                    return Err(UpdateErrorKind::InvalidBinary);
                }
                file.write_all(chunk)
                    .map_err(|_| UpdateErrorKind::IoFailed)?;

                if total_expected > 0 {
                    let pct = ((total_written.saturating_mul(100)) / total_expected).min(100) as u8;
                    if pct >= last_pct.saturating_add(2)
                        || last_emit.elapsed() >= Duration::from_millis(120)
                    {
                        last_pct = pct;
                        last_emit = Instant::now();
                        on_progress(pct);
                    }
                }
            }

            file.flush().map_err(|_| UpdateErrorKind::IoFailed)?;
            drop(file);

            validate_downloaded_artifact(
                &header[..header_len],
                total_written,
                expected_size,
                is_zip,
            )?;
            on_progress(100);
            Ok(())
        })();

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);

        if res.is_err() {
            let _ = fs::remove_file(dest_path);
        }
        res
    }
}

fn replace_file_atomic(target_path: &Path, staged_new: &Path) -> Result<(), UpdateErrorKind> {
    let old_path = old_exe_path(target_path);
    if old_path.exists() {
        let _ = fs::remove_file(&old_path);
    }
    if target_path.exists() {
        fs::rename(target_path, &old_path).map_err(|_| {
            let _ = fs::remove_file(staged_new);
            UpdateErrorKind::IoFailed
        })?;
    }
    if fs::rename(staged_new, target_path).is_err() {
        if old_path.exists() {
            let _ = fs::rename(&old_path, target_path);
        }
        let _ = fs::remove_file(staged_new);
        return Err(UpdateErrorKind::IoFailed);
    }
    Ok(())
}

fn install_downloaded_binary(new_path: &Path) -> Result<PathBuf, UpdateErrorKind> {
    let exe_path = std::env::current_exe().map_err(|_| UpdateErrorKind::IoFailed)?;
    replace_file_atomic(&exe_path, new_path)?;
    Ok(exe_path)
}

fn install_portable_zip(zip_path: &Path) -> Result<PathBuf, UpdateErrorKind> {
    let exe_path = std::env::current_exe().map_err(|_| UpdateErrorKind::IoFailed)?;
    let exe_dir = exe_path.parent().ok_or(UpdateErrorKind::IoFailed)?;

    let extract_dir =
        std::env::temp_dir().join(format!("nuggety-portable-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&extract_dir);
    fs::create_dir_all(&extract_dir).map_err(|_| UpdateErrorKind::IoFailed)?;

    let tar_status = std::process::Command::new("tar.exe")
        .arg("-xf")
        .arg(zip_path)
        .arg("-C")
        .arg(&extract_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .status();

    let _ = fs::remove_file(zip_path);

    let ok = tar_status.map(|s| s.success()).unwrap_or(false);
    if !ok {
        let _ = fs::remove_dir_all(&extract_dir);
        return Err(UpdateErrorKind::InvalidBinary);
    }

    let extracted_exe = [
        extract_dir.join("current").join("nuggety.exe"),
        extract_dir.join("nuggety.exe"),
    ]
    .into_iter()
    .find(|p| p.exists());

    let Some(src_exe) = extracted_exe else {
        let _ = fs::remove_dir_all(&extract_dir);
        return Err(UpdateErrorKind::InvalidBinary);
    };

    let extracted_settings = [
        extract_dir.join("current").join("nuggety-settings.exe"),
        extract_dir.join("nuggety-settings.exe"),
    ]
    .into_iter()
    .find(|p| p.exists());

    // Update sidecar nuggety-settings.exe first (same-volume stage -> atomic rename).
    if let Some(src_settings) = extracted_settings {
        let target_settings = exe_dir.join("nuggety-settings.exe");
        let staged_settings = temp_exe_path(&target_settings);
        if fs::copy(&src_settings, &staged_settings).is_err() {
            let _ = fs::remove_file(&staged_settings);
            let _ = fs::remove_dir_all(&extract_dir);
            return Err(UpdateErrorKind::IoFailed);
        }
        if let Err(err) = replace_file_atomic(&target_settings, &staged_settings) {
            let _ = fs::remove_dir_all(&extract_dir);
            return Err(err);
        }
    }

    // Update nuggety.exe via same-volume stage -> atomic rename.
    let staged_exe = temp_exe_path(&exe_path);
    if fs::copy(&src_exe, &staged_exe).is_err() {
        let _ = fs::remove_file(&staged_exe);
        let _ = fs::remove_dir_all(&extract_dir);
        return Err(UpdateErrorKind::IoFailed);
    }

    let _ = fs::remove_dir_all(&extract_dir);
    replace_file_atomic(&exe_path, &staged_exe)?;
    Ok(exe_path)
}

fn is_velopack_portable() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    exe.parent()
        .and_then(|p| p.parent())
        .map(|root| root.join(".portable").exists())
        .unwrap_or(false)
}

fn velopack_root_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?.parent()?.to_path_buf();
    if root.join("Update.exe").exists() && !root.join(".portable").exists() {
        Some(root)
    } else {
        None
    }
}

fn velopack_update_exe() -> Option<PathBuf> {
    velopack_root_dir().map(|root| root.join("Update.exe"))
}

fn is_velopack_installed() -> bool {
    velopack_update_exe().is_some()
}

fn nupkg_filename_from_url(url: &str, version: &str) -> String {
    url.rsplit('/')
        .next()
        .and_then(|seg| seg.split('?').next())
        .filter(|name| !name.is_empty() && name.to_ascii_lowercase().ends_with(".nupkg"))
        .map(|name| name.to_string())
        .unwrap_or_else(|| format!("Nuggety-{version}-full.nupkg"))
}

fn kill_legacy_nuggetly_processes() {
    let mut cmd = std::process::Command::new("taskkill.exe");
    cmd.args(["/F", "/IM", "nuggetly.exe", "/IM", "nuggetly-settings.exe"])
        .creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.status();
}

/// Cleans up a legacy `Nuggetly` installation when upgrading to `Nuggety`:
/// stops any running `nuggetly.exe` / `nuggetly-settings.exe` processes and silently
/// runs `%LOCALAPPDATA%\Nuggetly\Update.exe uninstall -s` so the user does not end up
/// with both Nuggetly and Nuggety installed or running side by side.
pub fn migrate_legacy_nuggetly_installation() {
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let legacy_root = PathBuf::from(local_app_data).join("Nuggetly");
    if !legacy_root.exists() {
        return;
    }

    kill_legacy_nuggetly_processes();

    let legacy_updater = legacy_root.join("Update.exe");
    if legacy_updater.exists() {
        let mut cmd = std::process::Command::new(&legacy_updater);
        cmd.args(["uninstall", "-s"])
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        let _ = cmd.spawn();
    }

    // Legacy v1.3.3's post-setup cmd script may briefly attempt to relaunch nuggetly.exe;
    // sweep once more after a short delay so no duplicate tray/taskbar widget survives.
    thread::spawn(|| {
        thread::sleep(Duration::from_millis(2500));
        kill_legacy_nuggetly_processes();
    });
}

fn has_sidecar_settings() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    exe.parent()
        .map(|dir| dir.join("nuggety-settings.exe").exists())
        .unwrap_or(false)
}

/// Seamless bridge for v1.1.0 / v1.2.0 single-exe users (or anyone who runs standalone `nuggety.exe`
/// without `nuggety-settings.exe`): downloads and launches `Nuggety-win-Setup.exe` so they migrate
/// to the full Velopack installation while keeping all existing registry settings.
pub fn run_velopack_bootstrap_if_needed(
    after_update: bool,
    on_before_spawn: impl FnOnce(),
) -> bool {
    if is_velopack_installed() || is_velopack_portable() || has_sidecar_settings() {
        return false;
    }

    // Preserve local `cargo run` / `target/release` developer runs unless explicitly migrating via `--after-update`.
    if !after_update {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        for cfg in ["Release", "Debug"] {
            let dev_settings = manifest
                .join("settings-ui")
                .join("bin")
                .join(cfg)
                .join("net8.0-windows10.0.22000.0")
                .join("nuggety-settings.exe");
            if dev_settings.exists() {
                return false;
            }
        }
    }

    let Ok(body) = winhttp_get_github_json(GITHUB_API_HOST, GITHUB_LATEST_RELEASE_PATH) else {
        return false;
    };
    let Ok(release) = serde_json::from_str::<GithubRelease>(&body) else {
        return false;
    };
    let Some(setup_asset) = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("Nuggety-win-Setup.exe"))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
        })
    else {
        return false;
    };

    let Some((host, _, _)) = split_https_url(&setup_asset.browser_download_url) else {
        return false;
    };
    if !is_trusted_download_host(&host) {
        return false;
    }

    let tmp_setup = std::env::temp_dir().join("Nuggety-win-Setup.exe");
    if winhttp_download_to_file(
        &setup_asset.browser_download_url,
        &tmp_setup,
        setup_asset.size,
        |_| {},
    )
    .is_err()
    {
        return false;
    }

    on_before_spawn();

    let startup_was_enabled = settings::is_startup_enabled();
    let already_installed = std::env::var_os("LOCALAPPDATA")
        .map(|la| PathBuf::from(la).join("Nuggety").join("Update.exe").exists())
        .unwrap_or(false);
    let mut setup_cmd = std::process::Command::new(&tmp_setup);
    if already_installed {
        setup_cmd.arg("--silent");
    }
    let Ok(mut child) = setup_cmd.spawn() else {
        return false;
    };

    if startup_was_enabled {
        // Only update the Run key after Setup completes and the new binary exists.
        if child.wait().map(|s| s.success()).unwrap_or(false) {
            if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
                let new_exe = PathBuf::from(local_app_data)
                    .join("Nuggety")
                    .join("current")
                    .join("nuggety.exe");
                if new_exe.exists() {
                    settings::set_startup_path(&new_exe);
                }
            }
        }
    }

    true
}

#[derive(Clone)]
pub struct UpdaterHandle {
    notify_hwnd_raw: usize,
    event_tx: Sender<AppEvent>,
    busy: Arc<AtomicBool>,
}

impl UpdaterHandle {
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    fn emit(&self, ev: AppEvent) {
        let _ = self.event_tx.send(ev);
        unsafe {
            let _ = PostMessageW(
                HWND(self.notify_hwnd_raw as *mut _),
                WM_APP_UPDATE_CHANGED,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub fn check(&self, manual: bool) {
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let handle = self.clone();
        thread::spawn(move || {
            handle.emit(AppEvent::UpdateStatusChanged {
                status: UpdateStatus::Checking,
                last_check_unix: None,
                manual,
            });
            let (status, checked_at) = fetch_latest_release();
            handle.busy.store(false, Ordering::SeqCst);
            handle.emit(AppEvent::UpdateStatusChanged {
                status,
                last_check_unix: checked_at,
                manual,
            });
        });
    }

    pub fn download_and_install(&self, info: UpdateInfo) {
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let handle = self.clone();
        thread::spawn(move || {
            let ver = info.version.clone();
            handle.emit(AppEvent::UpdateStatusChanged {
                status: UpdateStatus::Downloading {
                    version: ver.clone(),
                    percent: 0,
                },
                last_check_unix: None,
                manual: true,
            });

            // Velopack in-place .nupkg path: applies silently via Update.exe without triggering
            // Setup.exe's "already installed / Repair" dialog.
            let lower_url = info.download_url.to_ascii_lowercase();
            let is_nupkg = lower_url.ends_with(".nupkg");
            let is_setup = lower_url.ends_with("-setup.exe");
            let is_zip = lower_url.ends_with(".zip");
            if is_nupkg {
                if let Some(update_exe) = velopack_update_exe() {
                    let pkg_name = nupkg_filename_from_url(&info.download_url, &ver);
                    let pkg_path = velopack_root_dir()
                        .map(|root| {
                            let dir = root.join("packages");
                            let _ = fs::create_dir_all(&dir);
                            dir.join(&pkg_name)
                        })
                        .unwrap_or_else(|| std::env::temp_dir().join(&pkg_name));

                    let dl_res = winhttp_download_to_file(
                        &info.download_url,
                        &pkg_path,
                        info.asset_size,
                        |pct| {
                            handle.emit(AppEvent::UpdateStatusChanged {
                                status: UpdateStatus::Downloading {
                                    version: ver.clone(),
                                    percent: pct,
                                },
                                last_check_unix: None,
                                manual: true,
                            });
                        },
                    );

                    if let Err(err) = dl_res {
                        let _ = fs::remove_file(&pkg_path);
                        handle.busy.store(false, Ordering::SeqCst);
                        handle.emit(AppEvent::UpdateStatusChanged {
                            status: UpdateStatus::Error(err),
                            last_check_unix: None,
                            manual: true,
                        });
                        return;
                    }

                    handle.emit(AppEvent::UpdateStatusChanged {
                        status: UpdateStatus::Installing {
                            version: ver.clone(),
                        },
                        last_check_unix: None,
                        manual: true,
                    });

                    handle.busy.store(false, Ordering::SeqCst);
                    handle.emit(AppEvent::UpdateReadyToRestart {
                        exe_path: update_exe,
                        args: vec![
                            "apply".into(),
                            "-s".into(),
                            "--waitPid".into(),
                            std::process::id().to_string(),
                            "-p".into(),
                            pkg_path.to_string_lossy().into_owned(),
                            "--".into(),
                            "--after-update".into(),
                        ],
                    });
                    return;
                }
            }

            if is_setup {
                let tmp_path = std::env::temp_dir().join("Nuggety-Setup-update.exe");
                let dl_res = winhttp_download_to_file(
                    &info.download_url,
                    &tmp_path,
                    info.asset_size,
                    |pct| {
                        handle.emit(AppEvent::UpdateStatusChanged {
                            status: UpdateStatus::Downloading {
                                version: ver.clone(),
                                percent: pct,
                            },
                            last_check_unix: None,
                            manual: true,
                        });
                    },
                );

                if let Err(err) = dl_res {
                    handle.busy.store(false, Ordering::SeqCst);
                    handle.emit(AppEvent::UpdateStatusChanged {
                        status: UpdateStatus::Error(err),
                        last_check_unix: None,
                        manual: true,
                    });
                    return;
                }

                handle.emit(AppEvent::UpdateStatusChanged {
                    status: UpdateStatus::Installing {
                        version: ver.clone(),
                    },
                    last_check_unix: None,
                    manual: true,
                });

                // Hand off to the UI thread so tray icon, settings child process, and single-instance
                // mutex are cleanly dropped before Setup runs.
                handle.busy.store(false, Ordering::SeqCst);
                handle.emit(AppEvent::UpdateReadyToRestart {
                    exe_path: tmp_path,
                    args: vec!["--silent".into()],
                });
                return;
            }

            if is_zip {
                let tmp_zip = std::env::temp_dir().join("Nuggety-Portable-update.zip");
                let dl_res = winhttp_download_to_file(
                    &info.download_url,
                    &tmp_zip,
                    info.asset_size,
                    |pct| {
                        handle.emit(AppEvent::UpdateStatusChanged {
                            status: UpdateStatus::Downloading {
                                version: ver.clone(),
                                percent: pct,
                            },
                            last_check_unix: None,
                            manual: true,
                        });
                    },
                );

                if let Err(err) = dl_res {
                    handle.busy.store(false, Ordering::SeqCst);
                    handle.emit(AppEvent::UpdateStatusChanged {
                        status: UpdateStatus::Error(err),
                        last_check_unix: None,
                        manual: true,
                    });
                    return;
                }

                handle.emit(AppEvent::UpdateStatusChanged {
                    status: UpdateStatus::Installing {
                        version: ver.clone(),
                    },
                    last_check_unix: None,
                    manual: true,
                });

                match install_portable_zip(&tmp_zip) {
                    Ok(new_exe) => {
                        handle.busy.store(false, Ordering::SeqCst);
                        handle.emit(AppEvent::UpdateReadyToRestart {
                            exe_path: new_exe,
                            args: vec!["--after-update".into()],
                        });
                    }
                    Err(err) => {
                        handle.busy.store(false, Ordering::SeqCst);
                        handle.emit(AppEvent::UpdateStatusChanged {
                            status: UpdateStatus::Error(err),
                            last_check_unix: None,
                            manual: true,
                        });
                    }
                }
                return;
            }

            let Ok(exe_path) = std::env::current_exe() else {
                handle.busy.store(false, Ordering::SeqCst);
                handle.emit(AppEvent::UpdateStatusChanged {
                    status: UpdateStatus::Error(UpdateErrorKind::IoFailed),
                    last_check_unix: None,
                    manual: true,
                });
                return;
            };
            let tmp_path = temp_exe_path(&exe_path);

            let dl_res =
                winhttp_download_to_file(&info.download_url, &tmp_path, info.asset_size, |pct| {
                    handle.emit(AppEvent::UpdateStatusChanged {
                        status: UpdateStatus::Downloading {
                            version: ver.clone(),
                            percent: pct,
                        },
                        last_check_unix: None,
                        manual: true,
                    });
                });

            if let Err(err) = dl_res {
                handle.busy.store(false, Ordering::SeqCst);
                handle.emit(AppEvent::UpdateStatusChanged {
                    status: UpdateStatus::Error(err),
                    last_check_unix: None,
                    manual: true,
                });
                return;
            }

            handle.emit(AppEvent::UpdateStatusChanged {
                status: UpdateStatus::Installing {
                    version: ver.clone(),
                },
                last_check_unix: None,
                manual: true,
            });

            match install_downloaded_binary(&tmp_path) {
                Ok(new_exe) => {
                    handle.busy.store(false, Ordering::SeqCst);
                    handle.emit(AppEvent::UpdateReadyToRestart {
                        exe_path: new_exe,
                        args: vec!["--after-update".into()],
                    });
                }
                Err(err) => {
                    handle.busy.store(false, Ordering::SeqCst);
                    handle.emit(AppEvent::UpdateStatusChanged {
                        status: UpdateStatus::Error(err),
                        last_check_unix: None,
                        manual: true,
                    });
                }
            }
        });
    }
}

pub fn start_updater_service(notify_hwnd: HWND, event_tx: Sender<AppEvent>) -> UpdaterHandle {
    UpdaterHandle {
        notify_hwnd_raw: notify_hwnd.0 as usize,
        event_tx,
        busy: Arc::new(AtomicBool::new(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(parse_semver("v1.0.0"), Some((1, 0, 0)));
        assert_eq!(parse_semver("V2.3.4-beta.1"), Some((2, 3, 4)));
        assert_eq!(parse_semver("1.2"), Some((1, 2, 0)));
        assert_eq!(parse_semver("invalid"), None);
        assert_eq!(parse_semver("1.2.3.4"), None);

        assert!(is_newer_version("v1.1.0", "1.0.0"));
        assert!(is_newer_version("v1.0.1", "1.0.0"));
        assert!(is_newer_version("v2.0.0", "1.9.9"));
        assert!(!is_newer_version("v1.0.0", "1.0.0"));
        assert!(!is_newer_version("v0.9.9", "1.0.0"));
    }

    #[test]
    fn url_splitting_and_trust() {
        assert!(split_https_url("http://github.com/a/b").is_none());
        let (h, p, path) = split_https_url(
            "https://github.com/RogRogue/nuggety/releases/download/v1.1.0/nuggety.exe",
        )
        .unwrap();
        assert_eq!(h, "github.com");
        assert_eq!(p, 443);
        assert_eq!(
            path,
            "/RogRogue/nuggety/releases/download/v1.1.0/nuggety.exe"
        );

        assert!(is_trusted_download_host("github.com"));
        assert!(is_trusted_download_host("OBJECTS.GITHUBUSERCONTENT.COM"));
        assert!(is_trusted_download_host(
            "release-assets.githubusercontent.com"
        ));
        assert!(is_trusted_download_host(
            "github-releases.githubusercontent.com"
        ));
        assert!(!is_trusted_download_host("evil.example.com"));
        assert!(!is_trusted_download_host("github.com.evil.com"));
    }

    #[test]
    fn daily_check_schedule() {
        assert!(should_auto_check(None, 1_000_000));
        assert!(!should_auto_check(Some(1_000_000), 1_000_000 + 3600));
        assert!(!should_auto_check(Some(1_000_000), 1_000_000 + 86_399));
        assert!(should_auto_check(Some(1_000_000), 1_000_000 + 86_400));
        assert!(!should_auto_check(Some(1_000_500), 1_000_000));
    }

    #[test]
    fn pe_magic_and_size_validation() {
        assert!(validate_downloaded_binary(b"MZ", 900_000, 900_000).is_ok());
        assert!(validate_downloaded_binary(b"MZ", 900_000, 0).is_ok());
        assert_eq!(
            validate_downloaded_binary(b"PK", 900_000, 900_000),
            Err(UpdateErrorKind::InvalidBinary)
        );
        assert_eq!(
            validate_downloaded_binary(b"MZ", 50_000, 50_000),
            Err(UpdateErrorKind::InvalidBinary)
        );
        assert_eq!(
            validate_downloaded_binary(b"MZ", 900_000, 900_001),
            Err(UpdateErrorKind::InvalidBinary)
        );
        assert!(validate_downloaded_artifact(b"PK", 900_000, 900_000, true).is_ok());
        assert_eq!(
            validate_downloaded_artifact(b"MZ", 900_000, 900_000, true),
            Err(UpdateErrorKind::InvalidBinary)
        );
    }

    #[test]
    fn format_last_checked_labels() {
        assert_eq!(format_last_checked(1000, 1020, true), "az önce");
        assert_eq!(format_last_checked(1000, 1020, false), "just now");
        assert_eq!(format_last_checked(1000, 1300, true), "5 dk önce");
        assert_eq!(format_last_checked(1000, 1300, false), "5m ago");
        assert_eq!(format_last_checked(1000, 8200, true), "2 sa önce");
        assert_eq!(format_last_checked(1000, 8200, false), "2h ago");
        assert_eq!(
            format_last_checked(1000, 1000 + 3 * 86_400, true),
            "3 gün önce"
        );
        assert_eq!(
            format_last_checked(1000, 1000 + 3 * 86_400, false),
            "3d ago"
        );
    }

    #[test]
    fn setup_relaunch_command_detection_and_format() {
        let setup = Path::new(r"C:\Temp\Nuggety-Setup-update.exe");
        let app = Path::new(r"C:\Users\Demo\AppData\Local\Nuggety\current\nuggety.exe");
        assert!(is_setup_installer(setup));
        assert!(is_setup_installer(Path::new(
            r"C:\Temp\Nuggety-win-Setup.exe"
        )));
        assert!(!is_setup_installer(app));

        let raw = build_setup_relaunch_raw_arg(setup, &["--silent".into()], app);
        assert!(raw.starts_with("/C \""));
        assert!(raw.contains(r#""C:\Temp\Nuggety-Setup-update.exe" --silent"#));
        assert!(raw.contains(r#"del /f /q "C:\Temp\Nuggety-Setup-update.exe""#));
        assert!(raw.contains(
            r#"start "" "C:\Users\Demo\AppData\Local\Nuggety\current\nuggety.exe" --after-update"#
        ));

        assert!(is_velopack_updater(Path::new(
            r"C:\Users\Demo\AppData\Local\Nuggety\Update.exe"
        )));
        assert!(!is_velopack_updater(setup));
        assert_eq!(
            nupkg_filename_from_url(
                "https://github.com/RogRogue/nuggety/releases/download/v1.4.0/Nuggety-1.4.0-full.nupkg",
                "1.4.0"
            ),
            "Nuggety-1.4.0-full.nupkg"
        );
    }
}
