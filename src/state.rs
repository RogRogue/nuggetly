use std::sync::Arc;
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

// Custom UI thread notification messages
pub const WM_TRAY_ICON: u32 = WM_APP + 1;
pub const WM_APP_TRACK_UPDATED: u32 = WM_APP + 10;
pub const WM_APP_TIMELINE_UPDATED: u32 = WM_APP + 11;
pub const WM_APP_LYRICS_UPDATED: u32 = WM_APP + 12;
pub const WM_APP_UPDATE_CHANGED: u32 = WM_APP + 13;
pub const WM_APP_SHOW_SETTINGS: u32 = WM_APP + 14;
pub const WM_APP_SETTINGS_IPC: u32 = WM_APP + 15;
pub const WM_APP_VISUALIZER_UPDATED: u32 = WM_APP + 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RepeatMode {
    #[default]
    None,
    Track,
    List,
}

impl RepeatMode {
    /// UX cycle order: off -> repeat list -> repeat track -> off.
    pub fn next(self) -> Self {
        match self {
            Self::None => Self::List,
            Self::List => Self::Track,
            Self::Track => Self::None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TrackInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub duration_ms: i64,
    pub position_ms: i64,
    pub last_updated: Instant,
    pub thumbnail_bytes: Option<Arc<Vec<u8>>>,
    pub is_active: bool,
    pub source_app_token: String,
    pub shuffle_active: bool,
    pub shuffle_enabled: bool,
    pub repeat_mode: RepeatMode,
    pub repeat_enabled: bool,
}

impl TrackInfo {
    pub fn inactive() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            is_playing: false,
            duration_ms: 0,
            position_ms: 0,
            last_updated: Instant::now(),
            thumbnail_bytes: None,
            is_active: false,
            source_app_token: String::new(),
            shuffle_active: false,
            shuffle_enabled: false,
            repeat_mode: RepeatMode::None,
            repeat_enabled: false,
        }
    }

    pub fn track_key(&self) -> String {
        format!(
            "{}|{}",
            self.artist.trim().to_lowercase(),
            self.title.trim().to_lowercase()
        )
    }

    pub fn interpolated_position_ms(&self) -> i64 {
        if !self.is_active {
            return 0;
        }
        if !self.is_playing {
            return self.position_ms.max(0);
        }
        let elapsed = self.last_updated.elapsed().as_millis() as i64;
        let mut pos = self.position_ms.saturating_add(elapsed).max(0);
        if self.duration_ms > 0 && pos > self.duration_ms {
            pos = self.duration_ms;
        }
        pos
    }
}

#[derive(Clone, Debug)]
pub struct LyricLine {
    pub time_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct SyncedLyrics {
    pub lines: Vec<LyricLine>,
}

pub enum AppEvent {
    TrackChanged(TrackInfo),
    TimelineChanged {
        position_ms: i64,
        duration_ms: i64,
        is_playing: bool,
        at: Instant,
    },
    LyricsLoaded {
        track_key: String,
        lyrics: Option<Arc<SyncedLyrics>>,
    },
    SessionsDiscovered(Vec<String>),
    UpdateStatusChanged {
        status: crate::updater::UpdateStatus,
        last_check_unix: Option<u64>,
        manual: bool,
    },
    UpdateReadyToRestart {
        exe_path: std::path::PathBuf,
        args: Vec<String>,
    },
    VisualizerLevels([f32; crate::visualizer::BAR_COUNT]),
}

pub fn format_time_ms(ms: i64) -> String {
    let total_sec = (ms.max(0) / 1000) as u64;
    let hours = total_sec / 3600;
    let minutes = (total_sec % 3600) / 60;
    let seconds = total_sec % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn create_preview_album_art() -> Arc<Vec<u8>> {
    // Generate a 64x64 uncompressed BMP in memory (WIC decodes BMP natively, zero extra deps).
    const W: usize = 64;
    const H: usize = 64;
    const HEADER_SIZE: usize = 54;
    let pixel_bytes = W * H * 4;
    let file_size = HEADER_SIZE + pixel_bytes;
    let mut bmp = vec![0u8; file_size];

    bmp[0] = b'B';
    bmp[1] = b'M';
    bmp[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
    bmp[14..18].copy_from_slice(&(40u32).to_le_bytes());
    bmp[18..22].copy_from_slice(&(W as i32).to_le_bytes());
    bmp[22..26].copy_from_slice(&(H as i32).to_le_bytes());
    bmp[26..28].copy_from_slice(&(1u16).to_le_bytes());
    bmp[28..30].copy_from_slice(&(32u16).to_le_bytes());
    bmp[34..38].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());

    for y in 0..H {
        for x in 0..W {
            let t = (x + y) as f64 / (W + H) as f64;
            let mut r = 29.0 + (118.0 - 29.0) * t;
            let mut g = 36.0 + (52.0 - 36.0) * t;
            let mut b = 56.0 + (92.0 - 56.0) * t;

            let dx = x as f64 - 31.5;
            let dy = y as f64 - 31.5;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist < 20.0 {
                r = r * 0.65 + 232.0 * 0.35;
                g = g * 0.65 + 168.0 * 0.35;
                b = b * 0.65 + 76.0 * 0.35;
            }
            if dist < 8.5 {
                r = 246.0;
                g = 242.0;
                b = 234.0;
            }

            let row = (H - 1) - y;
            let idx = HEADER_SIZE + (row * W + x) * 4;
            bmp[idx] = b.clamp(0.0, 255.0) as u8;
            bmp[idx + 1] = g.clamp(0.0, 255.0) as u8;
            bmp[idx + 2] = r.clamp(0.0, 255.0) as u8;
            bmp[idx + 3] = 255;
        }
    }

    Arc::new(bmp)
}
