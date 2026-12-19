//! Offline speaker-and-room commands for the desktop shell.
//!
//! This module is the Tauri bridge for the `nf-room` R0 bench. It is deliberately
//! **offline**: no microphone, no audio device and no playback tap. The user
//! supplies a WAV impulse response, a REW text export or a synthetic shoebox
//! preset; the commands return analysis, design and a saved room profile.
//!
//! ```text
//! room_import_ir  -> analysis (direct, RT60 bands, SNR, smoothed magnitude)
//! room_simulate   -> the same analysis for a synthetic shoebox
//! room_analyze_captures -> per-channel analysis from desktop capture handles
//! room_design     -> caps, per-channel IIR bands, predicted correction, deviation
//! room_save_profile -> <app data>/room/<id>/profile.json + one IR sidecar per
//!                      position/channel and an nf-profile Profile with
//!                      Correction::Room(RoomRef)
//! ```
//!
//! # Where the bands reach the processing path
//!
//! `nf-profile`'s `Correction::Room` references the authoritative
//! `nf-room` `RoomProfile` document under `<app data>/room/<id>/profile.json`
//! (path + SHA-256) and also carries its executable `bands`/`preampDb` so the
//! dedicated Correction stage can run without parsing the room document on the
//! audio thread. `room_save_profile` no longer mirrors the designed bands into
//! `Profile.tone.user_eq`; room correction and the user's tone EQ stay in
//! different stages (see `nf-correction`).
//!
//! All analysis IDs are process-local. Live survey IRs never cross IPC: the
//! measurement commands store them in `capture_store`, the analysis carries
//! small handles, and save resolves those handles to write every position's
//! sidecar. Saving an analysis that was imported from REW text (no IR) fails
//! with `room.save.no_ir`; import a WAV to save a room profile.

use crate::capture_store::{CaptureChannel, CaptureStore, CaptureStoreError, ResolvedCapture};
use crate::profile_store::ProfileStore;
use crate::AppState;
use nf_eq::{BiquadCoeffs, FilterKind, ParametricBand};
use nf_profile::{
    Correction, LatencyMode, OutputBinding, Profile, ProvenanceEntry, RoomRef as ProfileRoomRef,
    Safety, TargetRef, Tone, PROFILE_KIND, SCHEMA_VERSION,
};
use nf_room::{
    add_white_noise, analyze, design_filter, deviation_metrics, fractional_octave_smoothing,
    import_wav_channels, parse_rew_text, rt60_bands, FilterCaps, MagnitudeSpectrum, MicCalibration,
    RoomChannel, RoomDevice, RoomFilter, RoomFilterBand, RoomFilterKind, RoomMeasurement,
    RoomMicRef, RoomPositionIndex, RoomProfile, RoomSidecar, RoomTarget, RoomTargetPoint,
    RoomVerification, ShoeboxDimensions, ShoeboxRoom, Vec3, ROOM_PROFILE_KIND,
    ROOM_PROFILE_SCHEMA_VERSION,
};
use nf_target::curve_file::{parse_curve_text, CurveFileError, CustomCurve};
use nf_target::room::{fit_adaptive_slope, RoomTarget as RoomTargetSpec, RoomTargetPreset};
use nf_target::{TargetParams, TargetPreset, TargetShape};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};

/// Points in the smoothed magnitude curve returned to the UI.
const MAGNITUDE_POINTS: usize = 192;
/// Octave-band centres used for the RT60 report.
const RT60_CENTERS_HZ: [f64; 7] = [63.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0];
/// Sample rate used for synthesized / REW-only analysis.
const DEFAULT_SAMPLE_RATE: u32 = 48_000;
/// Synthetic simulation noise (deterministic, fixed seed).
const SIMULATION_SNR_DB: f64 = 40.0;
/// Maximum cached analyses; the oldest is evicted first.
const MAX_CACHED_ANALYSES: usize = 16;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(1);

/// Structured command error, matching the shell's `{ code, message, line? }`
/// contract so the existing `ApiError` normaliser works unchanged.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCommandError {
    code: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
}

impl RoomCommandError {
    /// The human-readable message, for callers outside the command layer.
    pub fn message(&self) -> &str {
        &self.message
    }

    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            line: None,
        }
    }

    fn line(code: impl Into<String>, line: usize, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            line: Some(line),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }
}

fn io_error(context: &str, error: std::io::Error) -> RoomCommandError {
    RoomCommandError::new("io", format!("{context}: {error}"))
}

/// A frequency/magnitude point returned to the UI and stored in the room profile.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomPoint {
    pub hz: f64,
    pub db: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDirect {
    pub peak_index: usize,
    pub delay_samples: f64,
    pub onset_index: usize,
    pub peak_db: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRt60 {
    pub t20_s: Option<f64>,
    pub t30_s: Option<f64>,
    pub rt60_s: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRt60Band {
    pub center_hz: f64,
    pub t20_s: Option<f64>,
    pub t30_s: Option<f64>,
    pub rt60_s: Option<f64>,
}

/// One detected low-frequency mode.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMode {
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
}

/// One capture's small summary, kept on the analysis so save can resolve the
/// IR later without any audio crossing IPC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCaptureRef {
    pub handle: String,
    pub point_id: String,
    pub label: String,
    pub channel: String,
    pub sample_rate: u32,
    pub direct_delay_ms: Option<f64>,
    pub snr_db: Option<f64>,
    pub rt60_s: Option<f64>,
    pub level_db: f64,
    pub clipped: bool,
    pub drift_ppm: Option<f64>,
    pub drift_warning: Option<String>,
}

/// Per-channel summary of a measured survey.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChannelSummary {
    /// `left` or `right`.
    pub channel: String,
    /// Averaged 1/6-octave magnitude for this channel.
    pub magnitude: Vec<RoomPoint>,
    /// Mean broadband IR level in dBFS.
    pub level_db: Option<f64>,
    /// Mean direct-arrival delay in milliseconds.
    pub direct_delay_ms: Option<f64>,
    /// Seat SNR in dB.
    pub snr_db: Option<f64>,
    /// Seat RT60 in seconds.
    pub rt60_s: Option<f64>,
    /// Number of positions that contributed to this channel.
    pub points: usize,
    /// 1/6-octave magnitude at each position, so the results graph can
    /// show the spread across spots.
    #[serde(default)]
    pub spots: Vec<RoomSpotCurve>,
}

/// One position's 1/6-octave magnitude for a channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSpotCurve {
    /// Survey position id.
    pub point_id: String,
    /// Magnitude averaged over repeat captures at this position.
    pub magnitude: Vec<RoomPoint>,
}

/// Both measured channels plus their match metrics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChannelAnalysis {
    /// Left-channel summary, when a left (or both) capture exists.
    pub left: Option<RoomChannelSummary>,
    /// Right-channel summary, when a right (or both) capture exists.
    pub right: Option<RoomChannelSummary>,
    /// `left level - right level` in dB (positive means the left is louder).
    pub level_match_db: Option<f64>,
    /// `left delay - right delay` in milliseconds.
    pub delay_match_ms: Option<f64>,
    /// Number of distinct measured positions.
    pub positions: usize,
}

/// Analysis result shared by import, simulation and the UI survey adapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomAnalysis {
    pub analysis_id: String,
    /// Survey the captures belong to; empty for file/simulated analyses.
    #[serde(default)]
    pub survey_id: String,
    /// Handles + small metrics for every measured capture. Empty for imports.
    #[serde(default)]
    pub captures: Vec<RoomCaptureRef>,
    /// Per-channel curves and match metrics for a measured survey.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<RoomChannelAnalysis>,
    /// Spatial convergence of the running average after the newest capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convergence: Option<nf_room::Convergence>,
    /// `wav`, `rew` or `simulated`.
    pub kind: String,
    /// File name or synthetic preset label.
    pub source: String,
    pub sample_rate: u32,
    pub direct_delay_samples: Option<f64>,
    pub direct_delay_ms: Option<f64>,
    pub direct: Option<RoomDirect>,
    pub snr_db: Option<f64>,
    pub rt60: Option<RoomRt60>,
    pub rt60_bands: Vec<RoomRt60Band>,
    /// 1/6-octave smoothed magnitude, normalized to 0 dB at 1 kHz.
    pub magnitude: Vec<RoomPoint>,
    pub modes: Vec<RoomMode>,
    /// False for a REW text export: it carries magnitude but no impulse.
    pub ir_available: bool,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCaps {
    pub max_boost_db: f64,
    pub max_cut_db: f64,
    pub max_bands: usize,
    pub min_hz: f64,
    pub max_hz: f64,
    pub null_depth_db: f64,
    pub null_width_octaves: f64,
    pub max_q: f64,
    /// Share of the measured-to-target difference the design corrects, 0.1–1.
    #[serde(default = "default_amount")]
    pub amount: f64,
}

/// Partial caps from the UI. Every field has the same default as
/// [`nf_room::FilterCaps::default`].
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCapsInput {
    #[serde(default = "default_max_boost")]
    pub max_boost_db: f64,
    #[serde(default = "default_max_cut")]
    pub max_cut_db: f64,
    #[serde(default = "default_max_bands")]
    pub max_bands: usize,
    #[serde(default = "default_min_hz")]
    pub min_hz: f64,
    #[serde(default = "default_max_hz")]
    pub max_hz: f64,
    #[serde(default = "default_null_depth")]
    pub null_depth_db: f64,
    #[serde(default = "default_null_width")]
    pub null_width_octaves: f64,
    #[serde(default = "default_max_q")]
    pub max_q: f64,
    /// Share of the measured-to-target difference to correct, 0.1–1.
    #[serde(default = "default_amount")]
    pub amount: f64,
}

impl Default for RoomCapsInput {
    fn default() -> Self {
        Self {
            max_boost_db: default_max_boost(),
            max_cut_db: default_max_cut(),
            max_bands: default_max_bands(),
            min_hz: default_min_hz(),
            max_hz: default_max_hz(),
            null_depth_db: default_null_depth(),
            null_width_octaves: default_null_width(),
            max_q: default_max_q(),
            amount: default_amount(),
        }
    }
}

fn default_max_boost() -> f64 {
    6.0
}
fn default_max_cut() -> f64 {
    12.0
}
fn default_max_bands() -> usize {
    16
}
fn default_min_hz() -> f64 {
    20.0
}
fn default_max_hz() -> f64 {
    10_000.0
}
fn default_null_depth() -> f64 {
    6.0
}
fn default_null_width() -> f64 {
    1.0 / 6.0
}
fn default_max_q() -> f64 {
    18.0
}
fn default_amount() -> f64 {
    1.0
}

impl RoomCapsInput {
    fn resolved(self) -> RoomCaps {
        RoomCaps {
            max_boost_db: self.max_boost_db,
            max_cut_db: self.max_cut_db,
            max_bands: self.max_bands,
            min_hz: self.min_hz,
            max_hz: self.max_hz,
            null_depth_db: self.null_depth_db,
            null_width_octaves: self.null_width_octaves,
            max_q: self.max_q,
            amount: self.amount,
        }
    }

    fn to_filter_caps(self) -> FilterCaps {
        FilterCaps {
            max_boost_db: self.max_boost_db,
            max_cut_db: self.max_cut_db,
            max_bands: self.max_bands,
            min_frequency_hz: self.min_hz,
            max_frequency_hz: self.max_hz,
            null_depth_db: self.null_depth_db,
            null_width_octaves: self.null_width_octaves,
            max_q: self.max_q,
        }
    }
}

impl From<RoomCaps> for RoomCapsInput {
    fn from(caps: RoomCaps) -> Self {
        Self {
            max_boost_db: caps.max_boost_db,
            max_cut_db: caps.max_cut_db,
            max_bands: caps.max_bands,
            min_hz: caps.min_hz,
            max_hz: caps.max_hz,
            null_depth_db: caps.null_depth_db,
            null_width_octaves: caps.null_width_octaves,
            max_q: caps.max_q,
            amount: caps.amount,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignBand {
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
    /// `peaking`, `lowShelf`, `highShelf`, `lowPass`, `highPass`, `notch`,
    /// `bandPass` or `allPass`.
    #[serde(default = "default_band_kind")]
    pub kind: String,
    /// `left`, `right` or `both`.
    #[serde(default = "default_band_channel")]
    pub channel: String,
}

fn default_band_kind() -> String {
    "peaking".to_string()
}

fn default_band_channel() -> String {
    "both".to_string()
}

impl RoomDesignBand {
    fn filter_kind(&self) -> FilterKind {
        match self.kind.as_str() {
            "lowShelf" => FilterKind::LowShelf,
            "highShelf" => FilterKind::HighShelf,
            "lowPass" => FilterKind::LowPass,
            "highPass" => FilterKind::HighPass,
            "notch" => FilterKind::Notch,
            "bandPass" => FilterKind::BandPass,
            "allPass" => FilterKind::AllPass,
            _ => FilterKind::Peaking,
        }
    }

    fn eq_channel(&self) -> nf_eq::Channel {
        match self.channel.as_str() {
            "left" => nf_eq::Channel::Left,
            "right" => nf_eq::Channel::Right,
            _ => nf_eq::Channel::Both,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDeviation {
    #[serde(rename = "rms20To200Db")]
    pub rms_20_200_db: f64,
    #[serde(rename = "rms200To10kDb")]
    pub rms_200_10k_db: f64,
    #[serde(rename = "rms100To300Db")]
    pub rms_100_300_db: f64,
    pub max_abs_db: f64,
}

/// One designed channel: its bands, curves and deviation metrics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChannelDesign {
    /// `left` or `right`.
    pub channel: String,
    pub bands: Vec<RoomDesignBand>,
    pub measured: Vec<RoomPoint>,
    pub target: Vec<RoomPoint>,
    pub corrected: Vec<RoomPoint>,
    pub correction: Vec<RoomPoint>,
    pub deviation_before: RoomDeviation,
    pub deviation_after: RoomDeviation,
    /// Static level trim applied to this channel in dB (gain-only match).
    pub gain_trim_db: f64,
    /// Measured broadband level for this channel in dBFS.
    pub level_db: Option<f64>,
    /// Measured direct delay for this channel in milliseconds.
    pub direct_delay_ms: Option<f64>,
}

/// Per-channel design for a stereo measured survey.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChannelDesigns {
    pub left: RoomChannelDesign,
    pub right: RoomChannelDesign,
    pub level_match_db: Option<f64>,
    pub delay_match_ms: Option<f64>,
}

/// Designer output, including the curves the UI overlays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignResult {
    pub design_id: String,
    pub analysis_id: String,
    pub sample_rate: u32,
    /// Combined band list; each band names its channel.
    pub bands: Vec<RoomDesignBand>,
    /// Shared preamp for every channel (the most conservative attenuation).
    pub preamp_db: f64,
    pub measured: Vec<RoomPoint>,
    pub target: Vec<RoomPoint>,
    pub corrected: Vec<RoomPoint>,
    pub correction: Vec<RoomPoint>,
    pub deviation_before: RoomDeviation,
    pub deviation_after: RoomDeviation,
    pub caps: RoomCaps,
    pub target_params: TargetParams,
    /// Present when the analysis had per-channel curves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<RoomChannelDesigns>,
    #[serde(default)]
    pub channel_delay_ms: nf_profile::ChannelDelayMs,
    /// Room target the bands were designed toward. `None` when the legacy
    /// `target_params` curve was used. For Room Adaptive it carries the fitted
    /// slope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_target: Option<RoomTargetSpec>,
    /// Whether the left/right level trim was designed in.
    #[serde(default)]
    pub correct_level: bool,
    /// Largest magnitude difference between the fitted filters and the file,
    /// 20 Hz to 10 kHz, when the design fitted a finished correction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_max_error_db: Option<f64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMicInput {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub orientation: Option<String>,
    /// Raw calibration file text. When present it is written as a sidecar and
    /// hashed; the room profile references the original bytes.
    #[serde(default)]
    pub calibration_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMicSummary {
    pub model: Option<String>,
    pub serial: Option<String>,
    pub orientation: Option<String>,
    pub sens_factor_db: Option<f64>,
    pub sensitivity_dbfs_at_94_db: Option<f64>,
    pub min_hz: f64,
    pub max_hz: f64,
    pub point_count: usize,
    pub points: Vec<RoomPoint>,
    pub correction: Vec<RoomPoint>,
    /// `response` or `correction`.
    pub polarity: String,
    /// Lowercase hex SHA-256 of the calibration file's text.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSaveResult {
    pub profile: Profile,
    pub room_profile: RoomProfile,
    /// App-data-relative path of the room document.
    pub room_profile_path: String,
    /// App-data-relative path of the primary IR sidecar.
    pub ir_path: String,
    /// Every IR sidecar written for this profile (one per position/channel).
    pub ir_paths: Vec<String>,
    pub sha256: String,
    pub activated: bool,
}

#[derive(Clone)]
struct CachedAnalysis {
    sample_rate: u32,
    samples: Vec<f64>,
    right_samples: Option<Vec<f64>>,
    summary: RoomAnalysis,
}

#[derive(Default)]
struct AnalysisCache {
    order: VecDeque<String>,
    entries: std::collections::HashMap<String, CachedAnalysis>,
}

impl AnalysisCache {
    fn insert(&mut self, cached: CachedAnalysis) {
        let id = cached.summary.analysis_id.clone();
        if self.entries.contains_key(&id) {
            self.order.retain(|existing| existing != &id);
        }
        self.entries.insert(id.clone(), cached);
        self.order.push_back(id);
        while self.order.len() > MAX_CACHED_ANALYSES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }

    fn get(&self, id: &str) -> Option<&CachedAnalysis> {
        self.entries.get(id)
    }
}

static ANALYSIS_CACHE: OnceLock<Mutex<AnalysisCache>> = OnceLock::new();

fn cache() -> &'static Mutex<AnalysisCache> {
    ANALYSIS_CACHE.get_or_init(|| Mutex::new(AnalysisCache::default()))
}

fn lock_cache() -> Result<std::sync::MutexGuard<'static, AnalysisCache>, RoomCommandError> {
    cache()
        .lock()
        .map_err(|_| RoomCommandError::internal("analysis cache lock poisoned"))
}

fn next_id(prefix: &str) -> String {
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{sequence}", unix_seconds())
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

fn utc_timestamp(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let remainder = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        remainder / 3_600,
        (remainder % 3_600) / 60,
        remainder % 60
    )
}

/// Howard Hinnant's `civil_from_days`, valid for the whole Unix epoch range.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += if month <= 2 { 1 } else { 0 };
    (year, month as u32, day as u32)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Decode standard or URL-safe base64 without pulling in a dependency.
fn decode_base64(input: &str) -> Result<Vec<u8>, RoomCommandError> {
    let mut output = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0_u32;
    let mut bits = 0_u32;
    let mut padding = 0_usize;
    for character in input.bytes() {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => {
                return Err(RoomCommandError::new(
                    "room.import.base64",
                    format!("invalid base64 character {:?}", character as char),
                ))
            }
        };
        if padding > 0 {
            return Err(RoomCommandError::new(
                "room.import.base64",
                "base64 data follows padding",
            ));
        }
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
            buffer &= (1_u32 << bits) - 1;
        }
    }
    if bits >= 6 {
        return Err(RoomCommandError::new(
            "room.import.base64",
            "truncated base64 payload",
        ));
    }
    Ok(output)
}

fn smoothed_spectrum(spectrum: &MagnitudeSpectrum) -> Result<Vec<RoomPoint>, RoomCommandError> {
    let curve = spectrum
        .normalized_log_curve(20.0, 20_000.0, MAGNITUDE_POINTS, 1_000.0)
        .ok_or_else(|| {
            RoomCommandError::new("room.import.analysis", "magnitude curve unavailable")
        })?;
    let frequencies: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
    let raw: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();
    let smoothed = fractional_octave_smoothing(&frequencies, &raw, 6.0)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    Ok(frequencies
        .into_iter()
        .zip(smoothed)
        .map(|(hz, db)| RoomPoint { hz, db })
        .collect())
}

fn interpolate_curve(points: &[RoomPoint], hz: f64) -> Option<f64> {
    if points.len() < 2 || !hz.is_finite() || hz <= 0.0 {
        return None;
    }
    let first = points.first()?;
    let last = points.last()?;
    if hz < first.hz || hz > last.hz {
        return None;
    }
    if let Some(exact) = points
        .iter()
        .find(|point| (point.hz - hz).abs() < f64::EPSILON)
    {
        return Some(exact.db);
    }
    points.windows(2).find_map(|pair| {
        if hz > pair[0].hz && hz < pair[1].hz {
            let span = (pair[1].hz / pair[0].hz).ln();
            if span.abs() < f64::EPSILON {
                return Some(pair[1].db);
            }
            let t = (hz / pair[0].hz).ln() / span;
            Some(pair[0].db + (pair[1].db - pair[0].db) * t)
        } else {
            None
        }
    })
}

fn normalize_curve(points: &mut [RoomPoint], reference_hz: f64) -> Result<(), RoomCommandError> {
    let reference = interpolate_curve(points, reference_hz).ok_or_else(|| {
        RoomCommandError::new(
            "room.import.analysis",
            format!("response does not cover the {reference_hz} Hz reference"),
        )
    })?;
    for point in points.iter_mut() {
        point.db -= reference;
    }
    Ok(())
}

fn detect_modes(points: &[RoomPoint]) -> Vec<RoomMode> {
    let mut modes = Vec::new();
    for index in 6..points.len().saturating_sub(6) {
        let point = points[index];
        if point.hz > 300.0 {
            break;
        }
        let neighbours_are_lower =
            points[index - 1].db < point.db && points[index + 1].db < point.db;
        if !neighbours_are_lower {
            continue;
        }
        let shoulder = points[index - 6].db.min(points[index + 6].db);
        let prominence = point.db - shoulder;
        if prominence < 1.5 {
            continue;
        }
        // Estimate Q from the half-prominence width on the log grid.
        let half = point.db - prominence / 2.0;
        let mut low = point.hz;
        let mut high = point.hz;
        for offset in (0..=index).rev() {
            if points[offset].db <= half {
                low = points[offset].hz;
                break;
            }
        }
        for candidate in points.iter().skip(index) {
            if candidate.db <= half {
                high = candidate.hz;
                break;
            }
        }
        let bandwidth = (high - low).max(1.0);
        let q = (point.hz / bandwidth).clamp(0.5, 12.0);
        modes.push(RoomMode {
            hz: point.hz,
            gain_db: prominence,
            q,
        });
    }
    modes.sort_by(|left, right| {
        right
            .gain_db
            .partial_cmp(&left.gain_db)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    modes.truncate(6);
    modes
}

fn build_analysis(
    ir: &[f64],
    sample_rate: u32,
    kind: &str,
    source: String,
    ir_available: bool,
) -> Result<RoomAnalysis, RoomCommandError> {
    let analysis = analyze(ir, sample_rate)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let magnitude = smoothed_spectrum(&analysis.magnitude)?;
    let bands = rt60_bands(ir, sample_rate, &RT60_CENTERS_HZ)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let rt60_bands = bands
        .into_iter()
        .map(|band| RoomRt60Band {
            center_hz: band.center_hz,
            t20_s: band.t20_s,
            t30_s: band.t30_s,
            rt60_s: band.rt60_s,
        })
        .collect();
    let modes = detect_modes(&magnitude);
    let notes = match kind {
        "simulated" => vec![
            "Synthetic shoebox image-source simulation; deterministic and not a real room."
                .to_string(),
        ],
        "rew" => vec![
            "REW text carries magnitude only: direct delay, RT60 and SNR are unavailable."
                .to_string(),
            "Import a mono or stereo WAV impulse response to see direct delay, RT60 and SNR."
                .to_string(),
        ],
        "survey" => vec![
            "Captured with the phone microphone during a room survey; the phone is not reference-grade."
                .to_string(),
            "The deconvolved impulse response is stored under room/<survey>/ir/ in the app data folder."
                .to_string(),
        ],
        _ => Vec::new(),
    };
    let summary = RoomAnalysis {
        analysis_id: next_id("analysis"),
        survey_id: String::new(),
        captures: Vec::new(),
        channels: None,
        convergence: None,
        kind: kind.to_string(),
        source,
        sample_rate,
        direct_delay_samples: Some(analysis.direct.delay_samples),
        direct_delay_ms: Some(analysis.direct.delay_samples / f64::from(sample_rate) * 1_000.0),
        direct: Some(RoomDirect {
            peak_index: analysis.direct.peak_index,
            delay_samples: analysis.direct.delay_samples,
            onset_index: analysis.direct.onset_index,
            peak_db: analysis.direct.peak_db,
        }),
        snr_db: analysis.snr_db,
        rt60: analysis.rt60.map(|rt60| RoomRt60 {
            t20_s: rt60.t20_s,
            t30_s: rt60.t30_s,
            rt60_s: rt60.rt60_s,
        }),
        rt60_bands,
        magnitude,
        modes,
        ir_available,
        notes,
    };
    lock_cache()?.insert(CachedAnalysis {
        sample_rate,
        samples: ir.to_vec(),
        right_samples: None,
        summary: summary.clone(),
    });
    Ok(summary)
}

fn build_stereo_analysis(
    left_samples: &[f64],
    right_samples: &[f64],
    sample_rate: u32,
    source: String,
) -> Result<RoomAnalysis, RoomCommandError> {
    let left = analyze(left_samples, sample_rate)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let right = analyze(right_samples, sample_rate)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let left_curve = smoothed_spectrum(&left.magnitude)?;
    let right_curve = smoothed_spectrum(&right.magnitude)?;
    let frequencies: Vec<f64> = left_curve.iter().map(|point| point.hz).collect();
    let magnitude: Vec<RoomPoint> = frequencies
        .iter()
        .enumerate()
        .map(|(index, hz)| RoomPoint {
            hz: *hz,
            db: (left_curve[index].db + right_curve[index].db) / 2.0,
        })
        .collect();
    let bands = rt60_bands(left_samples, sample_rate, &RT60_CENTERS_HZ)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let rt60_bands = bands
        .into_iter()
        .map(|band| RoomRt60Band {
            center_hz: band.center_hz,
            t20_s: band.t20_s,
            t30_s: band.t30_s,
            rt60_s: band.rt60_s,
        })
        .collect();
    let modes = detect_modes(&magnitude);
    let delay_ms = |analysis: &nf_room::IrAnalysis| -> Option<f64> {
        Some(analysis.direct.delay_samples / f64::from(sample_rate) * 1_000.0)
    };
    let left_summary = RoomChannelSummary {
        channel: "left".to_string(),
        magnitude: left_curve,
        level_db: None,
        direct_delay_ms: delay_ms(&left),
        snr_db: left.snr_db,
        rt60_s: left.rt60.and_then(|rt60| rt60.rt60_s),
        points: 1,
        spots: Vec::new(),
    };
    let right_summary = RoomChannelSummary {
        channel: "right".to_string(),
        magnitude: right_curve,
        level_db: None,
        direct_delay_ms: delay_ms(&right),
        snr_db: right.snr_db,
        rt60_s: right.rt60.and_then(|rt60| rt60.rt60_s),
        points: 1,
        spots: Vec::new(),
    };
    let summary = RoomAnalysis {
        analysis_id: next_id("analysis"),
        survey_id: String::new(),
        captures: Vec::new(),
        channels: Some(RoomChannelAnalysis {
            left: Some(left_summary),
            right: Some(right_summary),
            level_match_db: None,
            delay_match_ms: None,
            positions: 1,
        }),
        convergence: None,
        kind: "wav".to_string(),
        source,
        sample_rate,
        direct_delay_samples: Some(left.direct.delay_samples),
        direct_delay_ms: delay_ms(&left),
        direct: Some(RoomDirect {
            peak_index: left.direct.peak_index,
            delay_samples: left.direct.delay_samples,
            onset_index: left.direct.onset_index,
            peak_db: left.direct.peak_db,
        }),
        snr_db: left.snr_db,
        rt60: left.rt60.map(|rt60| RoomRt60 {
            t20_s: rt60.t20_s,
            t30_s: rt60.t30_s,
            rt60_s: rt60.rt60_s,
        }),
        rt60_bands,
        magnitude,
        modes,
        ir_available: true,
        notes: vec!["Stereo WAV: left and right are analysed and designed separately.".to_string()],
    };
    lock_cache()?.insert(CachedAnalysis {
        sample_rate,
        samples: left_samples.to_vec(),
        right_samples: Some(right_samples.to_vec()),
        summary: summary.clone(),
    });
    Ok(summary)
}

fn analyze_rew_text(text: &str, source: String) -> Result<RoomAnalysis, RoomCommandError> {
    let export = parse_rew_text(text).map_err(import_error)?;
    let mut points: Vec<RoomPoint> = export
        .points
        .iter()
        .map(|point| RoomPoint {
            hz: point.hz,
            db: point.spl_db,
        })
        .collect();
    normalize_curve(&mut points, 1_000.0)?;
    let frequencies: Vec<f64> = points.iter().map(|point| point.hz).collect();
    let raw: Vec<f64> = points.iter().map(|point| point.db).collect();
    let smoothed = fractional_octave_smoothing(&frequencies, &raw, 6.0)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let magnitude: Vec<RoomPoint> = frequencies
        .into_iter()
        .zip(smoothed)
        .map(|(hz, db)| RoomPoint { hz, db })
        .collect();
    let modes = detect_modes(&magnitude);
    Ok(RoomAnalysis {
        analysis_id: next_id("analysis"),
        survey_id: String::new(),
        captures: Vec::new(),
        channels: None,
        convergence: None,
        kind: "rew".to_string(),
        source,
        sample_rate: DEFAULT_SAMPLE_RATE,
        direct_delay_samples: None,
        direct_delay_ms: None,
        direct: None,
        snr_db: None,
        rt60: None,
        rt60_bands: Vec::new(),
        magnitude,
        modes,
        ir_available: false,
        notes: vec![
            "REW text carries magnitude only: direct delay, RT60 and SNR are unavailable."
                .to_string(),
            "Import a mono or stereo WAV impulse response to see direct delay, RT60 and SNR."
                .to_string(),
        ],
    })
}

fn import_error(error: nf_room::ImportError) -> RoomCommandError {
    match error {
        nf_room::ImportError::Line { line, message } => {
            RoomCommandError::line("room.import.line", line, message)
        }
        other => RoomCommandError::new("room.import", other.to_string()),
    }
}

fn load_wav(
    path: Option<String>,
    bytes: Option<String>,
) -> Result<nf_room::ImportedWav, RoomCommandError> {
    match (path, bytes) {
        (Some(_), Some(_)) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide either `path` or `bytes`, not both",
        )),
        (None, None) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide `path` or `bytes`",
        )),
        (Some(path), None) => import_wav_channels(&path).map_err(import_error),
        (None, Some(encoded)) => {
            let decoded = decode_base64(&encoded)?;
            let sequence = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
            let mut temp = std::env::temp_dir();
            temp.push(format!(
                "nf-room-import-{}-{sequence}.wav",
                std::process::id()
            ));
            fs::write(&temp, &decoded).map_err(|error| io_error("write temporary WAV", error))?;
            let imported = import_wav_channels(&temp);
            let _ = fs::remove_file(&temp);
            imported.map_err(import_error)
        }
    }
}

fn load_text(
    path: Option<String>,
    bytes: Option<String>,
) -> Result<(String, String), RoomCommandError> {
    match (path, bytes) {
        (Some(_), Some(_)) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide either `path` or `bytes`, not both",
        )),
        (None, None) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide `path` or `bytes`",
        )),
        (Some(path), None) => {
            let text =
                fs::read_to_string(&path).map_err(|error| io_error("read REW text", error))?;
            let source = Path::new(&path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("rew-export.txt")
                .to_string();
            Ok((text, source))
        }
        (None, Some(encoded)) => {
            let decoded = decode_base64(&encoded)?;
            let text = String::from_utf8(decoded).map_err(|_| {
                RoomCommandError::new("room.import.encoding", "REW text is not valid UTF-8")
            })?;
            Ok((text, "pasted-rew-export.txt".to_string()))
        }
    }
}

/// The file's own name without any folder part, for files sent as bytes.
fn file_name_only(name: Option<String>) -> Option<String> {
    let name = name?;
    let only = Path::new(&name).file_name()?.to_str()?;
    (!only.is_empty()).then(|| only.to_string())
}

fn import_ir_blocking(
    path: Option<String>,
    bytes: Option<String>,
    kind: String,
    name: Option<String>,
) -> Result<RoomAnalysis, RoomCommandError> {
    let name = file_name_only(name);
    match kind.trim().to_ascii_lowercase().as_str() {
        "wav" => {
            let mut imported = load_wav(path, bytes)?;
            if let Some(name) = name {
                imported.source = name;
            }
            if imported.channels.len() == 2 {
                build_stereo_analysis(
                    &imported.channels[0],
                    &imported.channels[1],
                    imported.sample_rate,
                    imported.source,
                )
            } else {
                build_analysis(
                    &imported.channels[0],
                    imported.sample_rate,
                    "wav",
                    imported.source,
                    true,
                )
            }
        }
        "rew" => {
            let (text, source) = load_text(path, bytes)?;
            analyze_rew_text(&text, name.unwrap_or(source))
        }
        other => Err(RoomCommandError::new(
            "room.import.kind",
            format!("unsupported kind `{other}`; expected `wav` or `rew`"),
        )),
    }
}

struct SimulationPreset {
    dimensions: ShoeboxDimensions,
    rt60_s: f64,
    source: Vec3,
    receiver: Vec3,
    label: &'static str,
}

fn simulation_preset(preset: &str) -> Result<SimulationPreset, RoomCommandError> {
    let preset = match preset.trim().to_ascii_lowercase().as_str() {
        "" | "medium" | "medium-room" => SimulationPreset {
            dimensions: ShoeboxDimensions::new(5.0, 4.0, 3.0),
            rt60_s: 0.4,
            source: Vec3::new(1.5, 1.2, 1.1),
            receiver: Vec3::new(3.2, 2.4, 1.4),
            label: "Medium room",
        },
        "small" | "small-treated" => SimulationPreset {
            dimensions: ShoeboxDimensions::new(3.5, 3.0, 2.4),
            rt60_s: 0.25,
            source: Vec3::new(1.0, 1.1, 1.0),
            receiver: Vec3::new(2.4, 1.9, 1.2),
            label: "Small treated room",
        },
        "bright" | "bright-office" => SimulationPreset {
            dimensions: ShoeboxDimensions::new(4.0, 3.5, 2.7),
            rt60_s: 0.55,
            source: Vec3::new(1.2, 1.3, 1.2),
            receiver: Vec3::new(2.8, 2.4, 1.5),
            label: "Bright office",
        },
        "large" | "large-hall" => SimulationPreset {
            dimensions: ShoeboxDimensions::new(9.0, 7.0, 4.5),
            rt60_s: 0.8,
            source: Vec3::new(2.0, 1.8, 1.2),
            receiver: Vec3::new(6.5, 5.0, 1.5),
            label: "Large hall",
        },
        other => {
            return Err(RoomCommandError::new(
                "room.simulate.preset",
                format!(
                    "unknown preset `{other}`; expected small-treated, medium-room, bright-office or large-hall"
                ),
            ))
        }
    };
    Ok(preset)
}

fn simulate_analysis(preset: &str) -> Result<RoomAnalysis, RoomCommandError> {
    let preset = simulation_preset(preset)?;
    let room = ShoeboxRoom::with_rt60(
        preset.dimensions,
        preset.rt60_s,
        preset.source,
        preset.receiver,
        DEFAULT_SAMPLE_RATE,
    )
    .map_err(|error| RoomCommandError::new("room.simulate", error.to_string()))?;
    let impulse = room
        .simulate()
        .map_err(|error| RoomCommandError::new("room.simulate", error.to_string()))?;
    let noisy = add_white_noise(&impulse, SIMULATION_SNR_DB, 7)
        .map_err(|error| RoomCommandError::new("room.simulate", error.to_string()))?;
    build_analysis(
        &noisy,
        DEFAULT_SAMPLE_RATE,
        "simulated",
        format!("Simulated: {}", preset.label),
        true,
    )
}

/// Minimum impulse-response length accepted from a live capture.
const MIN_CAPTURE_SAMPLES: usize = 256;

fn capture_error(error: CaptureStoreError) -> RoomCommandError {
    RoomCommandError::new(error.code(), error.to_string())
}

fn average_curves(curves: &[&Vec<RoomPoint>]) -> Option<Vec<RoomPoint>> {
    let first = curves.first()?;
    let count = curves.len() as f64;
    Some(
        first
            .iter()
            .enumerate()
            .map(|(index, point)| RoomPoint {
                hz: point.hz,
                db: curves.iter().map(|curve| curve[index].db).sum::<f64>() / count,
            })
            .collect(),
    )
}

fn mean_level(resolved: &[ResolvedCapture], indices: &[usize]) -> Option<f64> {
    if indices.is_empty() {
        return None;
    }
    let sum: f64 = indices
        .iter()
        .map(|index| resolved[*index].summary.level_db)
        .sum();
    Some(sum / indices.len() as f64)
}

fn mean_delay(resolved: &[ResolvedCapture], indices: &[usize]) -> Option<f64> {
    let mut values = indices
        .iter()
        .filter_map(|index| resolved[*index].summary.direct_delay_ms);
    let first = values.next()?;
    let (sum, count) = values.fold((first, 1usize), |(sum, count), value| {
        (sum + value, count + 1)
    });
    Some(sum / count as f64)
}

fn channel_summary(
    channel: &str,
    resolved: &[ResolvedCapture],
    curves: &[Vec<RoomPoint>],
    indices: &[usize],
) -> Option<RoomChannelSummary> {
    if indices.is_empty() {
        return None;
    }
    let borrowed: Vec<&Vec<RoomPoint>> = indices.iter().map(|index| &curves[*index]).collect();
    let magnitude = average_curves(&borrowed)?;
    let mut points: Vec<&str> = indices
        .iter()
        .map(|index| resolved[*index].summary.point_id.as_str())
        .collect();
    points.sort_unstable();
    points.dedup();
    let spots = points
        .iter()
        .filter_map(|id| {
            let at_spot: Vec<&Vec<RoomPoint>> = indices
                .iter()
                .filter(|index| resolved[**index].summary.point_id == *id)
                .map(|index| &curves[*index])
                .collect();
            Some(RoomSpotCurve {
                point_id: (*id).to_string(),
                magnitude: average_curves(&at_spot)?,
            })
        })
        .collect();
    let first = &resolved[indices[0]].summary;
    Some(RoomChannelSummary {
        channel: channel.to_string(),
        magnitude,
        level_db: mean_level(resolved, indices),
        direct_delay_ms: mean_delay(resolved, indices),
        snr_db: first.snr_db,
        rt60_s: first.rt60_s,
        points: points.len(),
        spots,
    })
}

fn capture_ref(capture: &ResolvedCapture) -> RoomCaptureRef {
    let summary = &capture.summary;
    RoomCaptureRef {
        handle: summary.handle.clone(),
        point_id: summary.point_id.clone(),
        label: summary.label.clone(),
        channel: summary.channel.as_str().to_string(),
        sample_rate: summary.sample_rate,
        direct_delay_ms: summary.direct_delay_ms,
        snr_db: summary.snr_db,
        rt60_s: summary.rt60_s,
        level_db: summary.level_db,
        clipped: summary.clipped,
        drift_ppm: summary.drift_ppm,
        drift_warning: summary.drift_warning.clone(),
    }
}

/// Analyse the impulse responses captured at each listening position.
///
/// Handles are resolved from the desktop capture store, so no audio crosses
/// IPC. The reported magnitude averages every position; per-channel curves are
/// reported separately so design and verify can show L and R. The first
/// capture is the timing reference for direct delay, RT60 and SNR.
fn analyze_captures_blocking(
    store: &CaptureStore,
    survey_id: &str,
    handles: &[String],
) -> Result<RoomAnalysis, RoomCommandError> {
    if handles.is_empty() {
        return Err(RoomCommandError::new(
            "room.analyze.empty",
            "no measurement captures were provided",
        ));
    }
    let resolved = store.resolve(survey_id, handles).map_err(capture_error)?;
    let sample_rate = resolved[0].summary.sample_rate;
    let mut analyses = Vec::with_capacity(resolved.len());
    let mut curves = Vec::with_capacity(resolved.len());
    for capture in &resolved {
        if capture.summary.sample_rate != sample_rate {
            return Err(RoomCommandError::new(
                "room.analyze.sample_rate",
                format!(
                    "capture {} uses {} Hz; every point must share one sample rate",
                    capture.summary.label, capture.summary.sample_rate
                ),
            ));
        }
        if capture.samples.len() < MIN_CAPTURE_SAMPLES {
            return Err(RoomCommandError::new(
                "room.analyze.capture",
                format!(
                    "capture {} has {} samples; need at least {MIN_CAPTURE_SAMPLES}",
                    capture.summary.label,
                    capture.samples.len()
                ),
            ));
        }
        let analysis = analyze(&capture.samples, sample_rate)
            .map_err(|error| RoomCommandError::new("room.analyze.capture", error.to_string()))?;
        curves.push(smoothed_spectrum(&analysis.magnitude)?);
        analyses.push(analysis);
    }
    let left_indices: Vec<usize> = resolved
        .iter()
        .enumerate()
        .filter(|(_, capture)| {
            matches!(
                capture.summary.channel,
                CaptureChannel::Left | CaptureChannel::Both
            )
        })
        .map(|(index, _)| index)
        .collect();
    let right_indices: Vec<usize> = resolved
        .iter()
        .enumerate()
        .filter(|(_, capture)| {
            matches!(
                capture.summary.channel,
                CaptureChannel::Right | CaptureChannel::Both
            )
        })
        .map(|(index, _)| index)
        .collect();
    let summed = resolved
        .iter()
        .all(|capture| capture.summary.channel == CaptureChannel::Both);
    let left = channel_summary(
        if summed { "summed" } else { "left" },
        &resolved,
        &curves,
        &left_indices,
    );
    let right = channel_summary(
        if summed { "summed" } else { "right" },
        &resolved,
        &curves,
        &right_indices,
    );
    // Summed captures do not contain independent channel levels or delays.
    let left_only: Vec<usize> = left_indices
        .iter()
        .copied()
        .filter(|&index| resolved[index].summary.channel == CaptureChannel::Left)
        .collect();
    let right_only: Vec<usize> = right_indices
        .iter()
        .copied()
        .filter(|&index| resolved[index].summary.channel == CaptureChannel::Right)
        .collect();
    let level_match_db = match (
        mean_level(&resolved, &left_only),
        mean_level(&resolved, &right_only),
    ) {
        (Some(left), Some(right)) => Some(left - right),
        _ => None,
    };
    let delay_match_ms = match (
        mean_delay(&resolved, &left_only),
        mean_delay(&resolved, &right_only),
    ) {
        (Some(left), Some(right)) => Some(left - right),
        _ => None,
    };
    let mut position_ids: Vec<&str> = resolved
        .iter()
        .map(|capture| capture.summary.point_id.as_str())
        .collect();
    position_ids.sort_unstable();
    position_ids.dedup();
    let channels = RoomChannelAnalysis {
        left: left.clone(),
        right: right.clone(),
        level_match_db,
        delay_match_ms,
        positions: position_ids.len(),
    };
    let frequencies: Vec<f64> = curves[0].iter().map(|point| point.hz).collect();
    // Spatial convergence of the plain dB mean, one curve per spot in the
    // order spots were first captured. Each speaker is captured separately at
    // a spot, so its captures are averaged first; a spot is not a capture. A
    // grid without the 30-300 Hz band simply reports none.
    let mut spot_order: Vec<&str> = Vec::new();
    for capture in &resolved {
        let id = capture.summary.point_id.as_str();
        if !spot_order.contains(&id) {
            spot_order.push(id);
        }
    }
    let spot_curves: Vec<Vec<f64>> = spot_order
        .iter()
        .map(|&id| {
            let members: Vec<&Vec<RoomPoint>> = resolved
                .iter()
                .zip(&curves)
                .filter(|(capture, _)| capture.summary.point_id == id)
                .map(|(_, curve)| curve)
                .collect();
            (0..frequencies.len())
                .map(|k| {
                    members.iter().map(|curve| curve[k].db).sum::<f64>() / members.len() as f64
                })
                .collect()
        })
        .collect();
    let convergence = nf_room::spatial_convergence(&frequencies, &spot_curves).ok();
    let magnitude = match (&left, &right) {
        (Some(left), Some(right)) => frequencies
            .iter()
            .enumerate()
            .map(|(index, hz)| RoomPoint {
                hz: *hz,
                db: (left.magnitude[index].db + right.magnitude[index].db) / 2.0,
            })
            .collect(),
        (Some(left), None) => left.magnitude.clone(),
        (None, Some(right)) => right.magnitude.clone(),
        (None, None) => {
            return Err(RoomCommandError::new(
                "room.analyze.capture",
                "the captures had no left or right channel",
            ))
        }
    };
    let seat = &resolved[0];
    let seat_analysis = &analyses[0];
    let bands = rt60_bands(&seat.samples, sample_rate, &RT60_CENTERS_HZ)
        .map_err(|error| RoomCommandError::new("room.analyze.capture", error.to_string()))?;
    let rt60_bands = bands
        .into_iter()
        .map(|band| RoomRt60Band {
            center_hz: band.center_hz,
            t20_s: band.t20_s,
            t30_s: band.t30_s,
            rt60_s: band.rt60_s,
        })
        .collect();
    let modes = detect_modes(&magnitude);
    let mut labels: Vec<String> = Vec::new();
    for capture in &resolved {
        if !labels.iter().any(|label| label == &capture.summary.label) {
            labels.push(capture.summary.label.clone());
        }
    }
    let positions = position_ids.len();
    let mut notes = vec![format!(
        "Averaged {positions} live measurement position(s) with 1/6-octave smoothing."
    )];
    if let Some(level_match_db) = level_match_db {
        notes.push(format!(
            "Inter-channel level match: {level_match_db:+.1} dB (left minus right)."
        ));
    }
    if let Some(delay_match_ms) = delay_match_ms {
        notes.push(format!(
            "Inter-channel delay match: {delay_match_ms:+.2} ms (left minus right)."
        ));
    }
    notes.push(format!(
        "Channels: {} left position(s), {} right position(s).",
        left.as_ref().map(|channel| channel.points).unwrap_or(0),
        right.as_ref().map(|channel| channel.points).unwrap_or(0)
    ));
    if positions == 1 {
        notes.push(
            "One position measured: spatial coverage is limited, so low-frequency confidence is lower."
                .to_string(),
        );
    }
    notes.push(format!(
        "Seat reference: {} ({}).",
        seat.summary.label,
        seat.summary.channel.as_str()
    ));
    let summary = RoomAnalysis {
        analysis_id: next_id("analysis"),
        survey_id: survey_id.to_string(),
        captures: resolved.iter().map(capture_ref).collect(),
        channels: Some(channels),
        convergence,
        kind: "measured".to_string(),
        source: format!("Measured: {}", labels.join(", ")),
        sample_rate,
        direct_delay_samples: Some(seat_analysis.direct.delay_samples),
        direct_delay_ms: Some(
            seat_analysis.direct.delay_samples / f64::from(sample_rate) * 1_000.0,
        ),
        direct: Some(RoomDirect {
            peak_index: seat_analysis.direct.peak_index,
            delay_samples: seat_analysis.direct.delay_samples,
            onset_index: seat_analysis.direct.onset_index,
            peak_db: seat_analysis.direct.peak_db,
        }),
        snr_db: seat_analysis.snr_db,
        rt60: seat_analysis.rt60.map(|rt60| RoomRt60 {
            t20_s: rt60.t20_s,
            t30_s: rt60.t30_s,
            rt60_s: rt60.rt60_s,
        }),
        rt60_bands,
        magnitude,
        modes,
        ir_available: true,
        notes,
    };
    lock_cache()?.insert(CachedAnalysis {
        sample_rate,
        samples: seat.samples.clone(),
        right_samples: None,
        summary: summary.clone(),
    });
    Ok(summary)
}

fn design_error(error: nf_room::DesignError) -> RoomCommandError {
    let code = match &error {
        nf_room::DesignError::InvalidCaps => "room.design.caps",
        _ => "room.design",
    };
    RoomCommandError::new(code, error.to_string())
}

fn max_fit_error(target: &[RoomPoint], corrected: &[RoomPoint]) -> f64 {
    target
        .iter()
        .zip(corrected.iter())
        .filter(|(point, _)| point.hz >= 20.0 && point.hz <= 10_000.0)
        .map(|(target, corrected)| (target.db - corrected.db).abs())
        .fold(0.0, f64::max)
}

fn deviation(summary: nf_room::DeviationMetrics) -> RoomDeviation {
    RoomDeviation {
        rms_20_200_db: summary.rms_20_200_db,
        rms_200_10k_db: summary.rms_200_10k_db,
        rms_100_300_db: summary.rms_100_300_db,
        max_abs_db: summary.max_abs_db,
    }
}

/// What the designer works from: a cached analysis or bare magnitude points.
struct DesignInput {
    analysis_id: String,
    sample_rate: u32,
    points: Vec<RoomPoint>,
    analysis: Option<RoomAnalysis>,
}

#[cfg(test)]
fn design_blocking(
    analysis_id: Option<String>,
    magnitude: Option<Vec<RoomPoint>>,
    target: TargetParams,
    caps: Option<RoomCapsInput>,
    correct_level: bool,
    align_arrival: Option<bool>,
    room_target: Option<RoomTargetSpec>,
) -> Result<RoomDesignResult, RoomCommandError> {
    design_blocking_with(
        analysis_id,
        magnitude,
        DesignOptions {
            target,
            caps,
            correct_level,
            align_arrival,
            room_target,
            fit_magnitude: false,
            channel_selection: None,
        },
    )
}

/// Options shared by every room design entry point.
struct DesignOptions {
    target: TargetParams,
    caps: Option<RoomCapsInput>,
    correct_level: bool,
    align_arrival: Option<bool>,
    room_target: Option<RoomTargetSpec>,
    fit_magnitude: bool,
    channel_selection: Option<String>,
}

fn design_blocking_with(
    analysis_id: Option<String>,
    magnitude: Option<Vec<RoomPoint>>,
    options: DesignOptions,
) -> Result<RoomDesignResult, RoomCommandError> {
    let (analysis_id, sample_rate, points, analysis) = match analysis_id {
        Some(id) => {
            let guard = lock_cache()?;
            let cached = guard.get(&id).ok_or_else(|| {
                RoomCommandError::new(
                    "room.design.no_analysis",
                    format!("analysis `{id}` is not cached; import or simulate again"),
                )
            })?;
            (
                id,
                cached.sample_rate,
                cached.summary.magnitude.clone(),
                Some(cached.summary.clone()),
            )
        }
        None => {
            let points = magnitude.ok_or_else(|| {
                RoomCommandError::new(
                    "room.design.no_analysis",
                    "provide `analysisId` or `magnitude` points",
                )
            })?;
            (String::new(), DEFAULT_SAMPLE_RATE, points, None)
        }
    };
    design_from_input_with(
        DesignInput {
            analysis_id,
            sample_rate,
            points,
            analysis,
        },
        options,
    )
}

fn design_from_input(
    input: DesignInput,
    target: TargetParams,
    caps: Option<RoomCapsInput>,
    correct_level: bool,
    align_arrival: Option<bool>,
    room_target: Option<RoomTargetSpec>,
) -> Result<RoomDesignResult, RoomCommandError> {
    design_from_input_with(
        input,
        DesignOptions {
            target,
            caps,
            correct_level,
            align_arrival,
            room_target,
            fit_magnitude: false,
            channel_selection: None,
        },
    )
}

fn design_from_input_with(
    input: DesignInput,
    options: DesignOptions,
) -> Result<RoomDesignResult, RoomCommandError> {
    let DesignOptions {
        target,
        caps,
        correct_level,
        align_arrival,
        room_target,
        fit_magnitude,
        channel_selection,
    } = options;
    let channel_selection = channel_selection.as_deref();
    let DesignInput {
        analysis_id,
        sample_rate,
        points,
        analysis,
    } = input;
    let caps_input = caps.unwrap_or_default();
    if !caps_input.amount.is_finite() || !(0.1..=1.0).contains(&caps_input.amount) {
        return Err(RoomCommandError::new(
            "room.design.caps",
            format!(
                "amount must be between 0.1 and 1 (got {})",
                caps_input.amount
            ),
        ));
    }
    if !caps_input.min_hz.is_finite()
        || !caps_input.max_hz.is_finite()
        || caps_input.min_hz < 20.0
        || caps_input.max_hz > 20_000.0
        || caps_input.min_hz >= caps_input.max_hz
    {
        return Err(RoomCommandError::new(
            "room.design.caps",
            format!(
                "range must be from below to between 20 and 20000 Hz (got {} to {} Hz)",
                caps_input.min_hz, caps_input.max_hz
            ),
        ));
    }
    let resolved_caps = caps_input.resolved();
    if points.len() < 8 {
        return Err(RoomCommandError::new(
            "room.design",
            format!("need at least 8 magnitude points (got {})", points.len()),
        ));
    }
    if points.windows(2).any(|pair| pair[1].hz <= pair[0].hz) {
        return Err(RoomCommandError::new(
            "room.design",
            "magnitude frequencies must be strictly increasing",
        ));
    }
    target
        .validate()
        .map_err(|error| RoomCommandError::new("room.design.target", error.to_string()))?;
    let room_target = match room_target {
        Some(mut room_target) => {
            room_target
                .validate()
                .map_err(|error| RoomCommandError::new("room.design.target", error.to_string()))?;
            if room_target.preset == RoomTargetPreset::RoomAdaptive {
                let measured: Vec<(f64, f64)> =
                    points.iter().map(|point| (point.hz, point.db)).collect();
                room_target.adaptive_slope_db_per_oct = fit_adaptive_slope(&measured);
            }
            Some(room_target)
        }
        None => None,
    };
    // Night follows the listening volume in the live Correction stage, so the
    // fixed filters are designed without it.
    let target_curve = |hz: f64| match &room_target {
        Some(room_target) => RoomTargetSpec {
            night_amount: 0.0,
            ..room_target.clone()
        }
        .response_db(hz),
        None => room_target_db(&target, hz),
    };

    let per_channel = analysis.as_ref().and_then(|summary| {
        let channels = summary.channels.as_ref()?;
        let left = channels.left.as_ref()?;
        let right = channels.right.as_ref()?;
        let both_only = !summary.captures.is_empty()
            && summary
                .captures
                .iter()
                .all(|capture| capture.channel == "both");
        if both_only || left.magnitude.len() < 8 || right.magnitude.len() < 8 {
            return None;
        }
        Some((channels.clone(), left.clone(), right.clone()))
    });
    let selection = match channel_selection {
        Some("left") => Some("left"),
        Some("right") => Some("right"),
        _ => None,
    };

    if let Some((channels, left, right)) = per_channel {
        if let Some(chosen_channel) = selection {
            let chosen = if chosen_channel == "left" {
                &left
            } else {
                &right
            };
            let frequencies: Vec<f64> = chosen.magnitude.iter().map(|point| point.hz).collect();
            let chosen_db: Vec<f64> = chosen.magnitude.iter().map(|point| point.db).collect();
            let target_db: Vec<f64> = if fit_magnitude {
                chosen_db.clone()
            } else {
                frequencies.iter().map(|hz| target_curve(*hz)).collect()
            };
            let measured_db = if fit_magnitude {
                vec![0.0; frequencies.len()]
            } else {
                chosen_db
            };
            let parts = channel_design(
                ChannelCurves {
                    frequencies: &frequencies,
                    measured_db: &measured_db,
                    target_db: &target_db,
                },
                ChannelSpec {
                    sample_rate,
                    caps: &caps_input.to_filter_caps(),
                    channel: chosen_channel,
                    gain_trim_db: 0.0,
                    amount: caps_input.amount,
                },
            )?;
            let fit_max_error_db =
                fit_magnitude.then(|| max_fit_error(&parts.design.target, &parts.design.corrected));
            return Ok(RoomDesignResult {
                channel_delay_ms: Default::default(),
                design_id: next_id("design"),
                analysis_id,
                sample_rate,
                bands: parts.design.bands.clone(),
                preamp_db: parts.preamp_db,
                measured: parts.design.measured.clone(),
                target: parts.design.target.clone(),
                corrected: parts.design.corrected.clone(),
                correction: parts.design.correction.clone(),
                deviation_before: parts.design.deviation_before,
                deviation_after: parts.design.deviation_after,
                caps: resolved_caps,
                target_params: target,
                channels: None,
                room_target,
                correct_level,
                fit_max_error_db,
            });
        }
        let frequencies: Vec<f64> = left.magnitude.iter().map(|point| point.hz).collect();
        if right.magnitude.len() != frequencies.len() {
            return Err(RoomCommandError::new(
                "room.design.channel",
                "left and right magnitudes do not share a frequency grid",
            ));
        }
        let target_db: Vec<f64> = frequencies.iter().map(|hz| target_curve(*hz)).collect();
        let mut channel_caps = caps_input.to_filter_caps();
        let per_channel_bands =
            (channel_caps.max_bands.min(nf_room::MAX_ROOM_FILTER_BANDS) / 2).max(1);
        channel_caps.max_bands = if correct_level {
            per_channel_bands.saturating_sub(1).max(1)
        } else {
            per_channel_bands
        };
        let level_match = channels.level_match_db;
        let (trim_left, trim_right) = if correct_level {
            // The room schema caps a band at -12 dB; a larger mismatch is
            // reported in full but only this much can be trimmed safely.
            let limit = -f64::from(nf_room::MAX_ROOM_CUT_DB);
            match level_match {
                Some(value) if value > 0.0 => ((-value).max(limit), 0.0),
                Some(value) if value < 0.0 => (0.0, value.max(limit)),
                _ => (0.0, 0.0),
            }
        } else {
            (0.0, 0.0)
        };
        let left_file_db: Vec<f64> = left.magnitude.iter().map(|point| point.db).collect();
        let right_file_db: Vec<f64> = right.magnitude.iter().map(|point| point.db).collect();
        let left_db = if fit_magnitude {
            vec![0.0; frequencies.len()]
        } else {
            left_file_db.clone()
        };
        let right_db = if fit_magnitude {
            vec![0.0; frequencies.len()]
        } else {
            right_file_db.clone()
        };
        let left_target = if fit_magnitude {
            left_file_db
        } else {
            target_db.clone()
        };
        let right_target = if fit_magnitude {
            right_file_db
        } else {
            target_db
        };
        let left_parts = channel_design(
            ChannelCurves {
                frequencies: &frequencies,
                measured_db: &left_db,
                target_db: &left_target,
            },
            ChannelSpec {
                sample_rate,
                caps: &channel_caps,
                channel: "left",
                gain_trim_db: trim_left,
                amount: caps_input.amount,
            },
        )?;
        let right_parts = channel_design(
            ChannelCurves {
                frequencies: &frequencies,
                measured_db: &right_db,
                target_db: &right_target,
            },
            ChannelSpec {
                sample_rate,
                caps: &channel_caps,
                channel: "right",
                gain_trim_db: trim_right,
                amount: caps_input.amount,
            },
        )?;
        let preamp_db = left_parts.preamp_db.min(right_parts.preamp_db).min(0.0);
        let mut left_design = left_parts.design;
        left_design.level_db = left.level_db;
        left_design.direct_delay_ms = left.direct_delay_ms;
        let mut right_design = right_parts.design;
        right_design.level_db = right.level_db;
        right_design.direct_delay_ms = right.direct_delay_ms;
        let mut bands = left_design.bands.clone();
        bands.extend(right_design.bands.iter().cloned());
        let measured_left: Vec<f64> = left_design.measured.iter().map(|point| point.db).collect();
        let measured_right: Vec<f64> = right_design.measured.iter().map(|point| point.db).collect();
        let corrected_left: Vec<f64> = left_design.corrected.iter().map(|point| point.db).collect();
        let corrected_right: Vec<f64> = right_design
            .corrected
            .iter()
            .map(|point| point.db)
            .collect();
        let correction_left: Vec<f64> = left_design
            .correction
            .iter()
            .map(|point| point.db)
            .collect();
        let correction_right: Vec<f64> = right_design
            .correction
            .iter()
            .map(|point| point.db)
            .collect();
        let measured: Vec<f64> = measured_left
            .iter()
            .zip(measured_right.iter())
            .map(|(left, right)| (left + right) / 2.0)
            .collect();
        let corrected: Vec<f64> = corrected_left
            .iter()
            .zip(corrected_right.iter())
            .map(|(left, right)| (left + right) / 2.0)
            .collect();
        let correction: Vec<f64> = correction_left
            .iter()
            .zip(correction_right.iter())
            .map(|(left, right)| (left + right) / 2.0)
            .collect();
        let target_left: Vec<f64> = left_design.target.iter().map(|point| point.db).collect();
        let target_right: Vec<f64> = right_design.target.iter().map(|point| point.db).collect();
        let average_target: Vec<f64> = target_left
            .iter()
            .zip(target_right.iter())
            .map(|(left, right)| (left + right) / 2.0)
            .collect();
        let before =
            deviation_metrics(&frequencies, &measured, &average_target).map_err(design_error)?;
        let after =
            deviation_metrics(&frequencies, &corrected, &average_target).map_err(design_error)?;
        let fit_max_error_db = fit_magnitude.then(|| {
            max_fit_error(&left_design.target, &left_design.corrected)
                .max(max_fit_error(&right_design.target, &right_design.corrected))
        });
        let target_points: Vec<RoomPoint> = frequencies
            .iter()
            .zip(average_target.iter())
            .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
            .collect();
        let delay = channels
            .delay_match_ms
            .filter(|v| v.is_finite() && v.abs() <= 20.0)
            .unwrap_or(0.0);
        let align = align_arrival.unwrap_or(delay.abs() > 0.1 && delay.abs() < 20.0);
        let channel_delay_ms = if align {
            nf_profile::ChannelDelayMs {
                left: (-delay).max(0.0) as f32,
                right: delay.max(0.0) as f32,
            }
        } else {
            Default::default()
        };
        return Ok(RoomDesignResult {
            channel_delay_ms,
            design_id: next_id("design"),
            analysis_id,
            sample_rate,
            bands,
            preamp_db,
            measured: frequencies
                .iter()
                .zip(measured.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            target: target_points,
            corrected: frequencies
                .iter()
                .zip(corrected.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            correction: frequencies
                .iter()
                .zip(correction.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            deviation_before: deviation(before),
            deviation_after: deviation(after),
            caps: resolved_caps,
            target_params: target,
            channels: Some(RoomChannelDesigns {
                left: left_design,
                right: right_design,
                level_match_db: channels.level_match_db,
                delay_match_ms: channels.delay_match_ms,
            }),
            room_target,
            correct_level,
            fit_max_error_db,
        });
    }

    let frequencies: Vec<f64> = points.iter().map(|point| point.hz).collect();
    let file_db: Vec<f64> = points.iter().map(|point| point.db).collect();
    let target_db: Vec<f64> = if fit_magnitude {
        file_db.clone()
    } else {
        frequencies.iter().map(|hz| target_curve(*hz)).collect()
    };
    let measured: Vec<f64> = if fit_magnitude {
        vec![0.0; frequencies.len()]
    } else {
        file_db
    };
    let channel = selection.unwrap_or("both");
    let parts = channel_design(
        ChannelCurves {
            frequencies: &frequencies,
            measured_db: &measured,
            target_db: &target_db,
        },
        ChannelSpec {
            sample_rate,
            caps: &caps_input.to_filter_caps(),
            channel,
            gain_trim_db: 0.0,
            amount: caps_input.amount,
        },
    )?;
    let fit_max_error_db =
        fit_magnitude.then(|| max_fit_error(&parts.design.target, &parts.design.corrected));
    Ok(RoomDesignResult {
        channel_delay_ms: Default::default(),
        design_id: next_id("design"),
        analysis_id,
        sample_rate,
        bands: parts.design.bands.clone(),
        preamp_db: parts.preamp_db,
        measured: parts.design.measured.clone(),
        target: parts.design.target.clone(),
        corrected: parts.design.corrected.clone(),
        correction: parts.design.correction.clone(),
        deviation_before: parts.design.deviation_before,
        deviation_after: parts.design.deviation_after,
        caps: resolved_caps,
        target_params: target,
        channels: None,
        room_target,
        correct_level,
        fit_max_error_db,
    })
}

struct ChannelDesignParts {
    design: RoomChannelDesign,
    preamp_db: f64,
}

/// One channel's measured and target curves on a shared frequency grid.
struct ChannelCurves<'a> {
    frequencies: &'a [f64],
    measured_db: &'a [f64],
    target_db: &'a [f64],
}

/// How one channel's correction is designed.
struct ChannelSpec<'a> {
    sample_rate: u32,
    caps: &'a FilterCaps,
    channel: &'a str,
    gain_trim_db: f64,
    amount: f64,
}

fn channel_design(
    curves: ChannelCurves<'_>,
    spec: ChannelSpec<'_>,
) -> Result<ChannelDesignParts, RoomCommandError> {
    let ChannelCurves {
        frequencies,
        measured_db,
        target_db,
    } = curves;
    let ChannelSpec {
        sample_rate,
        caps,
        channel,
        gain_trim_db,
        amount,
    } = spec;
    let before = deviation_metrics(frequencies, measured_db, target_db).map_err(design_error)?;
    // A partial correction designs toward a point between measured and target;
    // curves and deviation are still reported against the real target.
    let design_target_db: Vec<f64> = measured_db
        .iter()
        .zip(target_db.iter())
        .map(|(measured, target)| measured + amount * (target - measured))
        .collect();
    let design = design_filter(&nf_room::DesignRequest {
        frequencies_hz: frequencies,
        measured_db,
        target_db: &design_target_db,
        sample_rate,
        caps: *caps,
    })
    .map_err(design_error)?;
    let mut bands: Vec<RoomDesignBand> = design
        .bands
        .iter()
        .map(|band| RoomDesignBand {
            hz: band.frequency_hz,
            gain_db: band.gain_db,
            q: band.q,
            kind: "peaking".to_string(),
            channel: channel.to_string(),
        })
        .collect();
    // `design_filter` fits inside the caps' frequency range, so its predicted
    // curves cover a prefix of our grid. Expand them back so every returned
    // curve shares one frequency grid (and the L/R curves can be compared).
    let nyquist = f64::from(sample_rate) * 0.5;
    let usable: Vec<usize> = frequencies
        .iter()
        .enumerate()
        .filter(|(_, hz)| {
            **hz >= caps.min_frequency_hz && **hz <= caps.max_frequency_hz.min(nyquist * 0.95)
        })
        .map(|(index, _)| index)
        .collect();
    let mut correction_db = vec![0.0; frequencies.len()];
    for (position, index) in usable.iter().enumerate() {
        correction_db[*index] = design.correction_db[position] + gain_trim_db;
    }
    let predicted_db: Vec<f64> = measured_db
        .iter()
        .zip(correction_db.iter())
        .map(|(measured, correction)| measured + correction)
        .collect();
    let mut preamp_db = design.preamp_db;
    if gain_trim_db.abs() > 1e-9 {
        // A low shelf at 20 Hz is effectively a broadband gain for the audio
        // band; it gives the gain-only L/R match a real executable band.
        bands.push(RoomDesignBand {
            hz: 20.0,
            gain_db: gain_trim_db,
            q: 0.7,
            kind: "lowShelf".to_string(),
            channel: channel.to_string(),
        });
        preamp_db = (preamp_db + gain_trim_db.min(0.0)).min(0.0);
    }
    let after = deviation_metrics(frequencies, &predicted_db, target_db).map_err(design_error)?;
    Ok(ChannelDesignParts {
        design: RoomChannelDesign {
            channel: channel.to_string(),
            bands,
            measured: frequencies
                .iter()
                .zip(measured_db.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            target: frequencies
                .iter()
                .zip(target_db.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            corrected: frequencies
                .iter()
                .zip(predicted_db.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            correction: frequencies
                .iter()
                .zip(correction_db.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            deviation_before: deviation(before),
            deviation_after: deviation(after),
            gain_trim_db,
            level_db: None,
            direct_delay_ms: None,
        },
        preamp_db,
    })
}

fn mic_error(error: nf_room::MicError) -> RoomCommandError {
    match error {
        nf_room::MicError::Line { line, message } => {
            RoomCommandError::line("room.mic.line", line, message)
        }
        other => RoomCommandError::new("room.mic", other.to_string()),
    }
}

fn mic_summary(text: &str) -> Result<RoomMicSummary, RoomCommandError> {
    let calibration = MicCalibration::parse(text).map_err(mic_error)?;
    let frequencies: Vec<f64> = calibration.points().iter().map(|point| point.hz).collect();
    let correction: Vec<RoomPoint> = frequencies
        .iter()
        .zip(calibration.correction_curve(&frequencies))
        .filter_map(|(hz, db)| db.map(|db| RoomPoint { hz: *hz, db }))
        .collect();
    Ok(RoomMicSummary {
        model: None,
        serial: calibration.serial().map(str::to_string),
        orientation: None,
        sens_factor_db: calibration.sens_factor_db(),
        sensitivity_dbfs_at_94_db: calibration.sensitivity_dbfs_at_94_db(),
        min_hz: calibration.min_hz(),
        max_hz: calibration.max_hz(),
        point_count: calibration.points().len(),
        points: calibration
            .points()
            .iter()
            .map(|point| RoomPoint {
                hz: point.hz,
                db: point.response_db,
            })
            .collect(),
        correction,
        polarity: match calibration.polarity() {
            nf_room::MicPolarity::Response => "response".to_string(),
            nf_room::MicPolarity::Correction => "correction".to_string(),
        },
        sha256: Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    })
}

fn slug(value: &str) -> String {
    let mut output = String::new();
    let mut last_dash = false;
    for character in value.chars().take(40) {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !output.is_empty() {
            output.push('-');
            last_dash = true;
        }
    }
    while output.ends_with('-') {
        output.pop();
    }
    if output.is_empty() {
        "room".to_string()
    } else {
        output
    }
}

fn write_ir_sidecar(
    path: &Path,
    samples: &[f64],
    sample_rate: u32,
) -> Result<(), RoomCommandError> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .map_err(|error| io_error("create IR sidecar", std::io::Error::other(error)))?;
    for sample in samples {
        writer
            .write_sample(*sample as f32)
            .map_err(|error| io_error("write IR sidecar", std::io::Error::other(error)))?;
    }
    writer
        .finalize()
        .map_err(|error| io_error("finalize IR sidecar", std::io::Error::other(error)))
}

fn build_mic_ref(
    room_dir: &Path,
    mic: Option<RoomMicInput>,
) -> Result<(RoomMicRef, bool), RoomCommandError> {
    let mut model = "Uncalibrated microphone".to_string();
    let mut serial = None;
    let mut orientation = None;
    let mut calibration = None;
    if let Some(input) = mic {
        if let Some(value) = input.model.filter(|value| !value.trim().is_empty()) {
            model = value;
        }
        serial = input.serial.filter(|value| !value.trim().is_empty());
        orientation = input.orientation.filter(|value| !value.trim().is_empty());
        if let Some(text) = input
            .calibration_text
            .filter(|value| !value.trim().is_empty())
        {
            let parsed = MicCalibration::parse(&text).map_err(mic_error)?;
            if serial.is_none() {
                serial = parsed.serial().map(str::to_string);
            }
            let mic_dir = room_dir.join("mic");
            fs::create_dir_all(&mic_dir)
                .map_err(|error| io_error("create mic directory", error))?;
            let path = mic_dir.join("calibration.txt");
            fs::write(&path, text.as_bytes())
                .map_err(|error| io_error("write mic calibration", error))?;
            calibration = Some(RoomSidecar {
                path: "mic/calibration.txt".to_string(),
                sha256: sha256_hex(text.as_bytes()),
            });
        }
    }
    let applied = calibration.is_some();
    Ok((
        RoomMicRef {
            model,
            serial,
            orientation,
            calibration,
        },
        applied,
    ))
}

fn build_room_profile(
    id: &str,
    analysis: &RoomAnalysis,
    design: &RoomDesignResult,
    measurements: Vec<RoomMeasurement>,
    positions: Vec<RoomPositionIndex>,
    mic: RoomMicRef,
    created_at: String,
) -> Result<RoomProfile, RoomCommandError> {
    if design.bands.len() > nf_room::MAX_ROOM_FILTER_BANDS {
        return Err(RoomCommandError::new(
            "room.save.invalid",
            format!(
                "design has {} bands; the room schema allows {}",
                design.bands.len(),
                nf_room::MAX_ROOM_FILTER_BANDS
            ),
        ));
    }
    let filter_bands: Vec<RoomFilterBand> = design
        .bands
        .iter()
        .map(|band| RoomFilterBand {
            kind: band.filter_kind(),
            hz: band.hz as f32,
            gain_db: band.gain_db as f32,
            q: band.q as f32,
            channel: band.eq_channel(),
        })
        .collect();
    let target_curve: Vec<RoomTargetPoint> = design
        .target
        .iter()
        .map(|point| RoomTargetPoint {
            hz: point.hz,
            db: point.db,
        })
        .collect();
    let profile = RoomProfile {
        schema_version: ROOM_PROFILE_SCHEMA_VERSION,
        kind: ROOM_PROFILE_KIND.to_string(),
        id: id.to_string(),
        created_at: Some(created_at),
        device: RoomDevice {
            platform: std::env::consts::OS.to_string(),
            uid: format!("offline-room:{id}"),
            sample_rate: analysis.sample_rate,
            channel_map: vec!["L".to_string(), "R".to_string()],
        },
        seat_id: "main".to_string(),
        mic,
        measurements,
        positions,
        target: RoomTarget {
            curve: target_curve,
            max_boost_db: design.caps.max_boost_db as f32,
            max_cut_db: design.caps.max_cut_db as f32,
            smoothing_octaves: 1.0 / 6.0,
        },
        filter: RoomFilter {
            kind: RoomFilterKind::Iir,
            sample_rate: design.sample_rate,
            bands: filter_bands,
            preamp_db: design.preamp_db as f32,
        },
        verification: Some(RoomVerification {
            deviation_rms_db: Some(design.deviation_after.rms_100_300_db as f32),
            measured_at: None,
        }),
    };
    profile
        .validate()
        .map_err(|error| RoomCommandError::new("room.save.invalid", error.to_string()))?;
    Ok(profile)
}

/// Write one WAV sidecar per capture and build the per-channel measurement list
/// plus the position index stored in the room profile.
fn write_capture_measurements(
    ir_dir: &Path,
    captures: &[ResolvedCapture],
    calibration_applied: bool,
) -> Result<(Vec<RoomMeasurement>, Vec<RoomPositionIndex>), RoomCommandError> {
    let mut measurements = Vec::new();
    let mut positions: Vec<RoomPositionIndex> = Vec::new();
    for capture in captures {
        let summary = &capture.summary;
        let stem = format!(
            "{}-{}",
            slug(&summary.point_id),
            match summary.channel {
                CaptureChannel::Left => "L",
                CaptureChannel::Right => "R",
                CaptureChannel::Both => "both",
            }
        );
        let relative = format!("ir/{stem}.wav");
        let path = ir_dir.join(format!("{stem}.wav"));
        write_ir_sidecar(&path, &capture.samples, summary.sample_rate)?;
        let bytes = fs::read(&path).map_err(|error| io_error("read IR sidecar", error))?;
        let sidecar = RoomSidecar {
            path: relative.clone(),
            sha256: sha256_hex(&bytes),
        };
        let direct_delay_samples = summary
            .direct_delay_ms
            .map(|delay| (delay / 1_000.0 * f64::from(summary.sample_rate)).round())
            .unwrap_or(0.0)
            .clamp(0.0, f64::from(u32::MAX)) as u32;
        let mut ids = Vec::new();
        match summary.channel {
            CaptureChannel::Both => {
                for (suffix, channel) in [("L", RoomChannel::Left), ("R", RoomChannel::Right)] {
                    let id = format!("{}-{suffix}", summary.point_id);
                    measurements.push(RoomMeasurement {
                        id: id.clone(),
                        channel,
                        ir: sidecar.clone(),
                        direct_delay_samples,
                        snr_db: summary.snr_db.map(|value| value as f32),
                        calibration_applied,
                    });
                    ids.push(id);
                }
            }
            CaptureChannel::Left | CaptureChannel::Right => {
                let (suffix, channel) = match summary.channel {
                    CaptureChannel::Left => ("L", RoomChannel::Left),
                    CaptureChannel::Right => ("R", RoomChannel::Right),
                    CaptureChannel::Both => unreachable!(),
                };
                let id = format!("{}-{suffix}", summary.point_id);
                measurements.push(RoomMeasurement {
                    id: id.clone(),
                    channel,
                    ir: sidecar.clone(),
                    direct_delay_samples,
                    snr_db: summary.snr_db.map(|value| value as f32),
                    calibration_applied,
                });
                ids.push(id);
            }
        }
        let channel_labels: Vec<String> = ids
            .iter()
            .map(|id| {
                if id.ends_with("-L") {
                    "L".to_string()
                } else {
                    "R".to_string()
                }
            })
            .collect();
        if let Some(position) = positions
            .iter_mut()
            .find(|position| position.id == summary.point_id)
        {
            position.channels.extend(channel_labels);
            position.channels.sort();
            position.channels.dedup();
            position.measurements.extend(ids);
        } else {
            positions.push(RoomPositionIndex {
                id: summary.point_id.clone(),
                label: summary.label.clone(),
                channels: channel_labels,
                measurements: ids,
            });
        }
    }
    Ok((measurements, positions))
}

/// Executable correction bands for the speaker profile, from a design.
fn profile_bands(design: &RoomDesignResult) -> Vec<ParametricBand> {
    design
        .bands
        .iter()
        .map(|band| ParametricBand {
            enabled: true,
            kind: band.filter_kind(),
            frequency_hz: band.hz as f32,
            gain_db: band.gain_db as f32,
            q: band.q as f32,
            channel: band.eq_channel(),
        })
        .collect()
}

fn build_profile_document(
    id: &str,
    name: &str,
    analysis: &RoomAnalysis,
    design: &RoomDesignResult,
    room_sha256: &str,
    created_at: String,
) -> Profile {
    // The room profile remains the source of truth. Its executable bands live
    // on the dedicated Correction stage (`correction.bands`), never in the
    // user's tone EQ, so room correction and the user's tone EQ cannot mix.
    let correction_bands = profile_bands(design);
    let licence = if analysis.kind == "simulated" {
        "synthetic image-source simulation; no third-party data"
    } else {
        "user-supplied measurement; source terms apply"
    };
    Profile {
        schema_version: SCHEMA_VERSION,
        kind: PROFILE_KIND.to_string(),
        id: id.to_string(),
        name: name.to_string(),
        output: OutputBinding::portable(analysis.sample_rate),
        correction: Correction::Room(ProfileRoomRef {
            channel_delay_ms: design.channel_delay_ms,
            profile_id: id.to_string(),
            // App-data-relative. ProfileStore's RoomRef validation accepts a
            // relative path without `..`; profiles themselves live in a sibling
            // `profiles/` directory, so a profile-directory-relative path would
            // have to escape and would be rejected.
            path: format!("room/{id}/profile.json"),
            sha256: room_sha256.to_string(),
            bands: correction_bands,
            preamp_db: design.preamp_db as f32,
            target: design.room_target.clone(),
            saved_targets: Vec::new(),
        }),
        tone: Tone {
            target: TargetRef {
                preset: TargetPreset::Preference,
                params: Some(design.target_params),
                shape: Some(ROOM_TARGET_SHAPE),
            },
            user_eq: nf_eq::GlobalEq::default(),
        },
        safety: Safety {
            headroom_db: (-design.preamp_db).max(0.0) as f32,
            auto_gain: true,
            limiter_ceiling_dbfs: -0.3,
        },
        latency_mode: LatencyMode::ZeroLatency,
        provenance: vec![ProvenanceEntry {
            source: format!("room/{id}/profile.json"),
            licence: licence.to_string(),
            retrieved_at: created_at,
            sha256: room_sha256.to_string(),
        }],
        extra: Default::default(),
    }
}

/// Beside each saved room profile: what the designer needs to re-design
/// toward another room target without measuring again.
const DESIGN_INPUT_FILE: &str = "design-input.json";

/// Designer input saved with a room profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredDesignInput {
    analysis: RoomAnalysis,
    caps: RoomCaps,
    correct_level: bool,
    align_arrival: bool,
}

fn write_design_input(
    room_dir: &Path,
    analysis: &RoomAnalysis,
    design: &RoomDesignResult,
) -> Result<(), RoomCommandError> {
    let stored = StoredDesignInput {
        analysis: analysis.clone(),
        caps: design.caps,
        correct_level: design.correct_level,
        // A non-zero delay means arrival alignment was on for this design.
        align_arrival: design.channel_delay_ms.left > 0.0 || design.channel_delay_ms.right > 0.0,
    };
    let json = serde_json::to_vec_pretty(&stored)
        .map_err(|error| RoomCommandError::internal(format!("design input: {error}")))?;
    fs::write(room_dir.join(DESIGN_INPUT_FILE), json)
        .map_err(|error| io_error("write design input", error))
}

fn room_ref_of(profile: &Profile) -> Result<&ProfileRoomRef, RoomCommandError> {
    match &profile.correction {
        Correction::Room(room) => Ok(room),
        _ => Err(RoomCommandError::new(
            "room.redesign.not_room",
            format!("profile `{}` has no room correction", profile.id),
        )),
    }
}

fn load_design_input(
    app_data: &Path,
    room: &ProfileRoomRef,
) -> Result<StoredDesignInput, RoomCommandError> {
    let folder = Path::new(&room.path)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let text = match fs::read_to_string(app_data.join(folder).join(DESIGN_INPUT_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(RoomCommandError::new(
                "room.redesign.no_input",
                "this room was saved before target switching; measure it again to switch targets",
            ))
        }
        Err(error) => return Err(io_error("read design input", error)),
    };
    serde_json::from_str(&text)
        .map_err(|error| RoomCommandError::new("room.redesign.input", error.to_string()))
}

/// Design toward `room_target` from the profile's stored design input.
fn redesign_blocking(
    app_data: &Path,
    profile: &Profile,
    room_target: RoomTargetSpec,
) -> Result<(StoredDesignInput, RoomDesignResult), RoomCommandError> {
    let stored = load_design_input(app_data, room_ref_of(profile)?)?;
    let design = design_from_input(
        DesignInput {
            analysis_id: stored.analysis.analysis_id.clone(),
            sample_rate: stored.analysis.sample_rate,
            points: stored.analysis.magnitude.clone(),
            analysis: Some(stored.analysis.clone()),
        },
        profile.tone.target.params.unwrap_or_default(),
        Some(stored.caps.into()),
        stored.correct_level,
        Some(stored.align_arrival),
        Some(room_target),
    )?;
    Ok((stored, design))
}

/// Re-design toward `room_target`, then rewrite the room profile and save the
/// speaker profile. Everything the user set on the profile is kept.
fn apply_target_blocking(
    app_data: &Path,
    store: &ProfileStore,
    profile_id: &str,
    room_target: RoomTargetSpec,
) -> Result<Profile, RoomCommandError> {
    let mut profile = store
        .get(profile_id)
        .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))?;
    let (stored, design) = redesign_blocking(app_data, &profile, room_target)?;
    let room_path = room_ref_of(&profile)?.path.clone();
    let room_profile_path = app_data.join(&room_path);
    let existing = RoomProfile::load(&room_profile_path)
        .map_err(|error| RoomCommandError::new("room.redesign.room_profile", error.to_string()))?;
    let created_at = existing
        .created_at
        .clone()
        .unwrap_or_else(|| utc_timestamp(unix_seconds()));
    let rebuilt = build_room_profile(
        &existing.id,
        &stored.analysis,
        &design,
        existing.measurements,
        existing.positions,
        existing.mic,
        created_at,
    )?;
    let room_json = rebuilt
        .to_json_pretty()
        .map_err(|error| RoomCommandError::new("room.save.invalid", error.to_string()))?;
    let room_sha256 = sha256_hex(room_json.as_bytes());
    if let Correction::Room(room) = &mut profile.correction {
        room.bands = profile_bands(&design);
        room.preamp_db = design.preamp_db as f32;
        room.channel_delay_ms = design.channel_delay_ms;
        room.target = design.room_target;
        room.sha256 = room_sha256.clone();
    }
    profile.safety.headroom_db = (-design.preamp_db).max(0.0) as f32;
    for entry in &mut profile.provenance {
        if entry.source == room_path {
            entry.sha256 = room_sha256.clone();
        }
    }
    // Validate before writing so a rejected profile leaves both files as they were.
    profile
        .validate()
        .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))?;
    fs::write(&room_profile_path, room_json.as_bytes())
        .map_err(|error| io_error("write room profile", error))?;
    store
        .save(&profile)
        .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))
}

struct SaveRequest {
    name: String,
    analysis: RoomAnalysis,
    design: RoomDesignResult,
    mic: Option<RoomMicInput>,
    /// IRs resolved from the capture store for a measured survey; empty for a
    /// WAV import or simulation, which falls back to the cached seat IR.
    captures: Vec<ResolvedCapture>,
    /// A refine replaces this existing room profile in place instead of
    /// creating one, so its name, bindings and saved targets stay.
    profile_id: Option<String>,
    /// Make the stored profile active and apply its correction to the live stage.
    activate: bool,
    /// Allow saving magnitude-only imports without an IR sidecar.
    allow_missing_ir: bool,
}

/// The stored room profile a refine replaces, or an error for an unknown id.
fn replaced_room_profile(store: &ProfileStore, id: &str) -> Result<Profile, RoomCommandError> {
    let unknown = || {
        RoomCommandError::new(
            "room.save.unknown_profile",
            format!("no room profile with id {id}"),
        )
    };
    let profile = store.get(id).map_err(|error| match error {
        crate::profile_store::StoreError::NotFound(_)
        | crate::profile_store::StoreError::InvalidId(_) => unknown(),
        other => RoomCommandError::new("room.save.profile", other.to_string()),
    })?;
    match profile.correction {
        Correction::Room(_) => Ok(profile),
        _ => Err(unknown()),
    }
}

fn save_room_profile_blocking(
    app_data: PathBuf,
    store: ProfileStore,
    request: SaveRequest,
) -> Result<RoomSaveResult, RoomCommandError> {
    let replaced = request
        .profile_id
        .as_deref()
        .map(|id| replaced_room_profile(&store, id))
        .transpose()?;
    let name = match &replaced {
        Some(profile) => profile.name.clone(),
        None => request.name.trim().to_string(),
    };
    if name.is_empty() {
        return Err(RoomCommandError::new(
            "room.save.invalid",
            "profile name must not be empty",
        ));
    }
    if request.analysis.captures.len() != request.captures.len() {
        return Err(RoomCommandError::new(
            "room.save.no_ir",
            "the survey captures are no longer in the desktop store; run the analysis again",
        ));
    }
    let cached = {
        let guard = lock_cache()?;
        guard.get(&request.analysis.analysis_id).cloned()
    };
    if request.captures.is_empty() && cached.is_none() && !request.allow_missing_ir {
        return Err(RoomCommandError::new(
            "room.save.no_ir",
            "this analysis has no impulse response in the session cache; import a WAV or simulate again",
        ));
    }
    let id = match &replaced {
        Some(profile) => profile.id.clone(),
        None => format!("room-{}", slug(&name)),
    };
    let created_at = utc_timestamp(unix_seconds());
    let room_dir = app_data.join("room").join(&id);
    let ir_dir = room_dir.join("ir");
    fs::create_dir_all(&ir_dir).map_err(|error| io_error("create room directory", error))?;
    let (mic_ref, calibration_applied) = build_mic_ref(&room_dir, request.mic)?;
    let (measurements, positions) = if request.captures.is_empty() {
        match cached {
            Some(cached)
                if request.analysis.ir_available
                    && !cached.samples.is_empty()
                    && cached.summary.kind != "rew" =>
            {
                let direct_delay_samples = request
                    .analysis
                    .direct_delay_samples
                    .unwrap_or(0.0)
                    .round()
                    .clamp(0.0, f64::from(u32::MAX))
                    as u32;
                if let Some(right_samples) = cached.right_samples.as_ref() {
                    let left_path = ir_dir.join("impulse-L.wav");
                    let right_path = ir_dir.join("impulse-R.wav");
                    write_ir_sidecar(&left_path, &cached.samples, cached.sample_rate)?;
                    write_ir_sidecar(&right_path, right_samples, cached.sample_rate)?;
                    let left_bytes =
                        fs::read(&left_path).map_err(|error| io_error("read IR sidecar", error))?;
                    let right_bytes = fs::read(&right_path)
                        .map_err(|error| io_error("read IR sidecar", error))?;
                    let left_sidecar = RoomSidecar {
                        path: "ir/impulse-L.wav".to_string(),
                        sha256: sha256_hex(&left_bytes),
                    };
                    let right_sidecar = RoomSidecar {
                        path: "ir/impulse-R.wav".to_string(),
                        sha256: sha256_hex(&right_bytes),
                    };
                    let snr_db = request.analysis.snr_db.map(|value| value as f32);
                    let measurements = vec![
                        RoomMeasurement {
                            id: "p0-L".to_string(),
                            channel: RoomChannel::Left,
                            ir: left_sidecar,
                            direct_delay_samples,
                            snr_db,
                            calibration_applied,
                        },
                        RoomMeasurement {
                            id: "p0-R".to_string(),
                            channel: RoomChannel::Right,
                            ir: right_sidecar,
                            direct_delay_samples,
                            snr_db,
                            calibration_applied,
                        },
                    ];
                    let positions = vec![RoomPositionIndex {
                        id: "p0".to_string(),
                        label: "Seat".to_string(),
                        channels: vec!["L".to_string(), "R".to_string()],
                        measurements: vec!["p0-L".to_string(), "p0-R".to_string()],
                    }];
                    (measurements, positions)
                } else {
                    let ir_path = ir_dir.join("impulse.wav");
                    write_ir_sidecar(&ir_path, &cached.samples, cached.sample_rate)?;
                    let ir_bytes =
                        fs::read(&ir_path).map_err(|error| io_error("read IR sidecar", error))?;
                    let ir_sidecar = RoomSidecar {
                        path: "ir/impulse.wav".to_string(),
                        sha256: sha256_hex(&ir_bytes),
                    };
                    let measurement = RoomMeasurement {
                        id: "p0-L".to_string(),
                        channel: RoomChannel::Left,
                        ir: ir_sidecar,
                        direct_delay_samples,
                        snr_db: request.analysis.snr_db.map(|value| value as f32),
                        calibration_applied,
                    };
                    (
                        vec![measurement],
                        vec![RoomPositionIndex {
                            id: "p0".to_string(),
                            label: "Seat".to_string(),
                            channels: vec!["L".to_string()],
                            measurements: vec!["p0-L".to_string()],
                        }],
                    )
                }
            }
            _ if request.allow_missing_ir => (Vec::new(), Vec::new()),
            _ => {
                return Err(RoomCommandError::new(
                    "room.save.no_ir",
                    if request.analysis.ir_available {
                        "this analysis has no impulse response in the session cache; import a WAV or simulate again"
                    } else {
                        "REW text is magnitude-only; import a mono WAV impulse response to save a room profile"
                    },
                ));
            }
        }
    } else {
        write_capture_measurements(&ir_dir, &request.captures, calibration_applied)?
    };
    let room_profile = build_room_profile(
        &id,
        &request.analysis,
        &request.design,
        measurements,
        positions,
        mic_ref,
        created_at.clone(),
    )?;
    let room_json = room_profile
        .to_json_pretty()
        .map_err(|error| RoomCommandError::new("room.save.invalid", error.to_string()))?;
    let room_json_bytes = room_json.as_bytes();
    let room_sha256 = sha256_hex(room_json_bytes);
    let room_profile_path = room_dir.join("profile.json");
    fs::write(&room_profile_path, room_json_bytes)
        .map_err(|error| io_error("write room profile", error))?;
    write_design_input(&room_dir, &request.analysis, &request.design)?;
    let mut profile = build_profile_document(
        &id,
        &name,
        &request.analysis,
        &request.design,
        &room_sha256,
        created_at,
    );
    if let Some(previous) = replaced {
        // Only the measurement changes: keep what the person set on the profile.
        profile.output = OutputBinding {
            sample_rate: profile.output.sample_rate,
            ..previous.output
        };
        profile.tone.user_eq = previous.tone.user_eq;
        profile.extra = previous.extra;
        if let (Correction::Room(room), Correction::Room(old)) =
            (&mut profile.correction, previous.correction)
        {
            room.saved_targets = old.saved_targets;
        }
    }
    let saved = store.save(&profile).map_err(|error| match error {
        crate::profile_store::StoreError::InvalidId(_) => {
            RoomCommandError::new("room.save.invalid", "generated profile id is invalid")
        }
        other => RoomCommandError::new("room.save.profile", other.to_string()),
    })?;
    if request.activate {
        store
            .activate(&saved.id)
            .map_err(|error| RoomCommandError::new("room.save.profile", error.to_string()))?;
    }
    let ir_paths: Vec<String> = room_profile
        .measurements
        .iter()
        .map(|measurement| format!("room/{id}/{}", measurement.ir.path))
        .collect();
    let ir_path = ir_paths
        .first()
        .cloned()
        .unwrap_or_else(|| format!("room/{id}/ir/impulse.wav"));
    Ok(RoomSaveResult {
        profile: saved,
        room_profile,
        room_profile_path: format!("room/{id}/profile.json"),
        ir_path,
        ir_paths,
        sha256: room_sha256,
        activated: request.activate,
    })
}

/* ------------------------------------------------------------------ */
/* Tauri commands                                                      */
/* ------------------------------------------------------------------ */

/// Import a WAV impulse response or a REW text export and analyse it.
///
/// Exactly one of `path` and `bytes` must be supplied. `bytes` is base64;
/// `name` is the original file name shown as the source.
#[tauri::command]
pub async fn room_import_ir(
    path: Option<String>,
    bytes: Option<String>,
    kind: String,
    name: Option<String>,
) -> Result<RoomAnalysis, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || import_ir_blocking(path, bytes, kind, name))
        .await
        .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Analyse a deterministic synthetic shoebox room.
#[tauri::command]
pub async fn room_simulate(preset: String) -> Result<RoomAnalysis, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || simulate_analysis(&preset))
        .await
        .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// `room_phone_transfer` input: take pairs recorded in one survey.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneTransferRequest {
    pub survey_id: String,
    /// Reference (wired) mic recordings, in take order.
    pub reference_handles: Vec<String>,
    /// Phone recordings at the same spots, in the same order.
    pub phone_handles: Vec<String>,
    /// Calibration file of the reference mic; absent treats it as flat.
    #[serde(default)]
    pub reference_mic_text: Option<String>,
    /// Name written into the file, such as the phone's model.
    pub phone_name: String,
}

/// The phone's calibration file and how consistent the takes were.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneTransferResult {
    /// Mic calibration file text for this phone.
    pub file_text: String,
    /// Phone response, 0 dB at 1 kHz.
    pub points: Vec<RoomPoint>,
    pub spread_db: f64,
    pub repeat_db: f64,
    pub takes: usize,
}

/// Compute a phone mic calibration from stored take pairs.
fn phone_transfer_blocking(
    store: &CaptureStore,
    request: &PhoneTransferRequest,
) -> Result<PhoneTransferResult, RoomCommandError> {
    if request.reference_handles.len() != request.phone_handles.len() {
        return Err(RoomCommandError::new(
            "room.phone_transfer.pairs",
            "every reference recording needs a phone recording",
        ));
    }
    let phone_name = request.phone_name.trim();
    // The name becomes a header line of the mic file, so one line only.
    if phone_name.is_empty()
        || phone_name.chars().count() > 80
        || phone_name.chars().any(char::is_control)
    {
        return Err(RoomCommandError::new(
            "room.phone_transfer.name",
            "name the phone in 1 to 80 characters",
        ));
    }
    let reference_mic = request
        .reference_mic_text
        .as_deref()
        .map(MicCalibration::parse)
        .transpose()
        .map_err(mic_error)?;
    let references = store
        .resolve(&request.survey_id, &request.reference_handles)
        .map_err(capture_error)?;
    let phones = store
        .resolve(&request.survey_id, &request.phone_handles)
        .map_err(capture_error)?;
    let rate = |captures: &[ResolvedCapture]| -> Result<u32, RoomCommandError> {
        let first = captures
            .first()
            .map(|capture| capture.summary.sample_rate)
            .unwrap_or(0);
        if captures
            .iter()
            .any(|capture| capture.summary.sample_rate != first)
        {
            return Err(RoomCommandError::new(
                "room.phone_transfer.sample_rate",
                "recordings of one mic must share a sample rate",
            ));
        }
        Ok(first)
    };
    let reference_rate = rate(&references)?;
    let phone_rate = rate(&phones)?;
    let takes: Vec<nf_room::phone_transfer::TransferTake<'_>> = references
        .iter()
        .zip(&phones)
        .map(|(reference, phone)| nf_room::phone_transfer::TransferTake {
            reference_ir: &reference.samples,
            phone_ir: &phone.samples,
        })
        .collect();
    let transfer = nf_room::phone_transfer::phone_transfer(
        &takes,
        reference_rate,
        phone_rate,
        reference_mic.as_ref(),
    )
    .map_err(|error| RoomCommandError::new("room.phone_transfer", error.to_string()))?;
    Ok(PhoneTransferResult {
        file_text: nf_room::phone_transfer::phone_mic_file_text(phone_name, &transfer),
        points: transfer
            .points
            .iter()
            .map(|&(hz, db)| RoomPoint { hz, db })
            .collect(),
        spread_db: transfer.spread_db,
        repeat_db: transfer.repeat_db,
        takes: transfer.takes,
    })
}

/// Calibrate a phone mic against a calibrated reference mic from take pairs
/// recorded at the same spots. The file is for this one phone; nothing is
/// shared or looked up.
#[tauri::command]
pub async fn room_phone_transfer(
    app: AppHandle,
    request: PhoneTransferRequest,
) -> Result<PhoneTransferResult, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        phone_transfer_blocking(&state.captures, &request)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Analyse the impulse responses captured at each listening position.
///
/// The UI passes opaque handles from the desktop capture store; no IR crosses
/// IPC. Live measurement positions are averaged with the same `nf-room` path a
/// WAV import uses, and the returned analysis is cached so design, save and
/// verify can reference it by id.
#[tauri::command]
pub async fn room_analyze_captures(
    app: AppHandle,
    survey_id: String,
    handles: Vec<String>,
) -> Result<RoomAnalysis, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        analyze_captures_blocking(&state.captures, &survey_id, &handles)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Release every IR a cancelled or completed survey left in the capture store.
#[tauri::command]
pub fn room_release_survey(app: AppHandle, survey_id: String) -> Result<usize, RoomCommandError> {
    app.state::<AppState>()
        .captures
        .delete_survey(&survey_id)
        .map_err(|e| RoomCommandError::new("io", e.to_string()))
}

/// Arguments of `room_design`, sent by the UI as one `request` object.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignCommand {
    pub analysis_id: Option<String>,
    pub magnitude: Option<Vec<RoomPoint>>,
    pub target: TargetParams,
    pub caps: Option<RoomCapsInput>,
    pub correct_level: Option<bool>,
    pub align_arrival: Option<bool>,
    pub room_target: Option<RoomTargetSpec>,
    pub fit_magnitude: Option<bool>,
    pub channel_selection: Option<String>,
}

/// Design a peaking-IIR correction from a cached analysis or explicit points.
/// `room_target` picks a room target card; without it the legacy `target` curve is used.
#[tauri::command]
pub async fn room_design(request: RoomDesignCommand) -> Result<RoomDesignResult, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        design_blocking_with(
            request.analysis_id,
            request.magnitude,
            DesignOptions {
                target: request.target,
                caps: request.caps,
                correct_level: request.correct_level.unwrap_or(false),
                align_arrival: request.align_arrival,
                room_target: request.room_target,
                fit_magnitude: request.fit_magnitude.unwrap_or(false),
                channel_selection: request.channel_selection,
            },
        )
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Arguments of `room_save_profile`, sent by the UI as one `request` object.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSaveCommand {
    pub name: String,
    pub analysis: RoomAnalysis,
    pub design: RoomDesignResult,
    pub mic: Option<RoomMicInput>,
    pub profile_id: Option<String>,
    pub activate: Option<bool>,
    pub allow_missing_ir: Option<bool>,
}

/// Persist a room profile + IR sidecar and create/activate the matching
/// `nf-profile` document.
#[tauri::command]
pub async fn room_save_profile(
    request: RoomSaveCommand,
    app: AppHandle,
    store: State<'_, ProfileStore>,
    state: State<'_, AppState>,
) -> Result<RoomSaveResult, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    let handles: Vec<String> = request
        .analysis
        .captures
        .iter()
        .map(|capture| capture.handle.clone())
        .collect();
    let captures = if handles.is_empty() {
        Vec::new()
    } else {
        state
            .captures
            .resolve(&request.analysis.survey_id, &handles)
            .map_err(capture_error)?
    };
    let saved = tauri::async_runtime::spawn_blocking(move || {
        save_room_profile_blocking(
            app_data,
            store,
            SaveRequest {
                name: request.name,
                analysis: request.analysis,
                design: request.design,
                mic: request.mic,
                captures,
                profile_id: request.profile_id,
                activate: request.activate.unwrap_or(true),
                allow_missing_ir: request.allow_missing_ir.unwrap_or(false),
            },
        )
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))??;
    // The captures stay in the store so the survey can be refined later. The
    // UI releases them with `room_release_survey` when the survey is
    // discarded, a newer refine replaces it, or the profile is deleted.
    // Apply the new profile's dedicated correction bands immediately only when
    // this save made it active.
    if saved.activated {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| RoomCommandError::internal("correction state lock poisoned"))?;
        control
            .apply_profile(&saved.profile)
            .map_err(|message| RoomCommandError::new("room.save.correction", message))?;
    }
    crate::tray::refresh(&app);
    Ok(saved)
}

/// Re-design a saved room profile toward another room target from its stored
/// measurements. Nothing is written; the UI shows the result to compare.
#[tauri::command]
pub async fn room_redesign(
    profile_id: String,
    room_target: RoomTargetSpec,
    app: AppHandle,
    store: State<'_, ProfileStore>,
) -> Result<RoomDesignResult, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profile = store
            .get(&profile_id)
            .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))?;
        redesign_blocking(&app_data, &profile, room_target).map(|(_, design)| design)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Re-design toward `room_target`, save the new filters into the room and
/// speaker profiles, and apply them now when this profile is active.
#[tauri::command]
pub async fn room_apply_target(
    profile_id: String,
    room_target: RoomTargetSpec,
    app: AppHandle,
    store: State<'_, ProfileStore>,
    state: State<'_, AppState>,
) -> Result<Profile, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    let worker_store = store.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        apply_target_blocking(&app_data, &worker_store, &profile_id, room_target)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))??;
    let active = store
        .active_id()
        .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))?;
    if active.as_deref() == Some(saved.id.as_str()) {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| RoomCommandError::internal("correction state lock poisoned"))?;
        control
            .apply_profile(&saved)
            .map_err(|message| RoomCommandError::new("room.redesign.correction", message))?;
    }
    // The menu bar ticks the saved target the correction now uses.
    crate::tray::refresh(&app);
    Ok(saved)
}

/// Parse a microphone calibration file with the canonical `nf-room` rules.
#[tauri::command]
pub fn room_mic_import(text: String) -> Result<RoomMicSummary, RoomCommandError> {
    mic_summary(&text)
}

/// Every room target card, add-on and overlay, in display order.
#[tauri::command]
pub fn room_target_catalog() -> Vec<nf_target::room::CurveInfo> {
    nf_target::room::catalog().to_vec()
}

/// The room target response in dB on 96 log-spaced points from 20 Hz to
/// 20 kHz, normalized to 0 dB at 1 kHz.
#[tauri::command]
pub fn room_target_curve(room_target: RoomTargetSpec) -> Result<Vec<RoomPoint>, RoomCommandError> {
    room_target
        .validate()
        .map_err(|error| RoomCommandError::new("room.target.invalid", error.to_string()))?;
    Ok((0..96)
        .map(|index| {
            let hz = 20.0 * 1_000f64.powf(index as f64 / 95.0);
            RoomPoint {
                hz,
                db: room_target.response_db(hz),
            }
        })
        .collect())
}

/// Parse a REW house curve or CSV file into a custom room target curve.
#[tauri::command]
pub fn room_target_parse_curve(text: String) -> Result<CustomCurve, RoomCommandError> {
    parse_curve_text(&text).map_err(|error| match error {
        CurveFileError::Line { line, .. } => {
            RoomCommandError::line("room.target.curve", line, error.to_string())
        }
        error => RoomCommandError::new("room.target.curve", error.to_string()),
    })
}

/// A custom room target curve as REW house-curve text.
#[tauri::command]
pub fn room_target_export_curve(curve: CustomCurve) -> Result<String, RoomCommandError> {
    curve
        .validate()
        .map_err(|error| RoomCommandError::new("room.target.curve", error.to_string()))?;
    Ok(curve.to_rew_text())
}

/// Room targets never carry the headphone ear-gain bell.
const ROOM_TARGET_SHAPE: TargetShape = TargetShape { ear_gain_db: 0.0 };

/// Room target response in dB at one frequency.
fn room_target_db(target: &TargetParams, frequency_hz: f64) -> f64 {
    nf_target::response_db_with_shape(target, &ROOM_TARGET_SHAPE, frequency_hz)
}

fn camilla_filter_type(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Peaking => "Peaking",
        FilterKind::LowShelf => "Lowshelf",
        FilterKind::HighShelf => "Highshelf",
        FilterKind::LowPass => "Lowpass",
        FilterKind::HighPass => "Highpass",
        FilterKind::Notch => "Notch",
        FilterKind::BandPass => "Bandpass",
        FilterKind::AllPass => "Allpass",
    }
}

/// CamillaDSP 4.1 YAML filter and two-channel pipeline text for a profile.
fn camilla_yaml(profile: &Profile) -> Result<String, RoomCommandError> {
    let room = room_ref_of(profile)?;
    let title = profile
        .name
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(|c: char| c.is_control(), " ");
    let mut text = String::new();
    text.push_str("---\n");
    text.push_str(&format!("title: \"{title}\"\n"));
    text.push_str("description: \"Neutrafi correction; CamillaDSP 4.1 format\"\n");
    text.push_str("filters:\n");
    text.push_str("  preamp:\n    type: Gain\n    parameters:\n");
    text.push_str(&format!(
        "      gain: {:.2}\n      scale: dB\n",
        f64::from(room.preamp_db)
    ));
    let mut names: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    let mut count = 0usize;
    for band in &room.bands {
        if !band.enabled {
            continue;
        }
        count += 1;
        let name = format!("band_{count}");
        text.push_str(&format!("  {name}:\n    type: Biquad\n    parameters:\n"));
        text.push_str(&format!(
            "      type: {}\n      freq: {:.3}\n",
            camilla_filter_type(band.kind),
            f64::from(band.frequency_hz)
        ));
        if band.kind.uses_gain() {
            text.push_str(&format!("      gain: {:.3}\n", f64::from(band.gain_db)));
        }
        text.push_str(&format!("      q: {:.3}\n", f64::from(band.q)));
        match band.channel {
            nf_eq::Channel::Both => {
                names[0].push(name.clone());
                names[1].push(name);
            }
            nf_eq::Channel::Left => names[0].push(name),
            nf_eq::Channel::Right => names[1].push(name),
        }
    }
    let delays = [room.channel_delay_ms.left, room.channel_delay_ms.right];
    for (channel, (label, ms)) in ["left", "right"].into_iter().zip(delays).enumerate() {
        if ms > 0.0 {
            let name = format!("delay_{label}");
            text.push_str(&format!(
                "  {name}:\n    type: Delay\n    parameters:\n      delay: {:.4}\n      unit: ms\n      subsample: true\n",
                f64::from(ms)
            ));
            names[channel].push(name);
        }
    }
    text.push_str("\npipeline:\n");
    for (channel, channel_names) in names.iter().enumerate() {
        text.push_str("  - type: Filter\n");
        text.push_str(&format!("    channels: [{channel}]\n"));
        text.push_str("    names:\n");
        text.push_str("      - preamp\n");
        for name in channel_names {
            text.push_str(&format!("      - {name}\n"));
        }
    }
    Ok(text)
}

fn impulse_channels(
    profile: &Profile,
    sample_rate: u32,
) -> Result<(Vec<Vec<f64>>, bool), RoomCommandError> {
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(RoomCommandError::new(
            "room.export.sample_rate",
            format!("sample rate {sample_rate} Hz is outside 8000 to 384000 Hz"),
        ));
    }
    let room = room_ref_of(profile)?;
    let mut plans: [Vec<BiquadCoeffs>; 2] = [Vec::new(), Vec::new()];
    let mut stereo = false;
    for band in &room.bands {
        if !band.enabled {
            continue;
        }
        let coefficients = BiquadCoeffs::new(
            band.kind,
            sample_rate as f32,
            band.frequency_hz,
            band.gain_db,
            band.q,
        );
        match band.channel {
            nf_eq::Channel::Both => {
                plans[0].push(coefficients);
                plans[1].push(coefficients);
            }
            nf_eq::Channel::Left => {
                stereo = true;
                plans[0].push(coefficients);
            }
            nf_eq::Channel::Right => {
                stereo = true;
                plans[1].push(coefficients);
            }
        }
    }
    // shortcut: whole-sample arrival delay (within half a sample); use a
    // fractional delay if exports must match the engine's exact delay.
    let delays = [room.channel_delay_ms.left, room.channel_delay_ms.right]
        .map(|ms| (f64::from(ms.max(0.0)) * f64::from(sample_rate) / 1_000.0).round() as usize);
    let stereo = stereo || delays[0] != delays[1];
    let used_channels = if stereo { 2 } else { 1 };
    // Four seconds lets a low, narrow band ring out; the silent tail is trimmed below.
    let length = sample_rate as usize * 4 + delays[0].max(delays[1]);
    let gain = 10.0_f64.powf(f64::from(room.preamp_db) / 20.0);
    let mut channels = Vec::with_capacity(used_channels);
    for (plan, delay) in plans.into_iter().zip(delays).take(used_channels) {
        let mut states = vec![(0.0_f64, 0.0_f64); plan.len()];
        let mut samples = vec![0.0_f64; length];
        for (index, output) in samples.iter_mut().enumerate() {
            let mut value = if index == delay { 1.0 } else { 0.0 };
            for (coefficients, (z1, z2)) in plan.iter().zip(states.iter_mut()) {
                let next = coefficients.b0 * value + *z1;
                *z1 = coefficients.b1 * value - coefficients.a1 * next + *z2;
                *z2 = coefficients.b2 * value - coefficients.a2 * next;
                value = next;
            }
            *output = value * gain;
        }
        channels.push(samples);
    }
    // Keep everything above -180 dBFS, and at least 1024 samples.
    let end = channels
        .iter()
        .filter_map(|samples| samples.iter().rposition(|sample| sample.abs() > 1e-9))
        .max()
        .unwrap_or(0);
    for samples in &mut channels {
        samples.truncate((end + 1).max(1024));
    }
    Ok((channels, stereo))
}

fn write_impulse_wav(
    path: &Path,
    channels: &[Vec<f64>],
    sample_rate: u32,
) -> Result<(), RoomCommandError> {
    let spec = hound::WavSpec {
        channels: channels.len() as u16,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .map_err(|error| io_error("create WAV", std::io::Error::other(error)))?;
    let frames = channels.first().map(Vec::len).unwrap_or(0);
    for frame in 0..frames {
        for channel in channels {
            writer
                .write_sample(channel[frame] as f32)
                .map_err(|error| io_error("write WAV", std::io::Error::other(error)))?;
        }
    }
    writer
        .finalize()
        .map_err(|error| io_error("finalize WAV", std::io::Error::other(error)))
}

fn export_profile(store: &ProfileStore, profile_id: &str) -> Result<Profile, RoomCommandError> {
    store
        .get(profile_id)
        .map_err(|error| RoomCommandError::new("room.export.profile", error.to_string()))
}

/// Write a saved correction as CamillaDSP YAML to the chosen path.
#[tauri::command]
pub async fn room_export_camilla(
    profile_id: String,
    path: String,
    store: State<'_, ProfileStore>,
) -> Result<(), RoomCommandError> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profile = export_profile(&store, &profile_id)?;
        let text = camilla_yaml(&profile)?;
        fs::write(&path, text).map_err(|error| io_error("write CamillaDSP YAML", error))
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Write the saved filters' impulse response as 32-bit float WAV at the chosen rate.
#[tauri::command]
pub async fn room_export_wav(
    profile_id: String,
    sample_rate: u32,
    path: String,
    store: State<'_, ProfileStore>,
) -> Result<(), RoomCommandError> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profile = export_profile(&store, &profile_id)?;
        let (channels, _) = impulse_channels(&profile, sample_rate)?;
        write_impulse_wav(Path::new(&path), &channels, sample_rate)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_target_has_no_ear_gain_bell() {
        let params = TargetParams::default();
        let room = room_target_db(&params, 3_000.0);
        let no_bell =
            nf_target::response_db_with_shape(&params, &TargetShape { ear_gain_db: 0.0 }, 3_000.0);
        assert!((room - no_bell).abs() < 1e-9);
        assert!(nf_target::response_db(&params, 3_000.0) - room > 2.0);
    }

    #[test]
    fn target_catalog_has_fifteen_entries_and_one_default() {
        let catalog = room_target_catalog();
        assert_eq!(catalog.len(), 15);
        let defaults: Vec<&str> = catalog
            .iter()
            .filter(|entry| entry.default)
            .map(|entry| entry.id)
            .collect();
        assert_eq!(defaults, vec!["livingRoomWarm"]);
    }

    #[test]
    fn target_curve_covers_20_hz_to_20_khz_in_96_points() {
        let points = room_target_curve(RoomTargetSpec::default()).expect("default curve");
        assert_eq!(points.len(), 96);
        assert!((points.first().expect("first").hz - 20.0).abs() < 1e-9);
        assert!((points.last().expect("last").hz - 20_000.0).abs() < 1e-6);
        assert!(points
            .iter()
            .all(|point| point.hz.is_finite() && point.db.is_finite()));
        let near_1k = points
            .iter()
            .min_by(|left, right| {
                (left.hz - 1_000.0)
                    .abs()
                    .total_cmp(&(right.hz - 1_000.0).abs())
            })
            .expect("point near 1 kHz");
        assert!(near_1k.db.abs() < 0.3, "near 1 kHz: {}", near_1k.db);
    }

    #[test]
    fn target_curve_rejects_an_invalid_fine_tune() {
        let error = room_target_curve(RoomTargetSpec {
            fine_tune: nf_target::room::FineTune {
                bass_db: 99.0,
                treble_db: 0.0,
            },
            ..RoomTargetSpec::default()
        })
        .unwrap_err();
        assert_eq!(error.code, "room.target.invalid");
    }

    #[test]
    fn parse_curve_returns_points_and_export_round_trips() {
        let curve = room_target_parse_curve("* house\n20 6\n1000 0\n20000 -3\n".to_string())
            .expect("curve");
        assert_eq!(curve.points.len(), 3);
        let text = room_target_export_curve(curve.clone()).expect("export");
        assert!(text.starts_with('*'));
        assert_eq!(
            room_target_parse_curve(text).expect("again").points.len(),
            3
        );
    }

    #[test]
    fn parse_curve_reports_the_parser_message() {
        let error =
            room_target_parse_curve("20 6\n1000 0\nnot a number\n".to_string()).unwrap_err();
        assert_eq!(error.code, "room.target.curve");
        assert_eq!(error.line, Some(3));
        assert!(error.message.contains("line 3"), "{}", error.message);
        let error = room_target_parse_curve("1000 0\n".to_string()).unwrap_err();
        assert_eq!(error.code, "room.target.curve");
        assert!(
            error.message.contains("at least 2 points"),
            "{}",
            error.message
        );
    }

    #[test]
    fn export_curve_rejects_an_invalid_curve() {
        let error = room_target_export_curve(CustomCurve {
            points: vec![nf_target::curve_file::CurvePoint { hz: 1.0, db: 0.0 }],
        })
        .unwrap_err();
        assert_eq!(error.code, "room.target.curve");
    }

    #[test]
    fn target_curve_follows_a_custom_curve() {
        let custom =
            room_target_parse_curve("20 4\n1000 0\n20000 -6\n".to_string()).expect("curve");
        let spec = RoomTargetSpec {
            custom: Some(custom.clone()),
            ..RoomTargetSpec::default()
        };
        let points = room_target_curve(spec).expect("curve");
        assert!((points[0].db - 4.0).abs() < 1e-9);
        assert!((points[95].db + 6.0).abs() < 1e-6);
    }

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nf-room-commands-{}-{unique}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("temp dir");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn simulated() -> RoomAnalysis {
        simulate_analysis("medium-room").expect("simulate")
    }

    fn design_for(analysis: &RoomAnalysis) -> RoomDesignResult {
        design_blocking(
            Some(analysis.analysis_id.clone()),
            None,
            TargetParams {
                bass_db: 3.0,
                tilt_db_at_20k: -3.0,
                treble_db: 0.0,
            },
            None,
            false,
            None,
            None,
        )
        .expect("design")
    }

    fn base64_encode(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut output = String::new();
        for chunk in bytes.chunks(3) {
            let first = chunk[0];
            let second = chunk.get(1).copied().unwrap_or(0);
            let third = chunk.get(2).copied().unwrap_or(0);
            output.push(TABLE[(first >> 2) as usize] as char);
            output.push(TABLE[(((first & 0b11) << 4) | (second >> 4)) as usize] as char);
            if chunk.len() > 1 {
                output.push(TABLE[(((second & 0b1111) << 2) | (third >> 6)) as usize] as char);
            } else {
                output.push('=');
            }
            if chunk.len() > 2 {
                output.push(TABLE[(third & 0b111111) as usize] as char);
            } else {
                output.push('=');
            }
        }
        output
    }

    #[test]
    fn simulates_a_room_and_reports_real_metrics() {
        let analysis = simulated();
        assert_eq!(analysis.kind, "simulated");
        assert!(analysis.ir_available);
        assert!(analysis.direct_delay_ms.unwrap() > 0.0);
        assert!(analysis.snr_db.unwrap() > 10.0);
        assert!(!analysis.rt60_bands.is_empty());
        assert!(analysis.magnitude.len() >= 100);
        assert!(analysis.magnitude.iter().all(|point| point.db.is_finite()));
        assert!(analysis
            .rt60
            .and_then(|rt60| rt60.rt60_s)
            .is_some_and(|rt60| (0.2..=0.8).contains(&rt60)));
    }

    #[test]
    fn designs_within_caps_and_improves_low_mid_deviation() {
        let analysis = simulated();
        let design = design_for(&analysis);
        assert!(!design.bands.is_empty());
        assert!(design.bands.len() <= 16);
        assert!(design
            .bands
            .iter()
            .all(|band| band.gain_db >= -12.0 - 1e-6 && band.gain_db <= 6.0 + 1e-6));
        assert!(design
            .correction
            .iter()
            .all(|point| point.db >= -12.0 - 1e-6 && point.db <= 6.0 + 1e-6));
        assert!(design.preamp_db <= 0.0);
        assert!(design.deviation_after.rms_100_300_db < design.deviation_before.rms_100_300_db);
        assert_eq!(design.corrected.len(), design.correction.len());
        assert!(design.corrected.len() <= design.measured.len());
        assert!(design.corrected.len() >= 8);
    }

    #[test]
    fn rejects_unknown_simulation_presets_and_missing_design_inputs() {
        assert!(simulate_analysis("no-such-room").is_err());
        let error = design_blocking(None, None, TargetParams::default(), None, false, None, None)
            .unwrap_err();
        assert_eq!(error.code, "room.design.no_analysis");
    }

    #[test]
    fn analyses_rew_fixture_as_magnitude_only() {
        let text = include_str!("../../../fixtures/room/rew/synthetic-response.txt");
        let analysis = analyze_rew_text(text, "synthetic-response.txt".to_string()).expect("rew");
        assert_eq!(analysis.kind, "rew");
        assert!(!analysis.ir_available);
        assert!(analysis.direct.is_none());
        assert!(analysis.rt60.is_none());
        assert!(analysis.rt60_bands.is_empty());
        assert!(analysis.magnitude.len() >= 2);
        assert!(analysis.magnitude.iter().all(|point| point.db.is_finite()));
        let at_reference = interpolate_curve(&analysis.magnitude, 1_000.0).expect("reference");
        assert!(at_reference.abs() < 1e-6);
    }

    #[test]
    fn line_numbered_rew_errors_keep_the_line() {
        let error = analyze_rew_text("20 -1\n20 0\n", "bad.txt".to_string()).unwrap_err();
        assert_eq!(error.code, "room.import.line");
        assert_eq!(error.line, Some(2));
    }

    #[test]
    fn imports_a_wav_path_and_reports_analysis() {
        let temp = TempDir::new();
        let path = temp.path.join("impulse.wav");
        let room = ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(4.0, 3.0, 2.5),
            0.3,
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(2.6, 2.0, 1.3),
            DEFAULT_SAMPLE_RATE,
        )
        .expect("room");
        let impulse = room.simulate().expect("impulse");
        write_ir_sidecar(&path, &impulse, DEFAULT_SAMPLE_RATE).expect("wav");
        let analysis = import_ir_blocking(
            Some(path.to_string_lossy().into_owned()),
            None,
            "wav".to_string(),
            None,
        )
        .expect("import");
        assert_eq!(analysis.kind, "wav");
        assert!(analysis.ir_available);
        assert!(analysis.direct_delay_samples.unwrap() > 0.0);
        assert!(analysis.magnitude.len() >= 100);
    }

    #[test]
    fn imports_wav_bytes_from_base64() {
        let temp = TempDir::new();
        let path = temp.path.join("source.wav");
        let room = ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(4.0, 3.0, 2.5),
            0.3,
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(2.6, 2.0, 1.3),
            DEFAULT_SAMPLE_RATE,
        )
        .expect("room");
        let impulse = room.simulate().expect("impulse");
        write_ir_sidecar(&path, &impulse, DEFAULT_SAMPLE_RATE).expect("wav");
        let bytes = fs::read(&path).expect("read wav");
        let encoded = base64_encode(&bytes);
        let analysis = import_ir_blocking(
            None,
            Some(encoded),
            "wav".to_string(),
            Some("C:\\Rooms\\living-room.wav".replace('\\', "/")),
        )
        .expect("import bytes");
        assert!(analysis.ir_available);
        assert_eq!(analysis.source, "living-room.wav");

        let rew = import_ir_blocking(
            None,
            Some(base64_encode(b"20 -3\n1000 0\n20000 -2\n")),
            "rew".to_string(),
            Some("desk.txt".to_string()),
        )
        .expect("import rew bytes");
        assert_eq!(rew.source, "desk.txt");
    }

    #[test]
    fn decodes_base64_with_padding_and_whitespace() {
        assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
        assert_eq!(decode_base64("TQ==").unwrap(), b"M");
        assert_eq!(decode_base64("T W\nF u").unwrap(), b"Man");
        assert!(decode_base64("!!!!").is_err());
    }

    #[test]
    fn saves_room_and_nf_profile_documents_into_a_temp_root() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let analysis = simulated();
        let design = design_for(&analysis);
        let result = save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            SaveRequest {
                name: "Demo room (simulated)".to_string(),
                analysis: analysis.clone(),
                design,
                mic: Some(RoomMicInput {
                    model: Some("UMIK-1".to_string()),
                    serial: Some("0000001".to_string()),
                    orientation: Some("90".to_string()),
                    calibration_text: Some(
                        include_str!("../../../fixtures/room/mic/synthetic-umik-90.txt")
                            .to_string(),
                    ),
                }),
                captures: Vec::new(),
                profile_id: None,
                activate: true,
                allow_missing_ir: false,
            },
        )
        .expect("save");

        assert_eq!(
            result.room_profile.schema_version,
            ROOM_PROFILE_SCHEMA_VERSION
        );
        assert_eq!(result.room_profile.measurements.len(), 1);
        assert!(result.room_profile.mic.calibration.is_some());
        assert!(result
            .room_profile
            .filter
            .bands
            .iter()
            .all(|band| band.gain_db >= -12.0 && band.gain_db <= 6.0));
        let Correction::Room(room_ref) = &result.profile.correction else {
            panic!("expected room correction");
        };
        assert_eq!(room_ref.profile_id, result.profile.id);
        assert_eq!(
            room_ref.path,
            format!("room/{}/profile.json", result.profile.id)
        );
        assert_eq!(room_ref.bands.len(), result.room_profile.filter.bands.len());
        assert_eq!(room_ref.preamp_db, result.room_profile.filter.preamp_db);
        assert_eq!(
            room_ref.bands[0].gain_db,
            result.room_profile.filter.bands[0].gain_db
        );
        assert!(
            result.profile.tone.user_eq.parametric.bands.is_empty(),
            "room correction must not be mirrored into the user EQ"
        );
        assert!(result.profile.tone.user_eq.preamp_db.abs() < 1e-6);
        assert_eq!(
            result
                .profile
                .tone
                .target
                .shape
                .as_ref()
                .map(|shape| shape.ear_gain_db),
            Some(0.0)
        );
        assert!(result.room_profile_path.starts_with("room/"));
        assert!(result.ir_path.ends_with("ir/impulse.wav"));
        assert!(temp.path.join(&result.room_profile_path).exists());
        assert!(temp.path.join(&result.ir_path).exists());

        let loaded = RoomProfile::load(temp.path.join(&result.room_profile_path))
            .expect("load room profile");
        assert_eq!(loaded.id, result.room_profile.id);
        assert_eq!(loaded.measurements, result.room_profile.measurements);
        assert_eq!(loaded.filter.bands, result.room_profile.filter.bands);
        assert_eq!(
            loaded.target.curve.len(),
            result.room_profile.target.curve.len()
        );
        let listed = store.list().expect("list");
        assert_eq!(
            listed.active_id.as_deref(),
            Some(result.profile.id.as_str())
        );
        assert!(listed
            .profiles
            .iter()
            .any(|row| row.id == result.profile.id && row.kind == "room"));
        let profile = store.get(&result.profile.id).expect("profile");
        assert_eq!(profile.name, "Demo room (simulated)");
        let Correction::Room(room_ref) = profile.correction else {
            panic!("expected room correction");
        };
        assert_eq!(room_ref.sha256.len(), 64);
        assert_eq!(room_ref.target, None);
        let bytes = fs::read(temp.path.join(&result.room_profile_path)).expect("read room json");
        assert_eq!(sha256_hex(&bytes), room_ref.sha256);
    }

    #[test]
    fn saved_profile_records_the_room_target() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let analysis = simulated();
        let room_target = RoomTargetSpec {
            preset: RoomTargetPreset::CinemaSmall,
            ..RoomTargetSpec::default()
        };
        let design = design_blocking(
            Some(analysis.analysis_id.clone()),
            None,
            TargetParams::default(),
            None,
            false,
            None,
            Some(room_target.clone()),
        )
        .expect("design");
        let result = save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            SaveRequest {
                name: "Cinema".to_string(),
                analysis,
                design,
                mic: None,
                captures: Vec::new(),
                profile_id: None,
                activate: true,
                allow_missing_ir: false,
            },
        )
        .expect("save");
        let Correction::Room(room_ref) = store.get(&result.profile.id).expect("profile").correction
        else {
            panic!("expected room correction");
        };
        assert_eq!(room_ref.target, Some(room_target));
    }

    #[test]
    fn saving_the_same_name_updates_the_same_ids() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let analysis = simulated();
        let design = design_for(&analysis);
        let request = |analysis: RoomAnalysis, design: RoomDesignResult| SaveRequest {
            name: "Living room".to_string(),
            analysis,
            design,
            mic: None,
            captures: Vec::new(),
            profile_id: None,
            activate: true,
            allow_missing_ir: false,
        };
        let first = save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            request(analysis.clone(), design.clone()),
        )
        .expect("first save");
        let second =
            save_room_profile_blocking(temp.path.clone(), store.clone(), request(analysis, design))
                .expect("second save");
        assert_eq!(first.profile.id, second.profile.id);
        assert_eq!(store.list().expect("list").profiles.len(), 1);
    }

    fn save_request(name: &str, profile_id: Option<&str>) -> SaveRequest {
        let analysis = simulated();
        let design = design_for(&analysis);
        SaveRequest {
            name: name.to_string(),
            analysis,
            design,
            mic: None,
            captures: Vec::new(),
            profile_id: profile_id.map(str::to_string),
            activate: true,
            allow_missing_ir: false,
        }
    }

    #[test]
    fn a_refine_replaces_the_room_profile_in_place() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let first =
            save_room_profile_blocking(temp.path.clone(), store.clone(), save_request("Den", None))
                .expect("first save");
        // The person renames the profile, binds it to a device and saves a target.
        let mut edited = store.get(&first.profile.id).expect("profile");
        edited.name = "Den speakers".to_string();
        edited.output.device_uid = "BuiltInSpeakerDevice".to_string();
        edited.output.platform = "macos".to_string();
        let Correction::Room(room) = &mut edited.correction else {
            panic!("expected room correction");
        };
        room.saved_targets.push(nf_profile::SavedRoomTarget {
            name: "Late night".to_string(),
            target: RoomTargetSpec::default(),
        });
        store.save(&edited).expect("save edits");

        let refined = save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            save_request("Ignored name", Some(&first.profile.id)),
        )
        .expect("refine save");
        assert_eq!(refined.profile.id, first.profile.id);
        let listed = store.list().expect("list");
        assert_eq!(listed.profiles.len(), 1);
        assert_eq!(listed.active_id.as_deref(), Some(first.profile.id.as_str()));
        let stored = store.get(&first.profile.id).expect("profile");
        assert_eq!(stored.name, "Den speakers");
        assert_eq!(stored.output.device_uid, "BuiltInSpeakerDevice");
        let Correction::Room(room) = stored.correction else {
            panic!("expected room correction");
        };
        assert_eq!(room.saved_targets.len(), 1);
        assert_eq!(room.saved_targets[0].name, "Late night");
        assert_eq!(room.path, format!("room/{}/profile.json", first.profile.id));
    }

    #[test]
    fn a_save_without_a_profile_id_creates_a_profile() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let first =
            save_room_profile_blocking(temp.path.clone(), store.clone(), save_request("Den", None))
                .expect("first save");
        let second = save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            save_request("Studio", None),
        )
        .expect("second save");
        assert_ne!(first.profile.id, second.profile.id);
        assert_eq!(store.list().expect("list").profiles.len(), 2);
    }

    #[test]
    fn a_refine_of_an_unknown_profile_is_refused() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        for id in ["room-missing", "../escape"] {
            let error = save_room_profile_blocking(
                temp.path.clone(),
                store.clone(),
                save_request("Den", Some(id)),
            )
            .unwrap_err();
            assert_eq!(error.code, "room.save.unknown_profile", "{id}");
        }
        assert!(store.list().expect("list").profiles.is_empty());
    }

    #[test]
    fn rew_analysis_cannot_be_saved_without_an_ir() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let text = include_str!("../../../fixtures/room/rew/synthetic-response.txt");
        let analysis = analyze_rew_text(text, "synthetic-response.txt".to_string()).expect("rew");
        let design = design_blocking(
            None,
            Some(analysis.magnitude.clone()),
            TargetParams::default(),
            None,
            false,
            None,
            None,
        )
        .expect("design");
        let error = save_room_profile_blocking(
            temp.path.clone(),
            store,
            SaveRequest {
                name: "REW only".to_string(),
                analysis,
                design,
                mic: None,
                captures: Vec::new(),
                profile_id: None,
                activate: true,
                allow_missing_ir: false,
            },
        )
        .unwrap_err();
        assert_eq!(error.code, "room.save.no_ir");
    }

    #[test]
    fn microphone_fixture_parses_with_canonical_correction() {
        let text = include_str!("../../../fixtures/room/mic/synthetic-umik-90.txt");
        let summary = mic_summary(text).expect("mic");
        assert_eq!(summary.serial.as_deref(), Some("0000001"));
        assert_eq!(summary.point_count, summary.points.len());
        assert!(summary.sensitivity_dbfs_at_94_db.is_none());
        assert!(summary.sens_factor_db.is_some());
        assert!(summary.min_hz <= 1_000.0 && summary.max_hz >= 1_000.0);
        assert_eq!(summary.sha256.len(), 64);
        assert!(summary.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let reference = summary
            .correction
            .iter()
            .find(|point| (point.hz - 1_000.0).abs() < f64::EPSILON)
            .expect("1 kHz correction");
        assert!(reference.db.abs() < 1e-12);
    }

    #[test]
    fn microphone_line_errors_keep_the_line() {
        let error = mic_summary("20 0\n20 1\n").unwrap_err();
        assert_eq!(error.code, "room.mic.line");
        assert_eq!(error.line, Some(2));
    }

    fn synthetic_ir(offset: f64, gain: f64) -> Vec<f64> {
        let room = ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(5.0, 4.0, 3.0),
            0.35,
            Vec3::new(1.4, 1.2, 1.1),
            Vec3::new(3.0 + offset, 2.2 + offset, 1.3),
            DEFAULT_SAMPLE_RATE,
        )
        .expect("room");
        room.simulate()
            .expect("impulse")
            .into_iter()
            .map(|sample| sample * gain)
            .collect()
    }

    fn insert_capture(
        store: &CaptureStore,
        survey: &str,
        point: &str,
        label: &str,
        channel: CaptureChannel,
        offset: f64,
        gain: f64,
    ) -> String {
        store
            .insert(crate::capture_store::NewCapture {
                survey_id: survey.to_string(),
                point_id: point.to_string(),
                label: label.to_string(),
                channel,
                sample_rate: DEFAULT_SAMPLE_RATE,
                samples: synthetic_ir(offset, gain),
                clipped: false,
                drift_ppm: Some(1.5),
                drift_warning: None,
            })
            .expect("insert capture")
            .handle
    }

    /// Three positions measured left and right; the right channel is 6 dB
    /// quieter so the level-match report has a real value.
    fn survey_store() -> (CaptureStore, Vec<String>) {
        let store = CaptureStore::new();
        let mut handles = Vec::new();
        for (index, offset) in [0.0, 0.25, -0.2].into_iter().enumerate() {
            let point = format!("p{index}");
            let label = format!("Point {}", index + 1);
            handles.push(insert_capture(
                &store,
                "survey-a",
                &point,
                &label,
                CaptureChannel::Left,
                offset,
                1.0,
            ));
            handles.push(insert_capture(
                &store,
                "survey-a",
                &point,
                &label,
                CaptureChannel::Right,
                offset + 0.08,
                0.5,
            ));
        }
        (store, handles)
    }

    /// One impulse-response capture shaped like the phone transfer tests need:
    /// 8192 samples, `1.0` at index 200, 48 kHz.
    fn insert_impulse_capture(
        store: &CaptureStore,
        survey: &str,
        point: &str,
        label: &str,
        channel: CaptureChannel,
    ) -> String {
        let mut samples = vec![0.0; 8192];
        samples[200] = 1.0;
        store
            .insert(crate::capture_store::NewCapture {
                survey_id: survey.to_string(),
                point_id: point.to_string(),
                label: label.to_string(),
                channel,
                sample_rate: 48_000,
                samples,
                clipped: false,
                drift_ppm: Some(1.5),
                drift_warning: None,
            })
            .expect("insert capture")
            .handle
    }

    #[test]
    fn phone_transfer_reads_take_pairs_from_the_store() {
        let store = CaptureStore::new();
        let reference = [
            insert_impulse_capture(&store, "s1", "ref-1", "Ref 1", CaptureChannel::Left),
            insert_impulse_capture(&store, "s1", "ref-2", "Ref 2", CaptureChannel::Left),
        ];
        let phone = [
            insert_impulse_capture(&store, "s1", "phone-1", "Phone 1", CaptureChannel::Left),
            insert_impulse_capture(&store, "s1", "phone-2", "Phone 2", CaptureChannel::Left),
        ];
        let request = PhoneTransferRequest {
            survey_id: "s1".to_string(),
            reference_handles: reference.to_vec(),
            phone_handles: phone.to_vec(),
            reference_mic_text: None,
            phone_name: "Test phone".to_string(),
        };
        let result = phone_transfer_blocking(&store, &request).expect("transfer");
        assert_eq!(result.takes, 2);
        assert!(result.file_text.contains("* Phone: Test phone"));
        assert!(result.points.iter().all(|point| point.db.abs() < 0.2));
        assert!(result.spread_db < 0.05);
    }

    #[test]
    fn phone_transfer_needs_matching_pairs() {
        let store = CaptureStore::new();
        let reference = [
            insert_impulse_capture(&store, "s1", "ref-1", "Ref 1", CaptureChannel::Left),
            insert_impulse_capture(&store, "s1", "ref-2", "Ref 2", CaptureChannel::Left),
        ];
        let phone = [insert_impulse_capture(
            &store,
            "s1",
            "phone-1",
            "Phone 1",
            CaptureChannel::Left,
        )];
        let request = PhoneTransferRequest {
            survey_id: "s1".to_string(),
            reference_handles: reference.to_vec(),
            phone_handles: phone.to_vec(),
            reference_mic_text: None,
            phone_name: "Test phone".to_string(),
        };
        let error = phone_transfer_blocking(&store, &request).expect_err("pairs must match");
        assert!(format!("{error:?}").contains("room.phone_transfer.pairs"));
    }

    #[test]
    fn phone_transfer_refuses_a_name_that_breaks_the_file() {
        let store = CaptureStore::new();
        let request = PhoneTransferRequest {
            survey_id: "s1".to_string(),
            reference_handles: Vec::new(),
            phone_handles: Vec::new(),
            reference_mic_text: None,
            phone_name: "Pixel\n* Sens Factor = 0".to_string(),
        };
        let error = phone_transfer_blocking(&store, &request).expect_err("newline in name");
        assert!(format!("{error:?}").contains("room.phone_transfer.name"));
    }

    #[test]
    fn analyses_live_captures_per_channel_and_caches_the_average() {
        let (store, handles) = survey_store();
        let analysis = analyze_captures_blocking(&store, "survey-a", &handles).expect("analysis");
        assert_eq!(analysis.kind, "measured");
        assert_eq!(analysis.survey_id, "survey-a");
        assert_eq!(analysis.captures.len(), 6);
        // Left and right are captured separately at each spot: three spots.
        let convergence = analysis.convergence.expect("convergence");
        assert_eq!(convergence.spots, 3);
        assert_eq!(
            Some(convergence.spots),
            analysis
                .channels
                .as_ref()
                .map(|channels| channels.positions)
        );
        assert!(analysis.ir_available);
        assert_eq!(analysis.sample_rate, DEFAULT_SAMPLE_RATE);
        assert!(analysis.direct_delay_ms.unwrap() > 0.0);
        assert!(analysis.rt60.is_some());
        assert_eq!(analysis.rt60_bands.len(), RT60_CENTERS_HZ.len());
        assert!(analysis.magnitude.len() >= 100);
        assert!(analysis.magnitude.iter().all(|point| point.db.is_finite()));
        assert!(analysis.source.starts_with("Measured: "));
        assert!(analysis.notes.iter().any(|note| note.contains("3 live")));
        let channels = analysis.channels.as_ref().expect("per-channel analysis");
        assert_eq!(channels.positions, 3);
        let left = channels.left.as_ref().expect("left");
        let right = channels.right.as_ref().expect("right");
        assert_eq!(left.points, 3);
        assert_eq!(right.points, 3);
        assert_eq!(left.spots.len(), 3);
        assert!(left
            .spots
            .iter()
            .all(|spot| spot.magnitude.len() == left.magnitude.len()));
        assert!(left.magnitude.len() >= 100);
        assert_eq!(left.magnitude.len(), right.magnitude.len());
        let difference = left
            .magnitude
            .iter()
            .zip(right.magnitude.iter())
            .map(|(left, right)| (left.db - right.db).abs())
            .fold(0.0_f64, f64::max);
        assert!(
            difference > 0.5,
            "asymmetric L/R captures must yield different curves (got {difference})"
        );
        let level_match = channels.level_match_db.expect("level match");
        assert!(
            level_match > 3.0,
            "the quieter right channel must be reported (got {level_match})"
        );
        assert!(channels.delay_match_ms.is_some());

        // The averaged analysis is cached, so design by id works.
        assert!(lock_cache()
            .expect("cache")
            .get(&analysis.analysis_id)
            .is_some());
        let design = design_blocking(
            Some(analysis.analysis_id.clone()),
            None,
            TargetParams::default(),
            None,
            true,
            None,
            None,
        )
        .expect("per-channel design");
        let delay = channels.delay_match_ms.unwrap();
        assert!(
            delay.abs() > 0.1 && delay.abs() < 20.0,
            "asymmetric arrivals: {delay}"
        );
        assert!((f64::from(design.channel_delay_ms.left) - (-delay).max(0.0)).abs() < 1e-5);
        assert!((f64::from(design.channel_delay_ms.right) - delay.max(0.0)).abs() < 1e-5);
        let profile = build_profile_document(
            "rm",
            "Room",
            &analysis,
            &design,
            &"a".repeat(64),
            "2026-01-01T00:00:00Z".into(),
        );
        let restored = Profile::from_json(&profile.to_json().unwrap()).unwrap();
        let Correction::Room(room) = restored.correction else {
            panic!("room profile")
        };
        assert_eq!(room.channel_delay_ms, design.channel_delay_ms);
        let disabled = design_blocking(
            Some(analysis.analysis_id.clone()),
            None,
            TargetParams::default(),
            None,
            false,
            Some(false),
            None,
        )
        .unwrap();
        assert_eq!(disabled.channel_delay_ms, Default::default());
        assert_eq!(design.analysis_id, analysis.analysis_id);
        let designs = design.channels.as_ref().expect("per-channel design");
        assert!(!designs.left.bands.is_empty());
        assert!(!designs.right.bands.is_empty());
        assert!(designs.left.bands.iter().all(|band| band.channel == "left"));
        assert!(designs
            .right
            .bands
            .iter()
            .all(|band| band.channel == "right"));
        assert!(designs.left.gain_trim_db < 0.0, "the louder left is cut");
        assert_eq!(designs.right.gain_trim_db, 0.0);
        assert!(designs
            .left
            .bands
            .iter()
            .any(|band| band.kind == "lowShelf"));
        let left_bands: Vec<(i64, i64)> = designs
            .left
            .bands
            .iter()
            .filter(|band| band.kind == "peaking")
            .map(|band| {
                (
                    (band.hz * 10.0).round() as i64,
                    (band.gain_db * 100.0).round() as i64,
                )
            })
            .collect();
        let right_bands: Vec<(i64, i64)> = designs
            .right
            .bands
            .iter()
            .filter(|band| band.kind == "peaking")
            .map(|band| {
                (
                    (band.hz * 10.0).round() as i64,
                    (band.gain_db * 100.0).round() as i64,
                )
            })
            .collect();
        assert!(
            left_bands != right_bands,
            "an asymmetric room must produce different L/R bands"
        );
        assert_eq!(design.preamp_db, design.preamp_db.min(0.0));
        // Bands stay within the room schema's total budget.
        assert!(design.bands.len() <= nf_room::MAX_ROOM_FILTER_BANDS);
        // Asymmetric rooms produce different per-channel curves.
        let design_difference = designs
            .left
            .corrected
            .iter()
            .zip(designs.right.corrected.iter())
            .map(|(left, right)| (left.db - right.db).abs())
            .fold(0.0_f64, f64::max);
        assert!(
            design_difference > 0.2,
            "L/R designs must not be forced to a shared curve (got {design_difference})"
        );

        // Saving writes every position and both channels, not just the seat.
        let resolved = store
            .resolve(&analysis.survey_id, &handles)
            .expect("resolve for save");
        let temp = TempDir::new();
        let profile_store = ProfileStore::new(temp.path.join("profiles"));
        let saved = save_room_profile_blocking(
            temp.path.clone(),
            profile_store.clone(),
            SaveRequest {
                name: "Measured room".to_string(),
                analysis: analysis.clone(),
                design,
                mic: None,
                captures: resolved,
                profile_id: None,
                activate: true,
                allow_missing_ir: false,
            },
        )
        .expect("save measured room");
        assert_eq!(saved.room_profile.measurements.len(), 6);
        assert_eq!(saved.room_profile.positions.len(), 3);
        assert_eq!(saved.ir_paths.len(), 6);
        assert!(saved
            .ir_paths
            .iter()
            .all(|path| temp.path.join(path).exists()));
        for position in &saved.room_profile.positions {
            assert_eq!(position.channels, vec!["L".to_string(), "R".to_string()]);
            assert_eq!(position.measurements.len(), 2);
        }
        assert!(saved
            .room_profile
            .measurements
            .iter()
            .any(|measurement| measurement.channel == RoomChannel::Right));
        assert_eq!(
            profile_store.list().expect("list").active_id.as_deref(),
            Some(saved.profile.id.as_str())
        );

        let loaded =
            RoomProfile::load(temp.path.join(&saved.room_profile_path)).expect("load room profile");
        assert_eq!(loaded.measurements.len(), 6);
        assert_eq!(loaded.positions.len(), 3);

        // An older single-IR profile (no positions index, no per-band channel)
        // still loads; the new fields are additive.
        let mut legacy: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(temp.path.join(&saved.room_profile_path)).unwrap(),
        )
        .unwrap();
        legacy.as_object_mut().unwrap().remove("positions");
        if let Some(bands) = legacy["filter"]["bands"].as_array_mut() {
            for band in bands {
                band.as_object_mut().unwrap().remove("channel");
            }
        }
        if let Some(measurements) = legacy["measurements"].as_array_mut() {
            measurements.truncate(1);
        }
        let legacy_profile = RoomProfile::from_json(&legacy.to_string()).expect("legacy profile");
        assert!(legacy_profile.positions.is_empty());
        assert_eq!(legacy_profile.measurements.len(), 1);
    }

    #[test]
    fn rejects_empty_or_mixed_rate_capture_handles() {
        let (store, handles) = survey_store();
        let error = analyze_captures_blocking(&store, "survey-a", &[]).unwrap_err();
        assert_eq!(error.code, "room.analyze.empty");

        let mut mixed = crate::capture_store::NewCapture {
            survey_id: "survey-a".to_string(),
            point_id: "p9".to_string(),
            label: "Point 9".to_string(),
            channel: CaptureChannel::Left,
            sample_rate: 44_100,
            samples: synthetic_ir(0.0, 1.0),
            clipped: false,
            drift_ppm: None,
            drift_warning: None,
        };
        mixed.samples.truncate(4_000);
        let mixed_handle = store.insert(mixed).expect("mixed-rate capture").handle;
        let mut mixed_handles = handles;
        mixed_handles.push(mixed_handle);
        let error = analyze_captures_blocking(&store, "survey-a", &mixed_handles).unwrap_err();
        assert_eq!(error.code, "room.analyze.sample_rate");
    }

    #[test]
    fn analysis_rejects_unknown_foreign_and_duplicate_handles() {
        let (store, handles) = survey_store();
        let foreign = analyze_captures_blocking(&store, "survey-b", &handles).unwrap_err();
        assert_eq!(foreign.code, "capture.foreign");

        let unknown =
            analyze_captures_blocking(&store, "survey-a", &["survey-a/p9/left".to_string()])
                .unwrap_err();
        assert_eq!(unknown.code, "capture.unknown");

        let duplicate = analyze_captures_blocking(
            &store,
            "survey-a",
            &[handles[0].clone(), handles[0].clone()],
        )
        .unwrap_err();
        assert_eq!(duplicate.code, "capture.duplicate");
    }

    #[test]
    fn both_channel_captures_apply_to_both_sides() {
        let store = CaptureStore::new();
        let handles: Vec<String> = ["p0", "p1", "p2"]
            .iter()
            .enumerate()
            .map(|(index, point)| {
                insert_capture(
                    &store,
                    "survey-mono",
                    point,
                    &format!("Point {}", index + 1),
                    CaptureChannel::Both,
                    index as f64 * 0.1,
                    1.0,
                )
            })
            .collect();
        let analysis =
            analyze_captures_blocking(&store, "survey-mono", &handles).expect("mono analysis");
        let channels = analysis.channels.expect("channels");
        let left = channels.left.expect("left");
        assert_eq!(left.points, 3);
        assert_eq!(left.channel, "summed");
        assert_eq!(channels.right.expect("right").points, 3);
        assert_eq!(channels.level_match_db, None);
        assert_eq!(channels.delay_match_ms, None);
        let design = design_blocking(
            Some(analysis.analysis_id.clone()),
            None,
            TargetParams::default(),
            None,
            false,
            None,
            None,
        )
        .expect("mono design");
        assert!(
            design.channels.is_none(),
            "one both-channel sweep should design a shared filter"
        );
        assert!(design.bands.iter().all(|band| band.channel == "both"));
    }

    #[test]
    fn timestamps_are_iso_8601_utc() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(1_784_764_800), "2026-07-23T00:00:00Z");
    }

    fn sloped_points(slope_db_per_oct: f64) -> Vec<RoomPoint> {
        (0..96)
            .map(|index| {
                let hz = 20.0 * 1_000f64.powf(index as f64 / 95.0);
                RoomPoint {
                    hz,
                    db: slope_db_per_oct * (hz / 1_000.0).log2(),
                }
            })
            .collect()
    }

    #[test]
    fn room_design_uses_the_room_target_curve() {
        let room_target = RoomTargetSpec {
            preset: RoomTargetPreset::StudioFlat,
            ..RoomTargetSpec::default()
        };
        let result = design_blocking(
            None,
            Some(sloped_points(0.0)),
            TargetParams::default(),
            None,
            false,
            None,
            Some(room_target.clone()),
        )
        .expect("design");
        assert_eq!(result.room_target.as_ref(), Some(&room_target));
        for point in &result.target {
            assert!((point.db - room_target.response_db(point.hz)).abs() < 1e-9);
        }
    }

    #[test]
    fn room_adaptive_fits_the_slope_from_the_measurement() {
        let room_target = RoomTargetSpec {
            preset: RoomTargetPreset::RoomAdaptive,
            ..RoomTargetSpec::default()
        };
        let result = design_blocking(
            None,
            Some(sloped_points(-1.0)),
            TargetParams::default(),
            None,
            false,
            None,
            Some(room_target),
        )
        .expect("design");
        let used = result.room_target.expect("room target");
        assert!((used.adaptive_slope_db_per_oct - -1.0).abs() < 1e-6);
        for point in &result.target {
            assert!((point.db - used.response_db(point.hz)).abs() < 1e-9);
        }
    }

    #[test]
    fn room_design_without_room_target_keeps_the_legacy_curve() {
        let params = TargetParams::default();
        let result = design_blocking(
            None,
            Some(sloped_points(0.0)),
            params,
            None,
            false,
            None,
            None,
        )
        .expect("design");
        assert_eq!(result.room_target, None);
        assert!(!result.correct_level);
        for point in &result.target {
            assert!((point.db - room_target_db(&params, point.hz)).abs() < 1e-9);
        }
    }

    #[test]
    fn invalid_room_target_is_rejected() {
        let room_target = RoomTargetSpec {
            night_amount: 2.0,
            ..RoomTargetSpec::default()
        };
        let error = design_blocking(
            None,
            Some(sloped_points(0.0)),
            TargetParams::default(),
            None,
            false,
            None,
            Some(room_target),
        )
        .unwrap_err();
        assert_eq!(error.code, "room.design.target");
    }

    fn saved_simulated_room(temp: &TempDir, store: &ProfileStore) -> RoomSaveResult {
        let analysis = simulated();
        let design = design_for(&analysis);
        save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            SaveRequest {
                name: "Living room".to_string(),
                analysis,
                design,
                mic: None,
                captures: Vec::new(),
                profile_id: None,
                activate: true,
                allow_missing_ir: false,
            },
        )
        .expect("save")
    }

    #[test]
    fn save_writes_the_design_input() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let result = saved_simulated_room(&temp, &store);
        let stored = load_design_input(&temp.path, room_ref_of(&result.profile).expect("room"))
            .expect("design input");
        assert!(stored.analysis.magnitude.len() >= 8);
        assert!(!stored.correct_level);
    }

    #[test]
    fn redesign_previews_another_target_without_writing() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let result = saved_simulated_room(&temp, &store);
        let room_json = temp.path.join(&result.room_profile_path);
        let before = fs::read(&room_json).expect("read room json");
        let room_target = RoomTargetSpec {
            preset: RoomTargetPreset::StudioFlat,
            ..RoomTargetSpec::default()
        };
        let started = std::time::Instant::now();
        let (_, design) =
            redesign_blocking(&temp.path, &result.profile, room_target.clone()).expect("redesign");
        let elapsed = started.elapsed();
        println!("redesign took {elapsed:?}");
        assert!(elapsed < std::time::Duration::from_secs(1), "{elapsed:?}");
        assert_eq!(design.room_target.as_ref(), Some(&room_target));
        for point in &design.target {
            assert!((point.db - room_target.response_db(point.hz)).abs() < 1e-9);
        }
        assert_eq!(fs::read(&room_json).expect("read room json"), before);
    }

    #[test]
    fn apply_target_saves_new_filters_and_keeps_user_settings() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let result = saved_simulated_room(&temp, &store);
        let mut profile = result.profile.clone();
        profile.safety.limiter_ceiling_dbfs = -1.0;
        store.save(&profile).expect("save edit");
        let room_target = RoomTargetSpec {
            preset: RoomTargetPreset::TightBass,
            ..RoomTargetSpec::default()
        };
        let (_, preview) =
            redesign_blocking(&temp.path, &profile, room_target.clone()).expect("preview");
        let saved = apply_target_blocking(&temp.path, &store, &profile.id, room_target.clone())
            .expect("apply");
        assert_eq!(saved.safety.limiter_ceiling_dbfs, -1.0);
        let Correction::Room(room) = &saved.correction else {
            panic!("expected room correction");
        };
        assert_eq!(room.target, Some(room_target));
        assert_eq!(room.bands, profile_bands(&preview));
        let bytes = fs::read(temp.path.join(&room.path)).expect("read room json");
        assert_eq!(sha256_hex(&bytes), room.sha256);
        let room_profile =
            RoomProfile::from_json(std::str::from_utf8(&bytes).expect("utf8")).expect("room");
        assert_eq!(room_profile.filter.bands.len(), preview.bands.len());
        assert_eq!(store.get(&profile.id).expect("reload"), saved);
    }

    #[test]
    fn redesign_needs_a_saved_design_input() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let result = saved_simulated_room(&temp, &store);
        let folder = Path::new(&result.room_profile_path)
            .parent()
            .expect("room folder");
        fs::remove_file(temp.path.join(folder).join(DESIGN_INPUT_FILE)).expect("remove");
        let error =
            redesign_blocking(&temp.path, &result.profile, RoomTargetSpec::default()).unwrap_err();
        assert_eq!(error.code, "room.redesign.no_input");
    }

    #[test]
    fn redesign_rejects_profiles_without_room_correction() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let result = saved_simulated_room(&temp, &store);
        let mut profile = result.profile.clone();
        profile.correction = Correction::None;
        let error = redesign_blocking(&temp.path, &profile, RoomTargetSpec::default()).unwrap_err();
        assert_eq!(error.code, "room.redesign.not_room");
    }

    fn mode_at_80_hz() -> Vec<RoomPoint> {
        (0..96)
            .map(|index| {
                let hz = 20.0 * 1_000f64.powf(index as f64 / 95.0);
                let octaves = (hz / 80.0).log2();
                RoomPoint {
                    hz,
                    db: 8.0 * (-(octaves * octaves) / (2.0 * 0.3 * 0.3)).exp(),
                }
            })
            .collect()
    }

    fn correction_near(design: &RoomDesignResult, hz: f64) -> f64 {
        design
            .correction
            .iter()
            .min_by(|a, b| (a.hz - hz).abs().total_cmp(&(b.hz - hz).abs()))
            .expect("points")
            .db
    }

    fn flat_target() -> TargetParams {
        TargetParams {
            bass_db: 0.0,
            tilt_db_at_20k: 0.0,
            treble_db: 0.0,
        }
    }

    #[test]
    fn partial_amount_corrects_part_of_the_difference() {
        let full = design_blocking(
            None,
            Some(mode_at_80_hz()),
            flat_target(),
            None,
            false,
            None,
            None,
        )
        .expect("full");
        let half = design_blocking(
            None,
            Some(mode_at_80_hz()),
            flat_target(),
            Some(RoomCapsInput {
                amount: 0.5,
                ..RoomCapsInput::default()
            }),
            false,
            None,
            None,
        )
        .expect("half");
        assert_eq!(half.caps.amount, 0.5);
        assert_eq!(full.target, half.target);
        assert_eq!(full.deviation_before, half.deviation_before);
        let full_cut = correction_near(&full, 80.0);
        let half_cut = correction_near(&half, 80.0);
        assert!(full_cut < -6.0, "full {full_cut}");
        assert!(half_cut > -5.5 && half_cut < -2.5, "half {half_cut}");
    }

    #[test]
    fn default_amount_designs_like_before() {
        let implicit = design_blocking(
            None,
            Some(mode_at_80_hz()),
            flat_target(),
            None,
            false,
            None,
            None,
        )
        .expect("implicit");
        let explicit = design_blocking(
            None,
            Some(mode_at_80_hz()),
            flat_target(),
            Some(RoomCapsInput {
                amount: 1.0,
                ..RoomCapsInput::default()
            }),
            false,
            None,
            None,
        )
        .expect("explicit");
        assert_eq!(implicit.bands, explicit.bands);
        assert_eq!(implicit.caps.amount, 1.0);
    }

    #[test]
    fn amount_out_of_range_is_rejected() {
        for amount in [0.05, 1.5, f64::NAN] {
            let error = design_blocking(
                None,
                Some(mode_at_80_hz()),
                flat_target(),
                Some(RoomCapsInput {
                    amount,
                    ..RoomCapsInput::default()
                }),
                false,
                None,
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, "room.design.caps");
        }
    }

    #[test]
    fn range_out_of_bounds_or_reversed_is_rejected() {
        for (min_hz, max_hz) in [
            (10.0, 1_000.0),
            (20.0, 24_000.0),
            (500.0, 500.0),
            (500.0, 100.0),
        ] {
            let error = design_blocking(
                None,
                Some(mode_at_80_hz()),
                flat_target(),
                Some(RoomCapsInput {
                    min_hz,
                    max_hz,
                    ..RoomCapsInput::default()
                }),
                false,
                None,
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, "room.design.caps");
        }
        let custom = design_blocking(
            None,
            Some(mode_at_80_hz()),
            flat_target(),
            Some(RoomCapsInput {
                min_hz: 20.0,
                max_hz: 2_000.0,
                ..RoomCapsInput::default()
            }),
            false,
            None,
            None,
        )
        .expect("custom range");
        assert_eq!(custom.caps.min_hz, 20.0);
        assert_eq!(custom.caps.max_hz, 2_000.0);
    }

    #[test]
    fn old_stored_caps_without_amount_load_as_full() {
        let caps: RoomCaps = serde_json::from_str(
            r#"{"maxBoostDb":6,"maxCutDb":12,"maxBands":16,"minHz":20,"maxHz":10000,"nullDepthDb":6,"nullWidthOctaves":0.1667,"maxQ":18}"#,
        )
        .expect("caps");
        assert_eq!(caps.amount, 1.0);
    }

    #[test]
    fn night_is_left_to_the_live_stage() {
        let room_target = RoomTargetSpec {
            night_amount: 1.0,
            ..RoomTargetSpec::default()
        };
        let result = design_blocking(
            None,
            Some(sloped_points(0.0)),
            TargetParams::default(),
            None,
            false,
            None,
            Some(room_target.clone()),
        )
        .expect("design");
        assert_eq!(result.room_target, Some(room_target));
        let without_night = RoomTargetSpec::default();
        for point in &result.target {
            assert!((point.db - without_night.response_db(point.hz)).abs() < 1e-9);
        }
    }

    fn known_profile(bands: Vec<ParametricBand>, preamp_db: f32) -> Profile {
        Profile {
            schema_version: SCHEMA_VERSION,
            kind: PROFILE_KIND.to_string(),
            id: "known-filter".to_string(),
            name: "Known filter".to_string(),
            output: OutputBinding::portable(48_000),
            correction: Correction::Room(ProfileRoomRef {
                channel_delay_ms: Default::default(),
                profile_id: "known-filter".to_string(),
                path: "room/known-filter/profile.json".to_string(),
                sha256: "a".repeat(64),
                bands,
                preamp_db,
                target: None,
                saved_targets: Vec::new(),
            }),
            tone: Tone {
                target: TargetRef::from_preset(TargetPreset::Flat),
                user_eq: nf_eq::GlobalEq::default(),
            },
            safety: Safety::default(),
            latency_mode: LatencyMode::ZeroLatency,
            provenance: Vec::new(),
            extra: Default::default(),
        }
    }

    fn normal_caps() -> RoomCapsInput {
        RoomCapsInput {
            max_boost_db: 3.0,
            ..RoomCapsInput::default()
        }
    }

    #[test]
    fn known_filter_wav_round_trips_within_half_db() {
        let temp = TempDir::new();
        let profile = known_profile(
            vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 320.0,
                gain_db: -6.0,
                q: 2.0,
                channel: nf_eq::Channel::Both,
            }],
            0.0,
        );
        let (channels, stereo) = impulse_channels(&profile, 48_000).expect("impulse");
        assert!(!stereo);
        let wav_path = temp.path.join("known-filter.wav");
        write_impulse_wav(&wav_path, &channels, 48_000).expect("wav");
        let analysis = import_ir_blocking(
            Some(wav_path.to_string_lossy().to_string()),
            None,
            "wav".to_string(),
            None,
        )
        .expect("import wav");
        let design = design_blocking_with(
            Some(analysis.analysis_id.clone()),
            None,
            DesignOptions {
                target: TargetParams::default(),
                caps: Some(normal_caps()),
                correct_level: false,
                align_arrival: Some(false),
                room_target: None,
                fit_magnitude: true,
                channel_selection: Some("both".to_string()),
            },
        )
        .expect("fit");
        let mut worst = 0.0_f64;
        for (target, fitted) in design.target.iter().zip(design.corrected.iter()) {
            if target.hz >= 30.0 && target.hz <= 10_000.0 {
                worst = worst.max((target.db - fitted.db).abs());
            }
        }
        assert!(worst < 0.5, "largest difference was {worst:.3} dB");
    }

    #[test]
    fn flat_measurement_correction_follows_the_target() {
        let temp = TempDir::new();
        let wav_path = temp.path.join("flat.wav");
        write_ir_sidecar(
            &wav_path,
            &{
                let mut samples = vec![0.0; 4_800];
                samples[240] = 1.0;
                samples
            },
            48_000,
        )
        .expect("flat wav");
        let analysis = import_ir_blocking(
            Some(wav_path.to_string_lossy().to_string()),
            None,
            "wav".to_string(),
            None,
        )
        .expect("import flat");
        let design = design_blocking_with(
            Some(analysis.analysis_id.clone()),
            None,
            DesignOptions {
                target: TargetParams::default(),
                caps: Some(normal_caps()),
                correct_level: false,
                align_arrival: Some(false),
                room_target: Some(RoomTargetSpec::default()),
                fit_magnitude: false,
                channel_selection: Some("both".to_string()),
            },
        )
        .expect("design flat measurement");
        assert!(!design.bands.is_empty());
        assert!(
            design.deviation_after.rms_100_300_db < design.deviation_before.rms_100_300_db,
            "before {:?} after {:?}",
            design.deviation_before.rms_100_300_db,
            design.deviation_after.rms_100_300_db
        );
    }

    #[test]
    fn camilla_dsp_text_for_a_known_profile_matches_the_4_1_format() {
        let profile = known_profile(
            vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 320.0,
                gain_db: -6.0,
                q: 2.0,
                channel: nf_eq::Channel::Both,
            }],
            -1.5,
        );
        let text = camilla_yaml(&profile).expect("yaml");
        let expected = r#"---
title: "Known filter"
description: "Neutrafi correction; CamillaDSP 4.1 format"
filters:
  preamp:
    type: Gain
    parameters:
      gain: -1.50
      scale: dB
  band_1:
    type: Biquad
    parameters:
      type: Peaking
      freq: 320.000
      gain: -6.000
      q: 2.000

pipeline:
  - type: Filter
    channels: [0]
    names:
      - preamp
      - band_1
  - type: Filter
    channels: [1]
    names:
      - preamp
      - band_1
"#;
        assert_eq!(text, expected);
    }

    #[test]
    fn exports_keep_the_arrival_delay_and_ring_out() {
        let mut profile = known_profile(
            vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 30.0,
                gain_db: -8.0,
                q: 8.0,
                channel: nf_eq::Channel::Both,
            }],
            0.0,
        );
        profile.name = "Desk \"A\"\\B".to_string();
        if let Correction::Room(room) = &mut profile.correction {
            room.channel_delay_ms.right = 0.5;
        }

        let text = camilla_yaml(&profile).expect("yaml");
        assert!(text.contains("title: \"Desk \\\"A\\\"\\\\B\"\n"), "{text}");
        assert!(text.contains(
            "  delay_right:\n    type: Delay\n    parameters:\n      delay: 0.5000\n      unit: ms\n      subsample: true\n"
        ));
        assert!(text.ends_with(
            "    channels: [1]\n    names:\n      - preamp\n      - band_1\n      - delay_right\n"
        ));
        assert!(!text.contains("delay_left"));

        let (channels, stereo) = impulse_channels(&profile, 48_000).expect("impulse");
        assert!(stereo);
        let first = |samples: &[f64]| samples.iter().position(|sample| sample.abs() > 1e-12);
        assert_eq!(first(&channels[0]), Some(0));
        assert_eq!(first(&channels[1]), Some(24));
        // The tail is kept until it falls below -180 dB, past the old half second.
        assert!(channels[0].len() > 24_000, "{}", channels[0].len());
        assert!(channels[0].len() < 4 * 48_000);
        assert_eq!(channels[0].len(), channels[1].len());
    }

    #[test]
    fn stereo_wav_import_keeps_each_channel_and_saves_without_activating() {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let mut left = vec![0.0_f64; 2_048];
        let mut right = vec![0.0_f64; 2_048];
        left[240] = 1.0;
        right[260] = 0.5;
        let wav_path = temp.path.join("stereo.wav");
        write_impulse_wav(&wav_path, &[left, right], 48_000).expect("stereo wav");
        let analysis = import_ir_blocking(
            Some(wav_path.to_string_lossy().to_string()),
            None,
            "wav".to_string(),
            None,
        )
        .expect("import stereo");
        let channels = analysis.channels.as_ref().expect("stereo channels");
        assert!(channels.left.is_some());
        assert!(channels.right.is_some());
        let design = design_blocking_with(
            Some(analysis.analysis_id.clone()),
            None,
            DesignOptions {
                target: TargetParams::default(),
                caps: Some(normal_caps()),
                correct_level: false,
                align_arrival: Some(false),
                room_target: Some(RoomTargetSpec::default()),
                fit_magnitude: false,
                channel_selection: Some("both".to_string()),
            },
        )
        .expect("stereo design");
        assert!(design.bands.iter().any(|band| band.channel == "left"));
        assert!(design.bands.iter().any(|band| band.channel == "right"));
        let saved = save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            SaveRequest {
                name: "stereo".to_string(),
                analysis,
                design,
                mic: None,
                captures: Vec::new(),
                profile_id: None,
                activate: false,
                allow_missing_ir: true,
            },
        )
        .expect("save stereo");
        assert!(!saved.activated);
        assert_eq!(store.active_id().expect("pointer"), None);
        assert_eq!(saved.room_profile.measurements.len(), 2);
        assert_eq!(saved.ir_paths.len(), 2);
    }
}
