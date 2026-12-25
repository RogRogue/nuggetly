use crate::app_catalog;
use crate::settings::{self, FilterMode};
use crate::state::{to_wide_null, AppEvent, RepeatMode, TrackInfo};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{PCWSTR, PWSTR};
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Media::MediaPlaybackAutoRepeatMode;
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SetForegroundWindow,
    ShowWindow, SW_RESTORE, SW_SHOW,
};

pub enum SmtcCommand {
    TogglePlayPause,
    SkipNext,
    SkipPrevious,
    ToggleShuffle,
    CycleRepeat,
    SeekMs(i64),
    FocusActiveApp,
    Refresh,
    UpdateFilter {
        enabled: bool,
        mode: FilterMode,
        apps: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug)]
struct ProcessSnapshot {
    spotify_running: bool,
    chromium_running: bool,
}

impl ProcessSnapshot {
    fn capture() -> Self {
        let mut spotify_running = false;
        let mut chromium_running = false;
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return Self {
                    spotify_running: true,
                    chromium_running: false,
                };
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if name.eq_ignore_ascii_case("Spotify.exe") {
                        spotify_running = true;
                    } else if name.eq_ignore_ascii_case("chromium.exe") {
                        chromium_running = true;
                    }
                    if spotify_running && chromium_running {
                        break;
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(snap);
        }
        Self {
            spotify_running,
            chromium_running,
        }
    }
}

#[derive(Clone)]
pub struct SmtcHandle {
    cmd_tx: Sender<SmtcCommand>,
}

impl SmtcHandle {
    pub fn send(&self, cmd: SmtcCommand) {
        if self.cmd_tx.send(cmd).is_err() {
            log::warn!(target: "smtc", "SMTC worker is not running; command dropped");
        }
    }
}

fn send_refresh(tx: &Sender<SmtcCommand>) {
    if tx.send(SmtcCommand::Refresh).is_err() {
        log::debug!(target: "smtc", "SMTC worker channel closed; refresh dropped");
    }
}

struct SessionTracker {
    manager: GlobalSystemMediaTransportControlsSessionManager,
    session: Option<GlobalSystemMediaTransportControlsSession>,
    session_media_token: Option<EventRegistrationToken>,
    session_playback_token: Option<EventRegistrationToken>,
    session_timeline_token: Option<EventRegistrationToken>,
    last_track_sig: String,
    cached_thumb: Option<Arc<Vec<u8>>>,
    last_raw_tl_ticks: i64,
    last_pos_ms: i64,
    last_dur_ms: i64,
    last_is_playing: bool,
    last_active: bool,
    attached_as_spotify_cef: bool,
    last_source_token: String,
    filter_enabled: bool,
    filter_mode: FilterMode,
    filter_apps: Vec<String>,
    last_discovered: Vec<String>,
    event_tx: Sender<AppEvent>,
    notify_hwnd_bits: isize,
}

impl SessionTracker {
    fn notify_ui(&self, msg: u32) {
        if self.notify_hwnd_bits != 0 {
            unsafe {
                if let Err(err) = PostMessageW(
                    HWND(self.notify_hwnd_bits as *mut _),
                    msg,
                    WPARAM(0),
                    LPARAM(0),
                ) {
                    log::debug!(target: "smtc", "failed to notify UI (msg={msg}): {err}");
                }
            }
        }
    }

    fn detach_session(&mut self) {
        if let Some(s) = self.session.take() {
            if let Some(tok) = self.session_media_token.take() {
                if let Err(err) = s.RemoveMediaPropertiesChanged(tok) {
                    log::debug!(target: "smtc", "RemoveMediaPropertiesChanged failed: {err}");
                }
            }
            if let Some(tok) = self.session_playback_token.take() {
                if let Err(err) = s.RemovePlaybackInfoChanged(tok) {
                    log::debug!(target: "smtc", "RemovePlaybackInfoChanged failed: {err}");
                }
            }
            if let Some(tok) = self.session_timeline_token.take() {
                if let Err(err) = s.RemoveTimelinePropertiesChanged(tok) {
                    log::debug!(target: "smtc", "RemoveTimelinePropertiesChanged failed: {err}");
                }
            }
        }
        self.last_track_sig.clear();
        self.cached_thumb = None;
        self.attached_as_spotify_cef = false;
        self.last_source_token.clear();
    }

    fn session_is_playing(s: &GlobalSystemMediaTransportControlsSession) -> bool {
        s.GetPlaybackInfo()
            .and_then(|p| p.PlaybackStatus())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false)
    }

    fn is_spotify_ghost_session(&self, raw_aumid: &str, snap: ProcessSnapshot) -> bool {
        is_spotify_ghost(
            raw_aumid,
            self.attached_as_spotify_cef,
            snap.spotify_running,
        )
    }

    fn discover_sessions(&mut self, snap: ProcessSnapshot) {
        let mut tokens: Vec<String> = Vec::new();
        if let Ok(sessions) = self.manager.GetSessions() {
            if let Ok(count) = sessions.Size() {
                for i in 0..count {
                    if let Ok(s) = sessions.GetAt(i) {
                        if let Ok(aumid) = s.SourceAppUserModelId() {
                            let raw = aumid.to_string_lossy();
                            let eff =
                                resolve_aumid(&raw, snap.spotify_running, snap.chromium_running);
                            let tok = settings::aumid_to_token(eff);
                            if !tok.is_empty() && !tokens.contains(&tok) {
                                tokens.push(tok);
                            }
                        }
                    }
                }
            }
        }
        tokens.sort();
        if tokens != self.last_discovered {
            log::debug!(target: "smtc", "discovered media sessions: {tokens:?}");
            self.last_discovered = tokens.clone();
            if self.event_tx.send(AppEvent::SessionsDiscovered(tokens)).is_err() {
                log::debug!(target: "smtc", "UI event channel closed; dropping session list");
            }
            self.notify_ui(crate::state::WM_APP_TRACK_UPDATED);
        }
    }

    fn find_best_session(
        &self,
        snap: ProcessSnapshot,
    ) -> Option<GlobalSystemMediaTransportControlsSession> {
        let sessions = self.manager.GetSessions().ok()?;
        let count = sessions.Size().ok()?;
        let mut allowed: Vec<(String, GlobalSystemMediaTransportControlsSession)> = Vec::new();
        for i in 0..count {
            if let Ok(s) = sessions.GetAt(i) {
                if let Ok(aumid) = s.SourceAppUserModelId() {
                    let aumid_s = aumid.to_string_lossy();
                    let eff = resolve_aumid(&aumid_s, snap.spotify_running, snap.chromium_running);
                    if settings::matches_filter(
                        eff,
                        self.filter_enabled,
                        self.filter_mode,
                        &self.filter_apps,
                    ) {
                        allowed.push((aumid_s, s));
                    }
                }
            }
        }
        if allowed.is_empty() {
            return None;
        }

        let current_aumid = self
            .manager
            .GetCurrentSession()
            .ok()
            .and_then(|s| s.SourceAppUserModelId().ok())
            .map(|s| s.to_string_lossy());

        if let Some(ref cur_id) = current_aumid {
            if let Some((_, s)) = allowed
                .iter()
                .find(|(id, s)| id == cur_id && Self::session_is_playing(s))
            {
                return Some(s.clone());
            }
        }
        if let Some((_, s)) = allowed.iter().find(|(_, s)| Self::session_is_playing(s)) {
            return Some(s.clone());
        }
        if let Some(ref cur_id) = current_aumid {
            if let Some((_, s)) = allowed.iter().find(|(id, _)| id == cur_id) {
                return Some(s.clone());
            }
        }
        Some(allowed.into_iter().next()?.1)
    }

    fn attach_best(&mut self, cmd_tx: &Sender<SmtcCommand>, snap: ProcessSnapshot) -> bool {
        let candidate = self.find_best_session(snap);
        let same = match (&self.session, &candidate) {
            (Some(a), Some(b)) => {
                let id_a = a
                    .SourceAppUserModelId()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                let id_b = b
                    .SourceAppUserModelId()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                id_a == id_b
            }
            (None, None) => true,
            _ => false,
        };

        if same {
            return false;
        }

        self.detach_session();

        if let Some(s) = candidate {
            let raw_id = s
                .SourceAppUserModelId()
                .map(|id| id.to_string_lossy())
                .unwrap_or_default();
            self.attached_as_spotify_cef =
                raw_id.trim().to_ascii_lowercase().starts_with("chromium.")
                    && snap.spotify_running
                    && !snap.chromium_running;
            let eff = resolve_aumid(&raw_id, snap.spotify_running, snap.chromium_running);
            self.last_source_token = settings::aumid_to_token(eff);

            let tx1 = cmd_tx.clone();
            if let Ok(tok) = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                send_refresh(&tx1);
                Ok(())
            })) {
                self.session_media_token = Some(tok);
            }

            let tx2 = cmd_tx.clone();
            if let Ok(tok) = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                send_refresh(&tx2);
                Ok(())
            })) {
                self.session_playback_token = Some(tok);
            }

            let tx3 = cmd_tx.clone();
            if let Ok(tok) = s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                send_refresh(&tx3);
                Ok(())
            })) {
                self.session_timeline_token = Some(tok);
            }

            self.session = Some(s);
        }

        true
    }

    fn emit_inactive(&mut self) {
        if self.last_active {
            self.last_active = false;
            self.last_is_playing = false;
            self.last_pos_ms = 0;
            self.last_dur_ms = 0;
            if self
                .event_tx
                .send(AppEvent::TrackChanged(TrackInfo::inactive()))
                .is_err()
            {
                log::debug!(target: "smtc", "UI event channel closed; dropping inactive track event");
            }
            self.notify_ui(crate::state::WM_APP_TRACK_UPDATED);
        }
    }

    fn toggle_shuffle(&mut self, cmd_tx: &Sender<SmtcCommand>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Ok(pb_info) = session.GetPlaybackInfo() else {
            return;
        };
        let enabled = pb_info
            .Controls()
            .ok()
            .and_then(|c| c.IsShuffleEnabled().ok())
            .unwrap_or(false);
        if !enabled {
            return;
        }
        let current = pb_info
            .IsShuffleActive()
            .ok()
            .and_then(|r| r.Value().ok())
            .unwrap_or(false);
        if let Err(err) = session
            .TryChangeShuffleActiveAsync(!current)
            .and_then(|op| op.get())
        {
            log::warn!(target: "smtc", "change shuffle failed: {err}");
        }
        self.refresh(cmd_tx);
    }

    fn cycle_repeat(&mut self, cmd_tx: &Sender<SmtcCommand>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Ok(pb_info) = session.GetPlaybackInfo() else {
            return;
        };
        let enabled = pb_info
            .Controls()
            .ok()
            .and_then(|c| c.IsRepeatEnabled().ok())
            .unwrap_or(false);
        if !enabled {
            return;
        }
        let current = pb_info
            .AutoRepeatMode()
            .ok()
            .and_then(|r| r.Value().ok())
            .map(repeat_mode_from_win)
            .unwrap_or(RepeatMode::None);
        let next = repeat_mode_to_win(current.next());
        if let Err(err) = session
            .TryChangeAutoRepeatModeAsync(next)
            .and_then(|op| op.get())
        {
            log::warn!(target: "smtc", "change repeat mode failed: {err}");
        }
        self.refresh(cmd_tx);
    }

    fn has_spotify_or_cef_session(&self) -> bool {
        let Ok(sessions) = self.manager.GetSessions() else {
            return false;
        };
        let Ok(count) = sessions.Size() else {
            return false;
        };
        for i in 0..count {
            if let Ok(s) = sessions.GetAt(i) {
                if let Ok(aumid) = s.SourceAppUserModelId() {
                    let lower = aumid.to_string_lossy().trim().to_ascii_lowercase();
                    if lower.contains("spotify") || lower.starts_with("chromium.") {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn refresh(&mut self, cmd_tx: &Sender<SmtcCommand>) {
        let snap = if self.attached_as_spotify_cef || self.has_spotify_or_cef_session() {
            ProcessSnapshot::capture()
        } else {
            ProcessSnapshot {
                spotify_running: false,
                chromium_running: false,
            }
        };
        self.discover_sessions(snap);
        self.attach_best(cmd_tx, snap);

        let Some(session) = self.session.clone() else {
            self.emit_inactive();
            return;
        };

        // Desktop Spotify can leave a ghost SMTC session after exiting.
        let aumid = session
            .SourceAppUserModelId()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        if self.is_spotify_ghost_session(&aumid, snap) {
            self.emit_inactive();
            return;
        }
        let eff = resolve_aumid(&aumid, snap.spotify_running, snap.chromium_running);
        self.last_source_token = settings::aumid_to_token(eff);

        let pb_info = match session.GetPlaybackInfo() {
            Ok(p) => p,
            Err(err) => {
                log::debug!(target: "smtc", "GetPlaybackInfo failed: {err}");
                self.emit_inactive();
                return;
            }
        };
        let status = match pb_info.PlaybackStatus() {
            Ok(st) => st,
            Err(err) => {
                log::debug!(target: "smtc", "PlaybackStatus failed: {err}");
                self.emit_inactive();
                return;
            }
        };

        if status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed
            || status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Stopped
        {
            self.emit_inactive();
            return;
        }

        let props = match session.TryGetMediaPropertiesAsync().and_then(|op| op.get()) {
            Ok(p) => p,
            Err(err) => {
                log::debug!(target: "smtc", "TryGetMediaPropertiesAsync failed: {err}");
                return;
            }
        };

        let title = props
            .Title()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();
        if title.is_empty() {
            self.emit_inactive();
            return;
        }
        let artist = props
            .Artist()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();
        let album = props
            .AlbumTitle()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();
        let is_playing = status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;

        let sig = format!("{title}\n{artist}");
        let track_changed = sig != self.last_track_sig;
        let was_playing = if self.last_active {
            Some(self.last_is_playing)
        } else {
            None
        };

        if track_changed {
            self.last_track_sig = sig;
            self.cached_thumb = read_thumbnail_bytes(&props).map(Arc::new);
            log::info!(
                target: "smtc",
                "track changed: app={} playing={is_playing}",
                self.last_source_token
            );
            log::debug!(
                target: "smtc",
                "track details: title={title:?} artist={artist:?} album={album:?}"
            );
        }

        let mut dur_ms = self.last_dur_ms;
        let mut pos_ms = self.last_pos_ms;
        let mut raw_tl_ticks = self.last_raw_tl_ticks;
        let mut anchor_instant = Instant::now();

        if let Ok(tl) = session.GetTimelineProperties() {
            if let (Ok(start), Ok(end), Ok(pos), Ok(updated)) = (
                tl.StartTime(),
                tl.EndTime(),
                tl.Position(),
                tl.LastUpdatedTime(),
            ) {
                let d_ticks = end.Duration - start.Duration;
                dur_ms = if d_ticks > 0 { d_ticks / 10_000 } else { 0 };
                let p_ms = if pos.Duration > 0 {
                    pos.Duration / 10_000
                } else {
                    0
                };
                raw_tl_ticks = updated.UniversalTime;

                if track_changed && raw_tl_ticks <= self.last_raw_tl_ticks {
                    // Stale timeline from previous track
                    pos_ms = 0;
                    anchor_instant = Instant::now();
                } else if was_playing == Some(false)
                    && is_playing
                    && raw_tl_ticks == self.last_raw_tl_ticks
                {
                    // Resumed from pause with unchanged timestamp: keep paused pos anchored at now
                    pos_ms = self.last_pos_ms;
                    anchor_instant = Instant::now();
                } else if dur_ms > 0 && p_ms > dur_ms {
                    pos_ms = 0;
                    anchor_instant = Instant::now();
                } else {
                    pos_ms = p_ms;
                    // Adjust anchor_instant backwards by how long ago SMTC reported this timestamp
                    if raw_tl_ticks > 0 {
                        let now_ft = current_filetime_100ns();
                        let age_100ns = now_ft.saturating_sub(raw_tl_ticks);
                        if age_100ns > 0 && age_100ns < 10_000_000 * 600 {
                            let age = Duration::from_nanos((age_100ns as u64) * 100);
                            if let Some(past) = Instant::now().checked_sub(age) {
                                anchor_instant = past;
                            }
                        }
                    }
                }
            }
        }

        self.last_raw_tl_ticks = raw_tl_ticks;
        self.last_dur_ms = dur_ms;
        self.last_pos_ms = pos_ms;
        self.last_is_playing = is_playing;
        self.last_active = true;

        let controls = pb_info.Controls().ok();
        let shuffle_enabled = controls
            .as_ref()
            .and_then(|c| c.IsShuffleEnabled().ok())
            .unwrap_or(false);
        let repeat_enabled = controls
            .as_ref()
            .and_then(|c| c.IsRepeatEnabled().ok())
            .unwrap_or(false);
        let shuffle_active = pb_info
            .IsShuffleActive()
            .ok()
            .and_then(|r| r.Value().ok())
            .unwrap_or(false);
        let repeat_mode = pb_info
            .AutoRepeatMode()
            .ok()
            .and_then(|r| r.Value().ok())
            .map(repeat_mode_from_win)
            .unwrap_or(RepeatMode::None);
        let (shuffle_active, repeat_mode) = effective_playback_state(
            shuffle_enabled,
            repeat_enabled,
            shuffle_active,
            repeat_mode,
        );

        let info = TrackInfo {
            title,
            artist,
            album,
            is_playing,
            duration_ms: dur_ms,
            position_ms: pos_ms,
            last_updated: anchor_instant,
            thumbnail_bytes: self.cached_thumb.clone(),
            is_active: true,
            source_app_token: self.last_source_token.clone(),
            shuffle_active,
            shuffle_enabled,
            repeat_mode,
            repeat_enabled,
        };

        if self.event_tx.send(AppEvent::TrackChanged(info)).is_err() {
            log::debug!(target: "smtc", "UI event channel closed; dropping track change event");
        }
        self.notify_ui(crate::state::WM_APP_TRACK_UPDATED);
    }
}

pub fn start_smtc_service(
    notify_hwnd: HWND,
    event_tx: Sender<AppEvent>,
    filter_enabled: bool,
    filter_mode: FilterMode,
    filter_apps: Vec<String>,
) -> SmtcHandle {
    let (cmd_tx, cmd_rx): (Sender<SmtcCommand>, Receiver<SmtcCommand>) = mpsc::channel();
    let tx_for_callbacks = cmd_tx.clone();
    let hwnd_bits = notify_hwnd.0 as isize;

    thread::Builder::new()
        .name("smtc-worker".into())
        .spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                log::warn!(target: "smtc", "SMTC worker CoInitializeEx failed");
            }

            let Ok(manager) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .and_then(|op| op.get())
            else {
                log::error!(target: "smtc", "failed to initialize SMTC session manager");
                CoUninitialize();
                return;
            };

            let tx_sessions = tx_for_callbacks.clone();
            let _sessions_tok = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
                send_refresh(&tx_sessions);
                Ok(())
            }));

            let tx_current = tx_for_callbacks.clone();
            let _current_tok =
                manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                    send_refresh(&tx_current);
                    Ok(())
                }));

            let mut tracker = SessionTracker {
                manager,
                session: None,
                session_media_token: None,
                session_playback_token: None,
                session_timeline_token: None,
                last_track_sig: String::new(),
                cached_thumb: None,
                last_raw_tl_ticks: 0,
                last_pos_ms: 0,
                last_dur_ms: 0,
                last_is_playing: false,
                last_active: false,
                attached_as_spotify_cef: false,
                last_source_token: String::new(),
                filter_enabled,
                filter_mode,
                filter_apps,
                last_discovered: Vec::new(),
                event_tx,
                notify_hwnd_bits: hwnd_bits,
            };

            tracker.refresh(&tx_for_callbacks);

            loop {
                match cmd_rx.recv_timeout(Duration::from_secs(4)) {
                    Ok(SmtcCommand::Refresh) => {
                        tracker.refresh(&tx_for_callbacks);
                    }
                    Ok(SmtcCommand::TogglePlayPause) => {
                        if let Some(s) = &tracker.session {
                            if let Err(err) =
                                s.TryTogglePlayPauseAsync().and_then(|op| op.get())
                            {
                                log::warn!(target: "smtc", "toggle play/pause failed: {err}");
                            }
                        }
                    }
                    Ok(SmtcCommand::SkipNext) => {
                        if let Some(s) = &tracker.session {
                            if let Err(err) = s.TrySkipNextAsync().and_then(|op| op.get()) {
                                log::warn!(target: "smtc", "skip next failed: {err}");
                            }
                        }
                    }
                    Ok(SmtcCommand::SkipPrevious) => {
                        if let Some(s) = &tracker.session {
                            if let Err(err) = s.TrySkipPreviousAsync().and_then(|op| op.get()) {
                                log::warn!(target: "smtc", "skip previous failed: {err}");
                            }
                        }
                    }
                    Ok(SmtcCommand::ToggleShuffle) => {
                        tracker.toggle_shuffle(&tx_for_callbacks);
                    }
                    Ok(SmtcCommand::CycleRepeat) => {
                        tracker.cycle_repeat(&tx_for_callbacks);
                    }
                    Ok(SmtcCommand::SeekMs(ms)) => {
                        let clamped = if tracker.last_dur_ms > 0 {
                            ms.clamp(0, tracker.last_dur_ms)
                        } else {
                            ms.max(0)
                        };
                        if let Some(s) = &tracker.session {
                            if let Err(err) = s
                                .TryChangePlaybackPositionAsync(clamped * 10_000)
                                .and_then(|op| op.get())
                            {
                                log::warn!(target: "smtc", "seek to {clamped}ms failed: {err}");
                            }
                            tracker.last_pos_ms = clamped;
                            if tracker
                                .event_tx
                                .send(AppEvent::TimelineChanged {
                                    position_ms: clamped,
                                    duration_ms: tracker.last_dur_ms,
                                    is_playing: tracker.last_is_playing,
                                    at: Instant::now(),
                                })
                                .is_err()
                            {
                                log::debug!(target: "smtc", "UI event channel closed; dropping timeline event");
                            }
                            tracker.notify_ui(crate::state::WM_APP_TIMELINE_UPDATED);
                        }
                    }
                    Ok(SmtcCommand::FocusActiveApp) => {
                        focus_app_window(&tracker.last_source_token);
                    }
                    Ok(SmtcCommand::UpdateFilter {
                        enabled,
                        mode,
                        apps,
                    }) => {
                        tracker.filter_enabled = enabled;
                        tracker.filter_mode = mode;
                        tracker.filter_apps = apps;
                        tracker.refresh(&tx_for_callbacks);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        // Light periodic liveness check for ghost desktop Spotify SMTC sessions
                        let raw_aumid = tracker
                            .session
                            .as_ref()
                            .and_then(|s| s.SourceAppUserModelId().ok())
                            .map(|id| id.to_string_lossy())
                            .unwrap_or_default();
                        if tracker.last_active && !raw_aumid.is_empty() {
                            if needs_spotify_liveness_check(
                                &raw_aumid,
                                tracker.attached_as_spotify_cef,
                            ) {
                                let snap = ProcessSnapshot::capture();
                                if tracker.is_spotify_ghost_session(&raw_aumid, snap) {
                                    tracker.emit_inactive();
                                }
                            }
                        } else if !tracker.last_active {
                            tracker.refresh(&tx_for_callbacks);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }

            tracker.detach_session();
            CoUninitialize();
        })
        .expect("failed to spawn smtc worker");

    SmtcHandle { cmd_tx }
}

fn read_thumbnail_bytes(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<Vec<u8>> {
    let thumb_ref = props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 10 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

fn current_filetime_100ns() -> i64 {
    use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    unsafe {
        let ft = GetSystemTimeAsFileTime();
        ((ft.dwHighDateTime as i64) << 32) | (ft.dwLowDateTime as i64)
    }
}

fn exe_name_for_token(token: &str) -> String {
    app_catalog::process_exe(token)
}

pub fn focus_app_window(app_token: &str) {
    let exe_name = exe_name_for_token(app_token);
    let pids = get_process_pids(&exe_name);
    if !pids.is_empty() {
        let found: Arc<Mutex<Option<HWND>>> = Arc::new(Mutex::new(None));
        let data = Box::into_raw(Box::new((pids, found.clone())));
        unsafe {
            if let Err(err) = EnumWindows(Some(enum_app_window), LPARAM(data as isize)) {
                log::debug!(target: "smtc", "EnumWindows (focus app) failed: {err}");
            }
            let _ = Box::from_raw(data);
        }
        let found_hwnd = found.lock().ok().and_then(|g| *g);
        if let Some(hwnd) = found_hwnd {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                if !SetForegroundWindow(hwnd).as_bool() {
                    log::debug!(target: "smtc", "SetForegroundWindow (focus app) failed");
                }
            }
            return;
        }
    }

    if app_token.is_empty() || app_token.eq_ignore_ascii_case("spotify") {
        unsafe {
            let op = to_wide_null("open");
            let uri = to_wide_null("spotify:");
            let res = ShellExecuteW(
                HWND::default(),
                PCWSTR(op.as_ptr()),
                PCWSTR(uri.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOW,
            );
            if res.0 as isize <= 32 {
                log::warn!(target: "smtc", "ShellExecuteW spotify: launch failed");
            }
        }
    }
}

pub(crate) fn repeat_mode_from_win(mode: MediaPlaybackAutoRepeatMode) -> RepeatMode {
    if mode == MediaPlaybackAutoRepeatMode::Track {
        RepeatMode::Track
    } else if mode == MediaPlaybackAutoRepeatMode::List {
        RepeatMode::List
    } else {
        RepeatMode::None
    }
}

pub(crate) fn repeat_mode_to_win(mode: RepeatMode) -> MediaPlaybackAutoRepeatMode {
    match mode {
        RepeatMode::None => MediaPlaybackAutoRepeatMode::None,
        RepeatMode::Track => MediaPlaybackAutoRepeatMode::Track,
        RepeatMode::List => MediaPlaybackAutoRepeatMode::List,
    }
}

fn effective_playback_state(
    shuffle_enabled: bool,
    repeat_enabled: bool,
    shuffle_active: bool,
    repeat_mode: RepeatMode,
) -> (bool, RepeatMode) {
    (
        shuffle_enabled && shuffle_active,
        if repeat_enabled {
            repeat_mode
        } else {
            RepeatMode::None
        },
    )
}

pub(crate) fn needs_spotify_liveness_check(
    raw_aumid: &str,
    attached_as_spotify_cef: bool,
) -> bool {
    let lower = raw_aumid.trim().to_ascii_lowercase();
    lower == "spotify.exe"
        || lower.contains("spotifyab.spotifymusic")
        || (lower.starts_with("chromium.") && attached_as_spotify_cef)
}

pub(crate) fn is_spotify_ghost(
    raw_aumid: &str,
    attached_as_spotify_cef: bool,
    spotify_running: bool,
) -> bool {
    needs_spotify_liveness_check(raw_aumid, attached_as_spotify_cef) && !spotify_running
}

/// Maps CEF-generated `Chromium.<hash>` AUMIDs produced by classic Win32 desktop Spotify
/// (`AppData\Roaming\Spotify\Spotify.exe`) to `"Spotify.exe"` when Spotify is running and
/// standalone Chromium browser is not.
pub(crate) fn resolve_aumid(raw: &str, spotify_running: bool, chromium_running: bool) -> &str {
    if raw.trim().to_ascii_lowercase().starts_with("chromium.")
        && spotify_running
        && !chromium_running
    {
        "Spotify.exe"
    } else {
        raw
    }
}

fn get_process_pids(target_exe: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case(target_exe) {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    pids
}

unsafe extern "system" fn enum_app_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let data = &*(lparam.0 as *const (Vec<u32>, Arc<Mutex<Option<HWND>>>));
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if data.0.contains(&pid) {
        let mut title_buf = [0u16; 128];
        let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut title_buf);
        if len > 0 {
            let _ = PWSTR(title_buf.as_mut_ptr());
            if let Ok(mut guard) = data.1.lock() {
                *guard = Some(hwnd);
            }
            return BOOL(0);
        }
    }
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_desktop_spotify_cef_aumid() {
        let cef = "Chromium.atuyy5x4sgu752b3snrv5qiodu";
        assert_eq!(resolve_aumid(cef, true, false), "Spotify.exe");
        assert_eq!(resolve_aumid(cef, false, false), cef);
        assert_eq!(resolve_aumid(cef, true, true), cef);
        assert_eq!(resolve_aumid("Chrome", true, false), "Chrome");
        assert_eq!(resolve_aumid("MSEdge", true, false), "MSEdge");
        assert_eq!(
            resolve_aumid("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", false, false),
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"
        );
    }

    #[test]
    fn ghost_detection_does_not_kill_other_cef_apps() {
        let cef = "Chromium.otherapp123456";
        // Attached as a non-Spotify CEF app -> NOT a ghost even when Spotify isn't running
        assert!(!is_spotify_ghost(cef, false, false));
        // Attached as Spotify CEF -> becomes ghost once Spotify exits
        assert!(is_spotify_ghost(cef, true, false));
        assert!(!is_spotify_ghost(cef, true, true));
        // Explicit Spotify AUMIDs always detect ghost when Spotify exits
        assert!(is_spotify_ghost("Spotify.exe", false, false));
        assert!(!is_spotify_ghost("Spotify.exe", false, true));
    }

    #[test]
    fn repeat_mode_cycle_order() {
        assert_eq!(RepeatMode::None.next(), RepeatMode::List);
        assert_eq!(RepeatMode::List.next(), RepeatMode::Track);
        assert_eq!(RepeatMode::Track.next(), RepeatMode::None);
    }

    #[test]
    fn repeat_mode_windows_mapping_round_trips() {
        for mode in [RepeatMode::None, RepeatMode::List, RepeatMode::Track] {
            assert_eq!(repeat_mode_from_win(repeat_mode_to_win(mode)), mode);
        }
        assert_eq!(
            repeat_mode_from_win(MediaPlaybackAutoRepeatMode(99)),
            RepeatMode::None
        );
    }

    #[test]
    fn unsupported_capabilities_suppress_state() {
        assert_eq!(
            effective_playback_state(false, false, true, RepeatMode::Track),
            (false, RepeatMode::None)
        );
        assert_eq!(
            effective_playback_state(true, true, true, RepeatMode::List),
            (true, RepeatMode::List)
        );
        assert_eq!(
            effective_playback_state(true, false, true, RepeatMode::Track),
            (true, RepeatMode::None)
        );
        assert_eq!(
            effective_playback_state(false, true, true, RepeatMode::List),
            (false, RepeatMode::List)
        );
    }
}
