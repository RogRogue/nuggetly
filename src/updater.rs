use crate::settings;
use crate::http::{self, HttpError};
use crate::state::{AppEvent, WM_APP_UPDATE_CHANGED};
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
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const GITHUB_API_HOST: &str = "api.github.com";
const GITHUB_LATEST_RELEASE_PATH: &str = "/repos/raizelkisuke/nuggety/releases/latest";
pub const UPDATE_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const MIN_BINARY_SIZE: u64 = 100_000;
const MAX_BINARY_SIZE: u64 = 250 * 1024 * 1024;
const MIN_SELF_CONTAINED_SETTINGS_SIZE: u64 = 50 * 1024 * 1024;
const LEGACY_FRAMEWORK_DEPENDENT_FILES: &[&str] = &[
    "nuggety-settings.dll",
    "nuggety-settings.deps.json",
    "nuggety-settings.runtimeconfig.json",
    "nuggety-settings.runtimeconfig.dev.json",
    "Microsoft.Windows.SDK.NET.dll",
    "WinRT.Runtime.dll",
    "Wpf.Ui.dll",
    "Wpf.Ui.Abstractions.dll",
];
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
    log::info!(
        target: "updater",
        "launching restart command: {} {:?}",
        exe_path.display(),
        args
    );
    if is_velopack_updater(exe_path) {
        let mut cmd = std::process::Command::new(exe_path);
        cmd.args(args)
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        if let Err(err) = cmd.spawn() {
            log::warn!(
                target: "updater",
                "failed to spawn Velopack updater {}: {err}",
                exe_path.display()
            );
        }
        return;
    }
    if is_setup_installer(exe_path) {
        if let Some(relaunch_exe) = resolve_relaunch_exe() {
            let raw = build_setup_relaunch_raw_arg(exe_path, args, &relaunch_exe);
            let mut cmd = std::process::Command::new("cmd.exe");
            cmd.raw_arg(raw)
                .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
            match cmd.spawn() {
                Ok(_) => return,
                Err(err) => {
                    log::debug!(target: "updater", "setup relaunch helper failed to spawn: {err}; falling back");
                }
            }
        }
    }
    if let Err(err) = std::process::Command::new(exe_path).args(args).spawn() {
        log::warn!(
            target: "updater",
            "failed to launch restart command {}: {err}",
            exe_path.display()
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub asset_name: String,
    pub download_url: String,
    pub asset_size: u64,
    pub checksums_url: Option<String>,
    pub release_notes: String,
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
    body: String,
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
    let response = http::get(
        host,
        443,
        path,
        [10_000, 10_000, 15_000, 20_000],
        Some("Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"),
    )
    .map_err(|_| UpdateErrorKind::Network)?;
    let status_code = response.status_code().map_err(|_| UpdateErrorKind::Network)?;
    if status_code != 200 {
        return Err(UpdateErrorKind::HttpStatus(status_code));
    }
    let bytes = response.read_body(MAX_JSON_SIZE).map_err(|error| match error {
        HttpError::Network => UpdateErrorKind::Network,
        HttpError::BodyTooLarge => UpdateErrorKind::InvalidResponse,
    })?;
    String::from_utf8(bytes).map_err(|_| UpdateErrorKind::InvalidResponse)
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
    } else {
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

    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .and_then(|a| {
            let (h, _, _) = split_https_url(&a.browser_download_url)?;
            is_trusted_download_host(&h).then(|| a.browser_download_url.clone())
        });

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
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            asset_size: asset.size,
            checksums_url,
            release_notes: sanitize_release_notes(&release.body),
            html_url: release.html_url,
        }),
        Some(checked_at),
    )
}

const MAX_RELEASE_NOTES_CHARS: usize = 1500;

pub fn sanitize_release_notes(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out_lines: Vec<String> = Vec::new();
    let mut prev_blank = true;

    for line in normalized.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !prev_blank {
                out_lines.push(String::new());
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;

        let cleaned = if let Some(rest) = trimmed.strip_prefix("### ") {
            rest.trim().to_string()
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            rest.trim().to_string()
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            rest.trim().to_string()
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            format!("• {}", rest.trim())
        } else {
            trimmed.to_string()
        };
        let cleaned = cleaned.replace("**", "");
        out_lines.push(cleaned);
    }

    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }

    let joined = out_lines.join("\n");
    if joined.chars().count() <= MAX_RELEASE_NOTES_CHARS {
        joined
    } else {
        let mut truncated: String = joined.chars().take(MAX_RELEASE_NOTES_CHARS).collect();
        while truncated.ends_with(char::is_whitespace) {
            truncated.pop();
        }
        truncated.push('…');
        truncated
    }
}

const MAX_CHECKSUMS_SIZE: usize = 64 * 1024;

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write as _;
            let _ = write!(out, "{word:08x}");
        }
        out
    }
}

pub fn parse_sha256sums(content: &str, asset_name: &str) -> Option<String> {
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let basename = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if basename.eq_ignore_ascii_case(asset_name)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn fetch_expected_sha256(
    checksums_url: Option<&str>,
    asset_name: &str,
) -> Result<Option<String>, UpdateErrorKind> {
    let Some(url) = checksums_url else {
        return Ok(None);
    };
    let (host, port, path) = split_https_url(url).ok_or(UpdateErrorKind::UntrustedUrl)?;
    if !is_trusted_download_host(&host) {
        return Err(UpdateErrorKind::UntrustedUrl);
    }
    let response = http::get(&host, port, &path, [10_000, 10_000, 15_000, 20_000], None)
        .map_err(|_| UpdateErrorKind::Network)?;
    let status_code = response.status_code().map_err(|_| UpdateErrorKind::Network)?;
    if status_code != 200 {
        return Err(UpdateErrorKind::HttpStatus(status_code));
    }
    let bytes = response.read_body(MAX_CHECKSUMS_SIZE).map_err(|err| match err {
        HttpError::Network => UpdateErrorKind::Network,
        HttpError::BodyTooLarge => UpdateErrorKind::InvalidResponse,
    })?;
    let text = String::from_utf8(bytes).map_err(|_| UpdateErrorKind::InvalidResponse)?;
    let expected = parse_sha256sums(&text, asset_name).ok_or(UpdateErrorKind::InvalidBinary)?;
    Ok(Some(expected))
}

fn winhttp_download_to_file<F>(
    url: &str,
    dest_path: &Path,
    expected_size: u64,
    expected_sha256: Option<&str>,
    mut on_progress: F,
) -> Result<(), UpdateErrorKind>
where
    F: FnMut(u8),
{
    let (host, port, path) = split_https_url(url).ok_or(UpdateErrorKind::UntrustedUrl)?;
    if !is_trusted_download_host(&host) {
        return Err(UpdateErrorKind::UntrustedUrl);
    }
    let response = http::get(&host, port, &path, [10_000, 10_000, 15_000, 60_000], None)
        .map_err(|_| UpdateErrorKind::Network)?;
    let status_code = response.status_code().map_err(|_| UpdateErrorKind::Network)?;
    if status_code != 200 {
        return Err(UpdateErrorKind::HttpStatus(status_code));
    }
    let total_expected = response.content_length().unwrap_or(expected_size);
    let lower_url = url.to_ascii_lowercase();
    let is_zip = lower_url.ends_with(".zip") || lower_url.ends_with(".nupkg");
    let expected_magic: &[u8; 2] = if is_zip { b"PK" } else { b"MZ" };
    let result = (|| -> Result<(), UpdateErrorKind> {
        let mut file = File::create(dest_path).map_err(|_| UpdateErrorKind::IoFailed)?;
        let mut buf = vec![0u8; 32 * 1024];
        let mut header = [0u8; 2];
        let mut header_len = 0usize;
        let mut total_written = 0u64;
        let mut hasher = Sha256::new();
        let mut last_pct = 0u8;
        let mut last_emit = Instant::now();
        loop {
            let read = response.read_chunk(&mut buf).map_err(|_| UpdateErrorKind::Network)?;
            if read == 0 {
                break;
            }
            let chunk = &buf[..read];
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
            hasher.update(chunk);
            file.write_all(chunk).map_err(|_| UpdateErrorKind::IoFailed)?;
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
        validate_downloaded_artifact(&header[..header_len], total_written, expected_size, is_zip)?;
        if let Some(expected_hash) = expected_sha256 {
            let actual_hash = hasher.finalize_hex();
            if !actual_hash.eq_ignore_ascii_case(expected_hash) {
                log::warn!(
                    target: "updater",
                    "SHA-256 mismatch for {}: expected {expected_hash}, got {actual_hash}",
                    dest_path.display()
                );
                return Err(UpdateErrorKind::InvalidBinary);
            }
            log::info!(target: "updater", "verified SHA-256 checksum for {}", dest_path.display());
        }
        on_progress(100);
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(dest_path);
    }
    result
}

fn replace_file_atomic(target_path: &Path, staged_new: &Path) -> Result<(), UpdateErrorKind> {
    let old_path = old_exe_path(target_path);
    if old_path.exists() {
        if let Err(err) = fs::remove_file(&old_path) {
            log::debug!(target: "updater", "failed to remove stale backup {}: {err}", old_path.display());
        }
    }
    if target_path.exists() {
        fs::rename(target_path, &old_path).map_err(|err| {
            log::warn!(
                target: "updater",
                "failed to move current file {} out of the way: {err}",
                target_path.display()
            );
            let _ = fs::remove_file(staged_new);
            UpdateErrorKind::IoFailed
        })?;
    }
    if let Err(err) = fs::rename(staged_new, target_path) {
        log::warn!(
            target: "updater",
            "failed to replace {} with staged update: {err}",
            target_path.display()
        );
        if old_path.exists() {
            if let Err(restore_err) = fs::rename(&old_path, target_path) {
                log::error!(
                    target: "updater",
                    "failed to restore previous file {}: {restore_err}",
                    target_path.display()
                );
            }
        }
        let _ = fs::remove_file(staged_new);
        return Err(UpdateErrorKind::IoFailed);
    }
    Ok(())
}

fn cleanup_legacy_framework_files(dir: &Path) {
    for name in LEGACY_FRAMEWORK_DEPENDENT_FILES {
        let path = dir.join(name);
        if path.exists() {
            if let Err(err) = fs::remove_file(&path) {
                log::debug!(
                    target: "updater",
                    "failed to remove legacy framework file {}: {err}",
                    path.display()
                );
            }
        }
    }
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
        let is_self_contained = fs::metadata(&src_settings)
            .map(|m| m.len() >= MIN_SELF_CONTAINED_SETTINGS_SIZE)
            .unwrap_or(false);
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
        if is_self_contained {
            cleanup_legacy_framework_files(exe_dir);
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
        if self.event_tx.send(ev).is_err() {
            log::debug!(target: "updater", "UI event channel closed; dropping updater event");
        }
        unsafe {
            if let Err(err) = PostMessageW(
                HWND(self.notify_hwnd_raw as *mut _),
                WM_APP_UPDATE_CHANGED,
                WPARAM(0),
                LPARAM(0),
            ) {
                log::debug!(target: "updater", "failed to notify UI of updater event: {err}");
            }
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
            match &status {
                UpdateStatus::UpToDate => {
                    log::info!(target: "updater", "update check: up to date (manual={manual})");
                }
                UpdateStatus::Available(info) => {
                    log::info!(
                        target: "updater",
                        "update available: v{} (manual={manual})",
                        info.version
                    );
                }
                UpdateStatus::Error(err) => {
                    log::warn!(target: "updater", "update check failed: {err:?}");
                }
                _ => {}
            }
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
            log::info!(
                target: "updater",
                "starting update download: v{ver} from {}",
                info.download_url
            );
            handle.emit(AppEvent::UpdateStatusChanged {
                status: UpdateStatus::Downloading {
                    version: ver.clone(),
                    percent: 0,
                },
                last_check_unix: None,
                manual: true,
            });

            // Resolve optional SHA256SUMS.txt before downloading the binary.
            let expected_sha256 =
                match fetch_expected_sha256(info.checksums_url.as_deref(), &info.asset_name) {
                    Ok(hash) => hash,
                    Err(err) => {
                        log::warn!(target: "updater", "failed to fetch/parse SHA256SUMS.txt: {err:?}");
                        handle.busy.store(false, Ordering::SeqCst);
                        handle.emit(AppEvent::UpdateStatusChanged {
                            status: UpdateStatus::Error(err),
                            last_check_unix: None,
                            manual: true,
                        });
                        return;
                    }
                };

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
                            if let Err(err) = fs::create_dir_all(&dir) {
                                log::warn!(target: "updater", "failed to create Velopack packages dir: {err}");
                            }
                            dir.join(&pkg_name)
                        })
                        .unwrap_or_else(|| std::env::temp_dir().join(&pkg_name));

                    let dl_res = winhttp_download_to_file(
                        &info.download_url,
                        &pkg_path,
                        info.asset_size,
                        expected_sha256.as_deref(),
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
                        log::warn!(target: "updater", "update package download failed: {err:?}");
                        if let Err(rm_err) = fs::remove_file(&pkg_path) {
                            log::debug!(target: "updater", "failed to clean partial update package: {rm_err}");
                        }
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
                    expected_sha256.as_deref(),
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
                    log::warn!(target: "updater", "update download failed: {err:?}");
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
                    expected_sha256.as_deref(),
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
                    log::warn!(target: "updater", "update download failed: {err:?}");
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
                        log::warn!(target: "updater", "portable ZIP install failed: {err:?}");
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

            log::warn!(target: "updater", "no compatible release asset found for v{ver}");
            handle.busy.store(false, Ordering::SeqCst);
            handle.emit(AppEvent::UpdateStatusChanged {
                status: UpdateStatus::Error(UpdateErrorKind::AssetNotFound),
                last_check_unix: None,
                manual: true,
            });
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
            "https://github.com/raizelkisuke/nuggety/releases/download/v1.1.0/nuggety.exe",
        )
        .unwrap();
        assert_eq!(h, "github.com");
        assert_eq!(p, 443);
        assert_eq!(
            path,
            "/raizelkisuke/nuggety/releases/download/v1.1.0/nuggety.exe"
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
                "https://github.com/raizelkisuke/nuggety/releases/download/v1.4.0/Nuggety-1.4.0-full.nupkg",
                "1.4.0"
            ),
            "Nuggety-1.4.0-full.nupkg"
        );
    }

    #[test]
    fn cleanup_legacy_framework_files_removes_only_sidecars() {
        let dir = std::env::temp_dir().join(format!(
            "nuggety-legacy-cleanup-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let keep_exe = dir.join("nuggety.exe");
        let keep_settings = dir.join("nuggety-settings.exe");
        fs::write(&keep_exe, b"exe").unwrap();
        fs::write(&keep_settings, b"settings").unwrap();

        for name in LEGACY_FRAMEWORK_DEPENDENT_FILES {
            fs::write(dir.join(name), b"stale").unwrap();
        }

        cleanup_legacy_framework_files(&dir);

        assert!(keep_exe.exists());
        assert!(keep_settings.exists());
        for name in LEGACY_FRAMEWORK_DEPENDENT_FILES {
            assert!(!dir.join(name).exists(), "{name} should have been removed");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        let hash = |input: &[u8]| {
            let mut h = Sha256::new();
            h.update(input);
            h.finalize_hex()
        };
        assert_eq!(
            hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        // Multi-chunk streaming produces identical digest.
        let mut streamed = Sha256::new();
        for chunk in b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".chunks(7) {
            streamed.update(chunk);
        }
        assert_eq!(
            streamed.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn parse_sha256sums_extracts_matching_asset() {
        let sample = "\
# Release checksums
BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD  Nuggety-win-Setup.exe
248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1 *dist/out/Nuggety-1.2.1-full.nupkg
notahash  Nuggety-win-Portable.zip
";
        assert_eq!(
            parse_sha256sums(sample, "nuggety-win-setup.exe").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(
            parse_sha256sums(sample, "Nuggety-1.2.1-full.nupkg").as_deref(),
            Some("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
        );
        assert_eq!(parse_sha256sums(sample, "Nuggety-win-Portable.zip"), None);
        assert_eq!(parse_sha256sums(sample, "missing.exe"), None);
    }

    #[test]
    fn sanitize_release_notes_cleans_markdown() {
        let raw = "## What's Changed\r\n\r\n- **Volume slider** in flyout\r\n* Expanded app catalog\r\n\r\n\r\n### Fixes\r\n- Multi-output WASAPI support\r\n";
        let cleaned = sanitize_release_notes(raw);
        assert_eq!(
            cleaned,
            "What's Changed\n\n• Volume slider in flyout\n• Expanded app catalog\n\nFixes\n• Multi-output WASAPI support"
        );
        assert_eq!(sanitize_release_notes("   \r\n  "), "");

        let long = "a".repeat(MAX_RELEASE_NOTES_CHARS + 50);
        let truncated = sanitize_release_notes(&long);
        assert!(truncated.ends_with('…'));
        assert_eq!(truncated.chars().count(), MAX_RELEASE_NOTES_CHARS + 1);
    }
}
