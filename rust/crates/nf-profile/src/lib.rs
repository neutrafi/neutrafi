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
//! correction is a placeholder reference:
//!
//! ```json
//! { "mode": "room", "profileId": "rm_01J8Z3", "path": "room/profile.json", "sha256": "..." }
//! ```
//!
//! ## Validation rules
//!
//! * `schemaVersion` must be `1`; `kind` must be `neutrafi.profile`.
//! * Sample rate is 8 kHz…384 kHz. `channelMap` has 1…32 unique labels.
//! * Correction gains are capped at **+6 dB boost** and **−12 dB cut**, per
//!   `the integration notes` §1/§5. The user EQ keeps the existing
//!   ±24 dB limits; correction is never allowed to reuse them.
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

/// Placeholder reference to a room-correction document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRef {
    /// Room profile id.
    pub profile_id: String,
    /// Relative path from the profile directory to the room document.
    pub path: String,
    /// SHA-256 of the referenced room document.
    pub sha256: String,
}

impl RoomRef {
    fn validate(&self) -> Result<(), ProfileError> {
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
        validate_sha256("sha256", &self.sha256)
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
    Ok(())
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
    if !value.is_finite() || value < MIN_CORRECTION_GAIN_DB || value > MAX_CORRECTION_BOOST_DB {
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

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::{Channel, FilterKind};
    use nf_target::TargetPreset;

    const EXAMPLE: &str = include_str!("../../../fixtures/profiles/example-profile.json");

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
            profile_id: "rm_1".to_string(),
            path: "/absolute/profile.json".to_string(),
            sha256: "a".repeat(64),
        });
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::AbsoluteRoomPath(_))
        ));

        profile.correction = Correction::Room(RoomRef {
            profile_id: "rm_1".to_string(),
            path: "../escape/profile.json".to_string(),
            sha256: "a".repeat(64),
        });
        assert!(matches!(
            profile.validate(),
            Err(ProfileError::EscapingRoomPath(_))
        ));

        profile.correction = Correction::Room(RoomRef {
            profile_id: "rm_1".to_string(),
            path: "room/profile.json".to_string(),
            sha256: "a".repeat(64),
        });
        assert!(profile.validate().is_ok());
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
}
