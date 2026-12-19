//! In-memory store for live room-survey impulse responses.
//!
//! The measurement session extracts one IR per position and channel. Those IRs
//! are large (roughly 1 MB of JSON per position) and never need to reach the
//! UI: this store keeps them on the desktop side, keyed by
//! `survey id / position id / channel`, and hands the UI only a small handle
//! plus the metrics the wizard renders (peak, level, SNR, drift, clipping and
//! a 256-point smoothed magnitude preview).
//!
//! The store is bounded: a single IR is capped at [`MAX_CAPTURE_SAMPLES`], the
//! whole store at [`MAX_TOTAL_SAMPLES`] and [`MAX_CAPTURES`] captures. A full
//! store returns a clear `capture.full` error instead of growing without limit.
//! Re-capturing the same `survey / position / channel` replaces the old IR, so
//! retrying a channel never leaks memory. `release_survey` frees every IR for a
//! survey; the command layer calls it when a survey is cancelled or completed.
//!
//! Handles are opaque to the UI and validated on every analysis: an unknown
//! handle, a handle from another survey or the same handle twice is an error,
//! never a silent partial analysis.

use crate::survey_link;
use nf_room::{analyze, fractional_octave_smoothing};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

mod handles;
mod maintenance;
mod persist;
mod records;
mod resolve;
mod restore;
mod store;
mod types;

use handles::amplitude_db;
pub use handles::make_handle;
use handles::now_unix_ms;
use handles::preview_curve;
use persist::persist;
use persist::read_legacy_ir;
use persist::remove_directory;
pub use persist::store_phone_capture;
use records::digest;
use records::valid_id;
pub use records::CaptureMetadata;
pub use records::CaptureStore;
pub use records::CaptureStoreStats;
use records::Inner;
pub use records::LegacyImportFailure;
pub use records::LegacyImportReport;
pub use records::RestoreFailure;
pub use records::RestoreResult;
use records::Sidecar;
use records::StoredCapture;
pub use types::CaptureChannel;
pub use types::CapturePreviewPoint;
pub use types::CaptureStoreError;
pub use types::CaptureSummary;
pub use types::NewCapture;
pub use types::ResolvedCapture;

/// Maximum number of stored captures across all surveys.
pub const MAX_CAPTURES: usize = 64;
/// Maximum samples in one impulse response (8 MB as `f64`).
pub const MAX_CAPTURE_SAMPLES: usize = 1_000_000;
/// Maximum samples across the whole store (64 MB as `f64`).
pub const MAX_TOTAL_SAMPLES: usize = 8_000_000;
/// Shortest IR accepted from a live capture.
pub const MIN_CAPTURE_SAMPLES: usize = 256;
/// Points in the smoothed magnitude preview sent to the UI.
pub const PREVIEW_POINTS: usize = 256;

#[cfg(test)]
mod tests;
