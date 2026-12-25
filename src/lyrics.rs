use crate::http::{self, HttpClient, HttpError};
use crate::state::{AppEvent, LyricLine, SyncedLyrics, WM_APP_LYRICS_UPDATED};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::SystemTime;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const MAX_CACHE_FILES: usize = 500;
const PRUNE_TARGET_FILES: usize = 400;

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
            let mut http_client: Option<HttpClient> = None;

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

                if http_client.is_none() {
                    http_client = HttpClient::new([3_000, 3_000, 5_000, 8_000]).ok();
                }

                let outcome = fetch_with_fallback(
                    req.generation,
                    || gen_worker.load(Ordering::SeqCst),
                    |host, search| {
                        if search {
                            fetch_search_fallback(
                                http_client.as_ref(),
                                host,
                                &req.title,
                                &req.artist,
                                req.duration_ms,
                            )
                        } else {
                            fetch_exact(
                                http_client.as_ref(),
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
                                } else {
                                    prune_cache_dir(dir, MAX_CACHE_FILES, PRUNE_TARGET_FILES);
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
    client: Option<&HttpClient>,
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

    let body = match winhttp_get_https(client, host, &path) {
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
    client: Option<&HttpClient>,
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

    let body = match winhttp_get_https(client, host, &path) {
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

fn winhttp_get_https(client: Option<&HttpClient>, host: &str, path: &str) -> FetchOutcome {
    let response = match client {
        Some(c) => c.get(host, 443, path, None),
        None => http::get(host, 443, path, [3_000, 3_000, 5_000, 8_000], None),
    };
    let response = match response {
        Ok(response) => response,
        Err(_) => {
            log::debug!(target: "lyrics", "WinHTTP request failed for {host}");
            return FetchOutcome::TransientError;
        }
    };
    let status_code = match response.status_code() {
        Ok(code) => code,
        Err(_) => {
            log::debug!(target: "lyrics", "LRCLIB status query failed for {host}");
            return FetchOutcome::TransientError;
        }
    };
    if status_code == 404 {
        return FetchOutcome::NotFound;
    }
    if status_code != 200 {
        log::debug!(target: "lyrics", "LRCLIB {host} returned HTTP {status_code}");
        return FetchOutcome::TransientError;
    }
    match response.read_body(512 * 1024) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(FetchOutcome::Found)
            .unwrap_or(FetchOutcome::TransientError),
        Err(HttpError::BodyTooLarge | HttpError::Network) => FetchOutcome::TransientError,
    }
}

pub fn parse_lrc(lrc: &str) -> Option<SyncedLyrics> {
    let mut lines = Vec::new();
    let mut offset_ms: i64 = 0;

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
            } else if let Some(parsed_offset) = parse_offset_tag_ms(tag) {
                offset_ms = parsed_offset;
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
    if offset_ms != 0 {
        for line in &mut lines {
            // Standard LRC [offset:+ms] shifts lyrics earlier (subtracts from timestamps);
            // negative offsets delay lyrics.
            line.time_ms = line.time_ms.saturating_sub(offset_ms).max(0);
        }
    }
    lines.sort_by_key(|l| l.time_ms);
    Some(SyncedLyrics { lines })
}

fn parse_offset_tag_ms(tag: &str) -> Option<i64> {
    let (key, val) = tag.split_once(':')?;
    if !key.trim().eq_ignore_ascii_case("offset") {
        return None;
    }
    val.trim().parse::<i64>().ok()
}

fn prune_cache_dir(dir: &Path, max_files: usize, keep_files: usize) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut lrc_files: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let is_lrc = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lrc"))
            .unwrap_or(false);
        if !is_lrc {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        lrc_files.push((modified, path));
    }
    if lrc_files.len() <= max_files {
        return;
    }
    lrc_files.sort_by_key(|(modified, _)| *modified);
    let remove_count = lrc_files.len().saturating_sub(keep_files.min(max_files));
    for (_, path) in lrc_files.into_iter().take(remove_count) {
        if let Err(err) = fs::remove_file(&path) {
            log::debug!(target: "lyrics", "failed to prune cached lyric {}: {err}", path.display());
        }
    }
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

    #[test]
    fn parse_lrc_applies_offset_tag() {
        let pos = parse_lrc("[offset:+500]\n[00:00.20]early\n[00:02.00]second").unwrap();
        assert_eq!(pos.lines[0].time_ms, 0);
        assert_eq!(pos.lines[0].text, "early");
        assert_eq!(pos.lines[1].time_ms, 1500);
        assert_eq!(pos.lines[1].text, "second");

        let neg = parse_lrc("[OFFSET:-750]\n[00:01.00]delayed").unwrap();
        assert_eq!(neg.lines[0].time_ms, 1750);
    }

    #[test]
    fn prune_cache_dir_removes_oldest_lrc_files_only() {
        let dir = std::env::temp_dir().join(format!(
            "nuggety-lyrics-prune-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let keep_other = dir.join("notes.txt");
        fs::write(&keep_other, "keep").unwrap();

        for i in 0..5 {
            fs::write(dir.join(format!("track_{i}.lrc")), format!("[00:0{i}.00]line")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }

        prune_cache_dir(&dir, 3, 2);

        let remaining_lrc: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.ends_with(".lrc").then_some(name)
            })
            .collect();
        assert_eq!(remaining_lrc.len(), 2);
        assert!(remaining_lrc.contains(&"track_3.lrc".to_string()));
        assert!(remaining_lrc.contains(&"track_4.lrc".to_string()));
        assert!(keep_other.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
