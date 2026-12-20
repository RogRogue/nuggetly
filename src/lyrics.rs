use crate::state::{to_wide_null, AppEvent, LyricLine, SyncedLyrics, WM_APP_LYRICS_UPDATED};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub struct LyricsRequest {
    pub track_key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub generation: u64,
}

#[derive(Clone)]
pub struct LyricsHandle {
    tx: Sender<LyricsRequest>,
    generation: Arc<AtomicU64>,
}

impl LyricsHandle {
    pub fn request(&self, title: String, artist: String, album: String, duration_ms: i64, track_key: String) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.tx.send(LyricsRequest {
            track_key,
            title,
            artist,
            album,
            duration_ms,
            generation: gen,
        });
    }

    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Deserialize)]
struct LrcLibEntry {
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
    duration: Option<f64>,
}

pub fn start_lyrics_service(notify_hwnd: HWND, event_tx: Sender<AppEvent>) -> LyricsHandle {
    let (tx, rx): (Sender<LyricsRequest>, Receiver<LyricsRequest>) = mpsc::channel();
    let generation = Arc::new(AtomicU64::new(0));
    let gen_worker = generation.clone();
    let hwnd_bits = notify_hwnd.0 as isize;

    thread::Builder::new()
        .name("lyrics-worker".into())
        .spawn(move || {
            let cache_dir = std::env::var_os("LOCALAPPDATA")
                .map(|p| PathBuf::from(p).join("Nuggetly").join("lyrics-cache"));
            let mut not_found = HashSet::<String>::new();

            while let Ok(req) = rx.recv() {
                if req.generation != gen_worker.load(Ordering::SeqCst) {
                    continue;
                }

                if not_found.contains(&req.track_key) {
                    send_lyrics(hwnd_bits, &event_tx, req.track_key, None);
                    continue;
                }

                let hash = fnv1a_hex(&req.track_key);
                let cache_path = cache_dir.as_ref().map(|d| d.join(format!("{hash}.lrc")));

                if let Some(ref path) = cache_path {
                    if let Ok(content) = fs::read_to_string(path) {
                        if let Some(parsed) = parse_lrc(&content) {
                            if req.generation == gen_worker.load(Ordering::SeqCst) {
                                send_lyrics(hwnd_bits, &event_tx, req.track_key, Some(Arc::new(parsed)));
                            }
                            continue;
                        }
                    }
                }

                let raw_lrc = fetch_exact(&req.title, &req.artist, &req.album, req.duration_ms)
                    .or_else(|| {
                        if req.generation != gen_worker.load(Ordering::SeqCst) {
                            return None;
                        }
                        fetch_search_fallback(&req.title, &req.artist, req.duration_ms)
                    });

                if req.generation != gen_worker.load(Ordering::SeqCst) {
                    continue;
                }

                match raw_lrc.and_then(|raw| parse_lrc(&raw).map(|p| (raw, p))) {
                    Some((raw, parsed)) => {
                        if let (Some(ref dir), Some(ref path)) = (&cache_dir, &cache_path) {
                            let _ = fs::create_dir_all(dir);
                            let _ = fs::write(path, raw);
                        }
                        send_lyrics(hwnd_bits, &event_tx, req.track_key, Some(Arc::new(parsed)));
                    }
                    None => {
                        not_found.insert(req.track_key.clone());
                        send_lyrics(hwnd_bits, &event_tx, req.track_key, None);
                    }
                }
            }
        })
        .expect("failed to spawn lyrics worker");

    LyricsHandle { tx, generation }
}

fn send_lyrics(
    hwnd_bits: isize,
    event_tx: &Sender<AppEvent>,
    track_key: String,
    lyrics: Option<Arc<SyncedLyrics>>,
) {
    let _ = event_tx.send(AppEvent::LyricsLoaded { track_key, lyrics });
    if hwnd_bits != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_bits as *mut _),
                WM_APP_LYRICS_UPDATED,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

fn fetch_exact(title: &str, artist: &str, album: &str, duration_ms: i64) -> Option<String> {
    let mut path = format!(
        "/api/get?artist_name={}&track_name={}",
        url_encode(artist),
        url_encode(title)
    );
    if !album.trim().is_empty() {
        path.push_str(&format!("&album_name={}", url_encode(album)));
    }
    if duration_ms >= 5000 {
        let secs = (duration_ms as f64 / 1000.0).round() as i64;
        path.push_str(&format!("&duration={secs}"));
    }

    let body = winhttp_get_https("lrclib.net", &path)?;
    let entry: LrcLibEntry = serde_json::from_str(&body).ok()?;
    entry.synced_lyrics.filter(|s| !s.trim().is_empty())
}

fn fetch_search_fallback(title: &str, artist: &str, duration_ms: i64) -> Option<String> {
    let clean = clean_title(title);
    let primary = primary_artist(artist);
    let path = format!(
        "/api/search?track_name={}&artist_name={}",
        url_encode(&clean),
        url_encode(&primary)
    );

    let body = winhttp_get_https("lrclib.net", &path)?;
    let entries: Vec<LrcLibEntry> = serde_json::from_str(&body).ok()?;
    let target_sec = duration_ms as f64 / 1000.0;

    let mut best: Option<(f64, String)> = None;
    for entry in entries {
        let Some(lrc) = entry.synced_lyrics.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let diff = if target_sec >= 5.0 {
            entry.duration.map(|d| (d - target_sec).abs()).unwrap_or(0.0)
        } else {
            0.0
        };
        if best.as_ref().map(|(bd, _)| diff < *bd).unwrap_or(true) {
            best = Some((diff, lrc));
        }
    }

    match best {
        Some((diff, lrc)) if target_sec < 5.0 || diff <= 8.0 => Some(lrc),
        _ => None,
    }
}

fn winhttp_get_https(host: &str, path: &str) -> Option<String> {
    unsafe {
        let ua = to_wide_null(concat!("Nuggetly/", env!("CARGO_PKG_VERSION")));
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }

        let host_w = to_wide_null(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), 443, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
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
            return None;
        }

        let ok = WinHttpSendRequest(
            h_request,
            None,
            None,
            0,
            0,
            0,
        )
        .is_ok()
            && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok();

        let mut result = None;
        if ok {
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

            if status_ok && status_code == 200 {
                let mut bytes = Vec::with_capacity(4096);
                loop {
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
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
                        break;
                    }
                    bytes.truncate(start + read as usize);
                    if bytes.len() > 512 * 1024 {
                        break;
                    }
                }
                result = String::from_utf8(bytes).ok();
            }
        }

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);
        result
    }
}

pub fn parse_lrc(lrc: &str) -> Option<SyncedLyrics> {
    let mut lines = Vec::new();
    for raw in lrc.lines() {
        let mut rest = raw;
        let mut timestamps = Vec::new();
        while let Some(open) = rest.find('[') {
            if open > 0 && !rest[..open].trim().is_empty() {
                break;
            }
            let after_open = &rest[open + 1..];
            let Some(close) = after_open.find(']') else {
                break;
            };
            let tag = &after_open[..close];
            if let Some(ms) = parse_timestamp_ms(tag) {
                timestamps.push(ms);
                rest = &after_open[close + 1..];
            } else {
                break;
            }
        }
        if timestamps.is_empty() {
            continue;
        }
        let text = rest.trim().to_string();
        for t in timestamps {
            lines.push(LyricLine {
                time_ms: t,
                text: text.clone(),
            });
        }
    }

    if lines.is_empty() {
        return None;
    }
    lines.sort_by_key(|l| l.time_ms);
    Some(SyncedLyrics { lines })
}

fn parse_timestamp_ms(tag: &str) -> Option<i64> {
    let (min_s, sec_part) = tag.split_once(':')?;
    let minutes: i64 = min_s.parse().ok()?;
    let (sec_s, frac_s) = match sec_part.split_once('.') {
        Some((s, f)) => (s, Some(f)),
        None => (sec_part, None),
    };
    let seconds: i64 = sec_s.parse().ok()?;
    let ms: i64 = match frac_s {
        Some(f) if f.len() == 1 => f.parse::<i64>().ok()? * 100,
        Some(f) if f.len() == 2 => f.parse::<i64>().ok()? * 10,
        Some(f) if f.len() >= 3 => f[..3].parse::<i64>().ok()?,
        _ => 0,
    };
    Some(minutes * 60_000 + seconds * 1_000 + ms)
}

fn clean_title(title: &str) -> String {
    let mut s = title.trim().to_string();
    for sep in [" - remaster", " - radio edit", " - single version", " - live", " (feat.", " (ft.", " (explicit", " [remaster"] {
        if let Some(idx) = s.to_lowercase().find(sep) {
            if idx >= 2 {
                s.truncate(idx);
                s = s.trim().to_string();
            }
        }
    }
    s
}

fn primary_artist(artist: &str) -> String {
    artist
        .split([',', ';'])
        .next()
        .unwrap_or(artist)
        .trim()
        .to_string()
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(hex_digit(b >> 4));
                out.push(hex_digit(b & 0x0F));
            }
        }
    }
    out
}

fn hex_digit(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        _ => (b'A' + (n - 10)) as char,
    }
}

fn fnv1a_hex(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}
