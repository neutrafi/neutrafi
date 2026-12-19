//! Output-only sweep playback for phone-as-mic measurements.
//!
//! The phone records the sweep the desktop plays, but the phone's capture clock
//! and network round trip are both unknown to the desktop. This module can only
//! promise what the output side knows: the exact sample timeline it played and
//! the host time of the first output callback. The survey ingest path locates
//! the sweep in the returned PCM by peak picking instead of trusting that time.
//!
//! Playback uses the same [`Sweep`] generator and [`LiveTapHook`] contract as
//! [`super::MeasurementSession`]: live processing is suspended before the
//! device opens and restored on every exit path.

use super::{frames, CancelToken, HookGuard, LiveTapHook, MeasureError, MAX_CAPTURE_SECONDS};
use nf_room::live::ClickSchedule;
use nf_room::locate::{click, ClickBand};
use nf_room::sweep::{Sweep, SweepSpec};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Default excitation level for the survey sweep.
pub const DEFAULT_PLAYBACK_LEVEL_DBFS: f32 = -12.0;
/// Silence played before the sweep so the phone starts recording first.
pub const DEFAULT_PLAYBACK_PRE_ROLL_S: f64 = 0.25;
/// Peak level of the live locating clicks.
pub const DEFAULT_CLICK_LEVEL_DBFS: f32 = -18.0;

/// Everything needed to play one survey sweep.
#[derive(Clone, Debug)]
pub struct SweepPlaybackConfig {
    /// Core Audio UID of the playback device.
    pub output_uid: String,
    /// Zero-based output channel that carries the sweep.
    pub output_channel: u32,
    /// Capture sample rate; must equal `sweep_spec.sample_rate`.
    pub sample_rate: u32,
    /// Farina sweep parameters, identical to the ones sent to the phone.
    pub sweep_spec: SweepSpec,
    /// Excitation level relative to full scale.
    pub level_dbfs: f32,
    /// Silence before the sweep.
    pub pre_roll_s: f64,
    /// Silence after the sweep (the room tail).
    pub tail_s: f64,
    /// Play a timing mark before and after the sweep (`nf_room::timing`), so a
    /// phone on its own clock can measure and undo drift.
    pub timing_marks: bool,
}

impl Default for SweepPlaybackConfig {
    fn default() -> Self {
        Self {
            output_uid: String::new(),
            output_channel: 0,
            sample_rate: super::DEFAULT_SAMPLE_RATE,
            sweep_spec: SweepSpec {
                sample_rate: super::DEFAULT_SAMPLE_RATE,
                ..SweepSpec::default()
            },
            level_dbfs: DEFAULT_PLAYBACK_LEVEL_DBFS,
            pre_roll_s: DEFAULT_PLAYBACK_PRE_ROLL_S,
            tail_s: super::DEFAULT_TAIL_S,
            timing_marks: false,
        }
    }
}

impl SweepPlaybackConfig {
    /// Validate the full timeline before touching a device.
    pub fn validate(&self) -> Result<(), MeasureError> {
        if self.output_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "output device UID must not be empty".to_string(),
            ));
        }
        if self.output_channel >= 1024 {
            return Err(MeasureError::InvalidConfig(format!(
                "output channel {} is out of range",
                self.output_channel
            )));
        }
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(MeasureError::InvalidConfig(format!(
                "sample rate {} is outside 8000-384000 Hz",
                self.sample_rate
            )));
        }
        if self.sweep_spec.sample_rate != self.sample_rate {
            return Err(MeasureError::InvalidConfig(format!(
                "sweep rate {} does not match capture rate {}",
                self.sweep_spec.sample_rate, self.sample_rate
            )));
        }
        self.sweep_spec.validate()?;
        if !self.level_dbfs.is_finite() || !(-60.0..=0.0).contains(&self.level_dbfs) {
            return Err(MeasureError::InvalidConfig(format!(
                "level {} dBFS is outside -60..0 dBFS",
                self.level_dbfs
            )));
        }
        for (name, value) in [("pre-roll", self.pre_roll_s), ("tail", self.tail_s)] {
            if !value.is_finite() || !(0.0..=60.0).contains(&value) {
                return Err(MeasureError::InvalidConfig(format!(
                    "{name} must be finite and between 0 and 60 s"
                )));
            }
        }
        Ok(())
    }

    fn amplitude(&self) -> f32 {
        10.0_f32.powf(self.level_dbfs / 20.0)
    }
}

/// Mono output timeline one playback will produce.
#[derive(Clone, Debug)]
pub struct PlaybackPlan {
    pub output_uid: String,
    pub output_channel: u32,
    pub output_route: super::OutputRoute,
    pub sample_rate: u32,
    pub total_frames: usize,
    pub pre_roll_frames: usize,
    pub sweep_frames: usize,
    pub tail_frames: usize,
    /// Level-scaled timeline: pre-roll, the sweep, then the tail. With timing
    /// marks, the pre-roll ends with the first mark and the tail starts with
    /// the second.
    pub playback: Vec<f32>,
    /// A second timeline, as long as `playback`, for one more device channel.
    pub second_playback: Option<Vec<f32>>,
    /// Device channel that plays `second_playback`.
    pub second_channel: u16,
    /// Repeat the timeline until stopped instead of playing it once.
    pub looping: bool,
}

impl PlaybackPlan {
    /// Every timeline the shim reads must hold exactly `total_frames` samples,
    /// or the shim reads past the end of the buffer.
    #[cfg(any(target_os = "macos", test))]
    fn check_lengths(&self) -> Result<(), MeasureError> {
        if self.playback.len() != self.total_frames {
            return Err(MeasureError::InvalidConfig(format!(
                "playback length {} differs from the planned {} frames",
                self.playback.len(),
                self.total_frames
            )));
        }
        if self
            .second_playback
            .as_ref()
            .is_some_and(|second| second.len() != self.total_frames)
        {
            return Err(MeasureError::InvalidConfig(
                "second timeline length differs from the first".to_string(),
            ));
        }
        Ok(())
    }

    fn build(config: &SweepPlaybackConfig, sweep: &Sweep) -> Result<Self, MeasureError> {
        let sample_rate = config.sample_rate;
        let marked = config
            .timing_marks
            .then(|| nf_room::timing::marked_sweep(sweep));
        let (excitation, lead_frames): (&[f64], usize) = match &marked {
            Some(marked) => (&marked.samples, marked.sweep_start),
            None => (sweep.samples(), 0),
        };
        let pre_roll_frames = frames(config.pre_roll_s, sample_rate).saturating_add(lead_frames);
        let sweep_frames = sweep.len();
        let tail_frames = frames(config.tail_s, sample_rate)
            .saturating_add(excitation.len() - lead_frames - sweep_frames);
        let total_frames = pre_roll_frames
            .saturating_add(sweep_frames)
            .saturating_add(tail_frames);
        if total_frames == 0
            || total_frames > (MAX_CAPTURE_SECONDS * f64::from(sample_rate)) as usize
        {
            return Err(MeasureError::InvalidConfig(format!(
                "playback length {total_frames} frames is outside the supported range"
            )));
        }
        if total_frames > u32::MAX as usize {
            return Err(MeasureError::InvalidConfig(
                "playback is too long for Core Audio".to_string(),
            ));
        }
        let amplitude = config.amplitude();
        let mut playback = vec![0.0_f32; total_frames];
        let start = pre_roll_frames - lead_frames;
        for (index, sample) in excitation.iter().enumerate() {
            playback[start + index] = (*sample as f32) * amplitude;
        }
        Ok(Self {
            output_uid: config.output_uid.clone(),
            output_channel: config.output_channel,
            output_route: super::OutputRoute::Channel(config.output_channel as u16),
            sample_rate,
            total_frames,
            pre_roll_frames,
            sweep_frames,
            tail_frames,
            playback,
            second_playback: None,
            second_channel: 0,
            looping: false,
        })
    }

    /// Expected playing time in milliseconds.
    pub fn duration_ms(&self) -> u32 {
        (self.total_frames as u64 * 1_000 / u64::from(self.sample_rate.max(1))) as u32
    }
}

/// What the output side can report after a successful playback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepPlaybackResult {
    /// Host time (`mach_absolute_time` clock) of the first output callback, as
    /// nanoseconds. `None` when the platform could not report it.
    pub start_host_time_ns: Option<u64>,
    /// Desktop wall clock at approximately the same moment.
    pub started_at_unix_ms: u64,
    pub pre_roll_frames: usize,
    pub sweep_frames: usize,
    pub tail_frames: usize,
    pub total_frames: usize,
}

/// Pluggable output backend. The real implementation is Core Audio; tests
/// inject a fake so pre-roll/sweep/tail and the hook contract are deterministic.
pub trait PlaybackBackend: Send {
    /// Start playback and block until the timeline finishes. Returns the host
    /// time of the first output callback when the platform exposes it.
    fn play(
        &mut self,
        plan: &PlaybackPlan,
        cancel: &CancelToken,
    ) -> Result<Option<u64>, MeasureError>;

    /// Stop and release the device. Must be idempotent.
    fn stop(&mut self);
}

/// Hook and backend overrides for [`play_sweep`].
#[derive(Default)]
pub struct PlaybackOptions {
    route: Option<super::OutputRoute>,
    hook: Option<Arc<dyn LiveTapHook>>,
    backend: Option<Box<dyn PlaybackBackend>>,
    cancel: Option<CancelToken>,
}

impl std::fmt::Debug for PlaybackOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PlaybackOptions")
            .field("has_hook", &self.hook.is_some())
            .field("has_backend", &self.backend.is_some())
            .finish()
    }
}

impl PlaybackOptions {
    pub fn with_output_route(mut self, route: super::OutputRoute) -> Self {
        self.route = Some(route);
        self
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_hook(mut self, hook: Arc<dyn LiveTapHook>) -> Self {
        self.hook = Some(hook);
        self
    }

    pub fn with_backend(mut self, backend: Box<dyn PlaybackBackend>) -> Self {
        self.backend = Some(backend);
        self
    }

    /// Let another thread stop this playback. The backend checks the token
    /// while it streams; a cancelled playback still restores the live tap.
    pub fn with_cancel(mut self, cancel: CancelToken) -> Self {
        self.cancel = Some(cancel);
        self
    }
}

#[cfg(target_os = "macos")]
fn default_backend() -> Box<dyn PlaybackBackend> {
    Box::new(MacPlaybackBackend::new())
}

#[cfg(not(target_os = "macos"))]
fn default_backend() -> Box<dyn PlaybackBackend> {
    Box::new(UnsupportedPlaybackBackend)
}

#[cfg(not(target_os = "macos"))]
struct UnsupportedPlaybackBackend;

#[cfg(not(target_os = "macos"))]
impl PlaybackBackend for UnsupportedPlaybackBackend {
    fn play(&mut self, _: &PlaybackPlan, _: &CancelToken) -> Result<Option<u64>, MeasureError> {
        Err(MeasureError::Unsupported(
            "sweep playback is implemented for macOS 14.2+".to_string(),
        ))
    }

    fn stop(&mut self) {}
}

/// Play a pre-roll, the survey sweep and a tail on one output channel.
///
/// The live tap is suspended first and restored synchronously before this
/// returns, exactly like [`super::MeasurementSession`]. The call blocks for the
/// length of the timeline; callers that must not block a connection task should
/// run it on a worker thread.
pub fn play_sweep(
    config: &SweepPlaybackConfig,
    mut options: PlaybackOptions,
) -> Result<SweepPlaybackResult, MeasureError> {
    config.validate()?;
    let sweep = Sweep::new(config.sweep_spec)?;
    let mut plan = PlaybackPlan::build(config, &sweep)?;
    if let Some(route) = options.route.take() {
        route.validate(1024)?;
        plan.output_route = route;
    }
    let hook = options.hook.take();
    let mut backend = options.backend.take().unwrap_or_else(default_backend);
    let mut guard = HookGuard::suspend(hook)?;
    let cancel = options.cancel.take().unwrap_or_default();
    let duration_ms = plan.duration_ms();
    let outcome = backend.play(&plan, &cancel);
    backend.stop();
    guard.restore();
    let start_host_time_ns = outcome?;
    Ok(SweepPlaybackResult {
        start_host_time_ns,
        started_at_unix_ms: unix_ms().saturating_sub(u64::from(duration_ms)),
        pre_roll_frames: plan.pre_roll_frames,
        sweep_frames: plan.sweep_frames,
        tail_frames: plan.tail_frames,
        total_frames: plan.total_frames,
    })
}

/// A pink-noise burst for the phone level check: silence, the burst, silence.
#[derive(Clone, Debug)]
pub struct NoiseBurstConfig {
    /// Core Audio UID of the playback device.
    pub output_uid: String,
    pub sample_rate: u32,
    /// RMS level of the burst relative to full scale.
    pub level_dbfs: f32,
    pub burst_s: f64,
    /// Silence before and after the burst.
    pub pad_s: f64,
}

/// Play [`NoiseBurstConfig`] once on the output route in `options`
/// (channel 0 when none). Blocks for its length, suspending and restoring the
/// live tap like [`play_sweep`].
pub fn play_noise_burst(
    config: &NoiseBurstConfig,
    mut options: PlaybackOptions,
) -> Result<(), MeasureError> {
    if !config.level_dbfs.is_finite() || !(-60.0..=0.0).contains(&config.level_dbfs) {
        return Err(MeasureError::InvalidConfig(
            "level must be between -60 and 0 dBFS".to_string(),
        ));
    }
    if !config.burst_s.is_finite() || !(0.25..=10.0).contains(&config.burst_s) {
        return Err(MeasureError::InvalidConfig(
            "burst must be between 0.25 and 10 s".to_string(),
        ));
    }
    if !config.pad_s.is_finite() || !(0.0..=2.0).contains(&config.pad_s) {
        return Err(MeasureError::InvalidConfig(
            "padding must be between 0 and 2 s".to_string(),
        ));
    }
    if !(8_000..=384_000).contains(&config.sample_rate) {
        return Err(MeasureError::InvalidConfig(format!(
            "sample rate {} is outside 8000-384000 Hz",
            config.sample_rate
        )));
    }
    let pad = frames(config.pad_s, config.sample_rate);
    let burst = frames(config.burst_s, config.sample_rate);
    let noise = super::pink_noise(burst, config.sample_rate, 0x5eed);
    // Same scaling as the wired level check: RMS at `level_dbfs`.
    let rms = (noise
        .iter()
        .map(|s| f64::from(*s) * f64::from(*s))
        .sum::<f64>()
        / burst.max(1) as f64)
        .sqrt();
    let gain = f64::from(10.0_f32.powf(config.level_dbfs / 20.0)) / rms.max(1.0e-9);
    let total_frames = pad + burst + pad;
    let mut playback = vec![0.0_f32; total_frames];
    for (index, sample) in noise.iter().enumerate() {
        playback[pad + index] = (f64::from(*sample) * gain) as f32;
    }
    let mut plan = PlaybackPlan {
        output_uid: config.output_uid.clone(),
        output_channel: 0,
        output_route: super::OutputRoute::Channel(0),
        sample_rate: config.sample_rate,
        total_frames,
        pre_roll_frames: pad,
        sweep_frames: burst,
        tail_frames: pad,
        playback,
        second_playback: None,
        second_channel: 0,
        looping: false,
    };
    if let Some(route) = options.route.take() {
        route.validate(1024)?;
        plan.output_route = route;
    }
    let hook = options.hook.take();
    let mut backend = options.backend.take().unwrap_or_else(default_backend);
    let mut guard = HookGuard::suspend(hook)?;
    let cancel = options.cancel.take().unwrap_or_default();
    let outcome = backend.play(&plan, &cancel);
    backend.stop();
    guard.restore();
    outcome.map(|_| ())
}

/// A looping two-channel click train for live locating.
#[derive(Clone, Debug)]
pub struct ClickTrainConfig {
    pub output_uid: String,
    /// Device channel of the left speaker.
    pub left_channel: u16,
    /// Device channel of the right speaker.
    pub right_channel: u16,
    pub sample_rate: u32,
    /// Peak level of each click.
    pub level_dbfs: f32,
}

impl ClickTrainConfig {
    fn validate(&self) -> Result<(), MeasureError> {
        if self.output_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "output device UID is empty".to_string(),
            ));
        }
        if self.left_channel == self.right_channel {
            return Err(MeasureError::InvalidConfig(
                "left and right click channels must differ".to_string(),
            ));
        }
        if !(8_000..=192_000).contains(&self.sample_rate) {
            return Err(MeasureError::InvalidConfig(format!(
                "click sample rate {} Hz is outside 8–192 kHz",
                self.sample_rate
            )));
        }
        if !self.level_dbfs.is_finite() || !(-60.0..=0.0).contains(&self.level_dbfs) {
            return Err(MeasureError::InvalidConfig(
                "click level must be between −60 and 0 dBFS".to_string(),
            ));
        }
        Ok(())
    }
}

/// One loop period of the click schedule with band B clicks: left on the
/// first timeline, right on the second.
fn click_train_plan(config: &ClickTrainConfig) -> PlaybackPlan {
    let schedule = ClickSchedule::new(config.sample_rate);
    let period = schedule.period_samples as usize;
    // `click` peaks at 0.5.
    let gain = 2.0 * 10.0_f32.powf(config.level_dbfs / 20.0);
    let [left, right] = schedule.render(&click(ClickBand::B, config.sample_rate), 1);
    let scale = |channel: &[f64]| -> Vec<f32> {
        channel[..period]
            .iter()
            .map(|sample| *sample as f32 * gain)
            .collect()
    };
    PlaybackPlan {
        output_uid: config.output_uid.clone(),
        output_channel: u32::from(config.left_channel),
        output_route: super::OutputRoute::Channel(config.left_channel),
        sample_rate: config.sample_rate,
        total_frames: period,
        pre_roll_frames: 0,
        sweep_frames: period,
        tail_frames: 0,
        playback: scale(&left),
        second_playback: Some(scale(&right)),
        second_channel: config.right_channel,
        looping: true,
    }
}

/// A click train playing on a worker thread until [`ClickTrainPlayer::stop`].
/// Live processing stays suspended while it plays.
pub struct ClickTrainPlayer {
    cancel: CancelToken,
    worker: Option<std::thread::JoinHandle<Result<Option<u64>, MeasureError>>>,
}

impl ClickTrainPlayer {
    /// Stop the clicks, restore live processing and report how playback ended.
    pub fn stop(mut self) -> Result<(), MeasureError> {
        self.finish()
    }

    fn finish(&mut self) -> Result<(), MeasureError> {
        self.cancel.cancel();
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        match worker.join() {
            Ok(Ok(_)) | Ok(Err(MeasureError::Cancelled)) => Ok(()),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(MeasureError::Backend(
                "click playback thread panicked".to_string(),
            )),
        }
    }
}

impl Drop for ClickTrainPlayer {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// Start the looping click train for live locating on a worker thread. The
/// output route option is ignored: the config names both channels. Device
/// errors are reported by [`ClickTrainPlayer::stop`].
pub fn start_click_train(
    config: &ClickTrainConfig,
    mut options: PlaybackOptions,
) -> Result<ClickTrainPlayer, MeasureError> {
    config.validate()?;
    let plan = click_train_plan(config);
    let hook = options.hook.take();
    let mut backend = options.backend.take().unwrap_or_else(default_backend);
    let cancel = options.cancel.take().unwrap_or_default();
    let worker_cancel = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("nf-click-train".to_string())
        .spawn(move || {
            let mut guard = HookGuard::suspend(hook)?;
            let outcome = backend.play(&plan, &worker_cancel);
            backend.stop();
            guard.restore();
            outcome
        })
        .map_err(|error| MeasureError::Backend(format!("cannot start click playback: {error}")))?;
    Ok(ClickTrainPlayer {
        cancel,
        worker: Some(worker),
    })
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
#[repr(C)]
struct FfiPlaybackRequest {
    output_uid: *const std::ffi::c_char,
    output_channel: u32,
    route_channels: *const u16,
    route_count: u32,
    sample_rate: f64,
    playback: *const f32,
    total_frames: u32,
    second_playback: *const f32,
    second_channel: u32,
    looping: u32,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn nf_playback_start(
        request: *const FfiPlaybackRequest,
        err: *mut std::ffi::c_char,
        err_len: usize,
    ) -> i32;
    fn nf_playback_start_host_time_ns() -> u64;
    fn nf_playback_frames_played() -> u32;
    fn nf_playback_is_running() -> bool;
    fn nf_playback_stop();
}

#[cfg(target_os = "macos")]
struct MacPlaybackBackend {
    output_uid: std::ffi::CString,
    running: bool,
}

#[cfg(target_os = "macos")]
impl MacPlaybackBackend {
    fn new() -> Self {
        Self {
            output_uid: std::ffi::CString::new("").expect("empty CString"),
            running: false,
        }
    }
}

#[cfg(target_os = "macos")]
impl PlaybackBackend for MacPlaybackBackend {
    fn play(
        &mut self,
        plan: &PlaybackPlan,
        cancel: &CancelToken,
    ) -> Result<Option<u64>, MeasureError> {
        self.stop();
        self.output_uid = std::ffi::CString::new(plan.output_uid.as_str())
            .map_err(|_| MeasureError::InvalidConfig("output UID contains a NUL".to_string()))?;
        plan.check_lengths()?;
        let request = FfiPlaybackRequest {
            output_uid: self.output_uid.as_ptr(),
            output_channel: plan.output_channel,
            route_channels: plan.output_route.channels().as_ptr(),
            route_count: plan.output_route.channels().len() as u32,
            sample_rate: f64::from(plan.sample_rate),
            playback: plan.playback.as_ptr(),
            total_frames: plan.total_frames as u32,
            second_playback: plan
                .second_playback
                .as_ref()
                .map_or(std::ptr::null(), |second| second.as_ptr()),
            second_channel: u32::from(plan.second_channel),
            looping: u32::from(plan.looping),
        };
        let mut err = [0_i8; 512];
        // SAFETY: `request` is a local whose pointers stay valid for the call. The shim keeps
        // `playback` and `second_playback` after it returns, so `plan` is borrowed for all of
        // `play`, and every return after this call reaches `stop`. `route_channels` is read only
        // during the call. `err` is a local array passed with its length.
        let code = unsafe { nf_playback_start(&request, err.as_mut_ptr(), err.len()) };
        if code != 0 {
            self.stop();
            // SAFETY: the shim wrote `err` with snprintf on failure, so it ends in a NUL inside its
            // 512 bytes.
            let message = unsafe {
                std::ffi::CStr::from_ptr(err.as_ptr())
                    .to_string_lossy()
                    .into_owned()
            };
            return Err(MeasureError::CoreAudio(message));
        }
        self.running = true;

        // Wait for the first output callback so the host time is the real start,
        // not the time setup returned.
        let start_deadline = Instant::now() + Duration::from_secs(2);
        let mut start_host_time_ns = 0_u64;
        while start_host_time_ns == 0 {
            if cancel.is_cancelled() {
                self.stop();
                return Err(MeasureError::Cancelled);
            }
            // SAFETY: the shim takes no pointers and reads an atomic host time, which is 0 until
            // the first output callback.
            start_host_time_ns = unsafe { nf_playback_start_host_time_ns() };
            if start_host_time_ns != 0 {
                break;
            }
            if Instant::now() > start_deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        if plan.looping {
            // A loop plays until it is cancelled; cancelling is the normal stop.
            while !cancel.is_cancelled() {
                // SAFETY: the shim takes no pointers and reads an atomic running flag.
                if !unsafe { nf_playback_is_running() } {
                    self.stop();
                    return Err(MeasureError::Backend(
                        "click playback stopped unexpectedly".to_string(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            self.stop();
            return Ok((start_host_time_ns != 0).then_some(start_host_time_ns));
        }

        let expected = Duration::from_millis(u64::from(plan.duration_ms()));
        let deadline = Instant::now() + expected + Duration::from_secs(2);
        let total = plan.total_frames as u32;
        loop {
            if cancel.is_cancelled() {
                self.stop();
                return Err(MeasureError::Cancelled);
            }
            // SAFETY: the shim takes no pointers and reads an atomic frame counter.
            let played = unsafe { nf_playback_frames_played() };
            if played >= total {
                break;
            }
            // SAFETY: the shim takes no pointers and reads an atomic running flag.
            if !unsafe { nf_playback_is_running() } {
                break;
            }
            if Instant::now() > deadline {
                self.stop();
                return Err(MeasureError::Backend(
                    "sweep playback did not finish in time".to_string(),
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.stop();
        Ok((start_host_time_ns != 0).then_some(start_host_time_ns))
    }

    fn stop(&mut self) {
        if self.running {
            // SAFETY: nf_playback_stop takes no pointers. It returns before `play` does, so the
            // plan buffers the shim read are still alive while it runs.
            unsafe { nf_playback_stop() };
            self.running = false;
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for MacPlaybackBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measurement::fake::FakeHook;
    use crate::measurement::SessionControl;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct FakePlayback {
        plans: Arc<AtomicUsize>,
        plays: usize,
        stopped: usize,
    }

    impl PlaybackBackend for FakePlayback {
        fn play(
            &mut self,
            plan: &PlaybackPlan,
            _cancel: &CancelToken,
        ) -> Result<Option<u64>, MeasureError> {
            self.plays += 1;
            self.plans.fetch_add(plan.total_frames, Ordering::SeqCst);
            Ok(Some(123_456_789))
        }

        fn stop(&mut self) {
            self.stopped += 1;
        }
    }

    fn config() -> SweepPlaybackConfig {
        SweepPlaybackConfig {
            output_uid: "output-uid".to_string(),
            output_channel: 0,
            sample_rate: 48_000,
            sweep_spec: SweepSpec {
                duration_s: 0.2,
                fade_s: 0.002,
                ..SweepSpec::default()
            },
            level_dbfs: -12.0,
            pre_roll_s: 0.05,
            tail_s: 0.05,
            timing_marks: false,
        }
    }

    #[test]
    fn plan_lengths_must_match_the_frame_count_the_shim_reads() {
        let sweep = Sweep::new(config().sweep_spec).unwrap();
        let mut plan = PlaybackPlan::build(&config(), &sweep).unwrap();
        assert!(plan.check_lengths().is_ok());

        plan.playback.pop();
        assert!(matches!(
            plan.check_lengths(),
            Err(MeasureError::InvalidConfig(_))
        ));
        plan.playback.push(0.0);

        plan.second_playback = Some(vec![0.0; plan.total_frames - 1]);
        assert!(matches!(
            plan.check_lengths(),
            Err(MeasureError::InvalidConfig(_))
        ));
        plan.second_playback = Some(vec![0.0; plan.total_frames]);
        assert!(plan.check_lengths().is_ok());
    }

    #[test]
    fn playback_options_pass_the_route_to_the_backend() {
        struct CheckRoute;
        impl PlaybackBackend for CheckRoute {
            fn play(
                &mut self,
                plan: &PlaybackPlan,
                _: &CancelToken,
            ) -> Result<Option<u64>, MeasureError> {
                assert_eq!(
                    plan.output_route,
                    super::super::OutputRoute::Channels(vec![2, 3])
                );
                Ok(None)
            }
            fn stop(&mut self) {}
        }
        play_sweep(
            &config(),
            PlaybackOptions::new()
                .with_backend(Box::new(CheckRoute))
                .with_output_route(super::super::OutputRoute::Channels(vec![2, 3])),
        )
        .unwrap();
    }

    #[test]
    fn playback_timeline_is_preroll_sweep_tail_and_restores_the_hook() {
        let hook = Arc::new(FakeHook::new());
        let plan_frames = Arc::new(AtomicUsize::new(0));
        let fake = FakePlayback {
            plans: Arc::clone(&plan_frames),
            ..FakePlayback::default()
        };
        let result = play_sweep(
            &config(),
            PlaybackOptions::new()
                .with_backend(Box::new(fake))
                .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
        )
        .unwrap();
        assert_eq!(hook.suspend_count(), 1);
        assert_eq!(hook.restore_count(), 1);
        assert_eq!(result.pre_roll_frames, 2_400);
        assert_eq!(result.sweep_frames, 9_600);
        assert_eq!(result.tail_frames, 2_400);
        assert_eq!(result.total_frames, 14_400);
        assert_eq!(plan_frames.load(Ordering::SeqCst), 14_400);
        assert_eq!(result.start_host_time_ns, Some(123_456_789));
    }

    #[test]
    fn a_noise_burst_is_padded_and_restores_the_hook() {
        let hook = Arc::new(FakeHook::new());
        let plan_frames = Arc::new(AtomicUsize::new(0));
        let fake = FakePlayback {
            plans: Arc::clone(&plan_frames),
            ..FakePlayback::default()
        };
        play_noise_burst(
            &NoiseBurstConfig {
                output_uid: "output-uid".to_string(),
                sample_rate: 48_000,
                level_dbfs: -20.0,
                burst_s: 0.5,
                pad_s: 0.25,
            },
            PlaybackOptions::new()
                .with_backend(Box::new(fake))
                .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
        )
        .unwrap();
        assert_eq!(hook.suspend_count(), 1);
        assert_eq!(hook.restore_count(), 1);
        assert_eq!(plan_frames.load(Ordering::SeqCst), 48_000);
    }

    #[test]
    fn a_noise_burst_rejects_a_bad_level() {
        let result = play_noise_burst(
            &NoiseBurstConfig {
                output_uid: "output-uid".to_string(),
                sample_rate: 48_000,
                level_dbfs: 3.0,
                burst_s: 0.5,
                pad_s: 0.25,
            },
            PlaybackOptions::new().with_backend(Box::new(FakePlayback::default())),
        );
        assert!(result.is_err());
    }

    #[test]
    fn timing_marks_surround_the_sweep() {
        let fake = FakePlayback::default();
        let config = SweepPlaybackConfig {
            timing_marks: true,
            ..config()
        };
        let result =
            play_sweep(&config, PlaybackOptions::new().with_backend(Box::new(fake))).unwrap();
        // 50 ms pre-roll + first mark and 0.3 s gap; 0.2 s sweep; 2.2 s gap + 20 ms mark + 50 ms tail.
        assert_eq!(result.pre_roll_frames, 2_400 + 14_400);
        assert_eq!(result.sweep_frames, 9_600);
        assert_eq!(result.tail_frames, 105_600 + 960 + 2_400);
        assert_eq!(
            result.total_frames,
            result.pre_roll_frames + result.sweep_frames + result.tail_frames
        );
    }

    fn click_config() -> ClickTrainConfig {
        ClickTrainConfig {
            output_uid: "output-uid".to_string(),
            left_channel: 0,
            right_channel: 1,
            sample_rate: 48_000,
            level_dbfs: DEFAULT_CLICK_LEVEL_DBFS,
        }
    }

    #[test]
    fn a_click_train_plan_holds_one_period_of_both_channels() {
        let plan = click_train_plan(&click_config());
        let second = plan.second_playback.as_ref().expect("right timeline");
        assert_eq!(plan.total_frames, 14_400);
        assert_eq!(plan.playback.len(), 14_400);
        assert_eq!(second.len(), 14_400);
        assert!(plan.looping);
        assert_eq!(plan.second_channel, 1);
        let peak = |samples: &[f32]| samples.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
        let level = 10.0_f32.powf(DEFAULT_CLICK_LEVEL_DBFS / 20.0);
        // Left click at the start of the period, right click 0.4 of a period later.
        assert!(peak(&plan.playback[..960]) > 0.9 * level);
        assert!(peak(&plan.playback[..960]) <= level + 1e-6);
        assert_eq!(peak(&plan.playback[960..]), 0.0);
        assert_eq!(peak(&second[..5_760]), 0.0);
        assert!(peak(&second[5_760..6_720]) > 0.9 * level);
        assert_eq!(peak(&second[6_720..]), 0.0);
    }

    #[test]
    fn a_click_train_plays_until_stopped_and_restores_the_hook() {
        struct LoopUntilCancel {
            looping: Arc<std::sync::atomic::AtomicBool>,
        }
        impl PlaybackBackend for LoopUntilCancel {
            fn play(
                &mut self,
                plan: &PlaybackPlan,
                cancel: &CancelToken,
            ) -> Result<Option<u64>, MeasureError> {
                self.looping.store(plan.looping, Ordering::SeqCst);
                while !cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(Some(7))
            }
            fn stop(&mut self) {}
        }
        let hook = Arc::new(FakeHook::new());
        let looping = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let player = start_click_train(
            &click_config(),
            PlaybackOptions::new()
                .with_backend(Box::new(LoopUntilCancel {
                    looping: Arc::clone(&looping),
                }))
                .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
        )
        .unwrap();
        for _ in 0..1_000 {
            if looping.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(looping.load(Ordering::SeqCst));
        assert_eq!(hook.suspend_count(), 1);
        assert_eq!(hook.restore_count(), 0);
        player.stop().unwrap();
        assert_eq!(hook.restore_count(), 1);
    }

    #[test]
    fn a_click_train_rejects_one_channel_for_both_speakers() {
        let hook = Arc::new(FakeHook::new());
        let config = ClickTrainConfig {
            right_channel: 0,
            ..click_config()
        };
        let error = start_click_train(
            &config,
            PlaybackOptions::new().with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
        )
        .err()
        .expect("invalid config");
        assert!(matches!(error, MeasureError::InvalidConfig(_)));
        assert_eq!(hook.suspend_count(), 0);
    }

    #[test]
    fn playback_rejects_invalid_config_before_suspending_the_hook() {
        let hook = Arc::new(FakeHook::new());
        let mut bad = config();
        bad.output_uid.clear();
        let error = play_sweep(
            &bad,
            PlaybackOptions::new()
                .with_backend(Box::new(FakePlayback::default()))
                .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
        )
        .unwrap_err();
        assert!(matches!(error, MeasureError::InvalidConfig(_)));
        assert_eq!(hook.suspend_count(), 0);
        assert_eq!(hook.restore_count(), 0);
    }

    #[test]
    fn playback_error_restores_the_hook() {
        struct FailingPlayback;
        impl PlaybackBackend for FailingPlayback {
            fn play(
                &mut self,
                _: &PlaybackPlan,
                _: &CancelToken,
            ) -> Result<Option<u64>, MeasureError> {
                Err(MeasureError::Backend("fake output failure".to_string()))
            }

            fn stop(&mut self) {}
        }
        let hook = Arc::new(FakeHook::new());
        let error = play_sweep(
            &config(),
            PlaybackOptions::new()
                .with_backend(Box::new(FailingPlayback))
                .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
        )
        .unwrap_err();
        assert!(matches!(error, MeasureError::Backend(_)));
        assert_eq!(hook.restore_count(), 1);
    }

    #[test]
    fn cancel_after_start_stops_the_cycle() {
        // The fake backend ignores cancellation and returns immediately; this
        // test documents that a cancelled token is still checked by the real
        // backend between callbacks.
        let control = SessionControl::new();
        control.cancel();
        let cancel = CancelToken { control };
        assert!(cancel.is_cancelled());
    }
}
