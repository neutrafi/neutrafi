//! The desktop's active room survey.
//!
//! This module owns the object the remote protocol backend was missing: one
//! survey with its positions, current point, sweep parameters and received
//! captures. It is deliberately independent of Tauri and audio I/O so the
//! protocol integration test can drive it over a real loopback TLS/WebSocket
//! server.
//!
//! ## Who decides when to record
//!
//! The desktop leads. Joining sends the phone no `capture_request`, and neither
//! does a finished capture. The survey screen asks for one capture at a time
//! with [`SurveyHub::request_capture`], naming the spot, the channel and the
//! output route; the server pushes that single request to the joined phone.
//!
//! ## What happens to an uploaded capture
//!
//! The phone records the exponential sine sweep in the same 48 kHz mono `f32le`
//! format as [`docs/protocol/LOCAL_PROTOCOL.md`] §8.3. On the final chunk the
//! server hands the reassembled samples here. This module deconvolves them with
//! the same `nf-room` sweep implementation the offline bench uses and stores the
//! impulse response in the desktop capture store under the wizard draft, the
//! spot and the real channel, exactly like a wired-mic capture. The waiting
//! request then resolves with the stored capture's summary.
//!
//! ## Events
//!
//! The session emits [`SurveyEvent`] values through an optional sink. The
//! desktop shell maps them to Tauri events for the phone-hand-off UI; the
//! integration tests record them.

use crate::capture_store::{
    CaptureChannel, CaptureStore, CaptureStoreError, CaptureSummary, RestoreResult,
};
use crate::survey_ingest::{estimate_capture_drift, locate_response, CaptureDrift, DRIFT_WARN_PPM};
use crate::survey_link::{self, LinkError, SurveyLink};
use nf_remote_proto::{
    CaptureMetrics, CaptureRequest, CaptureResult, ErrorCode, Guidance, GuidanceAction, MapPoint,
    MapSeat, MapSpeaker, PointStatus, PositionGuidance, ResponsePoint, SampleEncoding,
    SurveyEndReason, SurveyMap, SurveyResume, SurveyRole, SurveyStatus, Uncertainty,
    UncertaintyDelta, CAPTURE_SAMPLE_RATE_HZ,
};
use nf_remote_server::{BackendError, CaptureOutcome, CapturedPoint, SurveySession};
use nf_room::{
    analyze, sweep::Sweep, AnalysisError, BandSnr, MagnitudeSpectrum, SweepError, SweepSpec,
};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

mod active;
mod active_capture;
mod active_phone;
mod config;
mod errors;
mod helpers;
mod hub;
mod hub_phone;
mod pending;
mod sinks;
mod sweep_settings;
mod views;

pub use active::ActiveSurvey;
use active::SurveyPoint;
use active_capture::measure;
pub use config::CAPTURE_MAX_CHUNK_BYTES;
use config::CLIP_LEVEL;
pub use config::DEFAULT_CAPTURE_TAIL_MS;
pub use config::DEFAULT_POINT_COUNT;
pub use config::DEFAULT_SWEEP_DURATION_S;
pub use config::DEFAULT_SWEEP_END_HZ;
pub use config::DEFAULT_SWEEP_FADE_S;
pub use config::DEFAULT_SWEEP_START_HZ;
pub use config::DEFAULT_SYNC_MARGIN_MS;
pub use config::MAP_SEAT_M;
pub use config::MAP_SIZE_M;
pub use config::MAP_SPEAKERS_M;
pub use config::MAX_POINT_COUNT;
use config::MIN_PEAK_DBFS;
pub use config::MIN_POINT_COUNT;
use config::NEXT_SURVEY;
pub use config::TIMING_MARKS_MS;
pub use errors::SurveyError;
use helpers::capture_record_from_summary;
use helpers::cardinal;
use helpers::next_point_index;
use helpers::response_preview;
use helpers::resume_hint_for;
use helpers::unix_ms;
pub use hub::SurveyHub;
pub use pending::CaptureAsk;
pub use pending::CaptureReply;
use pending::PendingCapture;
pub use pending::PhoneCaptureDone;
pub use sinks::PhoneCapture;
pub use sinks::PhoneCaptureSink;
pub use sinks::PlaybackReport;
pub use sinks::SurveyEventSink;
pub use sinks::SweepPlaybackSink;
pub use sinks::SweepStop;
pub use sweep_settings::SweepSettings;
pub use views::CapturePhase;
pub use views::CaptureRecord;
pub use views::SurveyEvent;
pub use views::SurveyPointStatus;
pub use views::SurveyPointView;
pub use views::SurveySnapshot;

/// Load the recordings for a saved survey link from the wizard draft they were
/// stored under, mapping wizard position ids (`p0`) to phone survey positions
/// (`pt_001`). Older recordings stored under the survey id already have phone
/// ids and are kept as they are.
pub fn restore_linked_captures(
    captures: &CaptureStore,
    link: &SurveyLink,
) -> Result<RestoreResult, CaptureStoreError> {
    let key = link.draft_id.as_deref().unwrap_or(&link.survey_id);
    let mut restored = captures.load_survey(key)?;
    for summary in &mut restored.restored {
        if let Some(phone_id) = survey_link::phone_point_id(&summary.point_id) {
            summary.point_id = phone_id;
        }
    }
    Ok(restored)
}

#[cfg(test)]
mod tests;
