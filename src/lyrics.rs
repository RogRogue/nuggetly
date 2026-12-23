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
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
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
    pub fn request(
        &self,
        title: String,
        artist: String,
        album: String,
        duration_ms: i64,
        track_key: String,
    ) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if self
            .tx
            .send(LyricsRequest {
                track_key,
                title,
                artist,
                album,
                duration_ms,
                generation: gen,
            })
            .is_err()
        {
            log::warn!(target: "lyrics", "lyrics worker is not running; request dropped");
        }
    }

    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Debug, PartialEq)]
enum FetchOutcome {
    Found(String),
    NotFound,
    TransientError,
}

struct LyricsProvider {
    host: &'static str,
    supports_search: bool,
}

const LYRICS_PROVIDERS: &[LyricsProvider] = &[
    LyricsProvider {
        host: "lrclib.net",
        supports_search: true,
    },
    LyricsProvider {
        host: "clashgram.org",
        supports_search: false,
    },
];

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
                .map(|p| PathBuf::from(p).join("Nuggety").join("lyrics-cache"));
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
                            log::debug!(target: "lyrics", "lyrics cache hit for {}", req.track_key);
                            if req.generation == gen_worker.load(Ordering::SeqCst) {
                                send_lyrics(
                                    hwnd_bits,
                                    &event_tx,
                                    req.track_key,
                                    Some(Arc::new(parsed)),
                                );
                            }
                            continue;
                        }
                    }
                }

                let outcome = fetch_with_fallback(
                    req.generation,
                    || gen_worker.load(Ordering::SeqCst),
                    |host, search| {
                        if search {
                            fetch_search_fallback(host, &req.title, &req.artist, req.duration_ms)
                        } else {
                            fetch_exact(
                                host,
                                &req.title,
                                &req.artist,
                                &req.album,
                                req.duration_ms,
                            )
                        }
                    },
                );
                let Some(outcome) = outcome else {
                    continue;
                };

                match outcome {
                    FetchOutcome::Found(raw) => {
                        if let Some(parsed) = parse_lrc(&raw) {
                            if let (Some(ref dir), Some(ref path)) = (&cache_dir, &cache_path) {
                                if let Err(err) = fs::create_dir_all(dir) {
                                    log::warn!(target: "lyrics", "failed to create lyrics cache dir: {err}");
                                }
                                if let Err(err) = fs::write(path, &raw) {
                                    log::warn!(target: "lyrics", "failed to write lyrics cache: {err}");
                                }
                            }
                            log::debug!(target: "lyrics", "lyrics fetched for {}", req.track_key);
                            send_lyrics(
                                hwnd_bits,
                                &event_tx,
                                req.track_key,
                                Some(Arc::new(parsed)),
                            );
                        } else {
                            log::warn!(target: "lyrics", "failed to parse LRC response for {}", req.track_key);
                            not_found.insert(req.track_key.clone());
                            send_lyrics(hwnd_bits, &event_tx, req.track_key, None);
                        }
                    }
                    FetchOutcome::NotFound => {
                        log::debug!(target: "lyrics", "no lyrics found for {}", req.track_key);
                        not_found.insert(req.track_key.clone());
                        send_lyrics(hwnd_bits, &event_tx, req.track_key, None);
                    }
                    FetchOutcome::TransientError => {
                        // Do not poison `not_found` on network/timeout/5xx errors so later plays retry.
                        log::warn!(target: "lyrics", "lyrics fetch failed temporarily for {}", req.track_key);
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
    if event_tx
        .send(AppEvent::LyricsLoaded { track_key, lyrics })
        .is_err()
    {
        log::debug!(target: "lyrics", "UI event channel closed; dropping lyrics result");
    }
    if hwnd_bits != 0 {
        unsafe {
            if let Err(err) = PostMessageW(
                HWND(hwnd_bits as *mut _),
                WM_APP_LYRICS_UPDATED,
                WPARAM(0),
                LPARAM(0),
            ) {
                log::debug!(target: "lyrics", "failed to notify UI of lyrics update: {err}");
            }
        }
    }
}

fn fetch_with_fallback<G, F>(
    generation: u64,
    current_generation: G,
    mut fetch: F,
) -> Option<FetchOutcome>
where
    G: Fn() -> u64,
    F: FnMut(&'static str, bool) -> FetchOutcome,
{
    let mut combined: Option<FetchOutcome> = None;
    for provider in LYRICS_PROVIDERS {
        if generation != current_generation() {
            return None;
        }
        let mut outcome = fetch(provider.host, false);
        if !matches!(outcome, FetchOutcome::Found(_)) && provider.supports_search {
            if generation != current_generation() {
                return None;
            }
            let search_outcome = fetch(provider.host, true);
            outcome = combine_outcomes(outcome, search_outcome);
        }
        combined = Some(match combined {
            Some(prev) => combine_outcomes(prev, outcome),
            None => outcome,
        });
        if matches!(combined, Some(FetchOutcome::Found(_))) {
            if generation != current_generation() {
                return None;
            }
            return combined;
        }
    }
    if generation != current_generation() {
        return None;
    }
    combined
}

fn combine_outcomes(first: FetchOutcome, second: FetchOutcome) -> FetchOutcome {
    match (first, second) {
        (FetchOutcome::Found(raw), _) | (_, FetchOutcome::Found(raw)) => {
            FetchOutcome::Found(raw)
        }
        (FetchOutcome::TransientError, _) | (_, FetchOutcome::TransientError) => {
            FetchOutcome::TransientError
        }
        _ => FetchOutcome::NotFound,
    }
}

fn fetch_exact(
    host: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration_ms: i64,
) -> FetchOutcome {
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

    let body = match winhttp_get_https(host, &path) {
        FetchOutcome::Found(b) => b,
        other => return other,
    };
    let Ok(entry) = serde_json::from_str::<LrcLibEntry>(&body) else {
        return FetchOutcome::NotFound;
    };
    match entry.synced_lyrics.filter(|s| !s.trim().is_empty()) {
        Some(lrc) => FetchOutcome::Found(lrc),
        None => FetchOutcome::NotFound,
    }
}

fn fetch_search_fallback(
    host: &str,
    title: &str,
    artist: &str,
    duration_ms: i64,
) -> FetchOutcome {
    let clean = clean_title(title);
    let primary = primary_artist(artist);
    let path = format!(
        "/api/search?track_name={}&artist_name={}",
        url_encode(&clean),
        url_encode(&primary)
    );

    let body = match winhttp_get_https(host, &path) {
        FetchOutcome::Found(b) => b,
        other => return other,
    };
    let Ok(entries) = serde_json::from_str::<Vec<LrcLibEntry>>(&body) else {
        return FetchOutcome::NotFound;
    };
    let target_sec = duration_ms as f64 / 1000.0;

    let mut best: Option<(f64, String)> = None;
    for entry in entries {
        let Some(lrc) = entry.synced_lyrics.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let diff = if target_sec >= 5.0 {
            entry
                .duration
                .map(|d| (d - target_sec).abs())
                .unwrap_or(0.0)
        } else {
            0.0
        };
        if best.as_ref().map(|(bd, _)| diff < *bd).unwrap_or(true) {
            best = Some((diff, lrc));
        }
    }

    match best {
        Some((diff, lrc)) if target_sec < 5.0 || diff <= 8.0 => FetchOutcome::Found(lrc),
        _ => FetchOutcome::NotFound,
    }
}

fn winhttp_get_https(host: &str, path: &str) -> FetchOutcome {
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
            log::debug!(target: "lyrics", "WinHttpOpen failed for {host}");
            return FetchOutcome::TransientError;
        }
        if let Err(err) = WinHttpSetTimeouts(h_session, 3_000, 3_000, 5_000, 8_000) {
            log::debug!(target: "lyrics", "WinHttpSetTimeouts failed: {err}");
        }

        let host_w = to_wide_null(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), 443, 0);
        if h_connect.is_null() {
            log::debug!(target: "lyrics", "WinHttpConnect failed for {host}");
            let _ = WinHttpCloseHandle(h_session);
            return FetchOutcome::TransientError;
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
            return FetchOutcome::TransientError;
        }

        let ok = WinHttpSendRequest(h_request, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok();

        let result = if !ok {
            FetchOutcome::TransientError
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
                log::debug!(target: "lyrics", "LRCLIB status query failed for {host}");
                FetchOutcome::TransientError
            } else if status_code == 404 {
                FetchOutcome::NotFound
            } else if status_code != 200 {
                log::debug!(target: "lyrics", "LRCLIB {host} returned HTTP {status_code}");
                FetchOutcome::TransientError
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
                    if bytes.len().saturating_add(avail as usize) > 512 * 1024 {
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
                    FetchOutcome::TransientError
                } else {
                    match String::from_utf8(bytes) {
                        Ok(s) => FetchOutcome::Found(s),
                        Err(_) => FetchOutcome::TransientError,
                    }
                }
            }
        };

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
    for sep in [
        " - remaster",
        " - radio edit",
        " - single version",
        " - live",
        " (feat.",
        " (ft.",
        " (explicit",
        " [remaster",
    ] {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn primary_hit_skips_fallback() {
        let calls = RefCell::new(Vec::new());
        let outcome = fetch_with_fallback(1, || 1, |host, search| {
            calls.borrow_mut().push((host, search));
            if host == "lrclib.net" && !search {
                FetchOutcome::Found("[00:01.00]hi".into())
            } else {
                FetchOutcome::NotFound
            }
        });
        assert_eq!(outcome, Some(FetchOutcome::Found("[00:01.00]hi".into())));
        assert_eq!(*calls.borrow(), vec![("lrclib.net", false)]);
    }

    #[test]
    fn primary_not_found_uses_fallback_exact_without_search() {
        let calls = RefCell::new(Vec::new());
        let outcome = fetch_with_fallback(1, || 1, |host, search| {
            calls.borrow_mut().push((host, search));
            if host == "clashgram.org" && !search {
                FetchOutcome::Found("[00:02.00]fallback".into())
            } else {
                FetchOutcome::NotFound
            }
        });
        assert_eq!(outcome, Some(FetchOutcome::Found("[00:02.00]fallback".into())));
        assert_eq!(
            *calls.borrow(),
            vec![
                ("lrclib.net", false),
                ("lrclib.net", true),
                ("clashgram.org", false),
            ]
        );
    }

    #[test]
    fn primary_transient_error_tries_fallback() {
        let calls = RefCell::new(Vec::new());
        let outcome = fetch_with_fallback(1, || 1, |host, search| {
            calls.borrow_mut().push((host, search));
            if host == "lrclib.net" {
                FetchOutcome::TransientError
            } else {
                FetchOutcome::Found("[00:03.00]fallback".into())
            }
        });
        assert_eq!(outcome, Some(FetchOutcome::Found("[00:03.00]fallback".into())));
        assert_eq!(
            *calls.borrow(),
            vec![
                ("lrclib.net", false),
                ("lrclib.net", true),
                ("clashgram.org", false),
            ]
        );
    }

    #[test]
    fn search_hit_skips_fallback() {
        let calls = RefCell::new(Vec::new());
        let outcome = fetch_with_fallback(1, || 1, |host, search| {
            calls.borrow_mut().push((host, search));
            if host == "lrclib.net" && search {
                FetchOutcome::Found("[00:04.00]search".into())
            } else {
                FetchOutcome::NotFound
            }
        });
        assert_eq!(outcome, Some(FetchOutcome::Found("[00:04.00]search".into())));
        assert_eq!(
            *calls.borrow(),
            vec![("lrclib.net", false), ("lrclib.net", true)]
        );
    }

    #[test]
    fn not_found_only_when_all_providers_not_found() {
        let outcome = fetch_with_fallback(1, || 1, |_, _| FetchOutcome::NotFound);
        assert_eq!(outcome, Some(FetchOutcome::NotFound));

        let mixed = fetch_with_fallback(1, || 1, |host, _| {
            if host == "lrclib.net" {
                FetchOutcome::NotFound
            } else {
                FetchOutcome::TransientError
            }
        });
        assert_eq!(mixed, Some(FetchOutcome::TransientError));

        let mixed_reverse = fetch_with_fallback(1, || 1, |host, _| {
            if host == "lrclib.net" {
                FetchOutcome::TransientError
            } else {
                FetchOutcome::NotFound
            }
        });
        assert_eq!(mixed_reverse, Some(FetchOutcome::TransientError));
    }

    #[test]
    fn stale_generation_stops_before_second_provider() {
        let current = Cell::new(1);
        let calls = Cell::new(0);
        let outcome = fetch_with_fallback(1, || current.get(), |_, _| {
            calls.set(calls.get() + 1);
            current.set(2);
            FetchOutcome::NotFound
        });
        assert_eq!(outcome, None);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn stale_generation_stops_before_search() {
        let current = Cell::new(1);
        let calls = RefCell::new(Vec::new());
        let outcome = fetch_with_fallback(1, || current.get(), |host, search| {
            calls.borrow_mut().push((host, search));
            current.set(2);
            FetchOutcome::NotFound
        });
        assert_eq!(outcome, None);
        assert_eq!(*calls.borrow(), vec![("lrclib.net", false)]);
    }
}
