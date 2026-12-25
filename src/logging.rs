use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use log::{Level, LevelFilter, Log, Metadata, Record};
use windows::Win32::System::SystemInformation::GetLocalTime;

const ENV_VAR: &str = "NUGGETY_LOG";
const LOG_FILE_NAME: &str = "nuggety.log";
const PREVIEW_LOG_FILE_NAME: &str = "nuggety-preview.log";
const MAX_LOG_BYTES: u64 = 1024 * 1024;

struct FileLogger {
    file: Mutex<Option<File>>,
    level: LevelFilter,
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format_record(record, &local_timestamp());
        if let Ok(mut guard) = self.file.lock() {
            if let Some(file) = guard.as_mut() {
                let _ = file.write_all(line.as_bytes());
                let _ = file.flush();
            }
        }
    }

    fn flush(&self) {}
}

fn level_tag(level: Level) -> &'static str {
    match level {
        Level::Error => "ERROR",
        Level::Warn => "WARN",
        Level::Info => "INFO",
        Level::Debug => "DEBUG",
        Level::Trace => "TRACE",
    }
}

fn local_timestamp() -> String {
    let st = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
    )
}

fn format_record(record: &Record<'_>, timestamp: &str) -> String {
    format!(
        "{} [{}] [{}] {}\n",
        timestamp,
        level_tag(record.level()),
        record.target(),
        record.args()
    )
}

/// Parses `NUGGETY_LOG` values such as `debug`, `warn`, or `off`.
fn parse_level(raw: &str) -> Option<LevelFilter> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" => Some(LevelFilter::Off),
        "error" => Some(LevelFilter::Error),
        "warn" | "warning" => Some(LevelFilter::Warn),
        "info" => Some(LevelFilter::Info),
        "debug" => Some(LevelFilter::Debug),
        "trace" => Some(LevelFilter::Trace),
        _ => None,
    }
}

fn configured_level() -> LevelFilter {
    std::env::var(ENV_VAR)
        .ok()
        .and_then(|value| parse_level(&value))
        .unwrap_or(LevelFilter::Info)
}

fn file_name(preview: bool) -> &'static str {
    if preview {
        PREVIEW_LOG_FILE_NAME
    } else {
        LOG_FILE_NAME
    }
}

pub fn log_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Nuggety").join("logs")
}

fn log_file_path(preview: bool) -> PathBuf {
    log_dir().join(file_name(preview))
}

pub fn open_log_dir() {
    let dir = log_dir();
    if let Err(err) = fs::create_dir_all(&dir) {
        log::warn!(target: "app", "failed to create logs directory {}: {err}", dir.display());
    }
    if let Err(err) = std::process::Command::new("explorer.exe").arg(&dir).spawn() {
        log::warn!(target: "app", "failed to open logs directory {}: {err}", dir.display());
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(".1");
    PathBuf::from(name)
}

fn rotate_if_needed(path: &Path, max_bytes: u64) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.len() <= max_bytes {
        return;
    }
    let backup = backup_path(path);
    let _ = fs::remove_file(&backup);
    let _ = fs::rename(path, &backup);
}

fn open_log_file(path: &Path) -> Option<File> {
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return None;
        }
    }
    rotate_if_needed(path, MAX_LOG_BYTES);
    OpenOptions::new().create(true).append(true).open(path).ok()
}

/// Initializes file logging. Safe to call once per process before any other logging.
/// Preview instances write to a separate file so they never mix with a real session.
pub fn init(preview: bool, background: bool) {
    let level = configured_level();
    let path = log_file_path(preview);
    let file = open_log_file(&path);
    let logger: &'static FileLogger = Box::leak(Box::new(FileLogger {
        file: Mutex::new(file),
        level,
    }));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(level);
    }

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_string());
        log::error!(target: "panic", "panic at {location}: {info}");
        default_hook(info);
    }));

    let mode = if preview {
        "preview"
    } else if background {
        "background"
    } else {
        "normal"
    };
    log::info!(
        target: "app",
        "--- start pid={} version={} mode={} ---",
        std::process::id(),
        env!("CARGO_PKG_VERSION"),
        mode
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nuggety-log-test-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn parses_levels_case_insensitively() {
        assert_eq!(parse_level("debug"), Some(LevelFilter::Debug));
        assert_eq!(parse_level("  WARN "), Some(LevelFilter::Warn));
        assert_eq!(parse_level("Warning"), Some(LevelFilter::Warn));
        assert_eq!(parse_level("INFO"), Some(LevelFilter::Info));
        assert_eq!(parse_level("trace"), Some(LevelFilter::Trace));
        assert_eq!(parse_level("error"), Some(LevelFilter::Error));
        assert_eq!(parse_level("off"), Some(LevelFilter::Off));
        assert_eq!(parse_level("verbose"), None);
    }

    #[test]
    fn preview_uses_separate_file_name() {
        assert_eq!(file_name(false), "nuggety.log");
        assert_eq!(file_name(true), "nuggety-preview.log");
    }

    #[test]
    fn filters_records_and_formats_lines() {
        let dir = unique_temp_dir("write");
        let path = dir.join("test.log");
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .expect("open test log");
        let logger = FileLogger {
            file: Mutex::new(Some(file)),
            level: LevelFilter::Info,
        };
        logger.log(
            &Record::builder()
                .args(format_args!("hello world"))
                .level(Level::Info)
                .target("updater")
                .build(),
        );
        logger.log(
            &Record::builder()
                .args(format_args!("hidden detail"))
                .level(Level::Debug)
                .target("updater")
                .build(),
        );
        let content = fs::read_to_string(&path).expect("read test log");
        assert!(content.contains("[INFO] [updater] hello world"));
        assert!(!content.contains("hidden detail"));
        assert_eq!(content.matches('\n').count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotates_oversized_log_and_keeps_single_backup() {
        let dir = unique_temp_dir("rotate");
        let path = dir.join("nuggety.log");
        let backup = backup_path(&path);
        fs::write(&backup, b"older backup").expect("write existing backup");
        fs::write(&path, b"0123456789").expect("write oversized log");

        rotate_if_needed(&path, 5);
        assert!(!path.exists());
        assert_eq!(fs::read(&backup).expect("read backup"), b"0123456789");

        fs::write(&path, b"tiny").expect("write small log");
        rotate_if_needed(&path, 5);
        assert_eq!(fs::read(&path).expect("read small log"), b"tiny");
        assert_eq!(fs::read(&backup).expect("read backup"), b"0123456789");
        let _ = fs::remove_dir_all(&dir);
    }
}
