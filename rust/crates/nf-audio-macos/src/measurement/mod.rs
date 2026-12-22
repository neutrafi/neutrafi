//! Core Audio half of room measurement. The platform-neutral core is the
//! `nf-measure` crate. This module supplies its Core Audio backends and the
//! realtime render entry points, and re-exports the measurement API so
//! `nf_audio_macos::measurement::...` paths keep working.

mod macos;
mod parts;
mod playback {
    pub(crate) mod mac;
}
mod render;

#[cfg(test)]
mod hardware_tests;

use nf_measure::Platform;

pub use nf_measure::{dbfs, rms_dbfs};
pub use nf_measure::{
    default_output_uid, level_check, level_check_with, list_input_devices, output_channel_count,
    permission_status, pink_noise, play_noise_burst, play_sweep, request_permission,
    start_click_train, start_live_input, AnalysisSummary, CancelToken, CapturePlan, CaptureSink,
    ClickTrainConfig, ClickTrainPlayer, ClockDrift, InputDevice, LevelCheckConfig,
    LevelCheckResult, LevelSnapshot, LiveInput, LiveInputConfig, LiveInputSink, LiveTapHook,
    MeasureConfig, MeasureError, MeasureStage, MeasureWarning, MeasurementBackend,
    MeasurementResult, MeasurementSession, NoiseBurstConfig, OutputRoute, PermissionStatus,
    PlaybackBackend, PlaybackOptions, PlaybackPlan, ProgressEvent, SessionControl, SessionEvent,
    SessionOptions, SpectrumPoint, SweepPlaybackConfig, SweepPlaybackResult, TakeResult,
    TransportType, CLIP_LEVEL, DEFAULT_CLICK_LEVEL_DBFS, DEFAULT_LEVEL_DBFS,
    DEFAULT_PLAYBACK_LEVEL_DBFS, DEFAULT_PLAYBACK_PRE_ROLL_S, DEFAULT_PRE_ROLL_S,
    DEFAULT_SAMPLE_RATE, DEFAULT_TAIL_S, DIRECT_SEARCH_S, DRIFT_WARN_PPM, IR_PRE_ROLL_S,
    IR_WINDOW_S, MAX_CAPTURE_SECONDS, MIN_DIRECT_DBFS, NOISY_ROOM_THRESHOLD_DBFS,
};
pub use render::MeasureLoopArgs;

/// The Core Audio backends for `nf-measure`. The desktop passes this to
/// `nf_measure::install_platform` once at startup, on macOS.
pub static PLATFORM: Platform = Platform {
    measurement_backend: new_measurement_backend,
    playback_backend: new_playback_backend,
    list_input_devices: macos::list_input_devices,
    default_output_uid: macos::default_output_uid,
    output_channel_count: macos::output_channel_count,
    permission_status: macos::permission_status,
    request_permission: macos::request_permission,
};

fn new_measurement_backend() -> Box<dyn MeasurementBackend> {
    Box::new(macos::MacMeasurementBackend::new())
}

fn new_playback_backend() -> Box<dyn PlaybackBackend> {
    Box::new(playback::mac::MacPlaybackBackend::new())
}
