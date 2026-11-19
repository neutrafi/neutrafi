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
//! room_design     -> caps, IIR bands, predicted correction, deviation before/after
//! room_save_profile -> <app data>/room/<id>/profile.json + ir/impulse.wav
//!                      and an nf-profile Profile with Correction::Room(RoomRef)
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
//! All analysis IDs are process-local: the cache holds the IR samples needed to
//! write the sidecar. Saving an analysis that was imported from REW text (no IR)
//! fails with `room.save.no_ir`; import a WAV to save a room profile.

use crate::profile_store::ProfileStore;
use crate::AppState;
use nf_eq::{FilterKind, ParametricBand};
use nf_profile::{
    Correction, LatencyMode, OutputBinding, Profile, ProvenanceEntry, RoomRef as ProfileRoomRef,
    Safety, TargetRef, Tone, PROFILE_KIND, SCHEMA_VERSION,
};
use nf_room::{
    add_white_noise, analyze, design_filter, deviation_metrics, fractional_octave_smoothing,
    import_wav_ir, parse_rew_text, rt60_bands, FilterCaps, IrAnalysis, MagnitudeSpectrum,
    MicCalibration, RoomChannel, RoomDevice, RoomFilter, RoomFilterBand, RoomFilterKind,
    RoomMeasurement, RoomMicRef, RoomProfile, RoomSidecar, RoomTarget, RoomTargetPoint,
    RoomVerification, ShoeboxDimensions, ShoeboxRoom, Vec3, ROOM_PROFILE_KIND,
    ROOM_PROFILE_SCHEMA_VERSION,
};
use nf_target::{TargetParams, TargetPreset};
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

/// Analysis result shared by import, simulation and the UI survey adapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomAnalysis {
    pub analysis_id: String,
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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignBand {
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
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

/// Designer output, including the curves the UI overlays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignResult {
    pub design_id: String,
    pub analysis_id: String,
    pub sample_rate: u32,
    pub bands: Vec<RoomDesignBand>,
    pub preamp_db: f64,
    pub measured: Vec<RoomPoint>,
    pub target: Vec<RoomPoint>,
    pub corrected: Vec<RoomPoint>,
    pub correction: Vec<RoomPoint>,
    pub deviation_before: RoomDeviation,
    pub deviation_after: RoomDeviation,
    pub caps: RoomCaps,
    pub target_params: TargetParams,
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

/// One live measurement position handed back by the measurement session.
///
/// Only the extracted impulse response crosses IPC: the desktop command runs
/// the same `nf-room` analysis as a WAV import and averages the smoothed
/// magnitude across positions.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCaptureInput {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub point_id: Option<String>,
    pub sample_rate: u32,
    pub ir: Vec<f64>,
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
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSaveResult {
    pub profile: Profile,
    pub room_profile: RoomProfile,
    /// App-data-relative path of the room document.
    pub room_profile_path: String,
    /// App-data-relative path of the IR sidecar.
    pub ir_path: String,
    pub sha256: String,
    pub activated: bool,
}

#[derive(Clone)]
struct CachedAnalysis {
    sample_rate: u32,
    samples: Vec<f64>,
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
            "Import a mono WAV impulse response to save a room profile with an IR sidecar."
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
        summary: summary.clone(),
    });
    Ok(summary)
}

/// Register an IR produced by the remote survey in the same analysis cache the
/// import/simulation commands use, so the survey result can go straight into
/// the room designer.
pub(crate) fn ingest_survey_capture(
    ir: &[f64],
    sample_rate: u32,
    source: String,
) -> Result<String, String> {
    build_analysis(ir, sample_rate, "survey", source, true)
        .map(|analysis| analysis.analysis_id)
        .map_err(|error| error.message)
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
            "Import a mono WAV impulse response to save a room profile with an IR sidecar."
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
) -> Result<nf_room::ImportedIr, RoomCommandError> {
    match (path, bytes) {
        (Some(_), Some(_)) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide either `path` or `bytes`, not both",
        )),
        (None, None) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide `path` or `bytes`",
        )),
        (Some(path), None) => import_wav_ir(&path).map_err(import_error),
        (None, Some(encoded)) => {
            let decoded = decode_base64(&encoded)?;
            let sequence = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
            let mut temp = std::env::temp_dir();
            temp.push(format!(
                "nf-room-import-{}-{sequence}.wav",
                std::process::id()
            ));
            fs::write(&temp, &decoded).map_err(|error| io_error("write temporary WAV", error))?;
            let imported = import_wav_ir(&temp);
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

fn import_ir_blocking(
    path: Option<String>,
    bytes: Option<String>,
    kind: String,
) -> Result<RoomAnalysis, RoomCommandError> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "wav" => {
            let imported = load_wav(path, bytes)?;
            build_analysis(
                &imported.samples,
                imported.sample_rate,
                "wav",
                imported.source,
                true,
            )
        }
        "rew" => {
            let (text, source) = load_text(path, bytes)?;
            analyze_rew_text(&text, source)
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

/// Analyse the impulse responses captured at each listening position.
///
/// The seat capture is the timing reference (direct delay, RT60, SNR); the
/// reported magnitude is the arithmetic mean of every position's 1/6-octave
/// curve so the design sees the spatial average. The seat IR is cached as the
/// profile sidecar, matching what a single WAV import would store.
fn analyze_captures_blocking(
    captures: Vec<RoomCaptureInput>,
) -> Result<RoomAnalysis, RoomCommandError> {
    if captures.is_empty() {
        return Err(RoomCommandError::new(
            "room.analyze.empty",
            "no measurement captures were provided",
        ));
    }
    let sample_rate = captures[0].sample_rate;
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(RoomCommandError::new(
            "room.analyze.sample_rate",
            format!("capture sample rate {sample_rate} is outside 8000-384000 Hz"),
        ));
    }
    let mut grid: Option<Vec<f64>> = None;
    let mut magnitude_sum: Vec<f64> = Vec::new();
    let mut first_samples: Vec<f64> = Vec::new();
    let mut seat_analysis: Option<IrAnalysis> = None;
    for (index, capture) in captures.iter().enumerate() {
        if capture.sample_rate != sample_rate {
            return Err(RoomCommandError::new(
                "room.analyze.sample_rate",
                format!(
                    "capture {} uses {} Hz; every point must share one sample rate",
                    index + 1,
                    capture.sample_rate
                ),
            ));
        }
        if capture.ir.len() < MIN_CAPTURE_SAMPLES {
            return Err(RoomCommandError::new(
                "room.analyze.capture",
                format!(
                    "capture {} has {} samples; need at least {MIN_CAPTURE_SAMPLES}",
                    index + 1,
                    capture.ir.len()
                ),
            ));
        }
        if capture.ir.iter().any(|sample| !sample.is_finite()) {
            return Err(RoomCommandError::new(
                "room.analyze.capture",
                format!("capture {} contains a non-finite sample", index + 1),
            ));
        }
        let analysis = analyze(&capture.ir, sample_rate)
            .map_err(|error| RoomCommandError::new("room.analyze.capture", error.to_string()))?;
        let curve = smoothed_spectrum(&analysis.magnitude)?;
        if index == 0 {
            first_samples = capture.ir.clone();
            grid = Some(curve.iter().map(|point| point.hz).collect());
            magnitude_sum = curve.iter().map(|point| point.db).collect();
            seat_analysis = Some(analysis);
        } else {
            for (sum, point) in magnitude_sum.iter_mut().zip(curve.iter()) {
                *sum += point.db;
            }
        }
    }
    let frequencies = grid.expect("first capture populates the grid");
    let positions = captures.len() as f64;
    let magnitude: Vec<RoomPoint> = frequencies
        .iter()
        .zip(magnitude_sum.iter())
        .map(|(hz, sum)| RoomPoint {
            hz: *hz,
            db: *sum / positions,
        })
        .collect();
    let seat = seat_analysis.expect("the first capture is analysed");
    let bands = rt60_bands(&first_samples, sample_rate, &RT60_CENTERS_HZ)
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
    let labels: Vec<String> = captures
        .iter()
        .enumerate()
        .map(|(index, capture)| {
            capture
                .label
                .clone()
                .or_else(|| capture.point_id.clone())
                .unwrap_or_else(|| format!("position {}", index + 1))
        })
        .collect();
    let mut notes = vec![format!(
        "Averaged {} live measurement position(s) with 1/6-octave smoothing.",
        captures.len()
    )];
    if captures.len() == 1 {
        notes.push(
            "One position measured: spatial coverage is limited, so low-frequency confidence is lower."
                .to_string(),
        );
    }
    notes.push(format!("Seat reference: {}.", labels[0]));
    let summary = RoomAnalysis {
        analysis_id: next_id("analysis"),
        kind: "measured".to_string(),
        source: format!("Measured: {}", labels.join(", ")),
        sample_rate,
        direct_delay_samples: Some(seat.direct.delay_samples),
        direct_delay_ms: Some(seat.direct.delay_samples / f64::from(sample_rate) * 1_000.0),
        direct: Some(RoomDirect {
            peak_index: seat.direct.peak_index,
            delay_samples: seat.direct.delay_samples,
            onset_index: seat.direct.onset_index,
            peak_db: seat.direct.peak_db,
        }),
        snr_db: seat.snr_db,
        rt60: seat.rt60.map(|rt60| RoomRt60 {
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
        samples: first_samples,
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

fn deviation(summary: nf_room::DeviationMetrics) -> RoomDeviation {
    RoomDeviation {
        rms_20_200_db: summary.rms_20_200_db,
        rms_200_10k_db: summary.rms_200_10k_db,
        rms_100_300_db: summary.rms_100_300_db,
        max_abs_db: summary.max_abs_db,
    }
}

fn design_blocking(
    analysis_id: Option<String>,
    magnitude: Option<Vec<RoomPoint>>,
    target: TargetParams,
    caps: Option<RoomCapsInput>,
) -> Result<RoomDesignResult, RoomCommandError> {
    let caps_input = caps.unwrap_or_default();
    let resolved_caps = caps_input.resolved();
    let (analysis_id, sample_rate, points) = match analysis_id {
        Some(id) => {
            let guard = lock_cache()?;
            let cached = guard.get(&id).ok_or_else(|| {
                RoomCommandError::new(
                    "room.design.no_analysis",
                    format!("analysis `{id}` is not cached; import or simulate again"),
                )
            })?;
            (id, cached.sample_rate, cached.summary.magnitude.clone())
        }
        None => {
            let points = magnitude.ok_or_else(|| {
                RoomCommandError::new(
                    "room.design.no_analysis",
                    "provide `analysisId` or `magnitude` points",
                )
            })?;
            (String::new(), DEFAULT_SAMPLE_RATE, points)
        }
    };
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
    let frequencies: Vec<f64> = points.iter().map(|point| point.hz).collect();
    let measured: Vec<f64> = points.iter().map(|point| point.db).collect();
    let target_db: Vec<f64> = frequencies
        .iter()
        .map(|hz| nf_target::response_db(&target, *hz))
        .collect();
    let before = deviation_metrics(&frequencies, &measured, &target_db).map_err(design_error)?;
    let design = design_filter(&nf_room::DesignRequest {
        frequencies_hz: &frequencies,
        measured_db: &measured,
        target_db: &target_db,
        sample_rate,
        caps: caps_input.to_filter_caps(),
    })
    .map_err(design_error)?;
    Ok(RoomDesignResult {
        design_id: next_id("design"),
        analysis_id,
        sample_rate,
        bands: design
            .bands
            .iter()
            .map(|band| RoomDesignBand {
                hz: band.frequency_hz,
                gain_db: band.gain_db,
                q: band.q,
            })
            .collect(),
        preamp_db: design.preamp_db,
        measured: points,
        target: frequencies
            .iter()
            .zip(target_db.iter())
            .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
            .collect(),
        corrected: frequencies
            .iter()
            .zip(design.predicted_db.iter())
            .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
            .collect(),
        correction: frequencies
            .iter()
            .zip(design.correction_db.iter())
            .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
            .collect(),
        deviation_before: deviation(before),
        deviation_after: deviation(design.deviation),
        caps: resolved_caps,
        target_params: target,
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
    ir_sidecar: RoomSidecar,
    mic: RoomMicRef,
    calibration_applied: bool,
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
            kind: FilterKind::Peaking,
            hz: band.hz as f32,
            gain_db: band.gain_db as f32,
            q: band.q as f32,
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
        measurements: vec![RoomMeasurement {
            id: "p0-L".to_string(),
            channel: RoomChannel::Left,
            ir: ir_sidecar,
            direct_delay_samples: analysis
                .direct_delay_samples
                .unwrap_or(0.0)
                .round()
                .clamp(0.0, f64::from(u32::MAX)) as u32,
            snr_db: analysis.snr_db.map(|value| value as f32),
            calibration_applied,
        }],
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
    let correction_bands: Vec<ParametricBand> = design
        .bands
        .iter()
        .map(|band| ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: band.hz as f32,
            gain_db: band.gain_db as f32,
            q: band.q as f32,
            channel: nf_eq::Channel::Both,
        })
        .collect();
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
            profile_id: id.to_string(),
            // App-data-relative. ProfileStore's RoomRef validation accepts a
            // relative path without `..`; profiles themselves live in a sibling
            // `profiles/` directory, so a profile-directory-relative path would
            // have to escape and would be rejected.
            path: format!("room/{id}/profile.json"),
            sha256: room_sha256.to_string(),
            bands: correction_bands,
            preamp_db: design.preamp_db as f32,
        }),
        tone: Tone {
            target: TargetRef {
                preset: TargetPreset::Preference,
                params: Some(design.target_params),
                shape: None,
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

struct SaveRequest {
    name: String,
    analysis: RoomAnalysis,
    design: RoomDesignResult,
    mic: Option<RoomMicInput>,
}

fn save_room_profile_blocking(
    app_data: PathBuf,
    store: ProfileStore,
    request: SaveRequest,
) -> Result<RoomSaveResult, RoomCommandError> {
    let name = request.name.trim().to_string();
    if name.is_empty() {
        return Err(RoomCommandError::new(
            "room.save.invalid",
            "profile name must not be empty",
        ));
    }
    let cached = {
        let guard = lock_cache()?;
        guard.get(&request.analysis.analysis_id).cloned()
    }
    .ok_or_else(|| {
        RoomCommandError::new(
            "room.save.no_ir",
            "this analysis has no impulse response in the session cache; import a WAV or simulate again",
        )
    })?;
    if !request.analysis.ir_available || cached.samples.is_empty() {
        return Err(RoomCommandError::new(
            "room.save.no_ir",
            "REW text is magnitude-only; import a mono WAV impulse response to save a room profile",
        ));
    }
    let id = format!("room-{}", slug(&name));
    let created_at = utc_timestamp(unix_seconds());
    let room_dir = app_data.join("room").join(&id);
    let ir_dir = room_dir.join("ir");
    fs::create_dir_all(&ir_dir).map_err(|error| io_error("create room directory", error))?;
    let ir_path = ir_dir.join("impulse.wav");
    write_ir_sidecar(&ir_path, &cached.samples, cached.sample_rate)?;
    let ir_bytes = fs::read(&ir_path).map_err(|error| io_error("read IR sidecar", error))?;
    let ir_sha256 = sha256_hex(&ir_bytes);
    let (mic_ref, calibration_applied) = build_mic_ref(&room_dir, request.mic)?;
    let ir_sidecar = RoomSidecar {
        path: "ir/impulse.wav".to_string(),
        sha256: ir_sha256,
    };
    let room_profile = build_room_profile(
        &id,
        &request.analysis,
        &request.design,
        ir_sidecar,
        mic_ref,
        calibration_applied,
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
    let profile = build_profile_document(
        &id,
        &name,
        &request.analysis,
        &request.design,
        &room_sha256,
        created_at,
    );
    let saved = store.save(&profile).map_err(|error| match error {
        crate::profile_store::StoreError::InvalidId(_) => {
            RoomCommandError::new("room.save.invalid", "generated profile id is invalid")
        }
        other => RoomCommandError::new("room.save.profile", other.to_string()),
    })?;
    store
        .activate(&saved.id)
        .map_err(|error| RoomCommandError::new("room.save.profile", error.to_string()))?;
    Ok(RoomSaveResult {
        profile: saved,
        room_profile,
        room_profile_path: format!("room/{id}/profile.json"),
        ir_path: format!("room/{id}/ir/impulse.wav"),
        sha256: room_sha256,
        activated: true,
    })
}

/* ------------------------------------------------------------------ */
/* Tauri commands                                                      */
/* ------------------------------------------------------------------ */

/// Import a WAV impulse response or a REW text export and analyse it.
///
/// Exactly one of `path` and `bytes` must be supplied. `bytes` is base64.
#[tauri::command]
pub async fn room_import_ir(
    path: Option<String>,
    bytes: Option<String>,
    kind: String,
) -> Result<RoomAnalysis, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || import_ir_blocking(path, bytes, kind))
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

/// Analyse the impulse responses captured at each listening position.
///
/// Live measurement positions from `nf-audio-macos` are averaged with the same
/// `nf-room` path a WAV import uses; the returned analysis is cached so design,
/// save and verify can reference it by id.
#[tauri::command]
pub async fn room_analyze_captures(
    captures: Vec<RoomCaptureInput>,
) -> Result<RoomAnalysis, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || analyze_captures_blocking(captures))
        .await
        .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Design a peaking-IIR correction from a cached analysis or explicit points.
#[tauri::command]
pub async fn room_design(
    analysis_id: Option<String>,
    magnitude: Option<Vec<RoomPoint>>,
    target: TargetParams,
    caps: Option<RoomCapsInput>,
) -> Result<RoomDesignResult, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        design_blocking(analysis_id, magnitude, target, caps)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Persist a room profile + IR sidecar and create/activate the matching
/// `nf-profile` document.
#[tauri::command]
pub async fn room_save_profile(
    name: String,
    analysis: RoomAnalysis,
    design: RoomDesignResult,
    mic: Option<RoomMicInput>,
    app: AppHandle,
    store: State<'_, ProfileStore>,
    state: State<'_, AppState>,
) -> Result<RoomSaveResult, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        save_room_profile_blocking(
            app_data,
            store,
            SaveRequest {
                name,
                analysis,
                design,
                mic,
            },
        )
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))??;
    // Apply the new profile's dedicated correction bands immediately, even if
    // the UI has not processed the `profiles-changed` event yet.
    {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| RoomCommandError::internal("correction state lock poisoned"))?;
        control
            .apply_profile(&saved.profile)
            .map_err(|message| RoomCommandError::new("room.save.correction", message))?;
    }
    Ok(saved)
}

/// Parse a microphone calibration file with the canonical `nf-room` rules.
#[tauri::command]
pub fn room_mic_import(text: String) -> Result<RoomMicSummary, RoomCommandError> {
    mic_summary(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let error = design_blocking(None, None, TargetParams::default(), None).unwrap_err();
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
        let analysis =
            import_ir_blocking(None, Some(encoded), "wav".to_string()).expect("import bytes");
        assert!(analysis.ir_available);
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
        let bytes = fs::read(temp.path.join(&result.room_profile_path)).expect("read room json");
        assert_eq!(sha256_hex(&bytes), room_ref.sha256);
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

    fn capture_ir(offset: f64) -> RoomCaptureInput {
        let room = ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(5.0, 4.0, 3.0),
            0.35,
            Vec3::new(1.4, 1.2, 1.1),
            Vec3::new(3.0 + offset, 2.2 + offset, 1.3),
            DEFAULT_SAMPLE_RATE,
        )
        .expect("room");
        let impulse = room.simulate().expect("impulse");
        RoomCaptureInput {
            label: Some(format!("Point {offset}")),
            point_id: None,
            sample_rate: DEFAULT_SAMPLE_RATE,
            ir: impulse,
        }
    }

    #[test]
    fn analyses_live_captures_and_caches_the_average() {
        let captures = vec![capture_ir(0.0), capture_ir(0.2), capture_ir(-0.15)];
        let analysis = analyze_captures_blocking(captures).expect("analysis");
        assert_eq!(analysis.kind, "measured");
        assert!(analysis.ir_available);
        assert_eq!(analysis.sample_rate, DEFAULT_SAMPLE_RATE);
        assert!(analysis.direct_delay_ms.unwrap() > 0.0);
        assert!(analysis.rt60.is_some());
        assert_eq!(analysis.rt60_bands.len(), RT60_CENTERS_HZ.len());
        assert!(analysis.magnitude.len() >= 100);
        assert!(analysis.magnitude.iter().all(|point| point.db.is_finite()));
        assert!(analysis.source.starts_with("Measured: "));
        assert!(analysis.notes.iter().any(|note| note.contains("3 live")));
        // The averaged analysis is cached, so the existing design path works.
        assert!(lock_cache()
            .expect("cache")
            .get(&analysis.analysis_id)
            .is_some());
        let design = design_blocking(
            Some(analysis.analysis_id.clone()),
            None,
            TargetParams::default(),
            None,
        )
        .expect("design");
        assert!(!design.bands.is_empty());
        assert_eq!(design.analysis_id, analysis.analysis_id);

        // The seat IR is cached as the sidecar, so a measured survey saves the
        // same room + profile documents an imported WAV would.
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let saved = save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            SaveRequest {
                name: "Measured room".to_string(),
                analysis,
                design,
                mic: None,
            },
        )
        .expect("save measured room");
        assert!(temp.path.join(&saved.ir_path).exists());
        assert!(temp.path.join(&saved.room_profile_path).exists());
        assert_eq!(saved.room_profile.measurements.len(), 1);
        assert_eq!(
            store.list().expect("list").active_id.as_deref(),
            Some(saved.profile.id.as_str())
        );
    }

    #[test]
    fn rejects_empty_short_or_mixed_rate_captures() {
        let error = analyze_captures_blocking(Vec::new()).unwrap_err();
        assert_eq!(error.code, "room.analyze.empty");

        let mut short = capture_ir(0.0);
        short.ir.truncate(8);
        let error = analyze_captures_blocking(vec![short]).unwrap_err();
        assert_eq!(error.code, "room.analyze.capture");

        let mut mixed = capture_ir(0.2);
        mixed.sample_rate = 44_100;
        let error = analyze_captures_blocking(vec![capture_ir(0.0), mixed]).unwrap_err();
        assert_eq!(error.code, "room.analyze.sample_rate");
    }

    #[test]
    fn timestamps_are_iso_8601_utc() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(1_784_764_800), "2026-07-23T00:00:00Z");
    }
}
