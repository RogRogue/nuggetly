use crate::state::{AppEvent, WM_APP_VISUALIZER_UPDATED};
use std::f32::consts::PI;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{
    eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Number of logarithmic frequency bands, matching FluentFlyout's default bar count.
pub const BAR_COUNT: usize = 10;

const TARGET_FPS: u32 = 30;
const FRAME_MS: u64 = 1000 / TARGET_FPS as u64;
const FFT_SIZE: usize = 2048;
const MIN_FREQ_HZ: f32 = 40.0;
const MAX_FREQ_HZ: f32 = 8000.0;
const MIN_DB: f32 = -60.0;
const MAX_DB: f32 = -5.0;
/// Coherent gain of the 4-term Blackman-Harris window used for the FFT.
const WINDOW_COHERENT_GAIN: f32 = 0.35875;
/// Interval between probes to recover real WASAPI loopback after falling back to synthetic bars.
const LOOPBACK_RECOVERY_INTERVAL: Duration = Duration::from_secs(10);

fn blackman_harris_window() -> &'static [f32; FFT_SIZE] {
    static WINDOW: OnceLock<[f32; FFT_SIZE]> = OnceLock::new();
    WINDOW.get_or_init(|| {
        let mut table = [0.0f32; FFT_SIZE];
        let denom = (FFT_SIZE as f32 - 1.0).max(1.0);
        for (i, slot) in table.iter_mut().enumerate() {
            let t = 2.0 * PI * i as f32 / denom;
            *slot = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos()
                - 0.01168 * (3.0 * t).cos();
        }
        table
    })
}

#[derive(Clone, Copy, Debug)]
struct BandSpec {
    start_bin: usize,
    end_bin: usize,
    tilt: f32,
}

fn build_band_specs(sample_rate: u32, fft_len: usize) -> [BandSpec; BAR_COUNT] {
    let mut specs = [BandSpec {
        start_bin: 1,
        end_bin: 1,
        tilt: 1.0,
    }; BAR_COUNT];
    if sample_rate == 0 || fft_len < 2 {
        return specs;
    }
    let freq_per_bin = sample_rate as f32 / fft_len as f32;
    let max_freq = MAX_FREQ_HZ.min(sample_rate as f32 * 0.45).max(MIN_FREQ_HZ * 2.0);
    let half = fft_len / 2;
    let ratio = max_freq / MIN_FREQ_HZ;
    for (i, spec) in specs.iter_mut().enumerate() {
        let start_freq = MIN_FREQ_HZ * ratio.powf(i as f32 / BAR_COUNT as f32);
        let end_freq = MIN_FREQ_HZ * ratio.powf((i + 1) as f32 / BAR_COUNT as f32);
        let start_bin = ((start_freq / freq_per_bin).ceil() as usize).max(1);
        let end_bin = ((end_freq / freq_per_bin).ceil() as usize)
            .max(start_bin + 1)
            .min(half);
        // Gentle high-frequency tilt (+~21 dB across the band range) compensates
        // the natural rolloff of music without amplifying the noise floor.
        let progress = i as f32 / (BAR_COUNT as f32 - 1.0).max(1.0);
        *spec = BandSpec {
            start_bin,
            end_bin,
            tilt: 1.0 + progress * 12.0,
        };
    }
    specs
}

/// Calm, symmetric static levels used when reduced motion is enabled.
pub fn static_levels() -> [f32; BAR_COUNT] {
    [0.16, 0.30, 0.48, 0.66, 0.82, 0.82, 0.66, 0.48, 0.30, 0.16]
}

pub enum VisualizerCommand {
    Set { enabled: bool, synthetic: bool },
}

#[derive(Clone)]
pub struct VisualizerHandle {
    tx: Sender<VisualizerCommand>,
}

impl VisualizerHandle {
    pub fn set_enabled(&self, enabled: bool, synthetic: bool) {
        if self
            .tx
            .send(VisualizerCommand::Set {
                enabled,
                synthetic,
            })
            .is_err()
        {
            log::warn!(target: "visualizer", "visualizer worker is not running; command dropped");
        }
    }
}

pub fn start_visualizer_service(notify_hwnd: HWND, event_tx: Sender<AppEvent>) -> VisualizerHandle {
    let (tx, rx) = mpsc::channel();
    let hwnd_bits = notify_hwnd.0 as isize;
    if let Err(err) = thread::Builder::new()
        .name("visualizer-worker".into())
        .spawn(move || {
            unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    log::warn!(target: "visualizer", "visualizer worker CoInitializeEx failed");
                }
            }
            run_worker(rx, hwnd_bits, event_tx);
            unsafe {
                CoUninitialize();
            }
        })
    {
        log::error!(target: "visualizer", "failed to spawn visualizer worker: {err}");
    }
    VisualizerHandle { tx }
}

fn run_worker(rx: Receiver<VisualizerCommand>, hwnd_bits: isize, event_tx: Sender<AppEvent>) {
    let mut enabled = false;
    let mut forced_synthetic = false;
    let mut fallback_synthetic = false;
    let mut next_recovery_probe = Instant::now();
    let mut captures = CaptureSet::new();
    let mut levels = [0.0f32; BAR_COUNT];
    let mut phase = 0.0f32;
    let mut had_content = false;
    let mut init_failures = 0u32;

    loop {
        if !enabled {
            match rx.recv() {
                Ok(VisualizerCommand::Set {
                    enabled: true,
                    synthetic,
                }) => {
                    enabled = true;
                    forced_synthetic = synthetic;
                    fallback_synthetic = false;
                    captures.clear();
                    levels = [0.0; BAR_COUNT];
                    phase = 0.0;
                    had_content = false;
                    init_failures = 0;
                }
                Ok(VisualizerCommand::Set { enabled: false, .. }) => {}
                Err(_) => break,
            }
            continue;
        }

        let mut stop = false;
        loop {
            match rx.try_recv() {
                Ok(VisualizerCommand::Set {
                    enabled: e,
                    synthetic,
                }) => {
                    if !e {
                        stop = true;
                        break;
                    }
                    if synthetic != forced_synthetic {
                        forced_synthetic = synthetic;
                        fallback_synthetic = false;
                        init_failures = 0;
                        if forced_synthetic {
                            captures.clear();
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    stop = true;
                    break;
                }
            }
        }
        if stop {
            enabled = false;
            captures.clear();
            forced_synthetic = false;
            fallback_synthetic = false;
            levels = [0.0; BAR_COUNT];
            had_content = false;
            continue;
        }

        let frame_start = Instant::now();
        if fallback_synthetic && !forced_synthetic && Instant::now() >= next_recovery_probe {
            captures.refresh();
            if !captures.is_empty() {
                log::info!(target: "visualizer", "WASAPI loopback endpoint recovered; leaving synthetic fallback");
                fallback_synthetic = false;
                init_failures = 0;
            } else {
                next_recovery_probe = Instant::now() + LOOPBACK_RECOVERY_INTERVAL;
            }
        }

        let current = if forced_synthetic || fallback_synthetic {
            phase += 1.0 / TARGET_FPS as f32;
            synthetic_levels(phase)
        } else {
            if captures.due_for_refresh() {
                captures.refresh();
            }
            if captures.is_empty() {
                init_failures += 1;
                if init_failures == 1 {
                    log::warn!(target: "visualizer", "no usable WASAPI loopback endpoint detected");
                }
                if init_failures > TARGET_FPS / 2 {
                    // No usable render endpoint: fall back to a subtle synthetic
                    // animation and probe periodically in case a device returns.
                    log::info!(target: "visualizer", "visualizer falling back to synthetic bars");
                    fallback_synthetic = true;
                    next_recovery_probe = Instant::now() + LOOPBACK_RECOVERY_INTERVAL;
                }
                [0.0; BAR_COUNT]
            } else {
                init_failures = 0;
                let (_frames, out) = captures.capture_levels();
                out
            }
        };

        // FluentFlyout-style smoothing: snap up quickly, ease down slowly.
        for i in 0..BAR_COUNT {
            if current[i] > levels[i] {
                levels[i] = current[i];
            } else {
                levels[i] = levels[i] * 0.8 + current[i] * 0.2;
                if levels[i] < 0.003 {
                    levels[i] = 0.0;
                }
            }
        }

        let has_content = levels.iter().any(|v| *v > 0.01);
        if has_content || had_content {
            if event_tx
                .send(AppEvent::VisualizerLevels(levels))
                .is_err()
            {
                log::debug!(target: "visualizer", "UI event channel closed; dropping levels");
            }
            unsafe {
                if let Err(err) = PostMessageW(
                    HWND(hwnd_bits as *mut _),
                    WM_APP_VISUALIZER_UPDATED,
                    WPARAM(0),
                    LPARAM(0),
                ) {
                    log::debug!(target: "visualizer", "failed to notify UI of levels: {err}");
                }
            }
            had_content = has_content;
        }

        let elapsed = frame_start.elapsed();
        let frame = Duration::from_millis(FRAME_MS);
        if elapsed < frame {
            thread::sleep(frame - elapsed);
        }
    }
}

/// Subtle smooth synthetic animation used in preview mode or when playback
/// devices/loopback capture are unavailable.
fn synthetic_levels(phase: f32) -> [f32; BAR_COUNT] {
    let mut out = [0.0f32; BAR_COUNT];
    let mid = (BAR_COUNT as f32 - 1.0) * 0.5;
    let half = (BAR_COUNT as f32 * 0.5).max(1.0);
    for (i, slot) in out.iter_mut().enumerate() {
        let p = i as f32;
        let wave = 0.42
            + 0.22 * (phase * 2.1 + p * 0.55).sin()
            + 0.14 * (phase * 3.7 - p * 0.92).sin()
            + 0.08 * (phase * 5.3 + p * 1.31).sin();
        let center = 1.0 - ((p - mid).abs() / half).clamp(0.0, 1.0);
        *slot = (wave * (0.55 + 0.45 * center)).clamp(0.08, 0.92);
    }
    out
}

enum SampleFormat {
    F32,
    I16,
    I32,
}

struct LoopbackCapture {
    device_id: String,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    format: SampleFormat,
    channels: usize,
    band_specs: [BandSpec; BAR_COUNT],
    ring: Vec<f32>,
    ring_pos: usize,
    scratch_re: Vec<f32>,
    scratch_im: Vec<f32>,
    has_signal: bool,
    last_levels: [f32; BAR_COUNT],
}

impl LoopbackCapture {
    unsafe fn new_for_device(device: &IMMDevice, device_id: String) -> windows::core::Result<Self> {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let mix_ptr = client.GetMixFormat()?;
        if mix_ptr.is_null() {
            return Err(windows::core::Error::from(E_FAIL));
        }

        let fmt = *mix_ptr;
        let mut tag = fmt.wFormatTag;
        if tag == 0xFFFE {
            // WAVEFORMATEXTENSIBLE: SubFormat GUID starts at byte offset 24.
            let base = mix_ptr as *const u8;
            let mut tag_bytes = [0u8; 4];
            std::ptr::copy_nonoverlapping(base.add(24), tag_bytes.as_mut_ptr(), 4);
            tag = u32::from_le_bytes(tag_bytes) as u16;
        }
        let channels = fmt.nChannels as usize;
        let sample_rate = fmt.nSamplesPerSec;
        let format = match (tag, fmt.wBitsPerSample) {
            (3, 32) => SampleFormat::F32,
            (1, 16) => SampleFormat::I16,
            (1, 32) => SampleFormat::I32,
            _ => {
                CoTaskMemFree(Some(mix_ptr as *const _));
                return Err(windows::core::Error::from(E_FAIL));
            }
        };
        if channels == 0 {
            CoTaskMemFree(Some(mix_ptr as *const _));
            return Err(windows::core::Error::from(E_FAIL));
        }

        let init = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            10_000_000,
            0,
            mix_ptr,
            None,
        );
        CoTaskMemFree(Some(mix_ptr as *const _));
        init?;

        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        Ok(Self {
            device_id,
            client,
            capture,
            format,
            channels,
            band_specs: build_band_specs(sample_rate, FFT_SIZE),
            ring: vec![0.0; FFT_SIZE],
            ring_pos: 0,
            scratch_re: vec![0.0; FFT_SIZE],
            scratch_im: vec![0.0; FFT_SIZE],
            has_signal: false,
            last_levels: [0.0; BAR_COUNT],
        })
    }

    fn push_sample(&mut self, sample: f32) {
        if sample != 0.0 {
            self.has_signal = true;
        }
        self.ring[self.ring_pos] = sample;
        self.ring_pos = (self.ring_pos + 1) % FFT_SIZE;
    }

    unsafe fn drain_packets(&mut self) -> Result<usize, ()> {
        let mut total_frames = 0usize;
        loop {
            let packet_frames = match self.capture.GetNextPacketSize() {
                Ok(n) => n,
                Err(_) => return Err(()),
            };
            if packet_frames == 0 {
                break;
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            if self
                .capture
                .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                .is_err()
            {
                return Err(());
            }
            if frames == 0 {
                let _ = self.capture.ReleaseBuffer(0);
                continue;
            }
            let silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
            if silent || data.is_null() {
                for _ in 0..frames {
                    self.push_sample(0.0);
                }
            } else {
                let channels = self.channels;
                // Downmix the front L/R pair; virtual 7.1 devices often leave the
                // remaining channels silent, which would otherwise dilute the level.
                let mix_channels = channels.min(2).max(1);
                match self.format {
                    SampleFormat::F32 => {
                        let ptr = data as *const f32;
                        for f in 0..frames as usize {
                            let base = f * channels;
                            let mut sum = 0.0f32;
                            for c in 0..mix_channels {
                                sum += *ptr.add(base + c);
                            }
                            self.push_sample(sum / mix_channels as f32);
                        }
                    }
                    SampleFormat::I16 => {
                        let ptr = data as *const i16;
                        for f in 0..frames as usize {
                            let base = f * channels;
                            let mut sum = 0.0f32;
                            for c in 0..mix_channels {
                                sum += *ptr.add(base + c) as f32 / 32768.0;
                            }
                            self.push_sample(sum / mix_channels as f32);
                        }
                    }
                    SampleFormat::I32 => {
                        let ptr = data as *const i32;
                        for f in 0..frames as usize {
                            let base = f * channels;
                            let mut sum = 0.0f32;
                            for c in 0..mix_channels {
                                sum += *ptr.add(base + c) as f32 / 2_147_483_648.0;
                            }
                            self.push_sample(sum / mix_channels as f32);
                        }
                    }
                }
            }
            let _ = self.capture.ReleaseBuffer(frames);
            total_frames += frames as usize;
        }
        Ok(total_frames)
    }

    fn capture_levels(&mut self) -> Result<usize, ()> {
        self.has_signal = false;
        let frames = unsafe { self.drain_packets() }?;
        if frames == 0 || !self.has_signal {
            self.last_levels = [0.0; BAR_COUNT];
            return Ok(frames);
        }
        let window = blackman_harris_window();
        for i in 0..FFT_SIZE {
            let idx = (self.ring_pos + i) % FFT_SIZE;
            self.scratch_re[i] = self.ring[idx] * window[i];
            self.scratch_im[i] = 0.0;
        }
        fft_in_place(&mut self.scratch_re, &mut self.scratch_im);
        self.last_levels =
            compute_bands_with_specs(&self.scratch_re, &self.scratch_im, &self.band_specs);
        Ok(frames)
    }
}

unsafe fn device_id(device: &IMMDevice) -> String {
    match device.GetId() {
        Ok(p) => {
            let mut len = 0usize;
            while *p.0.add(len) != 0 {
                len += 1;
            }
            let id = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len));
            CoTaskMemFree(Some(p.0 as *const _));
            id
        }
        Err(_) => String::new(),
    }
}

/// Captures audio from every active render endpoint simultaneously.
/// Per-app output routing (e.g. SteelSeries Sonar, HyperX headphones plus a
/// virtual sink) can send media playback to a non-default endpoint, so relying
/// only on the default device produces silent bars. Combining all active
/// endpoints guarantees the audio being heard is represented.
struct CaptureSet {
    enumerator: Option<IMMDeviceEnumerator>,
    endpoints: Vec<LoopbackCapture>,
    next_refresh: Instant,
}

impl CaptureSet {
    fn new() -> Self {
        Self {
            enumerator: None,
            endpoints: Vec::new(),
            next_refresh: Instant::now(),
        }
    }

    fn clear(&mut self) {
        self.endpoints.clear();
        self.next_refresh = Instant::now();
    }

    fn is_empty(&self) -> bool {
        self.endpoints.is_empty()
    }

    fn due_for_refresh(&self) -> bool {
        Instant::now() >= self.next_refresh
    }

    fn refresh(&mut self) {
        let mut active: Vec<(String, IMMDevice)> = Vec::new();
        unsafe {
            if self.enumerator.is_none() {
                self.enumerator = CoCreateInstance::<_, IMMDeviceEnumerator>(
                    &MMDeviceEnumerator,
                    None,
                    CLSCTX_ALL,
                )
                .ok();
            }
            if let Some(ref enumerator) = self.enumerator {
                if let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
                    if let Ok(count) = collection.GetCount() {
                        for i in 0..count {
                            if let Ok(device) = collection.Item(i) {
                                let id = device_id(&device);
                                if !id.is_empty() {
                                    active.push((id, device));
                                }
                            }
                        }
                    }
                } else {
                    self.enumerator = None;
                }
            }
        }

        let mut old = std::mem::take(&mut self.endpoints);
        let mut next = Vec::with_capacity(active.len());
        for (id, device) in active {
            if let Some(pos) = old.iter().position(|c| c.device_id == id) {
                let cap = old.swap_remove(pos);
                next.push(cap);
            } else if let Ok(cap) = unsafe { LoopbackCapture::new_for_device(&device, id.clone()) } {
                next.push(cap);
            }
        }
        self.endpoints = next;
        let interval = if self.endpoints.is_empty() {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(5000)
        };
        self.next_refresh = Instant::now() + interval;
    }

    fn capture_levels(&mut self) -> (usize, [f32; BAR_COUNT]) {
        let mut total_frames = 0usize;
        let mut combined = [0.0f32; BAR_COUNT];
        let mut i = 0usize;
        let mut had_error = false;
        while i < self.endpoints.len() {
            match self.endpoints[i].capture_levels() {
                Ok(frames) => {
                    total_frames += frames;
                    for band in 0..BAR_COUNT {
                        let value = self.endpoints[i].last_levels[band];
                        if value > combined[band] {
                            combined[band] = value;
                        }
                    }
                    i += 1;
                }
                Err(()) => {
                    self.endpoints.remove(i);
                    had_error = true;
                }
            }
        }
        if had_error {
            // Re-enumerate immediately on next frame when an endpoint disappears or invalidates.
            self.next_refresh = Instant::now();
        }
        (total_frames, combined)
    }
}

impl Drop for LoopbackCapture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

fn fft_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    if n < 2 || !n.is_power_of_two() {
        return;
    }
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let angle = -2.0 * PI / len as f32;
        let wlen_re = angle.cos();
        let wlen_im = angle.sin();
        let half = len / 2;
        let mut i = 0usize;
        while i < n {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let a = i + k;
                let b = a + half;
                let u_re = re[a];
                let u_im = im[a];
                let v_re = re[b] * w_re - im[b] * w_im;
                let v_im = re[b] * w_im + im[b] * w_re;
                re[a] = u_re + v_re;
                im[a] = u_im + v_im;
                re[b] = u_re - v_re;
                im[b] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                let next_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
                w_im = next_im;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Maps FFT bins into logarithmic frequency bands using precomputed bin specs.
fn compute_bands_with_specs(
    re: &[f32],
    im: &[f32],
    specs: &[BandSpec; BAR_COUNT],
) -> [f32; BAR_COUNT] {
    let mut bars = [0.0f32; BAR_COUNT];
    if re.len() < 2 {
        return bars;
    }
    let norm = 2.0 / (re.len() as f32 * WINDOW_COHERENT_GAIN);
    for (bar, spec) in bars.iter_mut().zip(specs.iter()) {
        let mut max_amp = 0.0f32;
        for bin in spec.start_bin..spec.end_bin {
            let amp = (re[bin] * re[bin] + im[bin] * im[bin]).sqrt() * norm;
            if amp > max_amp {
                max_amp = amp;
            }
        }
        max_amp *= spec.tilt;
        let db = 20.0 * max_amp.max(1e-7).log10();
        *bar = ((db - MIN_DB) / (MAX_DB - MIN_DB)).clamp(0.0, 1.0);
    }
    bars
}

/// Maps FFT bins into logarithmic frequency bands and normalizes to 0..=1.
#[cfg(test)]
fn compute_bands(re: &[f32], im: &[f32], sample_rate: u32) -> [f32; BAR_COUNT] {
    if sample_rate == 0 || re.len() < 2 {
        return [0.0; BAR_COUNT];
    }
    let specs = build_band_specs(sample_rate, re.len());
    compute_bands_with_specs(re, im, &specs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_detects_sine_bin() {
        let mut re = vec![0.0f32; 256];
        let mut im = vec![0.0f32; 256];
        let bin = 8usize;
        for (n, slot) in re.iter_mut().enumerate() {
            *slot = (2.0 * PI * bin as f32 * n as f32 / 256.0).sin();
        }
        fft_in_place(&mut re, &mut im);
        let mut peak_bin = 0usize;
        let mut peak_mag = 0.0f32;
        for b in 1..128 {
            let mag = re[b] * re[b] + im[b] * im[b];
            if mag > peak_mag {
                peak_mag = mag;
                peak_bin = b;
            }
        }
        assert_eq!(peak_bin, bin);
    }

    #[test]
    fn compute_bands_maps_low_tone_to_low_bands() {
        let sample_rate = 48_000u32;
        let freq = 110.0f32;
        let mut re = vec![0.0f32; FFT_SIZE];
        let mut im = vec![0.0f32; FFT_SIZE];
        let denom = (FFT_SIZE - 1) as f32;
        for (i, slot) in re.iter_mut().enumerate() {
            let t = 2.0 * PI * i as f32 / denom;
            let window = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos()
                - 0.01168 * (3.0 * t).cos();
            *slot = (2.0 * PI * freq * i as f32 / sample_rate as f32).sin() * 0.5 * window;
        }
        fft_in_place(&mut re, &mut im);
        let bands = compute_bands(&re, &im, sample_rate);
        for v in bands {
            assert!((0.0..=1.0).contains(&v));
        }
        assert!(bands[1] > 0.5, "low tone should light low band: {bands:?}");
        assert!(bands[9] < 0.1, "low tone should not light top band: {bands:?}");

        let silence = compute_bands(&[0.0; FFT_SIZE], &[0.0; FFT_SIZE], sample_rate);
        assert_eq!(silence, [0.0; BAR_COUNT]);
    }

    #[test]
    fn static_levels_are_within_range() {
        for v in static_levels() {
            assert!(v > 0.0 && v <= 1.0);
        }
    }

    #[test]
    fn synthetic_levels_stay_bounded() {
        for step in 0..120 {
            let levels = synthetic_levels(step as f32 / 30.0);
            for v in levels {
                assert!(v >= 0.08 && v <= 0.92);
            }
        }
    }
}
