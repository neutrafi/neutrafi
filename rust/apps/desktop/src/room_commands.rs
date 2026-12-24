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
//! audio thread. Room correction and the user's EQ stay in different stages
//! (see `nf-correction`), and the EQ belongs to the output, not to the profile.
//!
//! All analysis IDs are process-local. Live survey IRs never cross IPC: the
//! measurement commands store them in `capture_store`, the analysis carries
//! small handles, and save resolves those handles to write every position's
//! sidecar. Saving an analysis that was imported from REW text (no IR) fails
//! with `room.save.no_ir`; import a WAV to save a room profile.

use crate::capture_store::{CaptureChannel, CaptureStore, CaptureStoreError, ResolvedCapture};
use crate::profile_store::ProfileStore;
use crate::AppState;
use nf_eq::{FilterKind, ParametricBand};
use nf_profile::export::{camilla_yaml, impulse_channels, ExportError};
use nf_profile::{
    Correction, LatencyMode, OutputBinding, Profile, ProfileEq, ProvenanceEntry,
    RoomRef as ProfileRoomRef, Safety, TargetRef, PROFILE_KIND, SCHEMA_VERSION,
};
use nf_room::{
    add_white_noise, analyze, design_filter, deviation_metrics, import_wav_channels,
    parse_rew_text, rt60_bands, FilterCaps, MagnitudeSpectrum, MicCalibration, RoomChannel,
    RoomDevice, RoomFilter, RoomFilterBand, RoomFilterKind, RoomMeasurement, RoomMicRef,
    RoomPositionIndex, RoomProfile, RoomSidecar, RoomTarget, RoomTargetPoint, RoomVerification,
    ShoeboxDimensions, ShoeboxRoom, Vec3, ROOM_PROFILE_KIND, ROOM_PROFILE_SCHEMA_VERSION,
};
use nf_target::curve_file::{parse_curve_text, CurveFileError, CustomCurve};
use nf_target::room::{fit_adaptive_slope, RoomTarget as RoomTargetSpec, RoomTargetPreset};
use nf_target::{TargetParams, TargetPreset, TargetShape};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

mod analysis;
mod cache;
mod captures;
mod design;
mod design_channels;
mod encoding;
mod export;
mod mic;
mod persist;
mod redesign;
mod restore;
mod save;
mod spectrum;
mod target;
mod types;

pub use analysis::__cmd__room_import_ir;
pub use analysis::__cmd__room_simulate;
pub use analysis::__tauri_command_name_room_import_ir;
pub use analysis::__tauri_command_name_room_simulate;
#[cfg(test)]
use analysis::analyze_rew_text;
#[cfg(test)]
use analysis::import_ir_blocking;
pub use analysis::room_import_ir;
pub use analysis::room_simulate;
#[cfg(test)]
use analysis::simulate_analysis;
use cache::lock_cache;
use cache::next_id;
use cache::CachedAnalysis;
pub use captures::__cmd__room_analyze_captures;
pub use captures::__cmd__room_release_survey;
pub use captures::__tauri_command_name_room_analyze_captures;
pub use captures::__tauri_command_name_room_release_survey;
#[cfg(test)]
use captures::analyze_captures_blocking;
use captures::capture_error;
pub use captures::room_analyze_captures;
pub use captures::room_release_survey;
pub use design::__cmd__room_design;
pub use design::__tauri_command_name_room_design;
#[cfg(test)]
use design::design_blocking;
#[cfg(test)]
use design::design_blocking_with;
use design::design_error;
use design::design_from_input;
use design::deviation;
use design::max_fit_error;
pub use design::room_design;
use design::DesignInput;
use design::DesignOptions;
use design_channels::design_from_input_with;
use encoding::decode_base64;
use encoding::sha256_hex;
use encoding::unix_seconds;
use encoding::utc_timestamp;
pub use export::__cmd__room_export_camilla;
pub use export::__cmd__room_export_wav;
pub use export::__tauri_command_name_room_export_camilla;
pub use export::__tauri_command_name_room_export_wav;
#[cfg(test)]
use export::profile_export_error;
pub use export::room_export_camilla;
pub use export::room_export_wav;
#[cfg(test)]
use export::wav_export_error;
#[cfg(test)]
use export::write_impulse_wav;
pub use mic::__cmd__room_mic_import;
pub use mic::__cmd__room_phone_transfer;
pub use mic::__tauri_command_name_room_mic_import;
pub use mic::__tauri_command_name_room_phone_transfer;
use mic::mic_error;
#[cfg(test)]
use mic::mic_summary;
#[cfg(test)]
use mic::phone_transfer_blocking;
pub use mic::room_mic_import;
pub use mic::room_phone_transfer;
#[cfg(test)]
pub use mic::PhoneTransferRequest;
use persist::build_mic_ref;
use persist::build_profile_document;
use persist::build_room_profile;
use persist::profile_bands;
use persist::slug;
use persist::write_capture_measurements;
use persist::write_ir_sidecar;
pub use redesign::__cmd__room_apply_target;
pub use redesign::__cmd__room_has_design_input;
pub use redesign::__cmd__room_redesign;
pub use redesign::__tauri_command_name_room_apply_target;
pub use redesign::__tauri_command_name_room_has_design_input;
pub use redesign::__tauri_command_name_room_redesign;
#[cfg(test)]
use redesign::apply_target_blocking;
use redesign::load_design_input;
#[cfg(test)]
use redesign::redesign_blocking;
pub use redesign::room_apply_target;
pub use redesign::room_has_design_input;
pub use redesign::room_redesign;
use redesign::room_ref_of;
use redesign::write_design_input;
#[cfg(test)]
use redesign::DESIGN_INPUT_FILE;
pub use restore::__cmd__room_restore_profile;
pub use restore::__tauri_command_name_room_restore_profile;
#[cfg(test)]
use restore::restore_profile_blocking;
pub use restore::room_restore_profile;
use restore::{
    backup_previous_profile, copy_dir_all, name_room_file, recover_interrupted_restore, StagedRoom,
};
pub(crate) use restore::{delete_with_room_files, own_room_folder};
pub use save::__cmd__room_save_profile;
pub use save::__tauri_command_name_room_save_profile;
pub use save::room_save_profile;
#[cfg(test)]
use save::save_room_profile_blocking;
#[cfg(test)]
use save::SaveRequest;
use spectrum::detect_modes;
use spectrum::find_nulls;
use spectrum::fine_spectrum;
#[cfg(test)]
use spectrum::interpolate_curve;
use spectrum::normalize_curve;
use spectrum::smoothed_file;
use spectrum::smoothed_spectrum;
pub use target::__cmd__room_target_catalog;
pub use target::__cmd__room_target_curve;
pub use target::__cmd__room_target_export_curve;
pub use target::__cmd__room_target_parse_curve;
pub use target::__tauri_command_name_room_target_catalog;
pub use target::__tauri_command_name_room_target_curve;
pub use target::__tauri_command_name_room_target_export_curve;
pub use target::__tauri_command_name_room_target_parse_curve;
use target::centred;
pub use target::room_target_catalog;
pub use target::room_target_curve;
use target::room_target_db;
pub use target::room_target_export_curve;
pub use target::room_target_parse_curve;
use target::ROOM_TARGET_SHAPE;
pub use types::RoomAnalysis;
pub use types::RoomCaps;
pub use types::RoomCapsInput;
pub use types::RoomCaptureRef;
pub use types::RoomChannelAnalysis;
pub use types::RoomChannelDesign;
pub use types::RoomChannelDesigns;
pub use types::RoomChannelSummary;
pub use types::RoomDesignBand;
pub use types::RoomDesignResult;
pub use types::RoomDeviation;
pub use types::RoomDirect;
pub use types::RoomMicInput;
pub use types::RoomMicSummary;
pub use types::RoomMode;
pub use types::RoomPoint;
pub use types::RoomRt60;
pub use types::RoomRt60Band;
pub use types::RoomSaveResult;
pub use types::RoomSeatCurves;
pub use types::RoomSpotCurve;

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
    pub(super) code: String,
    pub(super) message: String,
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

#[cfg(test)]
mod tests;
