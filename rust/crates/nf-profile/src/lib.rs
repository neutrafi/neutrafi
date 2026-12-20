//! # Neutrafi Profile document (schema version 1)
//!
//! A **Profile** is the unit of recall in Neutrafi: one output binding, one
//! correction (room, headphone, or none), one EQ/target, and one safety
//! configuration. Profiles never embed audio blobs and never store absolute
//! paths; room data is referenced by a relative path plus SHA-256.
//!
//! This crate is a pure document model. It performs no audio I/O, device access
//! or UI work. Audio processing reads the document through the DTOs here.
//! [`export`] renders a saved room correction as CamillaDSP YAML or impulse-response
//! samples, leaving the file write to the caller.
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
//!   "eq": {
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
//! Correction bands never live in `eq.userEq`. Legacy profiles that mirrored
//! room bands into `eq.userEq` are migrated only when those bands are
//! explicitly tagged (`source`/`origin`/`tag` = `room`, `headphone` or
//! `correction`); untagged user EQ is left untouched.
//!
//! ## Validation rules
//!
//! * `schemaVersion` must be `1`; `kind` must be `neutrafi.profile`.
//! * Sample rate is 8 kHz…384 kHz. `channelMap` has 1…32 unique labels.
//! * Room correction gains are capped at **+6 dB boost** and **−12 dB cut**.
//!   Imported headphone correction gains are capped at **±20 dB**. The user EQ
//!   keeps the existing ±24 dB limits; correction is never allowed to reuse them.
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

pub mod export;

/// Current on-disk schema version.
pub const SCHEMA_VERSION: u32 = 1;
/// Document `kind` discriminator.
pub const PROFILE_KIND: &str = "neutrafi.profile";
/// Maximum positive gain of a room correction band. Room designs keep this cap.
pub const MAX_ROOM_CORRECTION_BOOST_DB: f32 = 6.0;
/// Most negative gain of a room correction band.
pub const MIN_ROOM_CORRECTION_GAIN_DB: f32 = -12.0;
/// Maximum positive gain of an imported headphone correction band.
pub const MAX_HEADPHONE_CORRECTION_BOOST_DB: f32 = 20.0;
/// Most negative gain of an imported headphone correction band.
pub const MIN_HEADPHONE_CORRECTION_GAIN_DB: f32 = -20.0;

/// Which gain caps apply to a correction band or point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorrectionGainCap {
    /// Room correction, designed by `nf-room`.
    Room,
    /// Imported headphone correction (AutoEQ, APO, REW, CSV and online search).
    Headphone,
}

impl CorrectionGainCap {
    /// Most negative allowed gain in dB.
    pub const fn min_db(self) -> f32 {
        match self {
            Self::Room => MIN_ROOM_CORRECTION_GAIN_DB,
            Self::Headphone => MIN_HEADPHONE_CORRECTION_GAIN_DB,
        }
    }

    /// Largest allowed gain in dB.
    pub const fn max_db(self) -> f32 {
        match self {
            Self::Room => MAX_ROOM_CORRECTION_BOOST_DB,
            Self::Headphone => MAX_HEADPHONE_CORRECTION_BOOST_DB,
        }
    }

    /// Whether `value` is a finite gain within this kind's caps.
    pub fn contains(self, value: f32) -> bool {
        value.is_finite() && (self.min_db()..=self.max_db()).contains(&value)
    }
}

impl std::fmt::Display for CorrectionGainCap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self {
            Self::Room => "room correction",
            Self::Headphone => "headphone correction",
        };
        write!(f, "{kind} range {}..+{} dB", self.min_db(), self.max_db())
    }
}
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

mod correction;
mod error;
mod migrate;
mod output;
mod profile;
mod room;
mod settings;
mod target;
mod validate;

pub use correction::*;
pub use error::*;
pub use migrate::*;
pub use output::*;
pub use profile::*;
pub use room::*;
pub use settings::*;
pub use target::*;

use validate::{is_absolute_or_prefixed, validate_gain, validate_points, validate_sha256};

#[cfg(test)]
mod tests;

/// Public source repository, shared by the desktop app and the plugin.
// TODO(owner): confirm the public source URL (AGPL §13)
pub const SOURCE_URL: &str = "https://github.com/neutrafi/neutrafi";
