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
use crate::platform::installed;
mod click_train;
#[cfg(test)]
mod tests;

#[cfg(test)]
use click_train::click_train_plan;
use click_train::unix_ms;
pub use click_train::{start_click_train, ClickTrainConfig, ClickTrainPlayer};

use nf_room::sweep::{Sweep, SweepSpec};
use std::sync::Arc;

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
    pub fn check_lengths(&self) -> Result<(), MeasureError> {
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
        if self.second_playback.is_some() && !self.looping {
            return Err(MeasureError::InvalidConfig(
                "a second timeline needs a looping playback".to_string(),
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
    /// Host time of the first output callback, in nanoseconds: the
    /// `mach_absolute_time` clock on macOS, the QueryPerformanceCounter clock on
    /// Windows. `None` when the platform could not report it.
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

/// The installed platform's playback backend, or one that reports Unsupported.
pub(crate) fn default_backend() -> Box<dyn PlaybackBackend> {
    match installed() {
        Some(platform) => (platform.playback_backend)(),
        None => Box::new(UnsupportedPlaybackBackend),
    }
}

struct UnsupportedPlaybackBackend;

impl PlaybackBackend for UnsupportedPlaybackBackend {
    fn play(&mut self, _: &PlaybackPlan, _: &CancelToken) -> Result<Option<u64>, MeasureError> {
        Err(MeasureError::Unsupported(
            "Sweep playback is not available on this system.".to_string(),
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
