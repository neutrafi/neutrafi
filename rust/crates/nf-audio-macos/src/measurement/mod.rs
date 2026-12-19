//! Exclusive room-measurement capture for macOS.
//!
//! The module is split into a hardware-free orchestration core and a small
//! Core Audio backend:
//!
//! * [`MeasurementSession`] validates a [`MeasureConfig`], stops the live
//!   playback tap through a [`LiveTapHook`], plays a precomputed timeline on
//!   one output channel, records the selected input channel (plus an optional
//!   loopback reference), and deconvolves the result with `nf-room` after
//!   capture.
//! * [`CaptureSink`] is the only object the realtime IOProc touches. It pushes
//!   interleaved samples into a preallocated lock-free ring and updates atomic
//!   peak/RMS counters. No allocation, lock, log or dispatch happens in the
//!   callback.
//! * [`LiveTapHook`] is provided by the caller so measurement can take the
//!   device away from live playback and restore it on success, cancel or error.
//!
//! R1 targets stereo 48 kHz on macOS 14.2+. The same aggregate device carries
//! the output and input streams; when the input and output are different
//! devices the aggregate enables Core Audio drift compensation and the loopback
//! reference gives an explicit drift estimate.

mod diagnostics;
mod drift;
mod live_input;
mod playback;
mod ring;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(test)]
mod fake;

use crate::audio_callback::AudioCallbackGuard;
use crate::measurement::diagnostics::{
    amplitude_dbfs, assess, CaptureDiagnostics, MAX_NOISE_FLOOR_DBFS,
};
use crate::measurement::drift::{estimate_drift, find_peak};
use crate::measurement::ring::{RingConsumer, RingProducer, SampleRing};
use nf_room::sweep::{Sweep, SweepSpec};
use nf_room::{analyze, AnalysisError, IrAnalysis, SweepError};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub use diagnostics::{
    amplitude_dbfs as dbfs, rms_dbfs, CLIP_LEVEL,
    MAX_NOISE_FLOOR_DBFS as NOISY_ROOM_THRESHOLD_DBFS, MIN_DIRECT_DBFS,
};
pub use drift::DriftEstimate as ClockDrift;
pub use live_input::{start_live_input, LiveInput, LiveInputConfig, LiveInputSink};
pub use playback::{
    play_noise_burst, play_sweep, start_click_train, ClickTrainConfig, ClickTrainPlayer,
    NoiseBurstConfig, PlaybackBackend, PlaybackOptions, PlaybackPlan, SweepPlaybackConfig,
    SweepPlaybackResult, DEFAULT_CLICK_LEVEL_DBFS, DEFAULT_PLAYBACK_LEVEL_DBFS,
    DEFAULT_PLAYBACK_PRE_ROLL_S,
};

/// Sample rate R1 ships with. Other rates are accepted for bench work.
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;
/// Default sweep excitation level.
pub const DEFAULT_LEVEL_DBFS: f32 = -20.0;
/// Silence recorded before the first sweep, used for the noise floor.
pub const DEFAULT_PRE_ROLL_S: f64 = 0.5;
/// Silence recorded after the last sweep.
pub const DEFAULT_TAIL_S: f64 = 1.0;
/// Silence between repeated sweeps.
pub const DEFAULT_GAP_S: f64 = 0.5;
/// Length of the extracted impulse response handed to analysis and the UI.
pub const IR_WINDOW_S: f64 = 2.0;
/// Samples of pre-arrival data kept before the detected direct sound.
pub const IR_PRE_ROLL_S: f64 = 0.01;
/// Search window for a direct arrival after its expected sweep start.
pub const DIRECT_SEARCH_S: f64 = 0.5;
/// Drift magnitude above which a warning is emitted.
pub const DRIFT_WARN_PPM: f64 = 100.0;
/// Hard upper bound for one capture.
pub const MAX_CAPTURE_SECONDS: f64 = 120.0;

/// Zero-based output channels carrying the same measurement signal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputRoute {
    Channel(u16),
    Channels(Vec<u16>),
}

impl OutputRoute {
    fn channels(&self) -> &[u16] {
        match self {
            Self::Channel(channel) => std::slice::from_ref(channel),
            Self::Channels(channels) => channels,
        }
    }

    /// Validate against the actual number of channels on the output device.
    pub fn validate(&self, channel_count: u32) -> Result<(), MeasureError> {
        let channels = self.channels();
        if channels.is_empty() {
            return Err(MeasureError::InvalidConfig("output route is empty".into()));
        }
        for &channel in channels {
            if u32::from(channel) >= channel_count {
                return Err(MeasureError::InvalidConfig(format!(
                    "output channel {channel} is out of range for device with {channel_count} channels"
                )));
            }
        }
        Ok(())
    }

    /// Render a mono timeline into a silent interleaved output buffer.
    pub fn render(&self, samples: &[f32], channel_count: u32) -> Result<Vec<f32>, MeasureError> {
        self.validate(channel_count)?;
        let channels = self.channels();
        let count = channel_count as usize;
        let len = samples
            .len()
            .checked_mul(count)
            .ok_or_else(|| MeasureError::InvalidConfig("output buffer is too large".into()))?;
        let mut output = vec![0.0; len];
        let mut mask = vec![0; count];
        for &channel in channels {
            mask[usize::from(channel)] = 1;
        }
        render_output(samples, 0, &mut output, count, 0, &mask);
        Ok(output)
    }
}

// Each Core Audio buffer can hold a subset of the device's channels.
fn render_output(
    samples: &[f32],
    position: usize,
    output: &mut [f32],
    channels: usize,
    base: usize,
    mask: &[u8],
) {
    for (offset, frame) in output.chunks_exact_mut(channels).enumerate() {
        let sample = samples
            .get(position.saturating_add(offset))
            .copied()
            .unwrap_or(0.0);
        for (channel, value) in frame.iter_mut().enumerate() {
            *value = if mask.get(base.saturating_add(channel)).copied().unwrap_or(0) != 0 {
                sample
            } else {
                0.0
            };
        }
    }
}

// A looping timeline: `first` on the masked channels, `second` on
// `second_channel`, silence elsewhere. Each Core Audio buffer can hold a
// subset of the device's channels.
/// The looped playback: two timelines and the frame where playback sits.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct LoopSignal<'a> {
    first: &'a [f32],
    second: &'a [f32],
    position: usize,
}

/// Where the timelines land in the output buffer.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct LoopRoute<'a> {
    channels: usize,
    base: usize,
    mask: &'a [u8],
    second_channel: usize,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn render_loop(signal: LoopSignal<'_>, output: &mut [f32], route: LoopRoute<'_>) {
    let LoopSignal {
        first,
        second,
        position,
    } = signal;
    let LoopRoute {
        channels,
        base,
        mask,
        second_channel,
    } = route;
    let period = first.len();
    for (offset, frame) in output.chunks_exact_mut(channels).enumerate() {
        let index = if period == 0 {
            0
        } else {
            position.wrapping_add(offset) % period
        };
        let sample = first.get(index).copied().unwrap_or(0.0);
        let other = second.get(index).copied().unwrap_or(0.0);
        for (channel, value) in frame.iter_mut().enumerate() {
            let device = base.saturating_add(channel);
            *value = if device == second_channel {
                other
            } else if mask.get(device).copied().unwrap_or(0) != 0 {
                sample
            } else {
                0.0
            };
        }
    }
}

/// Render one Core Audio output buffer without allocating.
///
/// # Safety
/// The input, output and mask pointers must refer to valid buffers of the
/// lengths specified by the caller, and output must not overlap either input.
#[cfg(target_os = "macos")]
#[no_mangle]
pub unsafe extern "C" fn nf_measure_render_output(
    playback: *const f32,
    total_frames: u32,
    position: u32,
    output: *mut f32,
    frames: u32,
    channels: u32,
    base: u32,
    mask: *const u8,
) {
    if playback.is_null() || output.is_null() || mask.is_null() || channels == 0 {
        return;
    }
    // SAFETY: the caller guarantees `playback` holds `total_frames` samples (see # Safety).
    // The null check above covers the pointer.
    let samples = unsafe { std::slice::from_raw_parts(playback, total_frames as usize) };
    // SAFETY: the caller guarantees `output` holds `frames * channels` samples and does not
    // overlap the inputs (see # Safety). `channels` is non-zero, as checked above.
    let output =
        unsafe { std::slice::from_raw_parts_mut(output, frames as usize * channels as usize) };
    // SAFETY: the caller guarantees `mask` holds 1024 bytes (see # Safety).
    let mask = unsafe { std::slice::from_raw_parts(mask, 1024) };
    // A panic must not unwind into Objective-C. Silence is the neutral output.
    let finished = catch_unwind(AssertUnwindSafe(|| {
        let _audio = AudioCallbackGuard::enter();
        #[cfg(test)]
        crate::fail_point::hit();
        render_output(
            samples,
            position as usize,
            output,
            channels as usize,
            base as usize,
            mask,
        );
    }))
    .is_ok();
    if !finished {
        crate::dropouts::note_panic();
        output.fill(0.0);
    }
}

/// Arguments of [`nf_measure_render_loop`]. The Objective-C caller builds the
/// same layout on its stack as `NfMeasureLoopArgs` in `measurement.m`; change
/// both together. Layout is pinned by a test.
#[repr(C)]
pub struct MeasureLoopArgs {
    pub playback: *const f32,
    /// Optional second channel of the loop; null when there is none.
    pub second: *const f32,
    pub total_frames: u32,
    pub position: u32,
    pub output: *mut f32,
    pub frames: u32,
    pub channels: u32,
    pub base: u32,
    pub mask: *const u8,
    pub second_channel: u32,
}

/// Render one Core Audio output buffer of a looping playback without allocating.
///
/// # Safety
/// `args` must point to a valid `MeasureLoopArgs`. `playback` and `second`
/// (which may be null) must hold `total_frames` samples, output must hold
/// `frames * channels` samples, mask must hold 1024 bytes, and output must not
/// overlap any input.
#[cfg(target_os = "macos")]
#[no_mangle]
pub unsafe extern "C" fn nf_measure_render_loop(args: *const MeasureLoopArgs) {
    if args.is_null() {
        return;
    }
    // SAFETY: the caller passes a valid pointer (checked for null above) to a
    // struct it built on its stack for this call only; it is read, not kept.
    let args = unsafe { &*args };
    let (playback, output, mask) = (args.playback, args.output, args.mask);
    if playback.is_null() || output.is_null() || mask.is_null() || args.channels == 0 {
        return;
    }
    let total_frames = args.total_frames;
    let frames = args.frames;
    let channels = args.channels;
    let base = args.base;
    let position = args.position;
    let second_channel = args.second_channel;
    // SAFETY: the caller guarantees `playback` holds `total_frames` samples (see # Safety).
    // The null check above covers the pointer.
    let first = unsafe { std::slice::from_raw_parts(playback, total_frames as usize) };
    let second: &[f32] = if args.second.is_null() {
        &[]
    } else {
        // SAFETY: `second` is non-null in this branch and holds `total_frames` samples by the same
        // caller contract.
        unsafe { std::slice::from_raw_parts(args.second, total_frames as usize) }
    };
    // SAFETY: the caller guarantees `output` holds `frames * channels` samples and does not
    // overlap any input (see # Safety). `channels` is non-zero, as checked above.
    let output =
        unsafe { std::slice::from_raw_parts_mut(output, frames as usize * channels as usize) };
    // SAFETY: the caller guarantees `mask` holds 1024 bytes (see # Safety).
    let mask = unsafe { std::slice::from_raw_parts(mask, 1024) };
    let second_channel = if second.is_empty() {
        usize::MAX
    } else {
        second_channel as usize
    };
    // A panic must not unwind into Objective-C. Silence is the neutral output.
    let finished = catch_unwind(AssertUnwindSafe(|| {
        let _audio = AudioCallbackGuard::enter();
        #[cfg(test)]
        crate::fail_point::hit();
        render_loop(
            LoopSignal {
                first,
                second,
                position: position as usize,
            },
            output,
            LoopRoute {
                channels: channels as usize,
                base: base as usize,
                mask,
                second_channel,
            },
        );
    }))
    .is_ok();
    if !finished {
        crate::dropouts::note_panic();
        output.fill(0.0);
    }
}

#[cfg(test)]
mod loop_args_layout_tests {
    use super::MeasureLoopArgs;
    use std::mem::{align_of, offset_of, size_of};

    /// The Objective-C side mirrors this layout (`NfMeasureLoopArgs`, LP64).
    /// A change here without the matching change in `measurement.m` corrupts
    /// every argument the IOProc reads.
    #[test]
    fn loop_args_match_the_objc_layout() {
        assert_eq!(size_of::<MeasureLoopArgs>(), 64);
        assert_eq!(align_of::<MeasureLoopArgs>(), 8);
        assert_eq!(offset_of!(MeasureLoopArgs, playback), 0);
        assert_eq!(offset_of!(MeasureLoopArgs, second), 8);
        assert_eq!(offset_of!(MeasureLoopArgs, total_frames), 16);
        assert_eq!(offset_of!(MeasureLoopArgs, position), 20);
        assert_eq!(offset_of!(MeasureLoopArgs, output), 24);
        assert_eq!(offset_of!(MeasureLoopArgs, frames), 32);
        assert_eq!(offset_of!(MeasureLoopArgs, channels), 36);
        assert_eq!(offset_of!(MeasureLoopArgs, base), 40);
        assert_eq!(offset_of!(MeasureLoopArgs, mask), 48);
        assert_eq!(offset_of!(MeasureLoopArgs, second_channel), 56);
    }
}

#[cfg(test)]
mod output_route_tests {
    use super::{render_loop, render_output, LoopRoute, LoopSignal, OutputRoute};

    #[test]
    fn validates_and_renders_selected_channels() {
        let route = OutputRoute::Channels(vec![1, 3]);
        assert!(route.validate(3).is_err());
        assert!(OutputRoute::Channels(vec![]).validate(4).is_err());
        assert_eq!(
            route.render(&[0.5, -0.5], 4).unwrap(),
            vec![0.0, 0.5, 0.0, 0.5, 0.0, -0.5, 0.0, -0.5]
        );
        assert_eq!(
            OutputRoute::Channel(0).render(&[1.0], 2).unwrap(),
            vec![1.0, 0.0]
        );
        let mut output = [9.0; 6];
        render_output(&[0.5, -0.5], 1, &mut output, 2, 2, &[0, 0, 0, 1]);
        assert_eq!(output, [0.0, -0.5, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn loop_rendering_wraps_and_puts_the_second_timeline_on_its_channel() {
        let mut output = [9.0; 8];
        render_loop(
            LoopSignal {
                first: &[1.0, 2.0, 3.0],
                second: &[-1.0, -2.0, -3.0],
                position: 2,
            },
            &mut output,
            LoopRoute {
                channels: 2,
                base: 0,
                mask: &[1, 0],
                second_channel: 1,
            },
        );
        assert_eq!(output, [3.0, -3.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
        let mut empty = [9.0; 4];
        render_loop(
            LoopSignal {
                first: &[],
                second: &[],
                position: 0,
            },
            &mut empty,
            LoopRoute {
                channels: 2,
                base: 0,
                mask: &[1, 0],
                second_channel: 1,
            },
        );
        assert_eq!(empty, [0.0; 4]);
    }
}

/// Everything that can stop a measurement.
#[derive(Clone, Debug, thiserror::Error)]
pub enum MeasureError {
    #[error("measurement configuration: {0}")]
    InvalidConfig(String),
    #[error("Core Audio: {0}")]
    CoreAudio(String),
    #[error("microphone permission is not granted")]
    PermissionDenied,
    #[error("another measurement is already running")]
    AlreadyRunning,
    #[error("measurement cancelled")]
    Cancelled,
    #[error("capture lost frames: recorded {recorded}, expected {expected}")]
    CaptureTooShort { recorded: usize, expected: usize },
    #[error("capture ring buffer overflowed")]
    RingOverflow,
    #[error("no direct sound detected; check the input and level")]
    NoSignal,
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("backend: {0}")]
    Backend(String),
    #[error(transparent)]
    Sweep(#[from] SweepError),
    #[error(transparent)]
    Analysis(#[from] AnalysisError),
}

impl MeasureError {
    /// Stable code for the Tauri command/event payload.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig(_) => "measure.invalid_config",
            Self::CoreAudio(_) => "measure.core_audio",
            Self::PermissionDenied => "measure.permission",
            Self::AlreadyRunning => "measure.busy",
            Self::Cancelled => "measure.cancelled",
            Self::CaptureTooShort { .. } => "measure.capture_short",
            Self::RingOverflow => "measure.overflow",
            Self::NoSignal => "measure.no_signal",
            Self::Unsupported(_) => "measure.unsupported",
            Self::Backend(_) => "measure.backend",
            Self::Sweep(_) => "measure.sweep",
            Self::Analysis(_) => "measure.analysis",
        }
    }
}

/// How an input device reaches the Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportType {
    BuiltIn,
    Usb,
    Bluetooth,
    Virtual,
    Aggregate,
    Hdmi,
    DisplayPort,
    AirPlay,
    Thunderbolt,
    FireWire,
    Pci,
    Unknown,
}

impl TransportType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BuiltIn => "builtIn",
            Self::Usb => "usb",
            Self::Bluetooth => "bluetooth",
            Self::Virtual => "virtual",
            Self::Aggregate => "aggregate",
            Self::Hdmi => "hdmi",
            Self::DisplayPort => "displayPort",
            Self::AirPlay => "airPlay",
            Self::Thunderbolt => "thunderbolt",
            Self::FireWire => "fireWire",
            Self::Pci => "pci",
            Self::Unknown => "unknown",
        }
    }
}

impl TransportType {
    /// USB microphones and interfaces carry their own clock unless they share a
    /// word clock with the output.
    pub fn has_independent_clock(self) -> bool {
        matches!(
            self,
            Self::Usb | Self::Bluetooth | Self::AirPlay | Self::Unknown
        )
    }
}

/// One Core Audio device exposing input channels.
#[derive(Clone, Debug, PartialEq)]
pub struct InputDevice {
    pub uid: String,
    pub name: String,
    pub input_channels: u32,
    pub output_channels: u32,
    pub transport: TransportType,
    pub nominal_sample_rate: f64,
    pub available_sample_rates: Vec<f64>,
    pub is_default: bool,
}

/// Microphone TCC status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionStatus {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
    Unknown,
}

impl PermissionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotDetermined => "notDetermined",
            Self::Restricted => "restricted",
            Self::Denied => "denied",
            Self::Authorized => "authorized",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_authorized(self) -> bool {
        self == Self::Authorized
    }
}

/// Parameters of one measurement.
#[derive(Clone, Debug)]
pub struct MeasureConfig {
    /// Core Audio UID of the playback device.
    pub output_uid: String,
    /// Zero-based channel of the playback device that carries the sweep.
    pub output_channel: u32,
    /// Core Audio UID of the recording device.
    pub input_uid: String,
    /// Zero-based input channel that carries the microphone.
    pub input_channel: u32,
    /// Optional input channel carrying an electrical loopback of the output.
    pub loopback_channel: Option<u32>,
    /// Capture sample rate; must match `sweep_spec.sample_rate`.
    pub sample_rate: u32,
    /// ESS parameters from `nf-room`.
    pub sweep_spec: SweepSpec,
    /// Excitation level relative to full scale.
    pub level_dbfs: f32,
    /// Number of sweeps; must be at least one.
    pub repeats: u16,
    /// Silence before the first sweep.
    pub pre_roll_s: f64,
    /// Silence after the last sweep.
    pub tail_s: f64,
    /// Silence between sweeps.
    pub gap_s: f64,
}

impl Default for MeasureConfig {
    fn default() -> Self {
        Self {
            output_uid: String::new(),
            output_channel: 0,
            input_uid: String::new(),
            input_channel: 0,
            loopback_channel: None,
            sample_rate: DEFAULT_SAMPLE_RATE,
            sweep_spec: SweepSpec {
                sample_rate: DEFAULT_SAMPLE_RATE,
                ..SweepSpec::default()
            },
            level_dbfs: DEFAULT_LEVEL_DBFS,
            repeats: 1,
            pre_roll_s: DEFAULT_PRE_ROLL_S,
            tail_s: DEFAULT_TAIL_S,
            gap_s: DEFAULT_GAP_S,
        }
    }
}

impl MeasureConfig {
    /// Validate all fields before touching a device.
    pub fn validate(&self) -> Result<(), MeasureError> {
        if self.output_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "output device UID must not be empty".to_string(),
            ));
        }
        if self.input_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "input device UID must not be empty".to_string(),
            ));
        }
        if self.output_channel >= 1024 {
            return Err(MeasureError::InvalidConfig(format!(
                "output channel {} is out of range",
                self.output_channel
            )));
        }
        if self.input_channel >= 1024 {
            return Err(MeasureError::InvalidConfig(format!(
                "input channel {} is out of range",
                self.input_channel
            )));
        }
        if self.loopback_channel.is_some_and(|channel| channel >= 1024) {
            return Err(MeasureError::InvalidConfig(
                "loopback channel is out of range".to_string(),
            ));
        }
        if self.loopback_channel == Some(self.input_channel) {
            return Err(MeasureError::InvalidConfig(
                "loopback channel and microphone channel must differ".to_string(),
            ));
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
        if !(1..=16).contains(&self.repeats) {
            return Err(MeasureError::InvalidConfig(format!(
                "repeats {} is outside 1-16",
                self.repeats
            )));
        }
        for (name, value) in [
            ("pre-roll", self.pre_roll_s),
            ("tail", self.tail_s),
            ("gap", self.gap_s),
        ] {
            if !(0.0..=60.0).contains(&value) {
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

/// Realtime-safe capture statistics and the sample ring's producer side.
///
/// `push_interleaved` is called from the IOProc. It allocates nothing and takes
/// no lock: only atomic stores, `fetch_max` and a preallocated memcpy. Levels
/// are computed here so the callback never calls into `libm` for a dB value.
pub struct CaptureSink {
    producer: RingProducer,
    channels: usize,
    frames: AtomicUsize,
    peak_bits: AtomicU32,
    block_rms_bits: AtomicU32,
    clipped: AtomicBool,
    overflowed: AtomicBool,
}

impl CaptureSink {
    fn new(channels: usize, capacity_frames: usize) -> (Arc<Self>, RingConsumer) {
        let (producer, consumer) = SampleRing::new(channels, capacity_frames);
        (
            Arc::new(Self {
                producer,
                channels,
                frames: AtomicUsize::new(0),
                peak_bits: AtomicU32::new(0),
                block_rms_bits: AtomicU32::new(0),
                clipped: AtomicBool::new(false),
                overflowed: AtomicBool::new(false),
            }),
            consumer,
        )
    }

    /// Interleaved channels stored in the ring.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Frames accepted from the device so far.
    pub fn frames(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }

    /// Whether the ring or the scratch buffer overflowed.
    pub fn overflowed(&self) -> bool {
        self.overflowed.load(Ordering::Acquire) || self.producer.overran()
    }

    /// Peak amplitude over the whole capture.
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.peak_bits.load(Ordering::Acquire))
    }

    /// RMS of the most recent capture block in dBFS.
    pub fn level(&self) -> LevelSnapshot {
        let peak = self.peak();
        let rms = f32::from_bits(self.block_rms_bits.load(Ordering::Acquire));
        LevelSnapshot {
            rms_dbfs: amplitude_dbfs(rms),
            peak_dbfs: amplitude_dbfs(peak),
            clipped: self.clipped.load(Ordering::Relaxed),
        }
    }

    /// Push interleaved frames. Realtime-safe.
    pub fn push_interleaved(&self, frames: &[f32]) {
        if self.channels == 0 || !frames.len().is_multiple_of(self.channels) {
            return;
        }
        let frame_count = frames.len() / self.channels;
        if frame_count == 0 {
            return;
        }
        let mut peak = 0.0_f32;
        let mut sum = 0.0_f64;
        for frame in frames.chunks_exact(self.channels) {
            // RMS tracks the microphone (channel 0); clipping is checked on
            // every recorded channel so a hot loopback reference is visible.
            let sample = frame[0];
            sum += f64::from(sample) * f64::from(sample);
            for sample in frame {
                let magnitude = sample.abs();
                if magnitude > peak {
                    peak = magnitude;
                }
            }
        }
        if peak >= CLIP_LEVEL {
            self.clipped.store(true, Ordering::Relaxed);
        }
        self.peak_bits.fetch_max(peak.to_bits(), Ordering::AcqRel);
        let rms = (sum / frame_count as f64).sqrt() as f32;
        self.block_rms_bits.store(rms.to_bits(), Ordering::Release);
        if !self.producer.push_interleaved(frames) {
            self.overflowed.store(true, Ordering::Release);
        }
        self.frames.fetch_add(frame_count, Ordering::AcqRel);
    }
}

/// Snapshot of the most recent block for progress events.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelSnapshot {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub clipped: bool,
}

/// One planned capture: the mono playback timeline and the selected channels.
#[derive(Clone, Debug)]
pub struct CapturePlan {
    pub output_uid: String,
    pub input_uid: String,
    pub output_channel: u32,
    pub output_route: OutputRoute,
    pub input_channel: u32,
    pub loopback_channel: Option<u32>,
    pub sample_rate: u32,
    pub record_channels: usize,
    pub total_frames: usize,
    pub pre_roll_frames: usize,
    pub sweep_frames: usize,
    pub gap_frames: usize,
    /// Frame offset of each sweep in the playback timeline.
    pub sweep_starts: Vec<usize>,
    /// Level-scaled mono timeline played on `output_channel`.
    pub playback: Vec<f32>,
}

impl CapturePlan {
    fn build(config: &MeasureConfig, sweep: &Sweep) -> Result<Self, MeasureError> {
        let sample_rate = config.sample_rate;
        let sweep_frames = sweep.len();
        let pre_roll_frames = frames(config.pre_roll_s, sample_rate);
        let gap_frames = frames(config.gap_s, sample_rate);
        let tail_frames = frames(config.tail_s, sample_rate);
        let repeats = usize::from(config.repeats);
        let total_frames = pre_roll_frames
            .saturating_add(repeats.saturating_mul(sweep_frames))
            .saturating_add(repeats.saturating_sub(1).saturating_mul(gap_frames))
            .saturating_add(tail_frames);
        if total_frames == 0
            || total_frames > (MAX_CAPTURE_SECONDS * f64::from(sample_rate)) as usize
        {
            return Err(MeasureError::InvalidConfig(format!(
                "capture length {total_frames} frames is outside the supported range"
            )));
        }
        if total_frames > u32::MAX as usize {
            return Err(MeasureError::InvalidConfig(
                "capture is too long for Core Audio".to_string(),
            ));
        }
        let amplitude = config.amplitude();
        let mut playback = vec![0.0_f32; total_frames];
        let mut sweep_starts = Vec::with_capacity(repeats);
        for repeat in 0..repeats {
            let start =
                pre_roll_frames.saturating_add(repeat.saturating_mul(sweep_frames + gap_frames));
            sweep_starts.push(start);
            let end = (start + sweep_frames).min(total_frames);
            for (index, sample) in sweep.samples()[..end - start].iter().enumerate() {
                playback[start + index] = (*sample as f32) * amplitude;
            }
        }
        Ok(Self {
            output_uid: config.output_uid.clone(),
            input_uid: config.input_uid.clone(),
            output_channel: config.output_channel,
            output_route: OutputRoute::Channel(config.output_channel as u16),
            input_channel: config.input_channel,
            loopback_channel: config.loopback_channel,
            sample_rate,
            record_channels: if config.loopback_channel.is_some() {
                2
            } else {
                1
            },
            total_frames,
            pre_roll_frames,
            sweep_frames,
            gap_frames,
            sweep_starts,
            playback,
        })
    }
}

pub(crate) fn frames(seconds: f64, sample_rate: u32) -> usize {
    (seconds * f64::from(sample_rate)).round() as usize
}

/// A single extracted impulse response and its `nf-room` analysis.
#[derive(Clone, Debug)]
pub struct TakeResult {
    pub index: u16,
    /// Extracted IR, f32, starting `IR_PRE_ROLL_S` before the direct sound.
    pub ir: Vec<f32>,
    /// Absolute delay from the sweep start to the direct sound, in samples.
    pub direct_delay_samples: f64,
    /// Index where the extracted IR starts in the full deconvolved buffer.
    pub ir_offset_samples: usize,
    /// `nf-room` analysis of `ir`.
    pub analysis: AnalysisSummary,
    /// Loopback arrival delay relative to the sweep start, when a reference is
    /// configured.
    pub loopback_delay_samples: Option<f64>,
}

/// Platform-neutral copy of the `nf-room` analysis summary.
#[derive(Clone, Debug)]
pub struct AnalysisSummary {
    pub peak_index: usize,
    pub onset_index: usize,
    pub delay_samples: f64,
    pub peak_amplitude: f64,
    pub peak_db: f64,
    pub rt60_s: Option<f64>,
    pub t20_s: Option<f64>,
    pub t30_s: Option<f64>,
    pub snr_db: Option<f64>,
    /// Magnitude in dB on a logarithmic 20 Hz-20 kHz grid.
    pub magnitude: Vec<SpectrumPoint>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectrumPoint {
    pub hz: f32,
    pub db: f32,
}

/// Non-fatal measurement problems the UI should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureWarning {
    Clipped,
    TooQuiet,
    NoisyRoom,
    DriftWithoutReference,
    DriftTooHigh,
    UsbMicWithoutReference,
    ReferenceMissing,
}

impl MeasureWarning {
    pub fn code(self) -> &'static str {
        match self {
            Self::Clipped => "measure.clipped",
            Self::TooQuiet => "measure.too_quiet",
            Self::NoisyRoom => "measure.noisy_room",
            Self::DriftWithoutReference => "measure.no_drift_reference",
            Self::DriftTooHigh => "measure.drift",
            Self::UsbMicWithoutReference => "measure.usb_mic_without_reference",
            Self::ReferenceMissing => "measure.reference_missing",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Clipped => "The input clipped; lower the playback level and repeat.",
            Self::TooQuiet => {
                "The recorded sweep is too quiet; raise the level or check the input."
            }
            Self::NoisyRoom => "The pre-roll noise floor is high; phase and SNR are unreliable.",
            Self::DriftWithoutReference => {
                "Input and output use different clocks and no loopback reference was configured."
            }
            Self::DriftTooHigh => {
                "Clock drift is high for this sweep length; shorten the sweep or share a clock."
            }
            Self::UsbMicWithoutReference => {
                "A USB microphone has its own clock; use a loopback reference for phase work."
            }
            Self::ReferenceMissing => {
                "The loopback reference is silent; timing and drift could not be estimated."
            }
        }
    }
}

/// Everything one measurement produced.
#[derive(Clone, Debug)]
pub struct MeasurementResult {
    pub sample_rate: u32,
    pub takes: Vec<TakeResult>,
    pub drift: Option<ClockDrift>,
    pub diagnostics: CaptureDiagnostics,
    pub warnings: Vec<MeasureWarning>,
    /// Recorded microphone channel, one sample per frame.
    pub recorded_input: Vec<f32>,
    /// Recorded loopback reference, one sample per frame.
    pub recorded_loopback: Option<Vec<f32>>,
}

impl MeasurementResult {
    /// Convenience: the first take's IR.
    pub fn first_ir(&self) -> Option<&[f32]> {
        self.takes.first().map(|take| take.ir.as_slice())
    }
}

/// Progress stages reported through [`SessionEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureStage {
    Preparing,
    Recording,
    Deconvolving,
    Analyzing,
    Done,
}

impl MeasureStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Recording => "recording",
            Self::Deconvolving => "deconvolving",
            Self::Analyzing => "analyzing",
            Self::Done => "done",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProgressEvent {
    pub stage: MeasureStage,
    pub fraction: f32,
    pub recorded_frames: usize,
    pub total_frames: usize,
    pub message: String,
}

impl ProgressEvent {
    fn new(stage: MeasureStage, fraction: f32, recorded: usize, total: usize) -> Self {
        Self {
            stage,
            fraction: fraction.clamp(0.0, 1.0),
            recorded_frames: recorded,
            total_frames: total,
            message: match stage {
                MeasureStage::Preparing => "Preparing devices".to_string(),
                MeasureStage::Recording => "Recording sweep".to_string(),
                MeasureStage::Deconvolving => "Deconvolving impulse response".to_string(),
                MeasureStage::Analyzing => "Analyzing impulse response".to_string(),
                MeasureStage::Done => "Measurement complete".to_string(),
            },
        }
    }
}

/// Events streamed to the control plane. The realtime callback never sends on
/// this channel; the capture worker does.
#[derive(Clone, Debug)]
pub enum SessionEvent {
    Progress(ProgressEvent),
    Level(LevelSnapshot),
    Done(MeasurementResult),
    Error(MeasureError),
}

/// Stops and restores the live playback tap around a measurement.
///
/// `suspend` is called once synchronously before the capture starts. `restore`
/// is called exactly once on every exit path, including cancel, device error and
/// a dropped session. Implementations run on the measurement worker thread.
pub trait LiveTapHook: Send + Sync {
    fn suspend(&self) -> Result<(), MeasureError>;
    fn restore(&self);
}

/// Pluggable low-level capture backend. The real implementation drives Core
/// Audio; tests inject a fake backend.
pub trait MeasurementBackend: Send {
    /// Create the aggregate device and start streaming.
    fn start(&mut self, plan: &CapturePlan, sink: Arc<CaptureSink>) -> Result<(), MeasureError>;
    /// Block until `plan.total_frames` are captured or cancellation is
    /// requested. `monitor` is called periodically from this control thread.
    fn wait(
        &mut self,
        cancel: &CancelToken,
        monitor: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError>;
    /// Stop streaming and release the device. Must be idempotent.
    fn stop(&mut self);
}

/// Cancellation token shared by the command, session and worker.
#[derive(Clone, Debug)]
pub struct CancelToken {
    control: Arc<SessionControl>,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    /// A fresh, uncancelled token that a caller can share with a playback.
    pub fn new() -> Self {
        Self {
            control: SessionControl::new(),
        }
    }

    pub fn cancel(&self) {
        self.control.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.control.is_cancelled()
    }
}

/// Shared session state visible to the UI.
#[derive(Debug)]
pub struct SessionControl {
    cancelled: AtomicBool,
    finished: AtomicBool,
}

impl SessionControl {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            cancelled: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }
}

/// Hook and backend overrides for [`MeasurementSession::start`].
#[derive(Default)]
pub struct SessionOptions {
    route: Option<OutputRoute>,
    hook: Option<Arc<dyn LiveTapHook>>,
    backend: Option<Box<dyn MeasurementBackend>>,
}

impl std::fmt::Debug for SessionOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SessionOptions")
            .field("has_hook", &self.hook.is_some())
            .field("has_backend", &self.backend.is_some())
            .finish()
    }
}

impl SessionOptions {
    pub fn with_output_route(mut self, route: OutputRoute) -> Self {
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

    pub fn with_backend(mut self, backend: Box<dyn MeasurementBackend>) -> Self {
        self.backend = Some(backend);
        self
    }
}

struct HookGuard {
    hook: Option<Arc<dyn LiveTapHook>>,
}

impl HookGuard {
    fn suspend(hook: Option<Arc<dyn LiveTapHook>>) -> Result<Self, MeasureError> {
        if let Some(active) = &hook {
            active.suspend()?;
        }
        Ok(Self { hook })
    }

    fn restore(&mut self) {
        if let Some(hook) = self.hook.take() {
            hook.restore();
        }
    }
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

fn default_backend() -> Box<dyn MeasurementBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacMeasurementBackend::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(UnsupportedBackend)
    }
}

#[cfg(not(target_os = "macos"))]
struct UnsupportedBackend;

#[cfg(not(target_os = "macos"))]
impl MeasurementBackend for UnsupportedBackend {
    fn start(&mut self, _: &CapturePlan, _: Arc<CaptureSink>) -> Result<(), MeasureError> {
        Err(MeasureError::Unsupported(
            "room measurement is implemented for macOS 14.2+".to_string(),
        ))
    }

    fn wait(
        &mut self,
        _: &CancelToken,
        _: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError> {
        Err(MeasureError::Unsupported(
            "room measurement is implemented for macOS 14.2+".to_string(),
        ))
    }

    fn stop(&mut self) {}
}

/// Running measurement session.
pub struct MeasurementSession {
    control: Arc<SessionControl>,
    events: Receiver<SessionEvent>,
    worker: Option<JoinHandle<()>>,
}

impl MeasurementSession {
    /// Start a measurement with the default Core Audio backend and no live-tap
    /// hook.
    pub fn start(config: MeasureConfig) -> Result<Self, MeasureError> {
        Self::start_with(config, SessionOptions::new())
    }

    /// Validate the config, suspend live playback, build the sweep timeline and
    /// start the capture worker. Device errors arrive as
    /// [`SessionEvent::Error`].
    pub fn start_with(
        config: MeasureConfig,
        mut options: SessionOptions,
    ) -> Result<Self, MeasureError> {
        config.validate()?;
        let sweep = Sweep::new(config.sweep_spec)?;
        let mut plan = CapturePlan::build(&config, &sweep)?;
        if let Some(route) = options.route.take() {
            route.validate(1024)?;
            plan.output_route = route;
        }
        let hook = options.hook.take();
        let backend = options.backend.take().unwrap_or_else(default_backend);
        let (sink, consumer) = CaptureSink::new(
            plan.record_channels,
            plan.total_frames.saturating_add(16_384),
        );
        let guard = HookGuard::suspend(hook)?;
        let control = SessionControl::new();
        let (sender, events) = mpsc::channel();
        let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
            MeasureStage::Preparing,
            0.0,
            0,
            plan.total_frames,
        )));
        let worker_control = Arc::clone(&control);
        let worker = std::thread::Builder::new()
            .name("nf-measurement".to_string())
            .spawn(move || {
                run_worker(
                    WorkerJob {
                        backend,
                        guard,
                        plan,
                        sweep,
                    },
                    WorkerLinks {
                        sink,
                        consumer,
                        control: worker_control,
                        sender,
                    },
                );
            })
            .map_err(|error| {
                MeasureError::Backend(format!("cannot start measurement worker: {error}"))
            })?;
        Ok(Self {
            control,
            events,
            worker: Some(worker),
        })
    }

    pub fn control(&self) -> Arc<SessionControl> {
        Arc::clone(&self.control)
    }

    pub fn cancel_token(&self) -> CancelToken {
        CancelToken {
            control: Arc::clone(&self.control),
        }
    }

    pub fn cancel(&self) {
        self.control.cancel();
    }

    pub fn is_finished(&self) -> bool {
        self.control.is_finished()
    }

    pub fn recv(&self) -> Result<SessionEvent, RecvTimeoutError> {
        self.events
            .recv()
            .map_err(|_| RecvTimeoutError::Disconnected)
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<SessionEvent, RecvTimeoutError> {
        self.events.recv_timeout(timeout)
    }

    /// Drain events until the terminal one and return the result.
    pub fn wait(mut self) -> Result<MeasurementResult, MeasureError> {
        let outcome = loop {
            match self.events.recv() {
                Ok(SessionEvent::Done(result)) => break Ok(result),
                Ok(SessionEvent::Error(error)) => break Err(error),
                Ok(_) => {}
                Err(_) => {
                    break Err(MeasureError::Backend(
                        "measurement worker exited without a result".to_string(),
                    ))
                }
            }
        };
        self.join_thread();
        outcome
    }

    /// Join the worker without inspecting events.
    pub fn join(mut self) -> Result<(), MeasureError> {
        self.join_thread();
        Ok(())
    }

    fn join_thread(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for MeasurementSession {
    fn drop(&mut self) {
        self.control.cancel();
        self.join_thread();
    }
}

/// What the measurement worker runs: the backend, the hook guard and the plan.
struct WorkerJob {
    backend: Box<dyn MeasurementBackend>,
    guard: HookGuard,
    plan: CapturePlan,
    sweep: Sweep,
}

/// The worker's links to the capture thread and to the session.
struct WorkerLinks {
    sink: Arc<CaptureSink>,
    consumer: RingConsumer,
    control: Arc<SessionControl>,
    sender: Sender<SessionEvent>,
}

fn run_worker(job: WorkerJob, links: WorkerLinks) {
    let WorkerJob {
        mut backend,
        mut guard,
        plan,
        sweep,
    } = job;
    let WorkerLinks {
        sink,
        consumer,
        control,
        sender,
    } = links;
    let cancel = CancelToken {
        control: Arc::clone(&control),
    };
    let outcome = capture_and_analyze(
        backend.as_mut(),
        &plan,
        &sweep,
        &sink,
        &consumer,
        &cancel,
        &sender,
    );
    backend.stop();
    guard.restore();
    control.finished.store(true, Ordering::SeqCst);
    let terminal = match outcome {
        Ok(result) => SessionEvent::Done(result),
        Err(error) => SessionEvent::Error(error),
    };
    let _ = sender.send(terminal);
}

fn capture_and_analyze(
    backend: &mut dyn MeasurementBackend,
    plan: &CapturePlan,
    sweep: &Sweep,
    sink: &Arc<CaptureSink>,
    consumer: &RingConsumer,
    cancel: &CancelToken,
    sender: &Sender<SessionEvent>,
) -> Result<MeasurementResult, MeasureError> {
    backend.start(plan, Arc::clone(sink))?;
    let total_frames = plan.total_frames;
    let mut last_progress = 0_usize;
    let mut monitor = |sink: &CaptureSink| {
        let recorded = sink.frames().min(total_frames);
        if recorded == last_progress {
            let _ = sender.send(SessionEvent::Level(sink.level()));
        } else {
            last_progress = recorded;
            let fraction = recorded as f32 / total_frames.max(1) as f32;
            let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
                MeasureStage::Recording,
                fraction,
                recorded,
                total_frames,
            )));
            let _ = sender.send(SessionEvent::Level(sink.level()));
        }
    };
    backend.wait(cancel, &mut monitor)?;
    if cancel.is_cancelled() {
        return Err(MeasureError::Cancelled);
    }
    if sink.overflowed() {
        return Err(MeasureError::RingOverflow);
    }
    let interleaved = consumer.drain();
    let stride = plan.record_channels;
    let available = interleaved.len() / stride;
    if available < total_frames {
        return Err(MeasureError::CaptureTooShort {
            recorded: available,
            expected: total_frames,
        });
    }
    let interleaved = &interleaved[..total_frames * stride];
    let mut mic = Vec::with_capacity(total_frames);
    let mut loopback = if stride == 2 {
        Some(Vec::with_capacity(total_frames))
    } else {
        None
    };
    for frame in interleaved.chunks_exact(stride) {
        mic.push(frame[0]);
        if let Some(reference) = loopback.as_mut() {
            reference.push(frame[1]);
        }
    }
    let diagnostics = assess(&mic, plan.pre_roll_frames);

    if cancel.is_cancelled() {
        return Err(MeasureError::Cancelled);
    }
    let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
        MeasureStage::Deconvolving,
        0.55,
        total_frames,
        total_frames,
    )));
    let mic_f64: Vec<f64> = mic.iter().map(|sample| f64::from(*sample)).collect();
    let deconvolution = sweep.deconvolve(&mic_f64)?;
    let aligned = deconvolution.aligned();

    let reference_peaks = loopback
        .as_ref()
        .map(|reference| {
            let samples: Vec<f64> = reference.iter().map(|sample| f64::from(*sample)).collect();
            sweep
                .deconvolve(&samples)
                .map(|reference| reference_peaks(plan, reference.aligned()))
        })
        .transpose()?
        .unwrap_or_default();
    let drift = if plan.loopback_channel.is_some() {
        let mut found = reference_peaks
            .iter()
            .enumerate()
            .filter_map(|(index, peak)| peak.map(|peak| (index, peak)));
        match (found.next(), found.next_back()) {
            (Some((first_index, first)), Some((last_index, last))) if last_index > first_index => {
                estimate_drift(
                    first,
                    plan.sweep_starts[first_index] as f64,
                    last,
                    plan.sweep_starts[last_index] as f64,
                    plan.sample_rate,
                )
            }
            _ => None,
        }
    } else {
        None
    };

    let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
        MeasureStage::Analyzing,
        0.75,
        total_frames,
        total_frames,
    )));
    let mut takes = Vec::with_capacity(plan.sweep_starts.len());
    for (index, start) in plan.sweep_starts.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(MeasureError::Cancelled);
        }
        let search_start = *start;
        let search_end = (start + frames(DIRECT_SEARCH_S, plan.sample_rate)).min(aligned.len());
        let Some((_, refined, peak)) = find_peak(aligned, search_start, search_end) else {
            return Err(MeasureError::NoSignal);
        };
        if peak < 1.0e-7 {
            return Err(MeasureError::NoSignal);
        }
        let direct_delay = refined.max(0.0);
        let ir_start =
            (direct_delay - frames(IR_PRE_ROLL_S, plan.sample_rate) as f64).max(0.0) as usize;
        let ir_len = frames(IR_WINDOW_S, plan.sample_rate)
            .min(aligned.len().saturating_sub(ir_start))
            .min(available.saturating_sub(ir_start));
        if ir_len < 64 {
            return Err(MeasureError::NoSignal);
        }
        let ir_f64 = &aligned[ir_start..ir_start + ir_len];
        let ir: Vec<f32> = ir_f64.iter().map(|sample| *sample as f32).collect();
        let analysis = summarize(analyze(ir_f64, plan.sample_rate)?);
        let loopback_delay_samples = reference_peaks
            .get(index)
            .copied()
            .flatten()
            .map(|peak| peak - *start as f64);
        takes.push(TakeResult {
            index: index as u16,
            ir,
            direct_delay_samples: direct_delay,
            ir_offset_samples: ir_start,
            analysis,
            loopback_delay_samples,
        });
    }

    let mut warnings = Vec::new();
    if diagnostics.clipped || sink.level().clipped {
        warnings.push(MeasureWarning::Clipped);
    }
    if diagnostics.too_quiet
        || takes
            .iter()
            .all(|take| take.analysis.peak_db < f64::from(MIN_DIRECT_DBFS))
    {
        warnings.push(MeasureWarning::TooQuiet);
    }
    if diagnostics
        .noise_floor_dbfs
        .is_some_and(|level| level > MAX_NOISE_FLOOR_DBFS)
    {
        warnings.push(MeasureWarning::NoisyRoom);
    }
    if plan.loopback_channel.is_some() && reference_peaks.iter().all(Option::is_none) {
        warnings.push(MeasureWarning::ReferenceMissing);
    }
    if drift.is_none() && plan.loopback_channel.is_none() && plan.input_uid != plan.output_uid {
        warnings.push(MeasureWarning::DriftWithoutReference);
        if looks_like_usb(&plan.input_uid) {
            warnings.push(MeasureWarning::UsbMicWithoutReference);
        }
    } else if drift.is_some_and(|drift| drift.ppm.abs() > DRIFT_WARN_PPM) {
        warnings.push(MeasureWarning::DriftTooHigh);
    }
    let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
        MeasureStage::Done,
        1.0,
        total_frames,
        total_frames,
    )));
    Ok(MeasurementResult {
        sample_rate: plan.sample_rate,
        takes,
        drift,
        diagnostics,
        warnings,
        recorded_input: mic,
        recorded_loopback: loopback,
    })
}

fn reference_peaks(plan: &CapturePlan, aligned: &[f64]) -> Vec<Option<f64>> {
    let search = frames(DIRECT_SEARCH_S, plan.sample_rate);
    plan.sweep_starts
        .iter()
        .map(|start| {
            let end = (start + search).min(aligned.len());
            find_peak(aligned, *start, end).map(|(_, refined, _)| refined)
        })
        .collect()
}

fn summarize(analysis: IrAnalysis) -> AnalysisSummary {
    let curve = analysis
        .magnitude
        .log_curve(20.0, 20_000.0, 128)
        .into_iter()
        .map(|(hz, db)| SpectrumPoint {
            hz: hz as f32,
            db: db as f32,
        })
        .collect();
    AnalysisSummary {
        peak_index: analysis.direct.peak_index,
        onset_index: analysis.direct.onset_index,
        delay_samples: analysis.direct.delay_samples,
        peak_amplitude: analysis.direct.peak_amplitude,
        peak_db: analysis.direct.peak_db,
        rt60_s: analysis.rt60.and_then(|value| value.rt60_s),
        t20_s: analysis.rt60.and_then(|value| value.t20_s),
        t30_s: analysis.rt60.and_then(|value| value.t30_s),
        snr_db: analysis.snr_db,
        magnitude: curve,
    }
}

/// A USB UID is not necessarily self-describing; Core Audio UIDs for USB
/// devices frequently contain "usb" or the manufacturer string. This is only
/// used to add an advisory warning, never to route audio.
fn looks_like_usb(uid: &str) -> bool {
    let lowercase = uid.to_ascii_lowercase();
    lowercase.contains("usb") || lowercase.contains("umik")
}

// ---------------------------------------------------------------------------
// Pre-flight
// ---------------------------------------------------------------------------

/// Parameters of the pre-flight pink-noise level check.
#[derive(Clone, Debug)]
pub struct LevelCheckConfig {
    pub output_uid: String,
    pub output_channel: u32,
    pub input_uid: String,
    pub input_channel: u32,
    pub sample_rate: u32,
    pub level_dbfs: f32,
    pub burst_s: f64,
}

impl Default for LevelCheckConfig {
    fn default() -> Self {
        Self {
            output_uid: String::new(),
            output_channel: 0,
            input_uid: String::new(),
            input_channel: 0,
            sample_rate: DEFAULT_SAMPLE_RATE,
            level_dbfs: DEFAULT_LEVEL_DBFS,
            burst_s: 2.0,
        }
    }
}

impl LevelCheckConfig {
    pub fn validate(&self) -> Result<(), MeasureError> {
        if self.output_uid.trim().is_empty() || self.input_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "input and output device UIDs must not be empty".to_string(),
            ));
        }
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(MeasureError::InvalidConfig(format!(
                "sample rate {} is outside 8000-384000 Hz",
                self.sample_rate
            )));
        }
        if !self.level_dbfs.is_finite() || !(-60.0..=0.0).contains(&self.level_dbfs) {
            return Err(MeasureError::InvalidConfig(
                "level must be between -60 and 0 dBFS".to_string(),
            ));
        }
        if !self.burst_s.is_finite() || !(0.25..=10.0).contains(&self.burst_s) {
            return Err(MeasureError::InvalidConfig(
                "burst must be between 0.25 and 10 s".to_string(),
            ));
        }
        if self.output_channel >= 1024 || self.input_channel >= 1024 {
            return Err(MeasureError::InvalidConfig(
                "channel index is out of range".to_string(),
            ));
        }
        Ok(())
    }
}

/// Result of the pre-flight level check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelCheckResult {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub noise_floor_dbfs: Option<f32>,
    pub snr_db: Option<f32>,
    pub clipped: bool,
    /// Full band and band levels for the raw meter.
    pub bands: nf_room::BandLevels,
}

/// Play a short pink-noise burst and report input RMS, peak and SNR.
pub fn level_check(
    config: &LevelCheckConfig,
    options: SessionOptions,
) -> Result<LevelCheckResult, MeasureError> {
    level_check_with(config, options, &mut |_| {})
}

/// [`level_check`] that also reports the live input level while the burst plays.
///
/// `on_level` runs on the capture control thread during `backend.wait`; it must
/// stay cheap (a channel send or an event emit), never touch realtime state.
pub fn level_check_with(
    config: &LevelCheckConfig,
    options: SessionOptions,
    on_level: &mut dyn FnMut(LevelSnapshot),
) -> Result<LevelCheckResult, MeasureError> {
    config.validate()?;
    let mut options = options;
    let hook = options.hook.take();
    let mut backend = options.backend.take().unwrap_or_else(default_backend);
    let mut guard = HookGuard::suspend(hook)?;
    let result = run_level_check(backend.as_mut(), config, on_level);
    backend.stop();
    guard.restore();
    result
}

fn run_level_check(
    backend: &mut dyn MeasurementBackend,
    config: &LevelCheckConfig,
    on_level: &mut dyn FnMut(LevelSnapshot),
) -> Result<LevelCheckResult, MeasureError> {
    let pre_roll = frames(0.5, config.sample_rate);
    let burst_frames = frames(config.burst_s, config.sample_rate);
    let tail = frames(0.25, config.sample_rate);
    let total_frames = pre_roll + burst_frames + tail;
    let noise = pink_noise(burst_frames, config.sample_rate, 0x5eed);
    let rms = (noise
        .iter()
        .map(|s| f64::from(*s) * f64::from(*s))
        .sum::<f64>()
        / burst_frames.max(1) as f64)
        .sqrt();
    let gain = f64::from(10.0_f32.powf(config.level_dbfs / 20.0)) / rms.max(1.0e-9);
    let mut playback = vec![0.0_f32; total_frames];
    for (index, sample) in noise.iter().enumerate() {
        playback[pre_roll + index] = (*sample as f64 * gain) as f32;
    }
    let plan = CapturePlan {
        output_uid: config.output_uid.clone(),
        input_uid: config.input_uid.clone(),
        output_channel: config.output_channel,
        output_route: OutputRoute::Channel(config.output_channel as u16),
        input_channel: config.input_channel,
        loopback_channel: None,
        sample_rate: config.sample_rate,
        record_channels: 1,
        total_frames,
        pre_roll_frames: pre_roll,
        sweep_frames: burst_frames,
        gap_frames: 0,
        sweep_starts: vec![pre_roll],
        playback,
    };
    let (sink, consumer) = CaptureSink::new(1, total_frames.saturating_add(16_384));
    let control = SessionControl::new();
    let cancel = CancelToken { control };
    backend.start(&plan, Arc::clone(&sink))?;
    backend.wait(&cancel, &mut |sink| on_level(sink.level()))?;
    backend.stop();
    if sink.overflowed() {
        return Err(MeasureError::RingOverflow);
    }
    let recorded = consumer.drain();
    if recorded.len() < pre_roll + burst_frames {
        return Err(MeasureError::CaptureTooShort {
            recorded: recorded.len(),
            expected: pre_roll + burst_frames,
        });
    }
    let noise_floor_dbfs = rms_opt(&recorded[..pre_roll]);
    let burst = &recorded[pre_roll..pre_roll + burst_frames];
    let bands = nf_room::band_levels(&recorded[..pre_roll], burst, config.sample_rate);
    let burst_rms = rms_opt(burst).unwrap_or(-120.0);
    let peak = burst
        .iter()
        .fold(0.0_f32, |acc, sample| acc.max(sample.abs()));
    let peak_dbfs = amplitude_dbfs(peak);
    let snr_db = noise_floor_dbfs.map(|noise| (burst_rms - noise).clamp(-20.0, 120.0));
    Ok(LevelCheckResult {
        rms_dbfs: burst_rms,
        peak_dbfs,
        noise_floor_dbfs,
        snr_db,
        clipped: peak >= CLIP_LEVEL,
        bands,
    })
}

fn rms_opt(samples: &[f32]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    let mean_square = samples
        .iter()
        .map(|sample| f64::from(*sample) * f64::from(*sample))
        .sum::<f64>()
        / samples.len() as f64;
    Some(amplitude_dbfs(mean_square.sqrt() as f32))
}

/// Deterministic pink-ish noise for the level check. A Paul Kellet economy
/// filter over a seeded xorshift generator; normalised to peak 1.
pub fn pink_noise(frames: usize, sample_rate: u32, seed: u32) -> Vec<f32> {
    let mut rng = seed.max(1);
    let mut b0 = 0.0_f64;
    let mut b1 = 0.0_f64;
    let mut b2 = 0.0_f64;
    let mut b3 = 0.0_f64;
    let mut b4 = 0.0_f64;
    let mut b5 = 0.0_f64;
    let mut b6 = 0.0_f64;
    let mut out = Vec::with_capacity(frames);
    let mut peak = 0.0_f64;
    for _ in 0..frames {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        let white = f64::from(rng) / f64::from(u32::MAX) * 2.0 - 1.0;
        b0 = 0.99886 * b0 + white * 0.0555179;
        b1 = 0.99332 * b1 + white * 0.0750759;
        b2 = 0.96900 * b2 + white * 0.1538520;
        b3 = 0.86650 * b3 + white * 0.3104856;
        b4 = 0.55000 * b4 + white * 0.5329522;
        b5 = -0.7616 * b5 - white * 0.0168980;
        let value = b0 + b1 + b2 + b3 + b4 + b5 + b6 + white * 0.5362;
        b6 = white * 0.115926;
        peak = peak.max(value.abs());
        out.push(value as f32);
    }
    if peak > 0.0 {
        for sample in &mut out {
            *sample = (*sample as f64 / peak) as f32;
        }
    }
    let _ = sample_rate;
    out
}

// ---------------------------------------------------------------------------
// Platform queries
// ---------------------------------------------------------------------------

/// Enumerate Core Audio input devices. Empty on non-macOS builds.
pub fn list_input_devices() -> Result<Vec<InputDevice>, MeasureError> {
    #[cfg(target_os = "macos")]
    {
        macos::list_input_devices()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(MeasureError::Unsupported(
            "device enumeration is implemented for macOS".to_string(),
        ))
    }
}

/// UID of the current default output device.
pub fn default_output_uid() -> Result<String, MeasureError> {
    #[cfg(target_os = "macos")]
    {
        macos::default_output_uid()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(MeasureError::Unsupported(
            "device enumeration is implemented for macOS".to_string(),
        ))
    }
}

/// Number of output channels on a device.
pub fn output_channel_count(uid: &str) -> Result<u32, MeasureError> {
    #[cfg(target_os = "macos")]
    {
        macos::output_channel_count(uid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = uid;
        Err(MeasureError::Unsupported(
            "device enumeration is implemented for macOS".into(),
        ))
    }
}

/// Microphone TCC authorization status.
pub fn permission_status() -> PermissionStatus {
    #[cfg(target_os = "macos")]
    {
        macos::permission_status()
    }
    #[cfg(not(target_os = "macos"))]
    {
        PermissionStatus::Unknown
    }
}

/// Request microphone TCC access, blocking up to `timeout`.
pub fn request_permission(timeout: Duration) -> PermissionStatus {
    #[cfg(target_os = "macos")]
    {
        macos::request_permission(timeout)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = timeout;
        PermissionStatus::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{FakeBackend, FakeBehavior, FakeHook};
    use super::*;
    use std::sync::atomic::Ordering;

    fn test_config() -> MeasureConfig {
        MeasureConfig {
            output_uid: "output-uid".to_string(),
            output_channel: 1,
            input_uid: "input-uid".to_string(),
            input_channel: 0,
            loopback_channel: Some(1),
            sample_rate: 48_000,
            sweep_spec: SweepSpec {
                duration_s: 0.2,
                fade_s: 0.002,
                ..SweepSpec::default()
            },
            level_dbfs: -20.0,
            repeats: 2,
            pre_roll_s: 0.1,
            tail_s: 0.1,
            gap_s: 0.05,
        }
    }

    fn options(backend: FakeBackend, hook: Arc<FakeHook>) -> SessionOptions {
        SessionOptions::new()
            .with_backend(Box::new(backend))
            .with_hook(hook)
    }

    #[test]
    fn config_rejects_bad_rates_levels_channels_and_lengths() {
        test_config().validate().unwrap();
        let mut bad = test_config();
        bad.sample_rate = 12_345;
        assert!(bad.validate().is_err());
        let mut bad = test_config();
        bad.output_uid.clear();
        assert!(bad.validate().is_err());
        let mut bad = test_config();
        bad.level_dbfs = 6.0;
        assert!(bad.validate().is_err());
        let mut bad = test_config();
        bad.repeats = 0;
        assert!(bad.validate().is_err());
        let mut bad = test_config();
        bad.loopback_channel = Some(bad.input_channel);
        assert!(bad.validate().is_err());
        let mut bad = test_config();
        bad.sweep_spec.sample_rate = 44_100;
        assert!(bad.validate().is_err());
        let mut bad = test_config();
        bad.pre_roll_s = -1.0;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn successful_session_returns_ir_and_zero_drift() {
        let hook = Arc::new(FakeHook::new());
        let session = MeasurementSession::start_with(
            test_config(),
            options(
                FakeBackend::new(FakeBehavior::Success {
                    delay: 480,
                    gain: 1.0,
                }),
                Arc::clone(&hook),
            ),
        )
        .unwrap();
        let result = session.wait().unwrap();
        assert_eq!(hook.suspend_count(), 1);
        assert_eq!(hook.restore_count(), 1);
        assert_eq!(result.takes.len(), 2);
        assert!(result.recorded_loopback.is_some());
        let first = &result.takes[0];
        assert!(
            (first.direct_delay_samples - 5_280.0).abs() < 8.0,
            "delay {}",
            first.direct_delay_samples
        );
        assert!(
            first.analysis.peak_amplitude > 0.01,
            "peak {} db {} delay {}",
            first.analysis.peak_amplitude,
            first.analysis.peak_db,
            first.direct_delay_samples
        );
        assert!(!first.analysis.magnitude.is_empty());
        let drift = result.drift.expect("loopback drift estimate");
        assert!(drift.ppm.abs() < 1.0, "{drift:?}");
        assert!(result.recorded_input.len() == 31_200);
    }

    #[test]
    fn cancellation_restores_the_hook() {
        let hook = Arc::new(FakeHook::new());
        let session = MeasurementSession::start_with(
            test_config(),
            options(
                FakeBackend::new(FakeBehavior::CancelForever),
                Arc::clone(&hook),
            ),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(40));
        session.cancel();
        let error = session.wait().unwrap_err();
        assert!(matches!(error, MeasureError::Cancelled));
        assert_eq!(hook.suspend_count(), 1);
        assert_eq!(hook.restore_count(), 1);
    }

    #[test]
    fn backend_error_restores_the_hook() {
        let hook = Arc::new(FakeHook::new());
        let session = MeasurementSession::start_with(
            test_config(),
            options(FakeBackend::new(FakeBehavior::FailStart), Arc::clone(&hook)),
        )
        .unwrap();
        let error = session.wait().unwrap_err();
        assert!(matches!(error, MeasureError::Backend(_)));
        assert_eq!(hook.suspend_count(), 1);
        assert_eq!(hook.restore_count(), 1);
    }

    #[test]
    fn capture_error_restores_the_hook() {
        let hook = Arc::new(FakeHook::new());
        let session = MeasurementSession::start_with(
            test_config(),
            options(
                FakeBackend::new(FakeBehavior::FailAfter { frames: 1_000 }),
                Arc::clone(&hook),
            ),
        )
        .unwrap();
        let error = session.wait().unwrap_err();
        assert!(matches!(error, MeasureError::Backend(_)));
        assert_eq!(hook.restore_count(), 1);
    }

    #[test]
    fn suspended_live_tap_is_not_restored_when_suspend_fails() {
        let hook = Arc::new(FakeHook::new());
        hook.fail_suspend.store(true, Ordering::SeqCst);
        let Err(error) = MeasurementSession::start_with(
            test_config(),
            options(FakeBackend::new(FakeBehavior::FailStart), Arc::clone(&hook)),
        ) else {
            panic!("start should have failed");
        };
        assert!(matches!(error, MeasureError::Backend(_)));
        assert_eq!(hook.suspend_count(), 1);
        assert_eq!(hook.restore_count(), 0);
    }

    #[test]
    fn level_check_reports_level_and_noise_floor() {
        let config = LevelCheckConfig {
            output_uid: "output-uid".to_string(),
            output_channel: 0,
            input_uid: "input-uid".to_string(),
            input_channel: 0,
            sample_rate: 48_000,
            level_dbfs: -20.0,
            burst_s: 0.5,
        };
        let hook = Arc::new(FakeHook::new());
        let result = level_check(
            &config,
            SessionOptions::new()
                .with_backend(Box::new(FakeBackend::new(FakeBehavior::Success {
                    delay: 32,
                    gain: 1.0,
                })))
                .with_hook(hook.clone()),
        )
        .unwrap();
        assert!((result.rms_dbfs + 20.0).abs() < 1.5, "{result:?}");
        assert!(!result.clipped);
        assert_eq!(result.noise_floor_dbfs, Some(-120.0));
        assert!((result.bands.full.rms_dbfs - result.rms_dbfs).abs() < 1e-4);
        assert!(result.bands.mid.rms_dbfs > -40.0, "{:?}", result.bands);
        assert_eq!(hook.suspend_count(), 1);
        assert_eq!(hook.restore_count(), 1);
    }

    #[test]
    #[ignore = "requires NF_HW_TEST=1, a microphone and TCC permission"]
    fn hardware_default_devices_capture_an_ir_peak() {
        if std::env::var("NF_HW_TEST").ok().as_deref() != Some("1") {
            eprintln!("skipping hardware test: set NF_HW_TEST=1 to run it");
            return;
        }
        let status = permission_status();
        let status = if status.is_authorized() {
            status
        } else {
            request_permission(Duration::from_secs(15))
        };
        if !status.is_authorized() {
            eprintln!("skipping hardware test: microphone permission is {status:?}");
            return;
        }
        let output_uid = default_output_uid().expect("default output");
        let devices = list_input_devices().expect("input devices");
        eprintln!("default output: {output_uid}");
        for device in &devices {
            eprintln!("input: {device:?}");
        }
        let Some(input) = devices
            .iter()
            .find(|device| device.is_default)
            .or_else(|| devices.first())
        else {
            eprintln!("skipping hardware test: no input device");
            return;
        };
        let config = MeasureConfig {
            output_uid,
            output_channel: 0,
            input_uid: input.uid.clone(),
            input_channel: 0,
            loopback_channel: None,
            sample_rate: 48_000,
            sweep_spec: SweepSpec {
                duration_s: 1.0,
                fade_s: 0.01,
                ..SweepSpec::default()
            },
            level_dbfs: -20.0,
            repeats: 1,
            pre_roll_s: 0.3,
            tail_s: 0.5,
            gap_s: 0.2,
        };
        let session = MeasurementSession::start_with(config, SessionOptions::new()).expect("start");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            match session.recv_timeout(Duration::from_millis(250)) {
                Ok(SessionEvent::Done(result)) => {
                    let take = result.takes.first().expect("one take");
                    assert!(take.ir.len() > 1_000);
                    assert!(take.analysis.peak_amplitude > 1.0e-6, "{:?}", take.analysis);
                    eprintln!(
                        "hardware measurement: input={} peak_db={:.1} delay={:.1} warnings={:?}",
                        input.uid,
                        take.analysis.peak_db,
                        take.direct_delay_samples,
                        result.warnings
                    );
                    break;
                }
                Ok(SessionEvent::Error(error)) => panic!("hardware measurement failed: {error}"),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    if std::time::Instant::now() > deadline {
                        session.cancel();
                        panic!("hardware measurement timed out");
                    }
                }
                Err(RecvTimeoutError::Disconnected) => panic!("measurement worker disappeared"),
            }
        }
        session.join().expect("join");
    }

    #[test]
    #[ignore = "requires NF_HW_TEST=1 and a BlackHole device with at least two output channels"]
    fn hardware_playback_routes_to_two_channels() {
        if std::env::var("NF_HW_TEST").ok().as_deref() != Some("1") {
            eprintln!("skipping hardware test: set NF_HW_TEST=1 to run it");
            return;
        }
        let output = list_input_devices()
            .unwrap()
            .into_iter()
            .find(|device| device.uid.contains("BlackHole") && device.output_channels >= 2)
            .expect("BlackHole output with two channels");
        let config = SweepPlaybackConfig {
            output_uid: output.uid,
            sweep_spec: SweepSpec {
                duration_s: 1.0,
                ..SweepSpec::default()
            },
            ..SweepPlaybackConfig::default()
        };
        play_sweep(
            &config,
            PlaybackOptions::new().with_output_route(OutputRoute::Channels(vec![0, 1])),
        )
        .unwrap();
    }

    #[test]
    #[ignore = "requires NF_HW_TEST=1 and a BlackHole 2ch virtual loopback device"]
    fn hardware_virtual_loopback_captures_a_loud_ir() {
        if std::env::var("NF_HW_TEST").ok().as_deref() != Some("1") {
            eprintln!("skipping hardware test: set NF_HW_TEST=1 to run it");
            return;
        }
        let devices = list_input_devices().expect("input devices");
        let Some(loopback) = devices
            .iter()
            .find(|device| device.uid.contains("BlackHole") && device.output_channels > 0)
        else {
            eprintln!("skipping hardware loopback test: no BlackHole device");
            return;
        };
        let config = MeasureConfig {
            output_uid: loopback.uid.clone(),
            output_channel: 0,
            input_uid: loopback.uid.clone(),
            input_channel: 0,
            loopback_channel: None,
            sample_rate: 48_000,
            sweep_spec: SweepSpec {
                duration_s: 1.0,
                fade_s: 0.01,
                ..SweepSpec::default()
            },
            level_dbfs: -20.0,
            repeats: 1,
            pre_roll_s: 0.3,
            tail_s: 0.5,
            gap_s: 0.2,
        };
        let session = MeasurementSession::start_with(config, SessionOptions::new()).expect("start");
        let result = session.wait().expect("loopback measurement");
        let take = result.takes.first().expect("one take");
        eprintln!(
            "virtual loopback: peak_db={:.1} delay={:.1} ir={} warnings={:?}",
            take.analysis.peak_db,
            take.direct_delay_samples,
            take.ir.len(),
            result.warnings
        );
        assert!(
            take.analysis.peak_db > -40.0,
            "virtual loopback should capture the sweep, got {} dB",
            take.analysis.peak_db
        );
    }

    #[test]
    #[ignore = "requires NF_HW_TEST=1 and two different input/output devices"]
    fn hardware_mixed_devices_build_a_compensated_aggregate() {
        if std::env::var("NF_HW_TEST").ok().as_deref() != Some("1") {
            eprintln!("skipping hardware test: set NF_HW_TEST=1 to run it");
            return;
        }
        let output_uid = default_output_uid().expect("default output");
        let devices = list_input_devices().expect("input devices");
        let Some(input) = devices
            .iter()
            .find(|device| device.transport == TransportType::BuiltIn)
        else {
            eprintln!("skipping mixed-device test: no built-in input");
            return;
        };
        if input.uid == output_uid {
            eprintln!("skipping mixed-device test: default input and output are the same device");
            return;
        }
        let config = MeasureConfig {
            output_uid,
            output_channel: 0,
            input_uid: input.uid.clone(),
            input_channel: 0,
            loopback_channel: None,
            sample_rate: 48_000,
            sweep_spec: SweepSpec {
                duration_s: 0.5,
                fade_s: 0.005,
                ..SweepSpec::default()
            },
            level_dbfs: -20.0,
            repeats: 1,
            pre_roll_s: 0.3,
            tail_s: 0.5,
            gap_s: 0.2,
        };
        let session = MeasurementSession::start(config).expect("start");
        match session.wait() {
            Ok(result) => {
                assert!(!result.recorded_input.is_empty());
                assert!(result
                    .warnings
                    .contains(&MeasureWarning::DriftWithoutReference));
                eprintln!(
                    "mixed-device aggregate captured {} frames, warnings={:?}",
                    result.recorded_input.len(),
                    result.warnings
                );
            }
            Err(MeasureError::NoSignal) => {
                eprintln!("mixed-device aggregate captured but found no acoustic direct sound");
            }
            Err(error) => panic!("mixed-device measurement failed: {error}"),
        }
    }

    #[test]
    fn pink_noise_is_deterministic_finite_and_normalised() {
        let first = pink_noise(4_800, 48_000, 7);
        let second = pink_noise(4_800, 48_000, 7);
        assert_eq!(first, second);
        assert_eq!(first.len(), 4_800);
        assert!(first.iter().all(|sample| sample.is_finite()));
        let peak = first
            .iter()
            .fold(0.0_f32, |acc, sample| acc.max(sample.abs()));
        assert!((peak - 1.0).abs() < 1e-4, "{peak}");
        assert_ne!(first, pink_noise(4_800, 48_000, 8));
    }
}
