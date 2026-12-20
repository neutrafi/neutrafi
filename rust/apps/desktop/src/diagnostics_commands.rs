//! Hardware check: guided diagnostics the user runs on their own Mac.
//!
//! Tests cannot exercise a real interface, speakers or a phone, so this module
//! gives the user one page of checks that each report what they observed:
//!
//! - devices and a reversible volume write on the default output,
//! - a quiet sweep played to left, right or both channels (the user confirms
//!   what they heard in the UI),
//! - a loopback measurement through a selected input with per-channel arrival,
//! - the Correction stage control path and its bypass crossfade,
//! - live-tap exclusion status for one app,
//! - a throwaway survey recording saved, reloaded, checksummed and deleted,
//! - the Remote listener and paired-phone state (no secrets),
//! - a local Markdown + JSON report with the home folder shown as `~`.
//!
//! Audio only starts when the user presses Run. Playback is capped well below
//! full scale and always has a Stop control. Nothing leaves the machine.

use crate::capture_store::{CaptureChannel, CaptureStore, NewCapture};
use crate::device_commands;
use crate::dropout_counters::{self, DropoutStatus};
use crate::issue_link;
use crate::logging;
use crate::redact::Redactor;
use crate::remote_commands::{self, RemoteStatus};
use crate::report_bundle;
use crate::{AppState, CommandError};
use nf_devices::{AudioDevice, AudioProcess, DeviceBackend, DeviceKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::sync::Mutex;
#[cfg(target_os = "macos")]
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};

#[cfg(target_os = "macos")]
use crate::measure_commands::build_hook;
#[cfg(target_os = "macos")]
use nf_audio_macos::SweepSpec;
#[cfg(target_os = "macos")]
use nf_measure::{
    play_sweep, CancelToken, MeasureConfig, MeasurementResult, MeasurementSession, OutputRoute,
    PlaybackOptions, SessionEvent, SessionOptions, SweepPlaybackConfig,
};
#[cfg(target_os = "macos")]
use std::sync::mpsc::RecvTimeoutError;

mod correction;
mod devices;
mod exclusion;
mod export;
mod loopback;
mod phone;
mod report;
mod survey;
mod sweep;
mod sweep_run;
mod system;

pub use correction::__cmd__diagnostics_correction;
pub use correction::__tauri_command_name_diagnostics_correction;
#[cfg(test)]
pub(crate) use correction::correction_verdict;
pub use correction::diagnostics_correction;
pub use devices::__cmd__diagnostics_devices;
pub use devices::__tauri_command_name_diagnostics_devices;
#[cfg(test)]
pub(crate) use devices::device_rows;
#[cfg(test)]
pub(crate) use devices::devices_verdict;
pub use devices::diagnostics_devices;
#[cfg(test)]
pub(crate) use devices::probe_level;
#[cfg(test)]
pub(crate) use devices::volume_round_trip;
pub use devices::CheckInput;
#[cfg(test)]
pub use devices::VolumeProbe;
pub use devices::STATUSES;
pub use exclusion::__cmd__diagnostics_app_exclusion;
pub use exclusion::__tauri_command_name_diagnostics_app_exclusion;
pub use exclusion::diagnostics_app_exclusion;
#[cfg(test)]
pub(crate) use exclusion::exclusion_candidates;
#[cfg(test)]
pub(crate) use exclusion::exclusion_verdict;
pub use export::__cmd__diagnostics_export_report;
pub use export::__cmd__diagnostics_pending_crash;
pub use export::__cmd__diagnostics_report_link;
pub use export::__cmd__diagnostics_report_path;
pub use export::__tauri_command_name_diagnostics_export_report;
pub use export::__tauri_command_name_diagnostics_pending_crash;
pub use export::__tauri_command_name_diagnostics_report_link;
pub use export::__tauri_command_name_diagnostics_report_path;
pub use export::diagnostics_export_report;
pub use export::diagnostics_pending_crash;
pub use export::diagnostics_report_link;
pub use export::diagnostics_report_path;
pub use loopback::__cmd__diagnostics_loopback;
pub use loopback::__tauri_command_name_diagnostics_loopback;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(test)]
pub(crate) use loopback::arrival_from_samples;
pub use loopback::diagnostics_loopback;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(test)]
pub(crate) use loopback::summarize_loopback;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(test)]
pub(crate) use loopback::validate_loopback_request;
#[cfg(test)]
pub use loopback::ChannelArrival;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(test)]
pub use loopback::LoopbackRequest;
pub use phone::__cmd__diagnostics_phone_link;
pub use phone::__tauri_command_name_diagnostics_phone_link;
pub use phone::diagnostics_phone_link;
#[cfg(test)]
pub(crate) use phone::phone_verdict;
pub(crate) use report::build_report;
pub(crate) use report::normalize_status;
#[cfg(test)]
pub use report::overall_status;
pub(crate) use report::render_markdown;
#[cfg(test)]
pub(crate) use report::sanitize_value;
pub use report::AppInfo;
pub use report::Report;
pub use report::ReportCheck;
pub use report::SystemInfo;
pub use survey::__cmd__diagnostics_survey_roundtrip;
pub use survey::__tauri_command_name_diagnostics_survey_roundtrip;
pub use survey::diagnostics_survey_roundtrip;
#[cfg(test)]
pub(crate) use survey::survey_roundtrip;
#[cfg(test)]
pub(crate) use survey::synthetic_ir;
pub use sweep::__cmd__diagnostics_play_sweep;
pub use sweep::__cmd__diagnostics_stop_audio;
pub use sweep::__tauri_command_name_diagnostics_play_sweep;
pub use sweep::__tauri_command_name_diagnostics_stop_audio;
#[cfg(target_os = "macos")]
use sweep::check_sweep_spec;
pub use sweep::diagnostics_play_sweep;
pub use sweep::diagnostics_stop_audio;
#[cfg(not(target_os = "macos"))]
use sweep::unsupported;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(test)]
pub(crate) use sweep::validate_sweep_request;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(test)]
pub use sweep::SweepRequest;
#[cfg(target_os = "macos")]
use sweep_run::attach;
#[cfg(target_os = "macos")]
use sweep_run::request_stop;
#[cfg(target_os = "macos")]
use sweep_run::stop_requested;
#[cfg(target_os = "macos")]
use sweep_run::RunGuard;
pub(crate) use system::iso_utc;
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
#[cfg(test)]
pub(crate) use system::parse_os_release;
pub(crate) use system::resolve_bundle_path;
pub(crate) use system::system_info;
use system::unix_millis;
use system::unix_secs;

/// Lowest level the check sweeps may play at, in dBFS.
// macOS hardware checks and the cross-platform unit tests read these limits.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const SWEEP_LEVEL_MIN_DBFS: f32 = -60.0;
/// Highest level the check sweeps may play at. Deliberately far below full scale.
// macOS hardware checks and the cross-platform unit tests read these limits.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const SWEEP_LEVEL_MAX_DBFS: f32 = -12.0;
/// Largest per-channel arrival difference the Correction "Align arrival times"
/// control can compensate. Larger values are reported as a warning.
// macOS hardware checks and the cross-platform unit tests read these limits.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const ARRIVAL_LIMIT_MS: f64 = 20.0;
/// Below this SNR the arrival timing is not trusted.
// macOS hardware checks and the cross-platform unit tests read these limits.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const SNR_MIN_DB: f64 = 20.0;
const CHECK_SAMPLE_RATE: u32 = 48_000;
#[cfg(target_os = "macos")]
const CHECK_DURATION_S: f64 = 2.0;
const VOLUME_STEP: f32 = 0.01;
const VOLUME_TOLERANCE: f32 = 0.005;

/// Details with identifiers and serials mixed in, for the sanitiser tests.
#[cfg(test)]
fn sample_details() -> Value {
    serde_json::json!({ "uid": "dev-1", "name": "Studio", "nested": { "serialNumber": "C02X", "note": "/Users/alex/notes" } })
}

#[cfg(test)]
mod tests;
