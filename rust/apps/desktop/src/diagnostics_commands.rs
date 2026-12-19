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
use nf_audio_macos::{
    play_sweep, CancelToken, MeasureConfig, MeasurementResult, MeasurementSession, OutputRoute,
    PlaybackOptions, SessionEvent, SessionOptions, SweepPlaybackConfig, SweepSpec,
};
#[cfg(target_os = "macos")]
use std::sync::mpsc::RecvTimeoutError;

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

// ---------------------------------------------------------------------------
// Shared run slot: one diagnostic audio job at a time, with a Stop handle.
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
#[derive(Default)]
struct ActiveRun {
    stop_requested: bool,
    token: Option<CancelToken>,
}

#[cfg(target_os = "macos")]
static ACTIVE: Mutex<Option<ActiveRun>> = Mutex::new(None);

/// Marks an audio check as running; releases the slot on drop.
#[cfg(target_os = "macos")]
struct RunGuard;

#[cfg(target_os = "macos")]
impl RunGuard {
    fn begin() -> Result<Self, CommandError> {
        let mut slot = ACTIVE
            .lock()
            .map_err(|_| CommandError::internal("hardware check lock poisoned"))?;
        if slot.is_some() {
            return Err(CommandError::new(
                "diagnostics.busy",
                "Another hardware check is already playing audio.",
            ));
        }
        *slot = Some(ActiveRun::default());
        Ok(Self)
    }
}

#[cfg(target_os = "macos")]
impl Drop for RunGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = ACTIVE.lock() {
            *slot = None;
        }
    }
}

/// Hand the running playback or session to the Stop control.
#[cfg(target_os = "macos")]
fn attach(token: CancelToken) {
    if let Ok(mut slot) = ACTIVE.lock() {
        if let Some(run) = slot.as_mut() {
            if run.stop_requested {
                token.cancel();
            }
            run.token = Some(token);
        }
    }
}

#[cfg(target_os = "macos")]
fn stop_requested() -> bool {
    ACTIVE
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|run| run.stop_requested))
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn request_stop() -> bool {
    let Ok(mut slot) = ACTIVE.lock() else {
        return false;
    };
    match slot.as_mut() {
        Some(run) => {
            run.stop_requested = true;
            if let Some(token) = &run.token {
                token.cancel();
            }
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Check results (the UI sends these back when exporting)
// ---------------------------------------------------------------------------

/// Status values the report understands. Anything else becomes `notRun`.
pub const STATUSES: [&str; 4] = ["pass", "fail", "skipped", "notRun"];

/// One check result as the page shows it. `details` is the raw, sanitised
/// payload that the report carries.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckInput {
    pub id: String,
    pub title: String,
    pub status: String,
    pub summary: String,
    #[serde(default)]
    pub answer: Option<String>,
    #[serde(default)]
    pub details: Value,
}

// ---------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeRow {
    pub level_percent: f32,
    pub writable: bool,
    pub path: String,
}

/// One device as the page lists it. `uid` is needed to address the device in
/// later checks; the report strips it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRow {
    pub uid: String,
    pub name: String,
    pub kind: String,
    pub transport: String,
    pub input_channels: u32,
    pub output_channels: u32,
    pub nominal_sample_rate: f64,
    pub available_sample_rates: Vec<f64>,
    pub is_default: bool,
    pub alive: bool,
    pub volume: Option<VolumeRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeProbe {
    pub status: String,
    pub detail: String,
    pub original_percent: Option<f32>,
    pub probe_percent: Option<f32>,
    pub restored_percent: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicesCheck {
    pub status: String,
    pub summary: String,
    pub devices: Vec<DeviceRow>,
    pub volume_test: Option<VolumeProbe>,
}

pub(crate) fn device_rows(devices: &[AudioDevice]) -> Vec<DeviceRow> {
    devices
        .iter()
        .map(|device| {
            let is_default = match device.kind {
                DeviceKind::Output => device.is_default_output,
                DeviceKind::Input => device.is_default_input,
            };
            DeviceRow {
                uid: device.uid.clone(),
                name: device.name.clone(),
                kind: match device.kind {
                    DeviceKind::Output => "output".to_string(),
                    DeviceKind::Input => "input".to_string(),
                },
                transport: device_commands::transport_label(device.transport).to_string(),
                input_channels: device.input_channels,
                output_channels: device.output_channels,
                nominal_sample_rate: device.nominal_sample_rate,
                available_sample_rates: device.available_sample_rates.clone(),
                is_default,
                alive: device.alive,
                volume: device.volume.as_ref().map(|volume| VolumeRow {
                    level_percent: round_percent(volume.level),
                    writable: volume.writable,
                    path: volume.path.clone(),
                }),
            }
        })
        .collect()
}

fn round_percent(level: f32) -> f32 {
    (level * 100.0 * 10.0).round() / 10.0
}

/// The level the write test moves to: one percentage point, toward the middle
/// of the range so it never clips at either end.
pub(crate) fn probe_level(level: f32) -> f32 {
    let next = if level > 0.5 {
        level - VOLUME_STEP
    } else {
        level + VOLUME_STEP
    };
    next.clamp(0.0, 1.0)
}

/// Move the output volume one step, read it back, then restore the original.
/// The restore runs even when the write or read-back fails.
pub(crate) fn volume_round_trip(backend: &dyn DeviceBackend, uid: &str) -> VolumeProbe {
    let skipped = |detail: &str| VolumeProbe {
        status: "skipped".to_string(),
        detail: detail.to_string(),
        original_percent: None,
        probe_percent: None,
        restored_percent: None,
    };
    let original = match backend.get_volume(uid) {
        Ok(Some(volume)) if volume.writable => volume,
        Ok(Some(_)) => return skipped("This output reports its volume as read-only."),
        Ok(None) => return skipped("This output exposes no volume control."),
        Err(error) => return skipped(&format!("Volume could not be read: {error}")),
    };
    let target = probe_level(original.level);
    let written = backend.set_volume(uid, target).is_ok();
    let read_back = backend.get_volume(uid).ok().flatten().map(|v| v.level);
    let restore_ok = backend.set_volume(uid, original.level).is_ok();
    let restored = backend.get_volume(uid).ok().flatten().map(|v| v.level);

    let wrote =
        written && read_back.is_some_and(|level| (level - target).abs() <= VOLUME_TOLERANCE);
    let restored_ok = restore_ok
        && restored.is_some_and(|level| (level - original.level).abs() <= VOLUME_TOLERANCE);
    let detail = match (wrote, restored_ok) {
        (true, true) => "Stepped the volume by one point and restored it.".to_string(),
        (false, true) => "The device did not accept the one-point write. Volume was restored.".to_string(),
        (_, false) => format!(
            "Volume could not be restored automatically. Set the output volume back to {:.0}% in System Settings.",
            round_percent(original.level)
        ),
    };
    VolumeProbe {
        status: if wrote && restored_ok { "pass" } else { "fail" }.to_string(),
        detail,
        original_percent: Some(round_percent(original.level)),
        probe_percent: read_back.map(round_percent),
        restored_percent: restored.map(round_percent),
    }
}

pub(crate) fn devices_verdict(
    rows: Vec<DeviceRow>,
    volume_test: Option<VolumeProbe>,
) -> DevicesCheck {
    let outputs = rows.iter().filter(|row| row.kind == "output").count();
    let inputs = rows.iter().filter(|row| row.kind == "input").count();
    let volume_failed = volume_test
        .as_ref()
        .is_some_and(|probe| probe.status == "fail");
    let (status, mut summary) = if outputs == 0 {
        ("fail", "No output device was found.".to_string())
    } else if volume_failed {
        (
            "fail",
            format!("{outputs} output and {inputs} input devices."),
        )
    } else {
        (
            "pass",
            format!("{outputs} output and {inputs} input devices."),
        )
    };
    if let Some(probe) = &volume_test {
        summary.push(' ');
        summary.push_str(&probe.detail);
    }
    DevicesCheck {
        status: status.to_string(),
        summary,
        devices: rows,
        volume_test,
    }
}

#[tauri::command]
pub async fn diagnostics_devices(write_test: bool) -> Result<DevicesCheck, CommandError> {
    tauri::async_runtime::spawn_blocking(move || -> Result<DevicesCheck, CommandError> {
        let backend = device_commands::service().backend();
        let devices = backend.list_devices()?;
        let rows = device_rows(&devices);
        let volume_test = if write_test {
            devices
                .iter()
                .find(|device| device.kind == DeviceKind::Output && device.is_default_output)
                .map(|device| volume_round_trip(backend, &device.uid))
        } else {
            None
        };
        Ok(devices_verdict(rows, volume_test))
    })
    .await
    .map_err(|error| CommandError::internal(format!("device check failed: {error}")))?
}

// ---------------------------------------------------------------------------
// Sweep playback
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct SweepRequest {
    pub output_uid: String,
    /// Output channels to carry the sweep: `[left]`, `[right]` or `[left, right]`.
    pub channels: Vec<u16>,
    pub level_dbfs: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepOutcome {
    pub completed: bool,
    pub stopped: bool,
    pub channels: Vec<u16>,
    pub level_dbfs: f32,
    pub duration_ms: u32,
}

// Only the macOS sweep check calls this; the unit tests cover it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn validate_sweep_request(request: &SweepRequest) -> Result<(), CommandError> {
    if request.output_uid.trim().is_empty() {
        return Err(CommandError::new(
            "diagnostics.invalid",
            "Choose an output device first.",
        ));
    }
    let channels = &request.channels;
    let distinct = channels
        .iter()
        .enumerate()
        .all(|(index, channel)| !channels[..index].contains(channel));
    if channels.is_empty() || channels.len() > 2 || !distinct {
        return Err(CommandError::new(
            "diagnostics.invalid",
            "Choose the left, the right or both output channels.",
        ));
    }
    if !(SWEEP_LEVEL_MIN_DBFS..=SWEEP_LEVEL_MAX_DBFS).contains(&request.level_dbfs) {
        return Err(CommandError::new(
            "diagnostics.level",
            format!(
                "The check level must be between {SWEEP_LEVEL_MIN_DBFS} and {SWEEP_LEVEL_MAX_DBFS} dBFS."
            ),
        ));
    }
    Ok(())
}

/// The quiet 20 Hz to 20 kHz sweep used by every hardware check.
#[cfg(target_os = "macos")]
fn check_sweep_spec() -> SweepSpec {
    SweepSpec {
        start_hz: 20.0,
        end_hz: 20_000.0,
        duration_s: CHECK_DURATION_S,
        sample_rate: CHECK_SAMPLE_RATE,
        fade_s: 0.01,
    }
}

#[cfg(target_os = "macos")]
fn route_for(channels: &[u16]) -> OutputRoute {
    match channels {
        [single] => OutputRoute::Channel(*single),
        many => OutputRoute::Channels(many.to_vec()),
    }
}

#[cfg(target_os = "macos")]
fn play_check_sweep(app: &AppHandle, request: &SweepRequest) -> Result<SweepOutcome, CommandError> {
    let token = CancelToken::new();
    attach(token.clone());
    let config = SweepPlaybackConfig {
        output_uid: request.output_uid.clone(),
        output_channel: u32::from(request.channels[0]),
        sample_rate: CHECK_SAMPLE_RATE,
        sweep_spec: check_sweep_spec(),
        level_dbfs: request.level_dbfs,
        ..SweepPlaybackConfig::default()
    };
    let options = PlaybackOptions::new()
        .with_output_route(route_for(&request.channels))
        .with_hook(build_hook(app, true)?)
        .with_cancel(token.clone());
    let result = play_sweep(&config, options);
    let stopped = token.is_cancelled();
    let outcome = |completed: bool| SweepOutcome {
        completed,
        stopped,
        channels: request.channels.clone(),
        level_dbfs: request.level_dbfs,
        duration_ms: (CHECK_DURATION_S * 1_000.0 + 250.0) as u32,
    };
    match result {
        Ok(_) => Ok(outcome(!stopped)),
        Err(_) if stopped => Ok(outcome(false)),
        Err(error) => Err(CommandError::new(error.code(), error.to_string())),
    }
}

/// Play the check sweep to the chosen output channels. Returns when playback
/// finishes or Stop is pressed.
#[tauri::command]
pub async fn diagnostics_play_sweep(
    app: AppHandle,
    request: SweepRequest,
) -> Result<SweepOutcome, CommandError> {
    #[cfg(target_os = "macos")]
    {
        validate_sweep_request(&request)?;
        let guard = RunGuard::begin()?;
        tauri::async_runtime::spawn_blocking(move || {
            let _guard = guard;
            play_check_sweep(&app, &request)
        })
        .await
        .map_err(|error| CommandError::internal(format!("playback worker failed: {error}")))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, request);
        Err(unsupported())
    }
}

/// Stop the sweep or loopback run that is in progress, if any.
#[tauri::command]
pub fn diagnostics_stop_audio() -> bool {
    #[cfg(target_os = "macos")]
    {
        request_stop()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(not(target_os = "macos"))]
fn unsupported() -> CommandError {
    CommandError::new(
        "diagnostics.unsupported",
        "The hardware check plays audio through Core Audio, so it runs on macOS.",
    )
}

// ---------------------------------------------------------------------------
// Loopback measurement
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct LoopbackRequest {
    pub input_uid: String,
    #[serde(default)]
    pub input_channel: u32,
    pub output_uid: String,
    pub left_channel: u32,
    pub right_channel: u32,
    #[serde(default)]
    pub loopback_channel: Option<u32>,
    pub level_dbfs: f32,
}

/// Per-channel arrival derived from one measurement take.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelArrival {
    pub direct_delay_ms: f64,
    pub loopback_delay_ms: Option<f64>,
    pub snr_db: Option<f64>,
    pub peak_dbfs: f32,
    pub clipped: bool,
    pub too_quiet: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
// Built only by the macOS loopback check; tests cover the summary everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct LoopbackVerdict {
    pub status: String,
    pub summary: String,
    pub latency_ms: f64,
    pub arrival_difference_ms: f64,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoopbackCheck {
    pub status: String,
    pub summary: String,
    pub stopped: bool,
    pub left: Option<ChannelArrival>,
    pub right: Option<ChannelArrival>,
    pub latency_ms: Option<f64>,
    pub arrival_difference_ms: Option<f64>,
    pub warnings: Vec<String>,
}

/// Convert one take's delays (in samples) and metrics into a channel arrival.
// Only the macOS loopback check calls this; the unit tests cover it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn arrival_from_samples(
    direct_delay_samples: f64,
    snr_db: Option<f64>,
    loopback_delay_samples: Option<f64>,
    sample_rate: u32,
    peak_dbfs: f32,
    clipped: bool,
    too_quiet: bool,
) -> ChannelArrival {
    let to_ms = |samples: f64| samples / f64::from(sample_rate.max(1)) * 1_000.0;
    ChannelArrival {
        direct_delay_ms: to_ms(direct_delay_samples),
        loopback_delay_ms: loopback_delay_samples.map(to_ms),
        snr_db,
        peak_dbfs,
        clipped,
        too_quiet,
    }
}

/// Judge the left and right arrivals of one loopback run.
///
/// Clipping, a signal too quiet to use, or an SNR under [`SNR_MIN_DB`] fails
/// the check because the timing is not trustworthy. An arrival difference over
/// [`ARRIVAL_LIMIT_MS`] is a warning: it is a real room or placement property.
// Only the macOS loopback check calls this; the unit tests cover it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn summarize_loopback(left: &ChannelArrival, right: &ChannelArrival) -> LoopbackVerdict {
    let latency =
        |arrival: &ChannelArrival| arrival.loopback_delay_ms.unwrap_or(arrival.direct_delay_ms);
    let latency_ms = (latency(left) + latency(right)) / 2.0;
    let arrival_difference_ms = right.direct_delay_ms - left.direct_delay_ms;

    let mut warnings = Vec::new();
    let mut failed = false;
    for (name, arrival) in [("Left", left), ("Right", right)] {
        if arrival.clipped {
            failed = true;
            warnings.push(format!(
                "{name} clipped. Lower the check level and run again."
            ));
        }
        if arrival.too_quiet {
            failed = true;
            warnings.push(format!(
                "{name} was too quiet to measure. Raise the check level or check the input gain."
            ));
        }
        match arrival.snr_db {
            Some(snr) if snr < SNR_MIN_DB => {
                failed = true;
                warnings.push(format!(
                    "{name} SNR is {snr:.0} dB, below {SNR_MIN_DB:.0} dB. Timing is not reliable."
                ));
            }
            None => {
                failed = true;
                warnings.push(format!("{name} SNR could not be estimated."));
            }
            _ => {}
        }
    }
    if arrival_difference_ms.abs() > ARRIVAL_LIMIT_MS {
        warnings.push(format!(
            "The L/R arrival difference is {:.1} ms, more than the {ARRIVAL_LIMIT_MS:.0} ms that Align arrival times can correct.",
            arrival_difference_ms.abs()
        ));
    }
    let status = if failed { "fail" } else { "pass" };
    let summary = format!(
        "Latency {latency_ms:.1} ms, L/R arrival difference {arrival_difference_ms:+.2} ms, peak {:.1} dBFS.",
        left.peak_dbfs.max(right.peak_dbfs)
    );
    LoopbackVerdict {
        status: status.to_string(),
        summary,
        latency_ms,
        arrival_difference_ms,
        warnings,
    }
}

// Only the macOS loopback check calls this; the unit tests cover it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn validate_loopback_request(request: &LoopbackRequest) -> Result<(), CommandError> {
    if request.input_uid.trim().is_empty() || request.output_uid.trim().is_empty() {
        return Err(CommandError::new(
            "diagnostics.invalid",
            "Choose an input and an output device first.",
        ));
    }
    if request.left_channel == request.right_channel {
        return Err(CommandError::new(
            "diagnostics.invalid",
            "The left and right output channels must differ.",
        ));
    }
    if !(SWEEP_LEVEL_MIN_DBFS..=SWEEP_LEVEL_MAX_DBFS).contains(&request.level_dbfs) {
        return Err(CommandError::new(
            "diagnostics.level",
            format!(
                "The check level must be between {SWEEP_LEVEL_MIN_DBFS} and {SWEEP_LEVEL_MAX_DBFS} dBFS."
            ),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn wait_for_result(session: &MeasurementSession) -> Result<MeasurementResult, CommandError> {
    loop {
        match session.recv_timeout(Duration::from_millis(200)) {
            Ok(SessionEvent::Done(result)) => return Ok(result),
            Ok(SessionEvent::Error(error)) => {
                return Err(CommandError::new(error.code(), error.to_string()))
            }
            Ok(SessionEvent::Progress(_) | SessionEvent::Level(_)) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(CommandError::internal(
                    "measurement worker exited without a result",
                ))
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn arrival_from_result(result: &MeasurementResult) -> Result<ChannelArrival, CommandError> {
    let take = result.takes.first().ok_or_else(|| {
        CommandError::new(
            "measure.no_signal",
            "The measurement finished without a usable impulse response.",
        )
    })?;
    Ok(arrival_from_samples(
        take.direct_delay_samples,
        take.analysis.snr_db,
        take.loopback_delay_samples,
        result.sample_rate,
        result.diagnostics.peak_dbfs,
        result.diagnostics.clipped,
        result.diagnostics.too_quiet,
    ))
}

#[cfg(target_os = "macos")]
fn stopped_loopback() -> LoopbackCheck {
    LoopbackCheck {
        status: "skipped".to_string(),
        summary: "Stopped before the check finished.".to_string(),
        stopped: true,
        left: None,
        right: None,
        latency_ms: None,
        arrival_difference_ms: None,
        warnings: Vec::new(),
    }
}

/// Measure left and right in turn through the selected input, then judge the
/// arrivals. Each channel gets its own exclusive session so the live tap is
/// suspended and restored around each one.
#[cfg(target_os = "macos")]
fn run_loopback(app: &AppHandle, request: &LoopbackRequest) -> Result<LoopbackCheck, CommandError> {
    let mut arrivals = Vec::with_capacity(2);
    for channel in [request.left_channel, request.right_channel] {
        if stop_requested() {
            return Ok(stopped_loopback());
        }
        let config = MeasureConfig {
            output_uid: request.output_uid.clone(),
            output_channel: channel,
            input_uid: request.input_uid.clone(),
            input_channel: request.input_channel,
            loopback_channel: request.loopback_channel,
            sample_rate: CHECK_SAMPLE_RATE,
            sweep_spec: check_sweep_spec(),
            level_dbfs: request.level_dbfs,
            repeats: 1,
            ..MeasureConfig::default()
        };
        config
            .validate()
            .map_err(|error| CommandError::new(error.code(), error.to_string()))?;
        let channel_u16 = u16::try_from(channel).map_err(|_| {
            CommandError::new("diagnostics.invalid", "Output channel out of range.")
        })?;
        let options = SessionOptions::new()
            .with_hook(build_hook(app, true)?)
            .with_output_route(OutputRoute::Channel(channel_u16));
        let session = MeasurementSession::start_with(config, options)
            .map_err(|error| CommandError::new(error.code(), error.to_string()))?;
        attach(session.cancel_token());
        let outcome = wait_for_result(&session);
        let _ = session.join();
        match outcome {
            Ok(result) => arrivals.push(arrival_from_result(&result)?),
            Err(_) if stop_requested() => return Ok(stopped_loopback()),
            Err(error) => return Err(error),
        }
    }
    let (left, right) = (arrivals[0].clone(), arrivals[1].clone());
    let verdict = summarize_loopback(&left, &right);
    Ok(LoopbackCheck {
        status: verdict.status,
        summary: verdict.summary,
        stopped: false,
        left: Some(left),
        right: Some(right),
        latency_ms: Some(verdict.latency_ms),
        arrival_difference_ms: Some(verdict.arrival_difference_ms),
        warnings: verdict.warnings,
    })
}

#[tauri::command]
pub async fn diagnostics_loopback(
    app: AppHandle,
    request: LoopbackRequest,
) -> Result<LoopbackCheck, CommandError> {
    #[cfg(target_os = "macos")]
    {
        validate_loopback_request(&request)?;
        let guard = RunGuard::begin()?;
        tauri::async_runtime::spawn_blocking(move || {
            let _guard = guard;
            run_loopback(&app, &request)
        })
        .await
        .map_err(|error| CommandError::internal(format!("loopback worker failed: {error}")))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, request);
        Err(unsupported())
    }
}

// ---------------------------------------------------------------------------
// Correction stage
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionCheck {
    pub status: String,
    pub summary: String,
    pub enabled: bool,
    pub stage_count: usize,
    pub bypass_engaged: bool,
    pub bypass_released: bool,
    pub channel_delay_ms: [f32; 2],
    pub crossfade_completed: bool,
    pub crossfade_settle_ms: f64,
    pub crossfade_max_error: f64,
}

/// A small test correction: one broad +3 dB boost at 1 kHz and a 1 ms
/// alignment on the right channel, the same shape "Align arrival times" writes.
fn test_correction_settings() -> nf_correction::CorrectionSettings {
    use nf_correction::{CorrectionSettings, CorrectionSource};
    use nf_eq::{Channel, FilterKind, ParametricBand};
    CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Room,
        bands: vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 3.0,
            q: 1.0,
            channel: Channel::Both,
        }],
        preamp_db: 0.0,
    }
}

/// Run the Correction control path on a private stage, so the user's live
/// Correction settings are never touched. No audio is played.
pub(crate) fn correction_verdict() -> Result<CorrectionCheck, String> {
    use crate::correction_commands::CorrectionControl;
    let mut control = CorrectionControl::default();
    let enabled = control.set_settings(test_correction_settings())?;
    let delayed = control.set_channel_delay([0.0, 1.0])?;
    let engaged = control.set_bypass(true);
    let released = control.set_bypass(false);
    let crossfade = control.bypass_crossfade_selftest();

    let checks = [
        enabled.settings.enabled && enabled.stage_count == 1,
        delayed.channel_delay_ms == [0.0, 1.0],
        engaged.bypassed,
        !released.bypassed,
        crossfade.completed,
    ];
    let passed = checks.iter().all(|ok| *ok);
    let summary = if passed {
        format!(
            "Correction enabled with {} stage. Right channel aligned by {:.1} ms. Bypass crossfade settled in {:.1} ms.",
            delayed.stage_count, delayed.channel_delay_ms[1], crossfade.settle_ms
        )
    } else {
        "A Correction step did not behave as expected. See the details.".to_string()
    };
    Ok(CorrectionCheck {
        status: if passed { "pass" } else { "fail" }.to_string(),
        summary,
        enabled: delayed.settings.enabled,
        stage_count: delayed.stage_count,
        bypass_engaged: engaged.bypassed,
        bypass_released: !released.bypassed,
        channel_delay_ms: delayed.channel_delay_ms,
        crossfade_completed: crossfade.completed,
        crossfade_settle_ms: crossfade.settle_ms,
        crossfade_max_error: crossfade.max_error,
    })
}

#[tauri::command]
pub fn diagnostics_correction() -> Result<CorrectionCheck, CommandError> {
    correction_verdict().map_err(CommandError::internal)
}

// ---------------------------------------------------------------------------
// App exclusions
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCandidate {
    pub identifier: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppExclusionCheck {
    pub status: String,
    pub summary: String,
    pub supported: bool,
    pub identifier: Option<String>,
    pub running: bool,
    pub process_objects: usize,
    pub live_tap_running: bool,
    pub excluded_in_live_tap: bool,
    pub candidates: Vec<AppCandidate>,
}

/// Candidate apps are the processes that currently output audio, one per
/// bundle identifier.
pub(crate) fn exclusion_candidates(processes: &[AudioProcess]) -> Vec<AppCandidate> {
    let mut seen = std::collections::BTreeSet::new();
    let mut candidates = Vec::new();
    for process in processes
        .iter()
        .filter(|process| process.running_output && !process.bundle_id.trim().is_empty())
    {
        if seen.insert(process.bundle_id.trim().to_lowercase()) {
            candidates.push(AppCandidate {
                identifier: process.bundle_id.trim().to_string(),
                name: process.name.clone(),
            });
        }
    }
    candidates.sort_by_key(|candidate| candidate.name.to_lowercase());
    candidates
}

/// Whether one app is currently excluded from the live tap.
pub(crate) fn exclusion_verdict(
    identifier: Option<&str>,
    processes: &[AudioProcess],
    supported: bool,
    live_tap_running: bool,
    excluded_in_live_tap: bool,
) -> AppExclusionCheck {
    let candidates = exclusion_candidates(processes);
    let base = |status: &str, summary: String, running: bool, objects: usize| AppExclusionCheck {
        status: status.to_string(),
        summary,
        supported,
        identifier: identifier.map(str::to_string),
        running,
        process_objects: objects,
        live_tap_running,
        excluded_in_live_tap,
        candidates: candidates.clone(),
    };
    let Some(identifier) = identifier.map(str::trim).filter(|value| !value.is_empty()) else {
        return base("skipped", "Choose an app to check.".to_string(), false, 0);
    };
    if !supported {
        return base(
            "skipped",
            "Excluding an app from the live tap needs macOS 14.4 or newer.".to_string(),
            false,
            0,
        );
    }
    let resolution = nf_devices::resolve_exclusions(&[identifier.to_string()], processes);
    let running = resolution.applied.contains(&identifier.to_lowercase());
    let objects = resolution.objects.len();
    if !running {
        return base(
            "skipped",
            format!("{identifier} is not playing audio right now. Start audio in the app and check again."),
            false,
            0,
        );
    }
    if !live_tap_running {
        return base(
            "skipped",
            "Start system audio so the live tap runs, then check again.".to_string(),
            true,
            objects,
        );
    }
    if !excluded_in_live_tap {
        return base(
            "skipped",
            format!("{identifier} is not in the live exclusion list. Add it under Apps, then check again."),
            true,
            objects,
        );
    }
    if objects == 0 {
        return base(
            "fail",
            format!("{identifier} is excluded, but no process object matched it."),
            true,
            0,
        );
    }
    base(
        "pass",
        format!("{identifier} has {objects} process object(s) excluded from the live tap."),
        true,
        objects,
    )
}

#[tauri::command]
pub async fn diagnostics_app_exclusion(
    state: State<'_, AppState>,
    identifier: Option<String>,
) -> Result<AppExclusionCheck, CommandError> {
    #[cfg(target_os = "macos")]
    let live_tap_running = state
        .live
        .lock()
        .map(|live| live.is_some())
        .unwrap_or(false);
    #[cfg(target_os = "macos")]
    let excluded_in_live_tap = identifier.as_ref().is_some_and(|id| {
        nf_audio_macos::excluded_bundles()
            .iter()
            .any(|bundle| bundle.eq_ignore_ascii_case(id.trim()))
    });
    #[cfg(not(target_os = "macos"))]
    let (live_tap_running, excluded_in_live_tap) = {
        let _ = &state;
        (false, false)
    };
    tauri::async_runtime::spawn_blocking(move || -> Result<AppExclusionCheck, CommandError> {
        let backend = device_commands::service().backend();
        let capability = backend.process_capability();
        let processes = if capability.list_processes {
            backend.list_audio_processes().unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(exclusion_verdict(
            identifier.as_deref(),
            &processes,
            capability.exclusions,
            live_tap_running,
            excluded_in_live_tap,
        ))
    })
    .await
    .map_err(|error| CommandError::internal(format!("exclusion check failed: {error}")))?
}

// ---------------------------------------------------------------------------
// Survey persistence
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyCheck {
    pub status: String,
    pub summary: String,
    pub samples: usize,
    pub restored: usize,
    pub restore_failures: usize,
    pub sha256: Option<String>,
    pub sha256_matches: bool,
    pub deleted: bool,
}

/// A deterministic synthetic impulse response: a direct sound at sample 480,
/// an exponential tail and a small fixed noise floor.
pub(crate) fn synthetic_ir(length: usize) -> Vec<f64> {
    let mut seed: u32 = 0x1234_5678;
    (0..length)
        .map(|index| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(seed >> 8) / f64::from(1_u32 << 24) * 2.0 - 1.0;
            let direct = if index == 480 { 1.0 } else { 0.0 };
            let tail = (-(index as f64) / 400.0).exp();
            direct * 0.8 + tail * 0.05 * noise + 0.0005 * noise
        })
        .collect()
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Save one synthetic capture under `root`, reopen the store as if the app had
/// restarted, verify the file checksum and delete the throwaway survey.
pub(crate) fn survey_roundtrip(root: &Path, survey_id: &str) -> Result<SurveyCheck, String> {
    let samples = synthetic_ir(4_096);
    let sample_count = samples.len();
    let point_id = "check";
    let channel = CaptureChannel::Both;

    {
        let store = CaptureStore::with_root(root);
        store
            .insert(NewCapture {
                survey_id: survey_id.to_string(),
                point_id: point_id.to_string(),
                label: "Hardware check".to_string(),
                channel,
                sample_rate: CHECK_SAMPLE_RATE,
                samples,
                clipped: false,
                drift_ppm: None,
                drift_warning: None,
            })
            .map_err(|error| error.to_string())?;
    }

    // A fresh store over the same folder is the restart: nothing is cached.
    let resumed = CaptureStore::with_root(root);
    let restore = resumed
        .load_survey(survey_id)
        .map_err(|error| error.to_string())?;
    let restored = restore.restored.len();
    let restore_failures = restore.failures.len();

    let captures_dir = root.join("surveys").join(survey_id).join("captures");
    let stem = format!("{point_id}-{}", channel.as_str());
    let wav_bytes =
        fs::read(captures_dir.join(format!("{stem}.wav"))).map_err(|error| error.to_string())?;
    let sidecar: Value = serde_json::from_slice(
        &fs::read(captures_dir.join(format!("{stem}.json"))).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    let recorded = sidecar
        .get("sha256")
        .and_then(Value::as_str)
        .map(str::to_string);
    let actual = sha256_hex(&wav_bytes);
    let sha256_matches = recorded.as_deref() == Some(actual.as_str());

    resumed
        .delete_survey(survey_id)
        .map_err(|error| error.to_string())?;
    let deleted = !root.join("surveys").join(survey_id).exists();

    let ok = restored == 1 && restore_failures == 0 && sha256_matches && deleted;
    Ok(SurveyCheck {
        status: if ok { "pass" } else { "fail" }.to_string(),
        summary: if ok {
            "A synthetic recording saved, reloaded with a matching SHA-256, and was deleted."
                .to_string()
        } else {
            "The recording did not survive the reload. See the details.".to_string()
        },
        samples: sample_count,
        restored,
        restore_failures,
        sha256: Some(actual),
        sha256_matches,
        deleted,
    })
}

#[tauri::command]
pub fn diagnostics_survey_roundtrip(app: AppHandle) -> Result<SurveyCheck, CommandError> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|error| CommandError::internal(error.to_string()))?
        .join("diagnostics");
    let survey_id = format!("hardware-check-{}", unix_millis());
    survey_roundtrip(&root, &survey_id).map_err(CommandError::internal)
}

// ---------------------------------------------------------------------------
// Phone link
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneLinkCheck {
    pub status: String,
    pub summary: String,
    pub enabled: bool,
    pub running: bool,
    pub port: Option<u16>,
    pub mdns: bool,
    /// Certificate pin (`sha256:…`). A public fingerprint, not a secret.
    pub certificate_pin: Option<String>,
    pub paired_devices: usize,
    /// Authenticated phone connections open right now.
    pub connected_phones: usize,
}

pub(crate) fn phone_verdict(status: &RemoteStatus, paired_devices: usize) -> PhoneLinkCheck {
    let connected = status.connected_phones;
    let (state, summary) = if !status.running {
        (
            "skipped",
            "Remote is off. Turn it on under Remote devices, then run this check again."
                .to_string(),
        )
    } else if status.pin.is_none() {
        (
            "fail",
            "Remote is listening but no certificate pin is available.".to_string(),
        )
    } else {
        let port = status
            .port
            .map(|port| port.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let phones = if connected > 0 {
            format!("{connected} phone connection(s) open right now.")
        } else {
            "No paired phone is connected right now.".to_string()
        };
        (
            "pass",
            format!("Remote is listening on port {port} with a pinned certificate. {phones}"),
        )
    };
    PhoneLinkCheck {
        status: state.to_string(),
        summary,
        enabled: status.enabled,
        running: status.running,
        port: status.port,
        mdns: status.mdns,
        certificate_pin: status.pin.clone(),
        paired_devices,
        connected_phones: connected,
    }
}

#[tauri::command]
pub fn diagnostics_phone_link(app: AppHandle) -> Result<PhoneLinkCheck, CommandError> {
    let status = remote_commands::remote_status(app.clone())
        .map_err(|error| CommandError::new(error.code, error.message))?;
    let devices = remote_commands::remote_devices_list(app)
        .map_err(|error| CommandError::new(error.code, error.message))?
        .devices;
    Ok(phone_verdict(&status, devices.len()))
}

// ---------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------

/// Identifiers of the app and host the report describes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    /// `macOS`, `Linux` or `Windows`.
    pub platform: String,
    /// `15.4` on macOS, the PRETTY_NAME on Linux, `11 24H2 (build 26100)` on Windows.
    pub os_version: String,
    pub arch: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportCheck {
    pub id: String,
    pub title: String,
    pub status: String,
    pub summary: String,
    pub answer: Option<String>,
    pub details: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub schema: String,
    pub generated_at: String,
    pub app: AppInfo,
    pub system: SystemInfo,
    pub overall: String,
    pub checks: Vec<ReportCheck>,
    pub dropouts: DropoutStatus,
}

/// Keys that never reach a report: identifiers, pairing material and serials.
pub(crate) fn is_private_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.contains("serial")
        || matches!(
            key.as_str(),
            "uid" | "handle" | "token" | "secret" | "password" | "code" | "uri" | "pairing"
        )
}

pub(crate) fn sanitize_value(value: &Value, redactor: &Redactor) -> Value {
    match value {
        Value::String(text) => Value::String(redactor.apply(text)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| sanitize_value(item, redactor))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !is_private_key(key))
                .map(|(key, item)| (key.clone(), sanitize_value(item, redactor)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub(crate) fn normalize_status(status: &str) -> &'static str {
    STATUSES
        .iter()
        .copied()
        .find(|known| *known == status)
        .unwrap_or("notRun")
}

/// `fail` if any check failed, `pass` only when every check passed, and
/// `incomplete` otherwise (skipped or not run checks).
pub fn overall_status(statuses: &[&str]) -> &'static str {
    if statuses.contains(&"fail") {
        "fail"
    } else if !statuses.is_empty() && statuses.iter().all(|status| *status == "pass") {
        "pass"
    } else {
        "incomplete"
    }
}

pub(crate) fn build_report(
    checks: &[CheckInput],
    app: AppInfo,
    system: SystemInfo,
    redactor: &Redactor,
    generated_at: String,
) -> Report {
    let rows: Vec<ReportCheck> = checks
        .iter()
        .map(|check| ReportCheck {
            id: check.id.clone(),
            title: check.title.clone(),
            status: normalize_status(&check.status).to_string(),
            summary: redactor.apply(&check.summary),
            answer: check.answer.as_deref().map(|answer| redactor.apply(answer)),
            details: sanitize_value(&check.details, redactor),
        })
        .collect();
    let statuses: Vec<&str> = rows.iter().map(|row| row.status.as_str()).collect();
    Report {
        schema: "neutrafi.hardware-check/1".to_string(),
        generated_at,
        app,
        system,
        overall: overall_status(&statuses).to_string(),
        checks: rows,
        dropouts: dropout_counters::status(),
    }
}

/// One line for the report: the three counts, or why they are missing.
fn dropouts_label(dropouts: &DropoutStatus) -> String {
    match dropouts.counts {
        Some(counts) => format!(
            "{} overloads, {} underruns, {} panics",
            counts.overloads, counts.underruns, counts.panics
        ),
        None => "not available on this platform".to_string(),
    }
}

fn status_label(status: &str) -> &'static str {
    match status {
        "pass" => "PASS",
        "fail" => "FAIL",
        "skipped" => "SKIPPED",
        _ => "NOT RUN",
    }
}

pub(crate) fn render_markdown(report: &Report) -> String {
    let mut out = String::new();
    if report.checks.is_empty() {
        out.push_str("# Neutrafi report\n\n");
    } else {
        out.push_str("# Neutrafi hardware check\n\n");
    }
    out.push_str(&format!("- Generated: {}\n", report.generated_at));
    out.push_str(&format!(
        "- App: {} {}\n",
        report.app.name, report.app.version
    ));
    out.push_str(&format!(
        "- OS: {} {}, {}\n",
        report.system.platform, report.system.os_version, report.system.arch
    ));
    out.push_str(&format!("- Overall: {}\n", report.overall));
    out.push_str(&format!(
        "- Audio dropouts since launch: {}\n\n",
        dropouts_label(&report.dropouts)
    ));
    out.push_str("Local report. Nothing was uploaded. The home folder appears as `~`.\n");
    if report.checks.is_empty() {
        out.push_str("\nNo hardware check was run before this report was saved.\n");
    }
    for check in &report.checks {
        out.push_str(&format!(
            "\n## {} - {}\n\n",
            check.title,
            status_label(&check.status)
        ));
        out.push_str(&format!("{}\n", check.summary));
        if let Some(answer) = &check.answer {
            out.push_str(&format!("\nUser observation: {answer}\n"));
        }
        if !check.details.is_null() {
            let raw = serde_json::to_string_pretty(&check.details).unwrap_or_default();
            out.push_str("\n<details>\n<summary>Raw details</summary>\n\n```json\n");
            out.push_str(&raw);
            out.push_str("\n```\n\n</details>\n");
        }
    }
    out
}

/// Civil date from days since 1970-01-01 (proleptic Gregorian).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = (if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    }) / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    } as u32;
    let year = year_of_era as i64 + era * 400;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// `YYYY-MM-DDTHH:MM:SSZ` for a Unix timestamp in seconds.
pub(crate) fn iso_utc(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let seconds = unix_secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3_600,
        (seconds % 3_600) / 60,
        seconds % 60
    )
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

/// Turn the user's path into the zip file to write. `~/` expands to the home
/// folder; the path must be absolute, must not climb with `..`, and its folder
/// must already exist. A missing `.zip` extension is added.
pub(crate) fn resolve_bundle_path(path: &str, home: Option<&str>) -> Result<PathBuf, CommandError> {
    let trimmed = path.trim();
    let expanded = match (trimmed.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => format!("{}/{rest}", home.trim_end_matches('/')),
        (Some(_), None) => {
            return Err(CommandError::new(
                "report.path",
                "The home folder is not known, so ~ cannot be expanded.",
            ))
        }
        _ => trimmed.to_string(),
    };
    let mut file = PathBuf::from(&expanded);
    if !file.is_absolute() {
        return Err(CommandError::new(
            "report.path",
            "Enter an absolute path, for example ~/Documents/Neutrafi-report.zip.",
        ));
    }
    // The report stays in the folder the user picked; `..` could climb out.
    if file
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(CommandError::new(
            "report.path",
            "The report path cannot contain .. parts.",
        ));
    }
    if !expanded.to_ascii_lowercase().ends_with(".zip") {
        file = PathBuf::from(format!("{expanded}.zip"));
    }
    let name_ok = file
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.len() > ".zip".len());
    let parent_ok = file.parent().is_some_and(|parent| parent.is_dir());
    if !name_ok || !parent_ok {
        return Err(CommandError::new(
            "report.path",
            "The folder for the report must exist, and the file needs a name.",
        ));
    }
    Ok(file)
}

/// The OS family, version and architecture the report describes.
pub(crate) fn system_info() -> SystemInfo {
    let (platform, os_version) = os_details();
    SystemInfo {
        platform: platform.to_string(),
        os_version,
        arch: std::env::consts::ARCH.to_string(),
    }
}

#[cfg(target_os = "macos")]
fn os_details() -> (&'static str, String) {
    let version = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    ("macOS", version)
}

#[cfg(windows)]
fn os_details() -> (&'static str, String) {
    ("Windows", windows_version())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn os_details() -> (&'static str, String) {
    let text = fs::read_to_string("/etc/os-release").unwrap_or_default();
    (
        "Linux",
        parse_os_release(&text).unwrap_or_else(|| "unknown".to_string()),
    )
}

/// The `PRETTY_NAME` of an os-release file, else `NAME` and `VERSION_ID`.
// Only the Linux branch of `os_details` calls this; the unit tests cover it everywhere.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
pub(crate) fn parse_os_release(text: &str) -> Option<String> {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let rest = line.strip_prefix(key)?.strip_prefix('=')?;
            let unquoted = rest.trim().trim_matches(|c| c == '"' || c == '\'');
            (!unquoted.is_empty()).then(|| unquoted.to_string())
        })
    };
    value("PRETTY_NAME").or_else(|| match (value("NAME"), value("VERSION_ID")) {
        (Some(name), Some(version)) => Some(format!("{name} {version}")),
        (Some(name), None) => Some(name),
        _ => None,
    })
}

/// `11 24H2 (build 26100)` from the registry. Windows 11 starts at build 22000.
#[cfg(windows)]
fn windows_version() -> String {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key: Vec<u16> = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"
        .encode_utf16()
        .chain([0])
        .collect();
    let read = |name: &str| -> Option<String> {
        let value: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut len: u32 = 0;
        // SAFETY: the key and value names are NUL-terminated; a null data
        // pointer asks only for the size in bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                null_mut(),
                &mut len,
            )
        };
        if status != 0 || len < 2 {
            return None;
        }
        let mut buffer = vec![0u16; (len as usize).div_ceil(2)];
        // SAFETY: the buffer holds `len` bytes, the size the first call reported.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if status != 0 {
            return None;
        }
        let text = String::from_utf16_lossy(&buffer);
        let text = text.trim_end_matches('\0').trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    let build = read("CurrentBuild").unwrap_or_else(|| "unknown".to_string());
    let release = read("DisplayVersion")
        .or_else(|| read("ReleaseId"))
        .unwrap_or_default();
    let major = match build.parse::<u32>() {
        Ok(number) if number >= 22_000 => "11",
        _ => "10",
    };
    if release.is_empty() {
        format!("{major} (build {build})")
    } else {
        format!("{major} {release} (build {build})")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportPathSuggestion {
    pub path: String,
}

/// A suggested zip path for the report: `~/Documents/Neutrafi-report-<stamp>.zip`.
#[tauri::command]
pub fn diagnostics_report_path() -> ReportPathSuggestion {
    let home = std::env::var("HOME").ok().filter(|value| !value.is_empty());
    let folder = match &home {
        Some(home) => {
            let documents = PathBuf::from(home).join("Documents");
            if documents.is_dir() {
                documents
            } else {
                PathBuf::from(home)
            }
        }
        None => std::env::temp_dir(),
    };
    let stamp = iso_utc(unix_secs())
        .replace([':', '-'], "")
        .replace('T', "-");
    let stamp = stamp.trim_end_matches('Z');
    ReportPathSuggestion {
        path: folder
            .join(format!("Neutrafi-report-{stamp}.zip"))
            .to_string_lossy()
            .into_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    /// The zip file that was written.
    pub path: String,
    pub overall: String,
    /// Log files left out to keep the zip under GitHub's attachment limit.
    pub left_out: Vec<String>,
}

/// The report the bundle and the issue link describe. With no check run, a
/// short report with app and system details only.
pub(crate) fn current_report(
    app: &AppHandle,
    checks: &[CheckInput],
    redactor: &Redactor,
) -> Report {
    let info = app.package_info();
    let app_info = AppInfo {
        name: info.name.clone(),
        version: info.version.to_string(),
    };
    let generated_at = iso_utc(unix_secs());
    let ran = checks
        .iter()
        .any(|check| normalize_status(&check.status) != "notRun");
    if ran {
        return build_report(checks, app_info, system_info(), redactor, generated_at);
    }
    Report {
        schema: "neutrafi.report/1".to_string(),
        generated_at,
        app: app_info,
        system: system_info(),
        overall: "notRun".to_string(),
        checks: Vec::new(),
        dropouts: dropout_counters::status(),
    }
}

/// Write the report bundle (`Neutrafi-report-<stamp>.zip`) to the chosen path:
/// the report, logs, crash reports and system details. Nothing is uploaded.
#[tauri::command]
pub fn diagnostics_export_report(
    app: AppHandle,
    path: String,
    checks: Vec<CheckInput>,
) -> Result<ExportResult, CommandError> {
    let redactor = Redactor::from_environment();
    let dest = resolve_bundle_path(&path, std::env::var("HOME").ok().as_deref())?;
    let report = current_report(&app, &checks, &redactor);
    let markdown = render_markdown(&report);
    let json = serde_json::to_string_pretty(&report)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let generated_at = report.generated_at.clone();
    let parts = report_bundle::BundleParts {
        report_markdown: &markdown,
        report_json: &format!("{json}\n"),
        app: &report.app.version,
        os: &format!("{} {}", report.system.platform, report.system.os_version),
        arch: &report.system.arch,
        generated_at: &generated_at,
    };
    let outcome = report_bundle::write_bundle(
        &dest,
        &parts,
        &logging::current_log_dir(),
        &redactor,
        report_bundle::MAX_BUNDLE_BYTES,
    )
    .map_err(|error| CommandError::new("io", format!("could not write the report: {error}")))?;
    Ok(ExportResult {
        path: dest.display().to_string(),
        overall: report.overall,
        left_out: outcome.left_out,
    })
}

/// The GitHub bug report link, prefilled from the redacted report. It carries
/// the check table, never log lines.
#[tauri::command]
pub fn diagnostics_report_link(app: AppHandle, checks: Vec<CheckInput>) -> String {
    let redactor = Redactor::from_environment();
    let report = current_report(&app, &checks, &redactor);
    issue_link::bug_report_url(&report)
}

/// The newest crash report in the log folder, by file name. The window asks
/// once at start and shows its offer unless this file was already dealt with.
#[tauri::command]
pub fn diagnostics_pending_crash() -> Option<String> {
    report_bundle::newest_crash_report(&logging::current_log_dir())
}

/// Details with identifiers and serials mixed in, for the sanitiser tests.
#[cfg(test)]
fn sample_details() -> Value {
    serde_json::json!({ "uid": "dev-1", "name": "Studio", "nested": { "serialNumber": "C02X", "note": "/Users/alex/notes" } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_devices::{sample_output, sample_process_with_object, FakeBackend};
    use serde_json::json;

    fn redactor() -> Redactor {
        Redactor::new(Some("/Users/alex"), Some("alex"))
    }

    fn arrival(delay_ms: f64, snr: Option<f64>) -> ChannelArrival {
        ChannelArrival {
            direct_delay_ms: delay_ms,
            loopback_delay_ms: None,
            snr_db: snr,
            peak_dbfs: -18.0,
            clipped: false,
            too_quiet: false,
        }
    }

    fn check(id: &str, status: &str) -> CheckInput {
        CheckInput {
            id: id.to_string(),
            title: format!("Check {id}"),
            status: status.to_string(),
            summary: format!("Summary for {id}"),
            answer: None,
            details: json!({ "ok": true }),
        }
    }

    fn app() -> AppInfo {
        AppInfo {
            name: "Neutrafi".to_string(),
            version: "0.1.0".to_string(),
        }
    }

    fn system() -> SystemInfo {
        SystemInfo {
            platform: "macOS".to_string(),
            os_version: "15.4".to_string(),
            arch: "aarch64".to_string(),
        }
    }

    #[test]
    fn redaction_replaces_home_user_and_email_and_keeps_similar_words() {
        let redactor = redactor();
        assert_eq!(
            redactor.apply("saved to /Users/alex/Documents/report.md"),
            "saved to ~/Documents/report.md"
        );
        assert_eq!(redactor.apply("Alex's Mac"), "<user>'s Mac");
        assert_eq!(redactor.apply("ALEX-Studio"), "ALEX-Studio");
        assert_eq!(
            redactor.apply("/Users/alexandra/file"),
            "/Users/alexandra/file"
        );
        assert_eq!(
            redactor.apply("contact alex@example.com now"),
            "contact <email> now"
        );
        assert_eq!(redactor.apply("line one\nline two"), "line one\nline two");
    }

    #[test]
    fn redactor_falls_back_to_the_home_folder_name() {
        let redactor = Redactor::new(Some("/Users/sam"), None);
        assert_eq!(redactor.apply("sam was here"), "<user> was here");
    }

    #[test]
    fn sanitiser_strips_identifiers_and_serials_at_every_depth() {
        let value = sanitize_value(&sample_details(), &redactor());
        assert!(value.get("uid").is_none());
        assert_eq!(value["name"], json!("Studio"));
        assert!(value["nested"].get("serialNumber").is_none());
        assert_eq!(value["nested"]["note"], json!("~/notes"));
    }

    #[test]
    fn report_never_contains_uids_home_or_user_names() {
        let mut check_with_uid = check("devices", "pass");
        check_with_uid.details = json!({
            "devices": [{ "uid": "AppleUSBAudio:SECRET", "name": "alex USB", "path": "/Users/alex/x" }]
        });
        check_with_uid.summary = "Looked at /Users/alex/Music".to_string();
        let report = build_report(
            &[check_with_uid],
            app(),
            system(),
            &redactor(),
            "2026-11-20T10:00:00Z".to_string(),
        );
        let json = serde_json::to_string(&report).expect("json");
        let markdown = render_markdown(&report);
        for text in [&json, &markdown] {
            assert!(!text.contains("SECRET"), "uid leaked");
            assert!(!text.contains("/Users/alex"), "home leaked");
            assert!(!text.contains("alex USB"), "user name leaked");
        }
        assert!(json.contains("<user> USB"));
    }

    #[test]
    fn status_normalisation_and_overall_aggregation() {
        assert_eq!(normalize_status("pass"), "pass");
        assert_eq!(normalize_status("weird"), "notRun");
        assert_eq!(overall_status(&["pass", "pass"]), "pass");
        assert_eq!(overall_status(&["pass", "fail", "skipped"]), "fail");
        assert_eq!(overall_status(&["pass", "skipped"]), "incomplete");
        assert_eq!(overall_status(&[]), "incomplete");
    }

    #[test]
    fn build_report_normalises_statuses_and_counts_overall() {
        let report = build_report(
            &[check("a", "pass"), check("b", "bogus")],
            app(),
            system(),
            &redactor(),
            "t".to_string(),
        );
        assert_eq!(report.overall, "incomplete");
        assert_eq!(report.checks[1].status, "notRun");
        assert_eq!(report.schema, "neutrafi.hardware-check/1");
    }

    #[test]
    fn markdown_lists_every_check_and_collapses_raw_details() {
        let mut observed = check("sweep", "pass");
        observed.answer = Some("I heard it".to_string());
        let report = build_report(&[observed], app(), system(), &redactor(), "t".to_string());
        let markdown = render_markdown(&report);
        assert!(markdown.starts_with("# Neutrafi hardware check"));
        assert!(markdown.contains("## Check sweep - PASS"));
        assert!(markdown.contains("User observation: I heard it"));
        assert!(markdown.contains("<details>"));
        assert!(markdown.contains("- OS: macOS 15.4, aarch64"));
    }

    #[test]
    fn short_report_says_no_check_ran() {
        let report = Report {
            schema: "neutrafi.report/1".to_string(),
            generated_at: "2026-12-19T10:00:00Z".to_string(),
            app: AppInfo {
                name: "neutrafi".to_string(),
                version: "0.1.0".to_string(),
            },
            system: SystemInfo {
                platform: "Linux".to_string(),
                os_version: "Arch Linux".to_string(),
                arch: "x86_64".to_string(),
            },
            overall: "notRun".to_string(),
            checks: Vec::new(),
            dropouts: dropout_counters::status(),
        };
        let markdown = render_markdown(&report);
        assert!(markdown.starts_with("# Neutrafi report"));
        assert!(markdown.contains("No hardware check was run"));
        assert!(markdown.contains("- OS: Linux Arch Linux, x86_64"));
    }

    #[test]
    fn os_release_prefers_pretty_name() {
        let text = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\nID=arch\n";
        assert_eq!(parse_os_release(text).as_deref(), Some("Arch Linux"));
        let bare = "NAME=Ubuntu\nVERSION_ID=\"24.04\"\n";
        assert_eq!(parse_os_release(bare).as_deref(), Some("Ubuntu 24.04"));
        assert_eq!(parse_os_release("ID=x\n"), None);
        assert_eq!(parse_os_release(""), None);
    }

    #[test]
    fn bundle_path_gets_zip_and_refuses_bad_paths() {
        let temp = std::env::temp_dir();
        let temp_str = temp.to_string_lossy().into_owned();
        let zip = resolve_bundle_path(&format!("{temp_str}/report.zip"), None).expect("zip");
        assert_eq!(zip, temp.join("report.zip"));
        let added = resolve_bundle_path(&format!("{temp_str}/report"), None).expect("added");
        assert_eq!(added, temp.join("report.zip"));
        assert!(resolve_bundle_path("relative/report.zip", None).is_err());
        assert!(resolve_bundle_path("~/x.zip", None).is_err());
        assert!(resolve_bundle_path("/definitely/not/a/folder/report.zip", None).is_err());
        assert!(resolve_bundle_path(&format!("{temp_str}/../report.zip"), None).is_err());
        assert!(resolve_bundle_path(&format!("{temp_str}/.zip"), None).is_err());
    }

    #[test]
    fn iso_utc_matches_known_timestamps() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn probe_level_moves_toward_the_middle_of_the_range() {
        assert!((probe_level(0.5) - 0.51).abs() < 1e-6);
        assert!((probe_level(0.8) - 0.79).abs() < 1e-6);
        assert!((probe_level(0.0) - 0.01).abs() < 1e-6);
        assert!((probe_level(1.0) - 0.99).abs() < 1e-6);
    }

    #[test]
    fn volume_round_trip_steps_and_restores_a_writable_output() {
        let mut device = sample_output("out-1", "Desk speakers");
        device.volume = Some(nf_devices::DeviceVolume {
            level: 0.40,
            writable: true,
            path: "hardware".to_string(),
        });
        let backend = FakeBackend::with_devices(vec![device]);
        let probe = volume_round_trip(&backend, "out-1");
        assert_eq!(probe.status, "pass", "{}", probe.detail);
        assert_eq!(probe.original_percent, Some(40.0));
        assert_eq!(probe.probe_percent, Some(41.0));
        assert_eq!(probe.restored_percent, Some(40.0));
        let level = backend
            .get_volume("out-1")
            .expect("read")
            .expect("volume")
            .level;
        assert!((level - 0.40).abs() < 1e-6, "restored level {level}");
    }

    #[test]
    fn volume_round_trip_skips_read_only_and_missing_controls() {
        let mut read_only = sample_output("ro", "Read only");
        read_only.volume = Some(nf_devices::DeviceVolume {
            level: 0.5,
            writable: false,
            path: "hardware".to_string(),
        });
        let mut none = sample_output("none", "No control");
        none.volume = None;
        let backend = FakeBackend::with_devices(vec![read_only, none]);
        assert_eq!(volume_round_trip(&backend, "ro").status, "skipped");
        assert_eq!(volume_round_trip(&backend, "none").status, "skipped");
    }

    #[test]
    fn devices_verdict_fails_without_an_output_and_keeps_the_probe_detail() {
        let mut input = sample_output("in", "Mic");
        input.kind = DeviceKind::Input;
        input.output_channels = 0;
        input.input_channels = 1;
        let rows = device_rows(&[input]);
        let verdict = devices_verdict(rows, None);
        assert_eq!(verdict.status, "fail");
        assert!(verdict.summary.contains("No output device"));

        let outputs = device_rows(&[sample_output("out", "Speakers")]);
        let probe = VolumeProbe {
            status: "pass".to_string(),
            detail: "Stepped and restored.".to_string(),
            original_percent: Some(50.0),
            probe_percent: Some(49.0),
            restored_percent: Some(50.0),
        };
        let verdict = devices_verdict(outputs, Some(probe));
        assert_eq!(verdict.status, "pass");
        assert!(verdict.summary.ends_with("Stepped and restored."));
        assert_eq!(
            verdict.devices[0].volume.as_ref().map(|v| v.level_percent),
            Some(50.0)
        );
    }

    #[test]
    fn sweep_request_validation_caps_level_and_channels() {
        let good = SweepRequest {
            output_uid: "out".to_string(),
            channels: vec![0, 1],
            level_dbfs: -30.0,
        };
        assert!(validate_sweep_request(&good).is_ok());
        let loud = SweepRequest {
            level_dbfs: -3.0,
            ..good.clone()
        };
        assert!(validate_sweep_request(&loud).is_err());
        let quiet_enough = SweepRequest {
            level_dbfs: -60.0,
            ..good.clone()
        };
        assert!(validate_sweep_request(&quiet_enough).is_ok());
        let duplicate = SweepRequest {
            channels: vec![1, 1],
            ..good.clone()
        };
        assert!(validate_sweep_request(&duplicate).is_err());
        let none = SweepRequest {
            channels: vec![],
            ..good.clone()
        };
        assert!(validate_sweep_request(&none).is_err());
        let no_device = SweepRequest {
            output_uid: " ".to_string(),
            ..good
        };
        assert!(validate_sweep_request(&no_device).is_err());
    }

    #[test]
    fn loopback_request_rejects_identical_channels_and_loud_levels() {
        let good = LoopbackRequest {
            input_uid: "in".to_string(),
            input_channel: 0,
            output_uid: "out".to_string(),
            left_channel: 0,
            right_channel: 1,
            loopback_channel: None,
            level_dbfs: -30.0,
        };
        assert!(validate_loopback_request(&good).is_ok());
        assert!(validate_loopback_request(&LoopbackRequest {
            right_channel: 0,
            ..good.clone()
        })
        .is_err());
        assert!(validate_loopback_request(&LoopbackRequest {
            level_dbfs: 0.0,
            ..good
        })
        .is_err());
    }

    #[test]
    fn loopback_arrivals_from_a_synthetic_impulse_response_show_the_offset() {
        let sample_rate = 48_000;
        let left_ir = synthetic_ir(4_800);
        let mut right_ir = vec![0.0; 48];
        right_ir.extend_from_slice(&left_ir);
        right_ir.truncate(4_800);
        let left_analysis =
            nf_room::analysis::analyze(&left_ir, sample_rate).expect("left analysis");
        let right_analysis =
            nf_room::analysis::analyze(&right_ir, sample_rate).expect("right analysis");
        let left = arrival_from_samples(
            left_analysis.direct.delay_samples,
            left_analysis.snr_db,
            None,
            sample_rate,
            -20.0,
            false,
            false,
        );
        let right = arrival_from_samples(
            right_analysis.direct.delay_samples,
            right_analysis.snr_db,
            None,
            sample_rate,
            -20.0,
            false,
            false,
        );
        // The right channel is 48 samples (1 ms) later.
        let verdict = summarize_loopback(&left, &right);
        assert!(
            (verdict.arrival_difference_ms - 1.0).abs() < 0.05,
            "{verdict:?}"
        );
        assert_eq!(verdict.status, "pass", "{:?}", verdict.warnings);
        assert!(verdict.warnings.is_empty());
    }

    #[test]
    fn loopback_verdict_fails_on_clipping_quiet_or_noisy_takes() {
        let good = arrival(3.0, Some(40.0));
        let clipped = ChannelArrival {
            clipped: true,
            ..good.clone()
        };
        assert_eq!(summarize_loopback(&good, &clipped).status, "fail");
        let quiet = ChannelArrival {
            too_quiet: true,
            ..good.clone()
        };
        assert_eq!(summarize_loopback(&quiet, &good).status, "fail");
        let noisy = arrival(3.0, Some(12.0));
        let verdict = summarize_loopback(&good, &noisy);
        assert_eq!(verdict.status, "fail");
        assert!(verdict.warnings.iter().any(|w| w.contains("below 20 dB")));
    }

    #[test]
    fn loopback_large_arrival_difference_is_a_warning_not_a_failure() {
        let left = arrival(3.0, Some(40.0));
        let right = arrival(30.0, Some(40.0));
        let verdict = summarize_loopback(&left, &right);
        assert_eq!(verdict.status, "pass");
        assert!(verdict
            .warnings
            .iter()
            .any(|w| w.contains("Align arrival times")));
    }

    #[test]
    fn loopback_latency_prefers_the_loopback_reference_when_present() {
        let mut left = arrival(3.0, Some(40.0));
        left.loopback_delay_ms = Some(5.0);
        let right = arrival(3.0, Some(40.0));
        let verdict = summarize_loopback(&left, &right);
        assert!((verdict.latency_ms - 4.0).abs() < 1e-9);
    }

    #[test]
    fn correction_path_completes_with_delay_and_crossfade_on_a_private_stage() {
        let verdict = correction_verdict().expect("correction");
        assert_eq!(verdict.status, "pass", "{}", verdict.summary);
        assert_eq!(verdict.channel_delay_ms, [0.0, 1.0]);
        assert!(verdict.crossfade_completed);
        assert!(verdict.crossfade_settle_ms <= f64::from(nf_correction::BYPASS_CROSSFADE_MS) + 2.0);
        assert!(verdict.bypass_engaged && verdict.bypass_released);
    }

    #[test]
    fn exclusion_candidates_are_unique_running_outputs_sorted_by_name() {
        let mut silent = sample_process_with_object("com.example.silent", "Silent", 3, 9);
        silent.running_output = false;
        let processes = vec![
            sample_process_with_object("com.example.zed", "Zed", 1, 7),
            sample_process_with_object("COM.Example.Music", "Music", 2, 8),
            sample_process_with_object("com.example.music", "Music helper", 4, 10),
            silent,
        ];
        let candidates = exclusion_candidates(&processes);
        let ids: Vec<&str> = candidates.iter().map(|c| c.identifier.as_str()).collect();
        assert_eq!(ids, vec!["COM.Example.Music", "com.example.zed"]);
    }

    #[test]
    fn exclusion_status_reports_applied_only_when_the_live_tap_excludes_it() {
        let processes = vec![sample_process_with_object(
            "com.example.player",
            "Player",
            1,
            42,
        )];
        let applied = exclusion_verdict(Some("com.example.player"), &processes, true, true, true);
        assert_eq!(applied.status, "pass", "{}", applied.summary);
        assert_eq!(applied.process_objects, 1);

        let no_tap = exclusion_verdict(Some("com.example.player"), &processes, true, false, false);
        assert_eq!(no_tap.status, "skipped");
        assert!(no_tap.running);

        let not_listed =
            exclusion_verdict(Some("com.example.player"), &processes, true, true, false);
        assert_eq!(not_listed.status, "skipped");

        let absent = exclusion_verdict(Some("com.example.absent"), &processes, true, true, true);
        assert_eq!(absent.status, "skipped");
        assert!(!absent.running);

        let unsupported =
            exclusion_verdict(Some("com.example.player"), &processes, false, true, true);
        assert_eq!(unsupported.status, "skipped");
        assert!(unsupported.summary.contains("14.4"));

        let nothing = exclusion_verdict(None, &processes, true, true, true);
        assert_eq!(nothing.status, "skipped");
        assert_eq!(nothing.candidates.len(), 1);
    }

    #[test]
    fn survey_roundtrip_saves_reloads_checksums_and_deletes() {
        let root = std::env::temp_dir().join(format!("nf-hardware-check-test-{}", unix_millis()));
        let check = survey_roundtrip(&root, "hardware-check-test").expect("roundtrip");
        assert_eq!(check.status, "pass", "{}", check.summary);
        assert_eq!(check.restored, 1);
        assert_eq!(check.restore_failures, 0);
        assert!(check.sha256_matches);
        assert!(check.deleted);
        assert_eq!(check.samples, 4_096);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn phone_verdict_explains_each_remote_state_without_secrets() {
        let off = RemoteStatus {
            enabled: false,
            running: false,
            desktop_name: "Neutrafi".to_string(),
            pin: None,
            port: None,
            host: None,
            path: None,
            mdns: false,
            pairing: None,
            connected_phones: 0,
            connected_device_ids: Vec::new(),
            error: None,
        };
        assert_eq!(phone_verdict(&off, 0).status, "skipped");

        let on = RemoteStatus {
            enabled: true,
            running: true,
            pin: Some("sha256:abcd".to_string()),
            port: Some(8443),
            mdns: true,
            connected_phones: 1,
            connected_device_ids: vec!["dev_a".to_string()],
            ..off.clone()
        };
        let verdict = phone_verdict(&on, 2);
        assert_eq!(verdict.status, "pass");
        assert_eq!(verdict.certificate_pin.as_deref(), Some("sha256:abcd"));
        assert_eq!(verdict.connected_phones, 1);
        assert!(verdict.summary.contains("port 8443"));
        assert!(verdict.summary.contains("1 phone connection"));
        assert!(!verdict.summary.contains("10 minutes"));
        assert!(!verdict.summary.to_lowercase().contains("token"));

        let idle = RemoteStatus {
            connected_phones: 0,
            connected_device_ids: Vec::new(),
            ..on.clone()
        };
        let verdict = phone_verdict(&idle, 2);
        assert_eq!(verdict.status, "pass");
        assert!(verdict
            .summary
            .contains("No paired phone is connected right now."));

        let no_pin = RemoteStatus { pin: None, ..on };
        assert_eq!(phone_verdict(&no_pin, 0).status, "fail");
    }

    #[test]
    fn report_path_suggestion_is_absolute_and_dated() {
        let suggestion = diagnostics_report_path();
        assert!(Path::new(&suggestion.path).is_absolute());
        assert!(suggestion.path.contains("Neutrafi-report-"));
        assert!(suggestion.path.ends_with(".zip"));
    }
}
