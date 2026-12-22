//! Exclusive room-measurement core. It is platform-neutral and hardware-free;
//! a platform backend is installed once with [`install_platform`]:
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

mod capture;
mod config;
mod diagnostics;
mod drift;
mod level;
mod live_input;
mod platform;
mod playback;
mod render;
mod results;
mod session;
mod types;
mod worker;

use session::{default_backend, HookGuard};
use worker::{run_worker, WorkerJob, WorkerLinks};
mod ring;

use platform::installed;
pub use platform::{install_platform, Platform};

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

use std::time::Duration;

pub(crate) use capture::frames;
pub use capture::{CapturePlan, CaptureSink, LevelSnapshot};
pub use config::MeasureConfig;
pub use diagnostics::{
    amplitude_dbfs as dbfs, digital_silence, rms_dbfs, CLIP_LEVEL,
    MAX_NOISE_FLOOR_DBFS as NOISY_ROOM_THRESHOLD_DBFS, MIN_DIRECT_DBFS,
};
pub use drift::DriftEstimate as ClockDrift;
pub use level::{level_check, level_check_with, pink_noise, LevelCheckConfig, LevelCheckResult};
pub use live_input::{start_live_input, LiveInput, LiveInputConfig, LiveInputLost, LiveInputSink};
pub use playback::{
    play_noise_burst, play_sweep, start_click_train, ClickTrainConfig, ClickTrainPlayer,
    NoiseBurstConfig, PlaybackBackend, PlaybackOptions, PlaybackPlan, SweepPlaybackConfig,
    SweepPlaybackResult, DEFAULT_CLICK_LEVEL_DBFS, DEFAULT_PLAYBACK_LEVEL_DBFS,
    DEFAULT_PLAYBACK_PRE_ROLL_S,
};
pub use render::{render_loop, render_output, LoopRoute, LoopSignal, OutputRoute};
pub use results::{
    AnalysisSummary, MeasureStage, MeasureWarning, MeasurementResult, ProgressEvent, SessionEvent,
    SpectrumPoint, TakeResult,
};
pub use session::{
    CancelToken, LiveTapHook, MeasurementBackend, MeasurementSession, SessionControl,
    SessionOptions,
};
pub use types::{InputDevice, MeasureError, PermissionStatus, TransportType};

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
/// Seconds kept before the detected direct sound. The band-limited sweep pulse
/// rings around 20 Hz before it too; cutting that off bends the bass by 2 dB.
pub const IR_PRE_ROLL_S: f64 = 0.2;
/// Search window for a direct arrival after its expected sweep start.
pub const DIRECT_SEARCH_S: f64 = 0.5;
/// Drift magnitude above which a warning is emitted.
pub const DRIFT_WARN_PPM: f64 = 100.0;
/// Hard upper bound for one capture.
pub const MAX_CAPTURE_SECONDS: f64 = 120.0;

// ---------------------------------------------------------------------------
// Platform queries
// ---------------------------------------------------------------------------

const DEVICES_UNSUPPORTED: &str = "Audio devices are not available on this system.";

/// Enumerate input devices through the installed platform.
pub fn list_input_devices() -> Result<Vec<InputDevice>, MeasureError> {
    match installed() {
        Some(platform) => (platform.list_input_devices)(),
        None => Err(MeasureError::Unsupported(DEVICES_UNSUPPORTED.to_string())),
    }
}

/// UID of the current default output device.
pub fn default_output_uid() -> Result<String, MeasureError> {
    match installed() {
        Some(platform) => (platform.default_output_uid)(),
        None => Err(MeasureError::Unsupported(DEVICES_UNSUPPORTED.to_string())),
    }
}

/// Number of output channels on a device.
pub fn output_channel_count(uid: &str) -> Result<u32, MeasureError> {
    match installed() {
        Some(platform) => (platform.output_channel_count)(uid),
        None => Err(MeasureError::Unsupported(DEVICES_UNSUPPORTED.to_string())),
    }
}

/// Microphone TCC authorization status. `Unknown` without a platform.
pub fn permission_status() -> PermissionStatus {
    installed().map_or(PermissionStatus::Unknown, |platform| {
        (platform.permission_status)()
    })
}

/// Request microphone TCC access, blocking up to `timeout`. `Unknown` without a platform.
pub fn request_permission(timeout: Duration) -> PermissionStatus {
    installed().map_or(PermissionStatus::Unknown, |platform| {
        (platform.request_permission)(timeout)
    })
}
