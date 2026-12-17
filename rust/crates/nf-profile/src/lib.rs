//! # Neutrafi Profile document (schema version 1)
//!
//! A **Profile** is the unit of recall in Neutrafi: one output binding, one
//! correction (room, headphone, or none), one tone/target, and one safety
//! configuration. Profiles never embed audio blobs and never store absolute
//! paths; room data is referenced by a relative path plus SHA-256.
//!
//! This crate is a pure document model. It performs no audio I/O, device access
//! or UI work. Audio processing reads the document through the DTOs here.
//!
//! ## JSON schema
//!
//! `camelCase` field names are the on-disk contract. `schemaVersion` starts at
//! `1`; [`load`](Profile::from_json) rejects newer versions and routes older
//! ones through [`migrate_value`], the migration hook for future schema bumps.
//!
//! ```json
//! {
//!   "schemaVersion": 1,
//!   "kind": "neutrafi.profile",
//!   "id": "prf_01J8Z3K4",
//!   "name": "Studio — KH120 + seat",
//!   "output": {
//!     "platform": "macos",
//!     "deviceUid": "AppleUSBAudioEngine:RME:Babyface",
//!     "sampleRate": 48000,
//!     "channelMap": ["L", "R"]
//!   },
//!   "correction": {
//!     "mode": "headphone",
//!     "modelName": "My HD 600",
//!     "source": "ParametricEQ.txt",
//!     "fileSha256": "<64 hex characters>",
//!     "kind": "parametric",
//!     "bands": [
//!       {
//!         "enabled": true,
//!         "kind": "peaking",
//!         "frequencyHz": 1000.0,
//!         "gainDb": -2.0,
//!         "q": 1.0,
//!         "channel": "both"
//!       }
//!     ],
//!     "points": [],
//!     "preampDb": -3.0
//!   },
//!   "tone": {
//!     "target": { "preset": "preference" },
//!     "userEq": {
//!       "enabled": true,
//!       "preampDb": 0.0,
//!       "graphic": { "enabled": true, "bandsDb": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
//!       "parametric": { "enabled": true, "bands": [] }
//!     }
//!   },
//!   "safety": {
//!     "headroomDb": 3.0,
//!     "autoGain": true,
//!     "limiterCeilingDbfs": -0.3
//!   },
//!   "latencyMode": "zeroLatency",
//!   "provenance": [
//!     {
//!       "source": "my-file.txt",
//!       "licence": "user-supplied; source terms apply",
//!       "retrievedAt": "2026-11-18T00:00:00Z",
//!       "sha256": "<64 hex characters>"
//!     }
//!   ]
//! }
//! ```
//!
//! `correction.mode` is one of `none`, `headphone`, or `room`. A room
//! correction references the authoritative `nf-room` document and also carries
//! the executable bands for the dedicated Correction stage:
//!
//! ```json
//! {
//!   "mode": "room",
//!   "profileId": "rm_01J8Z3",
//!   "path": "room/profile.json",
//!   "sha256": "...",
//!   "bands": [
//!     { "enabled": true, "kind": "peaking", "frequencyHz": 80.0,
//!       "gainDb": -4.0, "q": 3.0, "channel": "both" }
//!   ],
//!   "preampDb": -4.0
//! }
//! ```
//!
//! Correction bands never live in `tone.userEq`. Legacy profiles that mirrored
//! room bands into `tone.userEq` are migrated only when those bands are
//! explicitly tagged (`source`/`origin`/`tag` = `room`, `headphone` or
//! `correction`); untagged user EQ is left untouched.
//!
//! ## Validation rules
//!
//! * `schemaVersion` must be `1`; `kind` must be `neutrafi.profile`.
//! * Sample rate is 8 kHz…384 kHz. `channelMap` has 1…32 unique labels.
//! * Correction gains are capped at **+6 dB boost** and **−12 dB cut**. The user
//!   EQ keeps the existing ±24 dB limits; correction is never allowed to reuse them.
//! * Headphone corrections carry a 64-character SHA-256 of the original file.
//!   Parametric corrections use 1…16 [`ParametricBand`]s; graphic/response
//!   corrections use 2…1024 strictly increasing points and never extrapolate
//!   outside the imported range.
//! * Room references must be relative paths (no `..`) and carry a SHA-256.
//! * `safety.headroomDb` is 0…24 dB; `limiterCeilingDbfs` is −12…0 dBFS.
//! * Target sliders use [`nf_target`]'s ranges: bass −6…+12, tilt −12…+6 at
//!   20 kHz, treble −6…+6 dB.
//!
//! Unknown **top-level** fields are preserved on save through [`Profile::extra`]
//! so a newer writer's document survives a round-trip through this version.

use nf_eq::{EqError, GlobalEq, ParametricBand};
use nf_target::room::RoomTarget;
use nf_target::{TargetError, TargetParams, TargetPreset, TargetShape};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Component, Path};

/// Current on-disk schema version.
pub const SCHEMA_VERSION: u32 = 1;
/// Document `kind` discriminator.
pub const PROFILE_KIND: &str = "neutrafi.profile";
/// Maximum positive correction gain.
pub const MAX_CORRECTION_BOOST_DB: f32 = 6.0;
/// Minimum (most negative) correction gain.
pub const MIN_CORRECTION_GAIN_DB: f32 = -12.0;
/// Minimum correction preamp (attenuation only).
pub const MIN_CORRECTION_PREAMP_DB: f32 = -24.0;
/// Maximum correction preamp. Correction never adds positive make-up gain.
pub const MAX_CORRECTION_PREAMP_DB: f32 = 0.0;
/// Maximum parametric correction bands; matches the EQ engine's limit.
pub const MAX_CORRECTION_BANDS: usize = nf_eq::MAX_PARAMETRIC_BANDS;
/// Maximum response-table points.
pub const MAX_CORRECTION_POINTS: usize = 1_024;
/// Lowest supported response frequency.
pub const MIN_RESPONSE_FREQ_HZ: f32 = 1.0;
/// Highest supported response frequency.
pub const MAX_RESPONSE_FREQ_HZ: f32 = 24_000.0;
/// Maximum provenance entries.
pub const MAX_PROVENANCE_ENTRIES: usize = 32;
/// Maximum channels in an output binding.
pub const MAX_OUTPUT_CHANNELS: usize = 32;
/// Most named room targets one room correction may store.
pub const MAX_SAVED_ROOM_TARGETS: usize = 16;
/// Longest saved room target name, in characters.
pub const MAX_SAVED_ROOM_TARGET_NAME_CHARS: usize = 64;

/// Errors from profile validation, loading, migration, or saving.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("unsupported schema version {found}; this build supports {supported}")]
    UnsupportedSchemaVersion { found: u32, supported: u32 },
    #[error("missing `schemaVersion` field")]
    MissingSchemaVersion,
    #[error("no migration path from schema version {0}")]
    NoMigrationPath(u32),
    #[error("invalid document kind `{0}`; expected `{PROFILE_KIND}`")]
    InvalidKind(String),
    #[error("profile id must not be empty")]
    EmptyId,
    #[error("profile name must not be empty")]
    EmptyName,
    #[error("output platform must not be empty")]
    EmptyPlatform,
    #[error("output deviceUid must not be empty")]
    EmptyDeviceUid,
    #[error("sample rate must be between 8000 and 384000 Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("channelMap must contain between 1 and {MAX_OUTPUT_CHANNELS} channels (got {0})")]
    InvalidChannelCount(usize),
    #[error("channelMap contains an empty label")]
    EmptyChannelLabel,
    #[error("channelMap contains duplicate label `{0}`")]
    DuplicateChannelLabel(String),
    #[error("correction has {0} parametric bands; maximum is {MAX_CORRECTION_BANDS}")]
    TooManyCorrectionBands(usize),
    #[error("correction band {index}: {source}")]
    InvalidCorrectionBand { index: usize, source: EqError },
    #[error(
        "correction band {index}: gain {value} dB is outside the correction range \
         {MIN_CORRECTION_GAIN_DB}..+{MAX_CORRECTION_BOOST_DB} dB"
    )]
    CorrectionBandGainOutOfRange { index: usize, value: f32 },
    #[error(
        "correction preamp {0} dB is outside \
         {MIN_CORRECTION_PREAMP_DB}..{MAX_CORRECTION_PREAMP_DB} dB"
    )]
    CorrectionPreampOutOfRange(f32),
    #[error("invalid channel delay")]
    InvalidChannelDelay,
    #[error("a room correction may save at most {MAX_SAVED_ROOM_TARGETS} targets (got {0})")]
    TooManySavedRoomTargets(usize),
    #[error("saved room target name must be 1-{MAX_SAVED_ROOM_TARGET_NAME_CHARS} characters (got {0:?})")]
    InvalidSavedRoomTargetName(String),
    #[error("saved room target name {0:?} is used twice")]
    DuplicateSavedRoomTargetName(String),
    #[error("headphone model name must not be empty")]
    EmptyModelName,
    #[error("headphone source must not be empty")]
    EmptySource,
    #[error("`{field}` must be a 64-character SHA-256 hex digest (got `{value}`)")]
    InvalidSha256 { field: &'static str, value: String },
    #[error("headphone correction kind `{kind}` requires {expected}")]
    InconsistentCorrection {
        kind: &'static str,
        expected: &'static str,
    },
    #[error("response table must contain between 2 and {MAX_CORRECTION_POINTS} points (got {0})")]
    InvalidPointCount(usize),
    #[error("response point {index}: frequency {value} Hz is outside {MIN_RESPONSE_FREQ_HZ}..{MAX_RESPONSE_FREQ_HZ} Hz")]
    InvalidPointFrequency { index: usize, value: f32 },
    #[error(
        "response point {index}: frequencies must be strictly increasing \
         (previous {previous} Hz, got {value} Hz)"
    )]
    NonMonotonicPoints {
        index: usize,
        previous: f32,
        value: f32,
    },
    #[error(
        "response point {index}: gain {value} dB is outside the correction range \
         {MIN_CORRECTION_GAIN_DB}..+{MAX_CORRECTION_BOOST_DB} dB"
    )]
    PointGainOutOfRange { index: usize, value: f32 },
    #[error("room profile id must not be empty")]
    EmptyRoomProfileId,
    #[error("room profile path must be relative (got `{0}`)")]
    AbsoluteRoomPath(String),
    #[error("room profile path must not contain `..` (got `{0}`)")]
    EscapingRoomPath(String),
    #[error("safety headroom {0} dB is outside 0..24 dB")]
    HeadroomOutOfRange(f32),
    #[error("limiter ceiling {0} dBFS is outside -12..0 dBFS")]
    LimiterCeilingOutOfRange(f32),
    #[error("provenance has {0} entries; maximum is {MAX_PROVENANCE_ENTRIES}")]
    TooManyProvenanceEntries(usize),
    #[error("provenance entry {0}: source must not be empty")]
    EmptyProvenanceSource(usize),
    #[error("provenance entry {0}: licence must not be empty")]
    EmptyProvenanceLicence(usize),
    #[error("provenance entry {0}: retrievedAt must not be empty")]
    EmptyProvenanceTimestamp(usize),
    #[error("target: {0}")]
    Target(#[from] TargetError),
    #[error("user EQ: {0}")]
    UserEq(#[from] EqError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// The device/output a profile is bound to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputBinding {
    /// `macos`, `windows`, `linux`, or `any` for a portable profile.
    pub platform: String,
    /// Stable device UID as reported by the platform backend.
    pub device_uid: String,
    /// Native sample rate the profile was designed for.
    pub sample_rate: u32,
    /// Ordered channel labels, for example `["L", "R"]`.
    pub channel_map: Vec<String>,
}

impl OutputBinding {
    /// Create a portable stereo binding.
    pub fn portable(sample_rate: u32) -> Self {
        Self {
            platform: "any".to_string(),
            device_uid: "any".to_string(),
            sample_rate,
            channel_map: vec!["L".to_string(), "R".to_string()],
        }
    }

    fn validate(&self) -> Result<(), ProfileError> {
        if self.platform.trim().is_empty() {
            return Err(ProfileError::EmptyPlatform);
        }
        if self.device_uid.trim().is_empty() {
            return Err(ProfileError::EmptyDeviceUid);
        }
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(ProfileError::InvalidSampleRate(self.sample_rate));
        }
        if self.channel_map.is_empty() || self.channel_map.len() > MAX_OUTPUT_CHANNELS {
            return Err(ProfileError::InvalidChannelCount(self.channel_map.len()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for label in &self.channel_map {
            let trimmed = label.trim();
            if trimmed.is_empty() {
                return Err(ProfileError::EmptyChannelLabel);
            }
            if !seen.insert(trimmed.to_string()) {
                return Err(ProfileError::DuplicateChannelLabel(trimmed.to_string()));
            }
        }
        Ok(())
    }
}

/// A point in an imported response table, in Hz and dB.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponsePoint {
    /// Frequency in Hz.
    pub hz: f32,
    /// Gain/response in dB.
    pub db: f32,
}

/// How an imported headphone correction is represented.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeadphoneCorrectionKind {
    /// Neutrafi parametric bands (`Preamp:` + `Filter:` lines).
    Parametric,
    /// An imported `GraphicEQ:` response, kept as a table.
    Graphic,
    /// A two-column frequency/response table.
    Response,
}

impl HeadphoneCorrectionKind {
    fn label(self) -> &'static str {
        match self {
            Self::Parametric => "parametric",
            Self::Graphic => "graphic",
            Self::Response => "response",
        }
    }
}

/// User-imported headphone correction.
///
/// `source` is the user's file name (never a bundled third-party result);
/// `file_sha256` is the hash of the exact bytes that were imported, so a later
/// re-import can prove it is the same file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadphoneCorrection {
    /// User-supplied model name, for example "My HD 600".
    pub model_name: String,
    /// Where the user got the file (normally its file name).
    pub source: String,
    /// SHA-256 of the original imported file, 64 lowercase hex characters.
    pub file_sha256: String,
    /// Representation of the imported correction.
    pub kind: HeadphoneCorrectionKind,
    /// Parametric bands. Empty for graphic/response corrections.
    #[serde(default)]
    pub bands: Vec<ParametricBand>,
    /// Response-table points. Empty for parametric corrections.
    #[serde(default)]
    pub points: Vec<ResponsePoint>,
    /// Preamp attenuation applied before the bands/table, in dB.
    #[serde(default)]
    pub preamp_db: f32,
}

impl HeadphoneCorrection {
    /// Validate the correction independently of its containing profile.
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.model_name.trim().is_empty() {
            return Err(ProfileError::EmptyModelName);
        }
        if self.source.trim().is_empty() {
            return Err(ProfileError::EmptySource);
        }
        validate_sha256("fileSha256", &self.file_sha256)?;
        if !self.preamp_db.is_finite()
            || self.preamp_db < MIN_CORRECTION_PREAMP_DB
            || self.preamp_db > MAX_CORRECTION_PREAMP_DB
        {
            return Err(ProfileError::CorrectionPreampOutOfRange(self.preamp_db));
        }

        match self.kind {
            HeadphoneCorrectionKind::Parametric => {
                if self.bands.is_empty() || !self.points.is_empty() {
                    return Err(ProfileError::InconsistentCorrection {
                        kind: self.kind.label(),
                        expected: "one or more bands and no points",
                    });
                }
                if self.bands.len() > MAX_CORRECTION_BANDS {
                    return Err(ProfileError::TooManyCorrectionBands(self.bands.len()));
                }
                for (index, band) in self.bands.iter().enumerate() {
                    band.validate(index)
                        .map_err(|source| ProfileError::InvalidCorrectionBand { index, source })?;
                    if band.kind.uses_gain() {
                        validate_gain(index, band.gain_db)?;
                    }
                }
            }
            HeadphoneCorrectionKind::Graphic | HeadphoneCorrectionKind::Response => {
                if self.points.is_empty() || !self.bands.is_empty() {
                    return Err(ProfileError::InconsistentCorrection {
                        kind: self.kind.label(),
                        expected: "one or more points and no bands",
                    });
                }
                validate_points(&self.points)?;
            }
        }
        Ok(())
    }

    /// Largest positive gain in the correction. Useful for setting safety
    /// headroom (the static attenuation should cancel this boost).
    pub fn suggested_headroom_db(&self) -> f32 {
        let mut max = 0.0_f32;
        for band in &self.bands {
            if band.enabled && band.kind.uses_gain() {
                max = max.max(band.gain_db);
            }
        }
        for point in &self.points {
            max = max.max(point.db);
        }
        max.clamp(0.0, 24.0)
    }

    /// Build the runtime EQ document for a parametric correction. Returns
    /// `None` for table-based imports, which the correction stage must fit or
    /// convolve instead.
    pub fn to_global_eq(&self) -> Option<GlobalEq> {
        if self.kind != HeadphoneCorrectionKind::Parametric {
            return None;
        }
        let eq = GlobalEq {
            preamp_db: self.preamp_db,
            parametric: nf_eq::ParametricEq {
                bands: self.bands.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        Some(eq)
    }

    /// Log-frequency interpolation inside the imported range. Returns `None`
    /// outside it: Neutrafi never extrapolates an imported correction.
    pub fn point_response_db(&self, frequency_hz: f32) -> Option<f32> {
        if self.kind == HeadphoneCorrectionKind::Parametric
            || self.points.len() < 2
            || !frequency_hz.is_finite()
        {
            return None;
        }
        let first = self.points.first()?;
        let last = self.points.last()?;
        if frequency_hz < first.hz || frequency_hz > last.hz {
            return None;
        }
        for point in &self.points {
            if (point.hz - frequency_hz).abs() < 1e-4 {
                return Some(point.db);
            }
        }
        for pair in self.points.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if frequency_hz >= low.hz && frequency_hz <= high.hz {
                let span = (high.hz / low.hz).ln();
                if span.abs() < f32::EPSILON {
                    return Some(high.db);
                }
                let t = (frequency_hz / low.hz).ln() / span;
                return Some(low.db + (high.db - low.db) * t);
            }
        }
        None
    }
}

/// Reference to a room-correction document, plus the executable filter bands
/// the dedicated Correction stage applies.
///
/// `path`/`sha256` still point at the authoritative `nf-room` document (which
/// owns measurements, target and verification). The `bands`/`preamp_db` fields
/// are the compiled design carried by the profile so the live processing path
/// does not need to parse the room document on the audio thread. Older profiles
/// without these fields load as a reference-only room correction; legacy
/// mirrors are migrated out of `tone.userEq` when they are tagged as room data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRef {
    /// Delay applied to the earlier arriving channel, in milliseconds.
    #[serde(default)]
    pub channel_delay_ms: ChannelDelayMs,
    /// Room profile id.
    pub profile_id: String,
    /// Relative path from the profile directory to the room document.
    pub path: String,
    /// SHA-256 of the referenced room document.
    pub sha256: String,
    /// Executable peaking/shelf bands for the dedicated Correction stage.
    #[serde(default)]
    pub bands: Vec<ParametricBand>,
    /// Designed attenuation (≤ 0) applied by the Correction stage.
    #[serde(default)]
    pub preamp_db: f32,
    /// Room target the bands were designed toward. `None` for corrections
    /// designed before room targets existed; those used the legacy Preference
    /// parameters kept in `tone.target`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<RoomTarget>,
    /// Targets the user saved by name for this room, to switch without
    /// measuring again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_targets: Vec<SavedRoomTarget>,
}

impl RoomRef {
    fn validate(&self) -> Result<(), ProfileError> {
        if !self.channel_delay_ms.is_valid() {
            return Err(ProfileError::InvalidChannelDelay);
        }
        if self.profile_id.trim().is_empty() {
            return Err(ProfileError::EmptyRoomProfileId);
        }
        if self.path.trim().is_empty() {
            return Err(ProfileError::AbsoluteRoomPath(self.path.clone()));
        }
        if is_absolute_or_prefixed(&self.path) {
            return Err(ProfileError::AbsoluteRoomPath(self.path.clone()));
        }
        let path = Path::new(&self.path);
        if path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(ProfileError::EscapingRoomPath(self.path.clone()));
        }
        validate_sha256("sha256", &self.sha256)?;
        if self.bands.len() > MAX_CORRECTION_BANDS {
            return Err(ProfileError::TooManyCorrectionBands(self.bands.len()));
        }
        for (index, band) in self.bands.iter().enumerate() {
            band.validate(index)
                .map_err(|source| ProfileError::InvalidCorrectionBand { index, source })?;
            if band.kind.uses_gain() {
                validate_gain(index, band.gain_db)?;
            }
        }
        if !self.preamp_db.is_finite()
            || self.preamp_db < MIN_CORRECTION_PREAMP_DB
            || self.preamp_db > MAX_CORRECTION_PREAMP_DB
        {
            return Err(ProfileError::CorrectionPreampOutOfRange(self.preamp_db));
        }
        if let Some(target) = &self.target {
            target.validate()?;
        }
        if self.saved_targets.len() > MAX_SAVED_ROOM_TARGETS {
            return Err(ProfileError::TooManySavedRoomTargets(
                self.saved_targets.len(),
            ));
        }
        let mut names: Vec<&str> = Vec::with_capacity(self.saved_targets.len());
        for saved in &self.saved_targets {
            let name = saved.name.trim();
            if name.is_empty() || name.chars().count() > MAX_SAVED_ROOM_TARGET_NAME_CHARS {
                return Err(ProfileError::InvalidSavedRoomTargetName(saved.name.clone()));
            }
            if names.contains(&name) {
                return Err(ProfileError::DuplicateSavedRoomTargetName(name.to_string()));
            }
            names.push(name);
            saved.target.validate()?;
        }
        Ok(())
    }
}

/// A room target saved under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRoomTarget {
    /// Name shown in menus, 1–64 characters after trimming.
    pub name: String,
    /// The saved target.
    pub target: RoomTarget,
}

/// Per-channel alignment delay in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDelayMs {
    #[serde(default)]
    pub left: f32,
    #[serde(default)]
    pub right: f32,
}

impl ChannelDelayMs {
    pub fn is_valid(self) -> bool {
        [self.left, self.right]
            .iter()
            .all(|v| v.is_finite() && (0.0..=20.0).contains(v))
            && (self.left == 0.0 || self.right == 0.0)
    }
}

/// What the Correction stage applies. Room and headphone correction are
/// mutually exclusive, matching the one-correction-per-profile rule.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum Correction {
    /// No correction.
    #[default]
    None,
    /// Imported headphone correction.
    Headphone(HeadphoneCorrection),
    /// Reference to a room-correction document.
    Room(RoomRef),
}

impl Correction {
    /// Validate the active correction.
    pub fn validate(&self) -> Result<(), ProfileError> {
        match self {
            Self::None => Ok(()),
            Self::Headphone(correction) => correction.validate(),
            Self::Room(room) => room.validate(),
        }
    }

    /// Executable biquad bands for the dedicated Correction stage.
    pub fn bands(&self) -> &[ParametricBand] {
        match self {
            Self::None => &[],
            Self::Headphone(correction) => &correction.bands,
            Self::Room(room) => &room.bands,
        }
    }

    /// Designed attenuation in dB (≤ 0).
    pub fn preamp_db(&self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Headphone(correction) => correction.preamp_db,
            Self::Room(room) => room.preamp_db,
        }
    }

    /// Whether this profile actually carries a correction.
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

/// A reference to a target preset plus optional slider/shape overrides.
///
/// Omitting `params`/`shape` uses the preset's documented defaults, which is
/// what the UI stores when the user has not moved a slider.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetRef {
    /// Named preset.
    pub preset: TargetPreset,
    /// Slider overrides; `None` means the preset defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<TargetParams>,
    /// Shape overrides; `None` means the preset defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<TargetShape>,
}

impl TargetRef {
    /// Reference a preset without overrides.
    pub fn from_preset(preset: TargetPreset) -> Self {
        Self {
            preset,
            params: None,
            shape: None,
        }
    }

    /// Reference a preset with explicit slider values.
    pub fn with_params(preset: TargetPreset, params: TargetParams) -> Self {
        Self {
            preset,
            params: Some(params),
            shape: None,
        }
    }

    /// Slider values, falling back to the preset defaults.
    pub fn resolved_params(&self) -> TargetParams {
        self.params.unwrap_or_else(|| self.preset.params())
    }

    /// Shape values, falling back to the preset defaults.
    pub fn resolved_shape(&self) -> TargetShape {
        self.shape.unwrap_or_else(|| self.preset.shape())
    }

    /// Validate the resolved slider and shape values.
    pub fn validate(&self) -> Result<(), ProfileError> {
        self.resolved_params().validate()?;
        self.resolved_shape().validate()?;
        Ok(())
    }

    /// Resolved response at one frequency.
    pub fn response_db(&self, frequency_hz: f64) -> f64 {
        nf_target::response_db_with_shape(
            &self.resolved_params(),
            &self.resolved_shape(),
            frequency_hz,
        )
    }
}

/// Tone stage: the preference target plus the user's own EQ.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tone {
    /// Preference target reference.
    pub target: TargetRef,
    /// User EQ, using the existing `nf-eq` document and its ±24 dB limits.
    pub user_eq: GlobalEq,
}

impl Tone {
    fn validate(&self) -> Result<(), ProfileError> {
        self.target.validate()?;
        self.user_eq.validate()?;
        Ok(())
    }
}

/// Safety stage: static headroom, automatic gain, and limiter ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Safety {
    /// Static attenuation applied before the correction/tone chain, in dB.
    pub headroom_db: f32,
    /// Recompute headroom from the largest boost when settings change.
    pub auto_gain: bool,
    /// Limiter ceiling in dBFS, at or below 0.
    pub limiter_ceiling_dbfs: f32,
}

impl Default for Safety {
    fn default() -> Self {
        Self {
            headroom_db: 0.0,
            auto_gain: true,
            limiter_ceiling_dbfs: -0.3,
        }
    }
}

impl Safety {
    fn validate(&self) -> Result<(), ProfileError> {
        if !self.headroom_db.is_finite() || !(0.0..=24.0).contains(&self.headroom_db) {
            return Err(ProfileError::HeadroomOutOfRange(self.headroom_db));
        }
        if !self.limiter_ceiling_dbfs.is_finite()
            || !(-12.0..=0.0).contains(&self.limiter_ceiling_dbfs)
        {
            return Err(ProfileError::LimiterCeilingOutOfRange(
                self.limiter_ceiling_dbfs,
            ));
        }
        Ok(())
    }
}

/// Playback latency mode. Changing mode rebuilds the chain at silence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LatencyMode {
    /// IIR only, no added latency.
    #[default]
    ZeroLatency,
    /// Moderate latency with more phase flexibility.
    Balanced,
    /// Linear-phase FIR; highest latency.
    LinearPhase,
}

/// Where a correction or curve came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvenanceEntry {
    /// Source description; for imports this is the user file and model.
    pub source: String,
    /// Licence/terms note, for example "user-supplied; source terms apply".
    pub licence: String,
    /// ISO-8601 retrieval timestamp.
    pub retrieved_at: String,
    /// SHA-256 of the source document.
    pub sha256: String,
}

impl ProvenanceEntry {
    fn validate(&self, index: usize) -> Result<(), ProfileError> {
        if self.source.trim().is_empty() {
            return Err(ProfileError::EmptyProvenanceSource(index));
        }
        if self.licence.trim().is_empty() {
            return Err(ProfileError::EmptyProvenanceLicence(index));
        }
        if self.retrieved_at.trim().is_empty() {
            return Err(ProfileError::EmptyProvenanceTimestamp(index));
        }
        validate_sha256("sha256", &self.sha256)
    }
}

/// The complete Profile document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// On-disk schema version.
    pub schema_version: u32,
    /// Document kind, always [`PROFILE_KIND`].
    pub kind: String,
    /// Stable profile id.
    pub id: String,
    /// User-visible name.
    pub name: String,
    /// Output/device binding.
    pub output: OutputBinding,
    /// Active correction.
    pub correction: Correction,
    /// Tone stage.
    pub tone: Tone,
    /// Safety stage.
    pub safety: Safety,
    /// Latency mode.
    pub latency_mode: LatencyMode,
    /// Provenance for correction/curve data.
    #[serde(default)]
    pub provenance: Vec<ProvenanceEntry>,
    /// Unknown top-level fields, preserved for forward compatibility.
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl Profile {
    /// Validate the complete document.
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ProfileError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: SCHEMA_VERSION,
            });
        }
        if self.kind != PROFILE_KIND {
            return Err(ProfileError::InvalidKind(self.kind.clone()));
        }
        if self.id.trim().is_empty() {
            return Err(ProfileError::EmptyId);
        }
        if self.name.trim().is_empty() {
            return Err(ProfileError::EmptyName);
        }
        self.output.validate()?;
        self.correction.validate()?;
        self.tone.validate()?;
        self.safety.validate()?;
        if self.provenance.len() > MAX_PROVENANCE_ENTRIES {
            return Err(ProfileError::TooManyProvenanceEntries(
                self.provenance.len(),
            ));
        }
        for (index, entry) in self.provenance.iter().enumerate() {
            entry.validate(index)?;
        }
        Ok(())
    }

    /// Parse, migrate and validate a profile from JSON text.
    pub fn from_json(text: &str) -> Result<Self, ProfileError> {
        let value: Value = serde_json::from_str(text)?;
        Self::from_value(value)
    }

    /// Parse, migrate and validate a profile from an already-parsed JSON value.
    pub fn from_value(mut value: Value) -> Result<Self, ProfileError> {
        let version = value
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .ok_or(ProfileError::MissingSchemaVersion)?;
        let version = u32::try_from(version).unwrap_or(u32::MAX);
        if version > SCHEMA_VERSION {
            return Err(ProfileError::UnsupportedSchemaVersion {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }
        migrate_value(&mut value, version)?;
        let profile: Self = serde_json::from_value(value)?;
        profile.validate()?;
        Ok(profile)
    }

    /// Validate and serialise to compact JSON.
    pub fn to_json(&self) -> Result<String, ProfileError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }

    /// Validate and serialise to pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, ProfileError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Load and validate a profile from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ProfileError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(&text)
    }

    /// Validate and write a profile to disk.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ProfileError> {
        let text = self.to_json_pretty()?;
        std::fs::write(path, format!("{text}\n"))?;
        Ok(())
    }
}

/// Migration hook for older documents.
///
/// This build only knows schema version 1, so any older version has no path
/// yet. When the schema is bumped, add an arm that rewrites `value` to the next
/// version and increments the loop variable; [`Profile::from_value`] calls this
/// before deserialising.
pub fn migrate_value(value: &mut Value, from_version: u32) -> Result<(), ProfileError> {
    if from_version > SCHEMA_VERSION {
        return Err(ProfileError::UnsupportedSchemaVersion {
            found: from_version,
            supported: SCHEMA_VERSION,
        });
    }
    let mut version = from_version;
    while version < SCHEMA_VERSION {
        version = migrate_one_step(version, value)?;
    }
    let object = value
        .as_object_mut()
        .ok_or_else(|| ProfileError::InvalidKind("(not an object)".to_string()))?;
    object.insert("schemaVersion".to_string(), json!(SCHEMA_VERSION));

    // Same-version compatibility migration: early room saves mirrored the
    // designed bands into `tone.userEq`. Bands explicitly tagged as room /
    // headphone correction are moved to the dedicated `correction` field.
    // Untagged user EQ is never touched.
    migrate_tagged_correction_bands(value);
    Ok(())
}

/// Move correction-tagged bands out of `tone.userEq` into `correction.bands`.
///
/// This is intentionally conservative: only bands carrying an explicit
/// `source`/`origin`/`tag` of `room`, `headphone` or `correction` (or a
/// `"correction": true` marker) move. Old mirrors written before tagging was
/// introduced are indistinguishable from user edits, so they stay in
/// `tone.userEq` exactly as before.
fn migrate_tagged_correction_bands(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };

    // Read-only phase: identify the correction mode and snapshot the user EQ
    // metadata we need before mutating either object.
    let (mode, kind) = {
        let Some(correction) = object.get("correction").and_then(Value::as_object) else {
            return;
        };
        (
            correction
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            correction
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("parametric")
                .to_string(),
        )
    };
    if mode != "room" && mode != "headphone" {
        return;
    }
    if mode == "headphone" && kind != "parametric" {
        // Graphic/response imports keep their response points; adding biquad
        // bands would violate the document's consistency rules.
        return;
    }

    let (bands, user_preamp, graphic_flat) = {
        let Some(tone) = object.get("tone") else {
            return;
        };
        let Some(user_eq) = tone.get("userEq").and_then(Value::as_object) else {
            return;
        };
        let Some(bands) = user_eq
            .get("parametric")
            .and_then(|parametric| parametric.get("bands"))
            .and_then(Value::as_array)
        else {
            return;
        };
        let user_preamp = user_eq
            .get("preampDb")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let graphic_flat = user_eq
            .get("graphic")
            .and_then(|graphic| graphic.get("bandsDb"))
            .and_then(Value::as_array)
            .map(|gains| {
                gains
                    .iter()
                    .all(|gain| gain.as_f64().map(f64::abs).unwrap_or(0.0) < 0.001)
            })
            .unwrap_or(true);
        (bands.clone(), user_preamp, graphic_flat)
    };

    let mut kept = Vec::with_capacity(bands.len());
    let mut moved = Vec::new();
    for mut band in bands {
        if band_is_correction_tagged(&band) {
            strip_correction_tag(&mut band);
            moved.push(band);
        } else {
            kept.push(band);
        }
    }
    if moved.is_empty() {
        return;
    }
    let move_preamp = graphic_flat && kept.is_empty() && user_preamp < -0.0001;

    // Write phase 1: append the tagged bands to the dedicated correction field.
    {
        let Some(correction) = object.get_mut("correction").and_then(Value::as_object_mut) else {
            return;
        };
        let destination = correction
            .entry("bands")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(destination_bands) = destination.as_array_mut() {
            destination_bands.extend(moved);
        }
        if move_preamp {
            let current = correction
                .get("preampDb")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            correction.insert("preampDb".to_string(), json!(current.min(user_preamp)));
        }
    }

    // Write phase 2: remove the moved bands from the user EQ (and move the
    // mirrored preamp only when the whole user EQ was the mirror).
    {
        let Some(tone) = object.get_mut("tone") else {
            return;
        };
        let Some(user_eq) = tone.get_mut("userEq").and_then(Value::as_object_mut) else {
            return;
        };
        if let Some(parametric) = user_eq.get_mut("parametric").and_then(Value::as_object_mut) {
            parametric.insert("bands".to_string(), Value::Array(kept));
        }
        if move_preamp {
            user_eq.insert("preampDb".to_string(), json!(0.0));
        }
    }
}

fn band_is_correction_tagged(band: &Value) -> bool {
    let Some(object) = band.as_object() else {
        return false;
    };
    if object
        .get("correction")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return true;
    }
    for key in ["source", "origin", "tag", "correctionSource"] {
        if let Some(value) = object.get(key).and_then(Value::as_str) {
            let value = value.trim().to_ascii_lowercase();
            if matches!(
                value.as_str(),
                "room" | "headphone" | "correction" | "correction.stage"
            ) {
                return true;
            }
        }
    }
    false
}

fn strip_correction_tag(band: &mut Value) {
    if let Some(object) = band.as_object_mut() {
        for key in ["source", "origin", "tag", "correctionSource", "correction"] {
            object.remove(key);
        }
    }
}

/// Apply one version-to-version migration.
///
/// This is the single place to add a schema bump. It currently has no older
/// published formats to interpret, so every step returns an error instead of
/// guessing. A future version would rewrite `value` and return `version + 1`.
fn migrate_one_step(version: u32, _value: &mut Value) -> Result<u32, ProfileError> {
    Err(ProfileError::NoMigrationPath(version))
}

/// Migrate a JSON document to the current schema and return canonical JSON.
///
/// This is the public migration entry point used by import/export tooling. It
/// also validates the migrated document.
pub fn migrate_json(text: &str) -> Result<String, ProfileError> {
    let value: Value = serde_json::from_str(text)?;
    let version = value
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .ok_or(ProfileError::MissingSchemaVersion)?;
    let version = u32::try_from(version).unwrap_or(u32::MAX);
    let mut value = value;
    migrate_value(&mut value, version)?;
    let profile: Profile = serde_json::from_value(value)?;
    profile.to_json_pretty()
}

fn validate_sha256(field: &'static str, value: &str) -> Result<(), ProfileError> {
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(ProfileError::InvalidSha256 {
            field,
            value: value.to_string(),
        })
    }
}

fn validate_gain(index: usize, value: f32) -> Result<(), ProfileError> {
    if !(MIN_CORRECTION_GAIN_DB..=MAX_CORRECTION_BOOST_DB).contains(&value) {
        return Err(ProfileError::CorrectionBandGainOutOfRange { index, value });
    }
    Ok(())
}

fn validate_points(points: &[ResponsePoint]) -> Result<(), ProfileError> {
    if points.len() < 2 || points.len() > MAX_CORRECTION_POINTS {
        return Err(ProfileError::InvalidPointCount(points.len()));
    }
    for (index, point) in points.iter().enumerate() {
        if !point.hz.is_finite()
            || !(MIN_RESPONSE_FREQ_HZ..=MAX_RESPONSE_FREQ_HZ).contains(&point.hz)
        {
            return Err(ProfileError::InvalidPointFrequency {
                index,
                value: point.hz,
            });
        }
        if index > 0 {
            let previous = points[index - 1].hz;
            if point.hz <= previous {
                return Err(ProfileError::NonMonotonicPoints {
                    index,
                    previous,
                    value: point.hz,
                });
            }
        }
        if !point.db.is_finite()
            || point.db < MIN_CORRECTION_GAIN_DB
            || point.db > MAX_CORRECTION_BOOST_DB
        {
            return Err(ProfileError::PointGainOutOfRange {
                index,
                value: point.db,
            });
        }
    }
    Ok(())
}

fn is_absolute_or_prefixed(path: &str) -> bool {
    if Path::new(path).is_absolute() || path.starts_with('/') || path.starts_with('\\') {
        return true;
    }
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Public source repository, shared by the desktop app and the plugin.
// TODO(owner): confirm the public source URL (AGPL §13)
pub const SOURCE_URL: &str = "https://github.com/neutrafi/neutrafi";

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::{Channel, FilterKind};
    use nf_target::TargetPreset;
    use proptest::prelude::*;

    const EXAMPLE: &str = include_str!("../../../fixtures/profiles/example-profile.json");

    fn env_cases(default: u32) -> u32 {
        std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    #[derive(Debug, Clone)]
    enum TextMutation {
        Flip(usize, u8),
        Truncate(usize),
        Insert(usize, String),
        DuplicateLine(usize),
        DeleteLine(usize),
        Separator(usize, String),
    }

    fn text_mutation() -> impl Strategy<Value = TextMutation> {
        prop_oneof![
            (any::<usize>(), any::<u8>()).prop_map(|(at, byte)| TextMutation::Flip(at, byte)),
            any::<usize>().prop_map(TextMutation::Truncate),
            (
                any::<usize>(),
                prop::sample::select(vec![
                    "NaN",
                    "inf",
                    "-inf",
                    "1e309",
                    "999999999999",
                    "\n",
                    " ",
                    ",",
                    ";",
                    "[",
                    "\"",
                    "null",
                    "\\u0000",
                ]),
            )
                .prop_map(|(at, token)| TextMutation::Insert(at, token.to_string())),
            any::<usize>().prop_map(TextMutation::DuplicateLine),
            any::<usize>().prop_map(TextMutation::DeleteLine),
            (
                any::<usize>(),
                prop::sample::select(vec![",", ";", "\t", " ", "\u{00a0}", "|"]),
            )
                .prop_map(|(at, separator)| TextMutation::Separator(at, separator.to_string())),
        ]
    }

    fn apply_text_mutation(text: String, mutation: &TextMutation) -> String {
        match mutation {
            TextMutation::Flip(at, byte) => {
                let mut bytes = text.into_bytes();
                if !bytes.is_empty() {
                    let index = at % bytes.len();
                    bytes[index] ^= byte;
                }
                String::from_utf8_lossy(&bytes).into_owned()
            }
            TextMutation::Truncate(at) => {
                let bytes = text.into_bytes();
                let cut = at % (bytes.len() + 1);
                String::from_utf8_lossy(&bytes[..cut]).into_owned()
            }
            TextMutation::Insert(at, token) => {
                let mut bytes = text.into_bytes();
                let index = at % (bytes.len() + 1);
                bytes.splice(index..index, token.bytes());
                String::from_utf8_lossy(&bytes).into_owned()
            }
            TextMutation::DuplicateLine(at) => {
                let mut lines: Vec<&str> = text.lines().collect();
                if lines.is_empty() {
                    return text;
                }
                let index = at % lines.len();
                let duplicate = lines[index];
                lines.insert(index, duplicate);
                let mut out = lines.join("\n");
                out.push('\n');
                out
            }
            TextMutation::DeleteLine(at) => {
                let mut lines: Vec<&str> = text.lines().collect();
                if lines.is_empty() {
                    return text;
                }
                let index = at % lines.len();
                lines.remove(index);
                lines.join("\n")
            }
            TextMutation::Separator(at, separator) => {
                let separators = text
                    .chars()
                    .filter(|ch| matches!(ch, ',' | ';' | '\t' | ' '))
                    .count();
                if separators == 0 {
                    return text;
                }
                let target = at % separators;
                let mut result = String::with_capacity(text.len() + separator.len());
                let mut ordinal = 0;
                for ch in text.chars() {
                    if matches!(ch, ',' | ';' | '\t' | ' ') {
                        if ordinal == target {
                            result.push_str(separator);
                        } else {
                            result.push(ch);
                        }
                        ordinal += 1;
                    } else {
                        result.push(ch);
                    }
                }
                result
            }
        }
    }

    fn mutated_text(sample: &str) -> impl Strategy<Value = String> {
        let sample = sample.to_string();
        prop::collection::vec(text_mutation(), 0..=4).prop_map(move |mutations| {
            mutations.iter().fold(sample.clone(), |text, mutation| {
                apply_text_mutation(text, mutation)
            })
        })
    }

    fn json_key() -> impl Strategy<Value = String> {
        prop_oneof![
            prop::sample::select(vec![
                "schemaVersion",
                "kind",
                "id",
                "name",
                "output",
                "correction",
                "tone",
                "safety",
                "provenance",
                "bands",
                "points",
                "target",
                "savedTargets",
                "custom",
                "userEq",
                "mode",
            ])
            .prop_map(str::to_string),
            "[a-zA-Z_][a-zA-Z0-9_]{0,12}".prop_map(|value| value),
        ]
    }

    fn json_value(depth: u32) -> BoxedStrategy<Value> {
        if depth == 0 {
            prop_oneof![
                Just(Value::Null),
                any::<bool>().prop_map(Value::Bool),
                any::<i64>().prop_map(Value::from),
                any::<f64>()
                    .prop_filter("finite", |value| value.is_finite())
                    .prop_map(Value::from),
                "[a-zA-Z0-9 _./:-]{0,40}".prop_map(Value::String),
            ]
            .boxed()
        } else {
            prop_oneof![
                json_value(0),
                prop::collection::vec(json_value(depth - 1), 0..=4).prop_map(Value::Array),
                prop::collection::vec((json_key(), json_value(depth - 1)), 0..=5)
                    .prop_map(|entries| Value::Object(entries.into_iter().collect())),
            ]
            .boxed()
        }
    }

    fn next_byte(seed: &[u8], cursor: &mut usize) -> u8 {
        let byte = seed.get(*cursor).copied().unwrap_or(0);
        *cursor += 1;
        byte
    }

    fn mutate_json_value(value: &mut Value, seed: &[u8]) {
        let mut cursor = 0usize;
        mutate_json_value_at(value, seed, &mut cursor);
    }

    fn mutate_json_value_at(value: &mut Value, seed: &[u8], cursor: &mut usize) {
        match value {
            Value::Object(map) if !map.is_empty() => {
                let keys: Vec<String> = map.keys().cloned().collect();
                let key = keys[usize::from(next_byte(seed, cursor)) % keys.len()].clone();
                match next_byte(seed, cursor) % 5 {
                    0 => {
                        map.remove(&key);
                    }
                    1 => {
                        map.insert(key, Value::String("changed".to_string()));
                    }
                    _ => {
                        if next_byte(seed, cursor).is_multiple_of(2) {
                            map.insert(key.clone(), leaf_value(next_byte(seed, cursor)));
                        } else if let Some(entry) = map.get_mut(&key) {
                            mutate_json_value_at(entry, seed, cursor);
                        }
                    }
                }
            }
            Value::Array(items) if !items.is_empty() => {
                let index = usize::from(next_byte(seed, cursor)) % items.len();
                if next_byte(seed, cursor).is_multiple_of(4) {
                    items.remove(index);
                } else {
                    mutate_json_value_at(&mut items[index], seed, cursor);
                }
            }
            _ => {
                *value = leaf_value(next_byte(seed, cursor));
            }
        }
    }

    fn leaf_value(selector: u8) -> Value {
        match selector % 10 {
            0 => Value::Null,
            1 => Value::Bool(true),
            2 => Value::Bool(false),
            3 => Value::from(-1_i64),
            4 => Value::from(1e308_f64),
            5 => Value::from(f64::MIN_POSITIVE),
            6 => Value::from("NaN"),
            7 => Value::Array(Vec::new()),
            8 => Value::Object(serde_json::Map::new()),
            _ => Value::from("inf"),
        }
    }

    fn example_profile() -> Profile {
        Profile::from_json(EXAMPLE).expect("example profile")
    }

    fn example_json_value() -> Value {
        serde_json::from_str(EXAMPLE).expect("example JSON")
    }

    #[test]
    fn example_profile_fixture_is_valid_and_round_trips() {
        let profile = example_profile();
        assert_eq!(profile.schema_version, SCHEMA_VERSION);
        assert_eq!(profile.kind, PROFILE_KIND);
        assert_eq!(profile.latency_mode, LatencyMode::ZeroLatency);
        assert!(matches!(profile.correction, Correction::Headphone(_)));

        let json = profile.to_json_pretty().expect("serialize");
        let reparsed = Profile::from_json(&json).expect("reparse");
        assert_eq!(profile, reparsed);
    }

    #[test]
    fn unknown_top_level_fields_are_preserved() {
        let mut value = example_json_value();
        value
            .as_object_mut()
            .unwrap()
            .insert("futureField".to_string(), json!({"answer": 42}));
        let profile = Profile::from_value(value).expect("profile");
        assert_eq!(
            profile.extra.get("futureField"),
            Some(&json!({"answer": 42}))
        );
        let json = profile.to_json().expect("serialize");
        assert!(json.contains("futureField"), "{json}");
        assert!(json.contains("\"answer\":42"), "{json}");
    }

    #[test]
    fn newer_schema_is_rejected() {
        let mut value = example_json_value();
        value
            .as_object_mut()
            .unwrap()
            .insert("schemaVersion".to_string(), json!(2));
        let error = Profile::from_value(value).unwrap_err();
        assert!(matches!(
            error,
            ProfileError::UnsupportedSchemaVersion {
                found: 2,
                supported: 1
            }
        ));
    }

    #[test]
    fn missing_schema_is_rejected() {
        let mut value = example_json_value();
        value.as_object_mut().unwrap().remove("schemaVersion");
        let error = Profile::from_value(value).unwrap_err();
        assert!(matches!(error, ProfileError::MissingSchemaVersion));
    }

    #[test]
    fn older_schema_has_no_migration_yet() {
        let mut value = example_json_value();
        value
            .as_object_mut()
            .unwrap()
            .insert("schemaVersion".to_string(), json!(0));
        let error = Profile::from_value(value).unwrap_err();
        assert!(matches!(error, ProfileError::NoMigrationPath(0)));
        assert!(error.to_string().contains("no migration path"));
    }

    #[test]
    fn migrate_json_is_current_and_idempotent() {
        let canonical = migrate_json(EXAMPLE).expect("migrate");
        let profile = Profile::from_json(&canonical).expect("reparse");
        assert_eq!(profile, example_profile());
    }

    #[test]
    fn identity_fields_are_required() {
        let mut profile = example_profile();
        profile.id.clear();
        assert!(profile.validate().is_err());
        profile.id = "prf_x".to_string();
        profile.name = "  ".to_string();
        assert!(profile.validate().is_err());
        profile.name = "Profile".to_string();
        profile.kind = "neutrafi.notAProfile".to_string();
        assert!(profile.validate().is_err());
    }

    #[test]
    fn output_binding_validation() {
        let mut profile = example_profile();
        profile.output.sample_rate = 0;
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::InvalidSampleRate(0))
        ));
        profile.output.sample_rate = 48_000;
        profile.output.channel_map = vec!["L".into(), "L".into()];
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::DuplicateChannelLabel(_))
        ));
        profile.output.channel_map = Vec::new();
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::InvalidChannelCount(0))
        ));
    }

    #[test]
    fn correction_caps_are_enforced() {
        let mut profile = example_profile();
        if let Correction::Headphone(correction) = &mut profile.correction {
            correction.bands[0].gain_db = MAX_CORRECTION_BOOST_DB + 0.1;
        }
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::CorrectionBandGainOutOfRange { .. })
        ));

        let mut profile = example_profile();
        if let Correction::Headphone(correction) = &mut profile.correction {
            correction.bands[0].gain_db = MIN_CORRECTION_GAIN_DB - 0.1;
        }
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::CorrectionBandGainOutOfRange { .. })
        ));
    }

    #[test]
    fn correction_preamp_is_attenuation_only() {
        let mut profile = example_profile();
        if let Correction::Headphone(correction) = &mut profile.correction {
            correction.preamp_db = 1.0;
        }
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::CorrectionPreampOutOfRange(1.0))
        ));
        if let Correction::Headphone(correction) = &mut profile.correction {
            correction.preamp_db = -48.0;
        }
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::CorrectionPreampOutOfRange(-48.0))
        ));
    }

    #[test]
    fn sha256_fields_are_checked() {
        let mut profile = example_profile();
        if let Correction::Headphone(correction) = &mut profile.correction {
            correction.file_sha256 = "not-a-hash".to_string();
        }
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::InvalidSha256 {
                field: "fileSha256",
                ..
            })
        ));
    }

    #[test]
    fn room_reference_must_be_relative_and_safe() {
        let mut profile = example_profile();
        profile.correction = Correction::Room(RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_1".to_string(),
            path: "/absolute/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands: Vec::new(),
            preamp_db: 0.0,
            target: None,
            saved_targets: Vec::new(),
        });
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::AbsoluteRoomPath(_))
        ));

        profile.correction = Correction::Room(RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_1".to_string(),
            path: "../escape/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands: Vec::new(),
            preamp_db: 0.0,
            target: None,
            saved_targets: Vec::new(),
        });
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::EscapingRoomPath(_))
        ));

        profile.correction = Correction::Room(RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_1".to_string(),
            path: "room/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands: Vec::new(),
            preamp_db: 0.0,
            target: None,
            saved_targets: Vec::new(),
        });
        assert!(profile.validate().is_ok());
    }

    fn legacy_room_profile(tagged: bool) -> Profile {
        let mut value: Value = serde_json::from_str(EXAMPLE).expect("fixture");
        value["correction"] = json!({
            "mode": "room",
            "profileId": "rm_legacy",
            "path": "room/rm_legacy/profile.json",
            "sha256": "a".repeat(64)
        });
        value["tone"]["userEq"]["preampDb"] = json!(-4.0);
        let mut band = json!({
            "enabled": true,
            "kind": "peaking",
            "frequencyHz": 80.0,
            "gainDb": -3.0,
            "q": 2.0,
            "channel": "both"
        });
        if tagged {
            band["source"] = json!("room");
        }
        value["tone"]["userEq"]["parametric"]["bands"] = json!([band]);
        Profile::from_value(value).expect("legacy room profile")
    }

    #[test]
    fn room_delay_round_trips_and_legacy_defaults_to_zero() {
        let mut profile = legacy_room_profile(false);
        let Correction::Room(room) = &mut profile.correction else {
            panic!("room")
        };
        assert_eq!(room.channel_delay_ms, ChannelDelayMs::default());
        room.channel_delay_ms = ChannelDelayMs {
            left: 1.25,
            right: 0.0,
        };
        let loaded = Profile::from_json(&profile.to_json().unwrap()).unwrap();
        assert_eq!(loaded.correction, profile.correction);
        let Correction::Room(room) = &mut profile.correction else {
            panic!("room")
        };
        room.channel_delay_ms.right = 1.0;
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::InvalidChannelDelay)
        ));
    }

    #[test]
    fn tagged_room_bands_migrate_out_of_user_eq() {
        let profile = legacy_room_profile(true);
        let Correction::Room(room) = &profile.correction else {
            panic!("expected room correction");
        };
        assert_eq!(room.bands.len(), 1);
        assert_eq!(room.bands[0].frequency_hz, 80.0);
        assert!((room.preamp_db + 4.0).abs() < 1e-6);
        assert!(profile.tone.user_eq.parametric.bands.is_empty());
        assert!(profile.tone.user_eq.preamp_db.abs() < 1e-6);
        profile.validate().expect("migrated profile validates");
    }

    #[test]
    fn untagged_user_eq_is_left_alone() {
        let profile = legacy_room_profile(false);
        let Correction::Room(room) = &profile.correction else {
            panic!("expected room correction");
        };
        assert!(room.bands.is_empty());
        assert_eq!(profile.tone.user_eq.parametric.bands.len(), 1);
        assert!((profile.tone.user_eq.preamp_db + 4.0).abs() < 1e-6);
    }

    #[test]
    fn room_bands_are_capped_and_validated() {
        let mut profile = example_profile();
        profile.correction = Correction::Room(RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_1".to_string(),
            path: "room/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 100.0,
                gain_db: 6.5,
                q: 1.0,
                channel: Channel::Both,
            }],
            preamp_db: 0.0,
            target: None,
            saved_targets: Vec::new(),
        });
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::CorrectionBandGainOutOfRange { .. })
        ));
        if let Correction::Room(room) = &mut profile.correction {
            room.bands[0].gain_db = 3.0;
            room.preamp_db = 1.0;
        }
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::CorrectionPreampOutOfRange(1.0))
        ));
    }

    fn room_profile(target: Option<RoomTarget>, saved_targets: Vec<SavedRoomTarget>) -> Profile {
        let mut profile = example_profile();
        profile.correction = Correction::Room(RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_1".to_string(),
            path: "room/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands: Vec::new(),
            preamp_db: 0.0,
            target,
            saved_targets,
        });
        profile
    }

    #[test]
    fn room_ref_without_target_loads_and_omits_new_keys() {
        let profile = room_profile(None, Vec::new());
        let json = profile.to_json().expect("serialize");
        assert!(!json.contains("savedTargets"), "{json}");
        let value: Value = serde_json::from_str(&json).expect("json value");
        assert!(value["correction"].get("target").is_none());
        let loaded = Profile::from_json(&json).expect("load");
        assert_eq!(loaded, profile);
    }

    #[test]
    fn room_ref_target_and_saved_targets_round_trip() {
        let profile = room_profile(
            Some(RoomTarget::default()),
            vec![
                SavedRoomTarget {
                    name: "Movies".to_string(),
                    target: RoomTarget::default(),
                },
                SavedRoomTarget {
                    name: "Late night".to_string(),
                    target: RoomTarget {
                        night_amount: 1.0,
                        ..RoomTarget::default()
                    },
                },
            ],
        );
        let json = profile.to_json().expect("serialize");
        assert!(json.contains("savedTargets"), "{json}");
        let loaded = Profile::from_json(&json).expect("load");
        assert_eq!(loaded, profile);
    }

    fn custom_target() -> RoomTarget {
        RoomTarget {
            custom: Some(
                nf_target::curve_file::parse_curve_text("20 4\n1000 0\n20000 -6\n").expect("curve"),
            ),
            ..RoomTarget::default()
        }
    }

    #[test]
    fn custom_room_targets_round_trip() {
        let profile = room_profile(
            Some(custom_target()),
            vec![SavedRoomTarget {
                name: "My curve".to_string(),
                target: custom_target(),
            }],
        );
        profile.validate().expect("valid");
        let json = profile.to_json().expect("serialize");
        let value: Value = serde_json::from_str(&json).expect("json value");
        assert!(value["correction"]["target"]["custom"]["points"].is_array());
        assert!(value["correction"]["savedTargets"][0]["target"]["custom"].is_object());
        let loaded = Profile::from_json(&json).expect("load");
        assert_eq!(loaded, profile);

        let plain = room_profile(Some(RoomTarget::default()), Vec::new());
        let json = plain.to_json().expect("serialize");
        assert!(!json.contains("custom"), "{json}");
    }

    #[test]
    fn room_targets_saved_before_custom_curves_still_load() {
        let json = room_profile(None, Vec::new()).to_json().expect("serialize");
        let mut value: Value = serde_json::from_str(&json).expect("json value");
        let old_target = serde_json::json!({
            "preset": "relaxed",
            "adaptiveSlopeDbPerOct": -0.7,
            "fineTune": { "bassDb": 0.0, "trebleDb": 0.0 },
            "nightAmount": 0.0,
            "dialogue": false
        });
        value["correction"]["target"] = old_target.clone();
        value["correction"]["savedTargets"] =
            serde_json::json!([{ "name": "Old", "target": old_target }]);
        let loaded = Profile::from_json(&value.to_string()).expect("load");
        let Correction::Room(room) = loaded.correction else {
            panic!("room correction");
        };
        assert_eq!(room.target.expect("target").custom, None);
        assert_eq!(room.saved_targets[0].target.custom, None);
    }

    #[test]
    fn invalid_custom_room_targets_are_rejected() {
        let mut target = custom_target();
        if let Some(custom) = &mut target.custom {
            custom.points[1].hz = 10.0;
        }
        assert!(matches!(
            room_profile(Some(target.clone()), Vec::new()).validate(),
            Err(ProfileError::Target(_))
        ));
        let saved = vec![SavedRoomTarget {
            name: "Bad".to_string(),
            target,
        }];
        assert!(matches!(
            room_profile(None, saved).validate(),
            Err(ProfileError::Target(_))
        ));
    }

    #[test]
    fn saved_room_targets_are_validated() {
        let many: Vec<SavedRoomTarget> = (0..17)
            .map(|index| SavedRoomTarget {
                name: format!("T{index}"),
                target: RoomTarget::default(),
            })
            .collect();
        assert!(matches!(
            room_profile(None, many).validate(),
            Err(ProfileError::TooManySavedRoomTargets(17))
        ));

        let blank = vec![SavedRoomTarget {
            name: "   ".to_string(),
            target: RoomTarget::default(),
        }];
        assert!(matches!(
            room_profile(None, blank).validate(),
            Err(ProfileError::InvalidSavedRoomTargetName(_))
        ));

        let long = vec![SavedRoomTarget {
            name: "x".repeat(65),
            target: RoomTarget::default(),
        }];
        assert!(matches!(
            room_profile(None, long).validate(),
            Err(ProfileError::InvalidSavedRoomTargetName(_))
        ));

        let duplicated = vec![
            SavedRoomTarget {
                name: "A".to_string(),
                target: RoomTarget::default(),
            },
            SavedRoomTarget {
                name: " A ".to_string(),
                target: RoomTarget::default(),
            },
        ];
        assert!(matches!(
            room_profile(None, duplicated).validate(),
            Err(ProfileError::DuplicateSavedRoomTargetName(name)) if name == "A"
        ));

        let out_of_range = RoomTarget {
            fine_tune: nf_target::room::FineTune {
                bass_db: 9.0,
                treble_db: 0.0,
            },
            ..RoomTarget::default()
        };
        assert!(matches!(
            room_profile(Some(out_of_range), Vec::new()).validate(),
            Err(ProfileError::Target(_))
        ));
    }

    #[test]
    fn safety_ranges_are_enforced() {
        let mut profile = example_profile();
        profile.safety.headroom_db = -1.0;
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::HeadroomOutOfRange(_))
        ));
        profile.safety.headroom_db = 0.0;
        profile.safety.limiter_ceiling_dbfs = 1.0;
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::LimiterCeilingOutOfRange(_))
        ));
        profile.safety.limiter_ceiling_dbfs = -0.3;
        assert!(profile.validate().is_ok());
    }

    #[test]
    fn provenance_is_validated() {
        let mut profile = example_profile();
        profile.provenance[0].source.clear();
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::EmptyProvenanceSource(0))
        ));
        profile.provenance[0].source = "file.txt".to_string();
        profile.provenance[0].sha256 = "xyz".to_string();
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::InvalidSha256 { .. })
        ));
    }

    #[test]
    fn response_tables_are_strictly_increasing() {
        let points = vec![
            ResponsePoint { hz: 100.0, db: 0.0 },
            ResponsePoint { hz: 100.0, db: 1.0 },
        ];
        let profile = headphone_profile_with_points(points);
        let error = profile.validate().unwrap_err();
        assert!(matches!(
            error,
            ProfileError::NonMonotonicPoints { index: 1, .. }
        ));
        assert!(error.to_string().contains("strictly increasing"));
    }

    #[test]
    fn response_points_are_capped_and_range_checked() {
        let profile = headphone_profile_with_points(vec![
            ResponsePoint { hz: 100.0, db: 7.0 },
            ResponsePoint {
                hz: 1_000.0,
                db: 0.0,
            },
        ]);
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::PointGainOutOfRange { index: 0, .. })
        ));

        let profile = headphone_profile_with_points(vec![
            ResponsePoint { hz: 0.0, db: 0.0 },
            ResponsePoint {
                hz: 1_000.0,
                db: 0.0,
            },
        ]);
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::InvalidPointFrequency { index: 0, .. })
        ));
    }

    #[test]
    fn point_interpolation_never_extrapolates() {
        let correction = HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "test.csv".to_string(),
            file_sha256: "a".repeat(64),
            kind: HeadphoneCorrectionKind::Response,
            bands: Vec::new(),
            points: vec![
                ResponsePoint {
                    hz: 100.0,
                    db: -2.0,
                },
                ResponsePoint {
                    hz: 1_000.0,
                    db: 0.0,
                },
                ResponsePoint {
                    hz: 10_000.0,
                    db: 2.0,
                },
            ],
            preamp_db: 0.0,
        };
        assert_eq!(correction.point_response_db(100.0), Some(-2.0));
        assert_eq!(correction.point_response_db(1_000.0), Some(0.0));
        assert_eq!(correction.point_response_db(10_000.0), Some(2.0));
        assert!(correction.point_response_db(20.0).is_none());
        assert!(correction.point_response_db(20_000.0).is_none());
        let midpoint = correction.point_response_db(316.227_75).unwrap();
        assert!(midpoint > -2.0 && midpoint < 0.0, "midpoint {midpoint}");
    }

    #[test]
    fn parametric_correction_builds_the_runtime_eq() {
        let profile = example_profile();
        let Correction::Headphone(correction) = &profile.correction else {
            panic!("expected a headphone correction");
        };
        let eq = correction.to_global_eq().expect("parametric EQ");
        assert_eq!(eq.preamp_db, correction.preamp_db);
        assert_eq!(eq.parametric.bands, correction.bands);
        assert!(correction.suggested_headroom_db() >= 0.0);
    }

    #[test]
    fn target_ref_resolves_preset_defaults_and_overrides() {
        let flat = TargetRef::from_preset(TargetPreset::Flat);
        assert_eq!(flat.resolved_params(), TargetPreset::Flat.params());
        assert_eq!(flat.resolved_shape().ear_gain_db, 0.0);
        assert!(flat.response_db(3_000.0).abs() < 1e-9);

        let preference = TargetRef::from_preset(TargetPreset::Preference);
        // The tilt and ear-gain stages are gated below 1 kHz, so the default
        // 20 Hz response is the +6 dB bass shelf alone (not the old ~+11.4 dB
        // produced by the full-band tilt).
        assert!((preference.response_db(20.0) - 6.0).abs() < 0.5);
        assert!(preference.response_db(1_000.0).abs() < 1e-9);

        let custom = TargetRef::with_params(
            TargetPreset::Flat,
            TargetParams {
                bass_db: 12.0,
                tilt_db_at_20k: -12.0,
                treble_db: 6.0,
            },
        );
        assert!(custom.response_db(20.0) > 10.0);
    }

    #[test]
    fn latency_modes_use_camel_case() {
        assert_eq!(
            serde_json::to_string(&LatencyMode::LinearPhase).unwrap(),
            "\"linearPhase\""
        );
        assert_eq!(
            serde_json::to_string(&LatencyMode::ZeroLatency).unwrap(),
            "\"zeroLatency\""
        );
    }

    #[test]
    fn correction_is_internally_tagged() {
        let profile = example_profile();
        let json = profile.to_json().expect("serialize");
        assert!(json.contains("\"mode\":\"headphone\""), "{json}");
    }

    #[test]
    fn load_and_save_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "nf-profile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profile.json");
        let profile = example_profile();
        profile.save(&path).unwrap();
        let loaded = Profile::load(&path).unwrap();
        assert_eq!(profile, loaded);
        std::fs::remove_dir_all(&dir).ok();
    }

    fn headphone_profile_with_points(points: Vec<ResponsePoint>) -> Profile {
        let mut profile = example_profile();
        profile.correction = Correction::Headphone(HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "test.csv".to_string(),
            file_sha256: "a".repeat(64),
            kind: HeadphoneCorrectionKind::Response,
            bands: Vec::new(),
            points,
            preamp_db: 0.0,
        });
        profile
    }

    #[test]
    fn example_bands_use_engine_vocabulary() {
        let profile = example_profile();
        let Correction::Headphone(correction) = &profile.correction else {
            panic!("expected headphone correction");
        };
        assert_eq!(correction.kind, HeadphoneCorrectionKind::Parametric);
        assert_eq!(correction.bands[0].kind, FilterKind::LowShelf);
        assert_eq!(correction.bands[0].channel, Channel::Both);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn from_json_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
            let text = String::from_utf8_lossy(&bytes);
            let _ = Profile::from_json(&text);
            let _ = migrate_json(&text);
        }

        #[test]
        fn from_json_never_panics_on_random_json(value in json_value(3)) {
            let text = value.to_string();
            let _ = Profile::from_json(&text);
            let _ = Profile::from_value(value);
            let _ = migrate_json(&text);
        }

        #[test]
        fn from_json_never_panics_on_mutated_example(text in mutated_text(EXAMPLE)) {
            let _ = Profile::from_json(&text);
            let _ = migrate_json(&text);
        }

        #[test]
        fn from_value_never_panics_on_mutated_example_fields(seed in prop::collection::vec(any::<u8>(), 0..64)) {
            let mut value: Value = serde_json::from_str(EXAMPLE).expect("example JSON");
            mutate_json_value(&mut value, &seed);
            let text = value.to_string();
            let _ = Profile::from_value(value);
            let _ = Profile::from_json(&text);
            let _ = migrate_json(&text);
        }
    }
}
