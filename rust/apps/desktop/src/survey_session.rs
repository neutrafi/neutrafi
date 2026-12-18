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

use crate::capture_store::{CaptureChannel, CaptureSummary};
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

/// Default number of survey positions (the product "Standard 9" budget).
pub const DEFAULT_POINT_COUNT: usize = 9;
/// Largest position list the UI offers.
pub const MAX_POINT_COUNT: usize = 15;
/// Smallest useful survey (the product requires at least three points).
pub const MIN_POINT_COUNT: usize = 3;
/// Capture chunk size requested from the phone.
pub const CAPTURE_MAX_CHUNK_BYTES: u32 = 65_536;
/// The default sweep settings.
pub const DEFAULT_SWEEP_START_HZ: f64 = 20.0;
/// The default sweep settings.
pub const DEFAULT_SWEEP_END_HZ: f64 = 20_000.0;
/// The default sweep settings.
pub const DEFAULT_SWEEP_DURATION_S: f64 = 4.0;
/// The default sweep settings.
pub const DEFAULT_SWEEP_FADE_S: f64 = 0.01;
/// Extra recording time after the sweep for the room tail.
pub const DEFAULT_CAPTURE_TAIL_MS: u32 = 1_000;
/// Recording margin that covers the round trip between "phone ready" and the
/// desktop actually starting playback. The desktop locates the sweep by peak
/// picking, so this only has to be generous, not exact.
pub const DEFAULT_SYNC_MARGIN_MS: u32 = 2_000;
/// Extra recording for the timing marks around the sweep: the first mark's
/// lead, the gap before the second mark and the mark itself.
pub const TIMING_MARKS_MS: u32 = 2_520;

static NEXT_SURVEY: AtomicU64 = AtomicU64::new(1);

/// A callback the desktop shell uses to publish events.
pub type SurveyEventSink = Arc<dyn Fn(SurveyEvent) + Send + Sync>;

/// A phone IR ready for durable storage.
pub struct PhoneCapture<'a> {
    /// Wizard draft id the recording is stored under.
    pub survey_id: &'a str,
    pub point_id: &'a str,
    pub label: &'a str,
    /// Speaker the sweep played on.
    pub channel: CaptureChannel,
    pub samples: &'a [f64],
    /// The raw recording reached full scale.
    pub clipped: bool,
    pub sweep: &'a SweepSettings,
    pub drift_ppm: Option<f64>,
    pub warning: Option<String>,
    /// SHA-256 of the phone's upload, as received.
    pub upload_sha256: &'a str,
    /// Unix milliseconds when the desktop accepted the upload.
    pub captured_at_ms: u64,
}

/// Store a phone capture before acknowledging it to the phone.
pub type PhoneCaptureSink =
    Arc<dyn Fn(PhoneCapture<'_>) -> Result<CaptureSummary, String> + Send + Sync>;

/// What the output side reports after playing one survey sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackReport {
    /// Host time of the first output callback, in nanoseconds.
    pub start_host_time_ns: Option<u64>,
    /// Desktop wall clock at approximately the start.
    pub started_at_ms: u64,
    /// Timeline length actually played.
    pub duration_ms: u32,
}

/// A callback that plays one sweep and blocks until the timeline finishes.
/// The flag keeps the live correction running (a verification sweep). The
/// sink stops early once the [`SweepStop`] is set.
///
/// [`SurveyHub`] runs it on a worker thread, so the remote protocol task never
/// blocks for the sweep duration. It never runs two sweeps at once.
pub type SweepPlaybackSink =
    Arc<dyn Fn(SweepSettings, bool, SweepStop) -> Result<PlaybackReport, String> + Send + Sync>;

/// Set when the desktop stops waiting for a capture whose sweep may be playing.
#[derive(Debug, Clone, Default)]
pub struct SweepStop(Arc<AtomicBool>);

impl SweepStop {
    /// Ask the playing sweep to stop.
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether the sweep should stop.
    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Raw phone samples at or above this count as clipped, as for a wired mic.
const CLIP_LEVEL: f32 = 0.99;
/// A recording that never rises above this is too quiet, as for a wired mic.
const MIN_PEAK_DBFS: f64 = -60.0;

/// One capture the desktop asks the phone for.
#[derive(Debug, Clone, PartialEq)]
pub struct CaptureAsk {
    /// Wizard draft the recording is stored under.
    pub draft_id: String,
    /// Spot id in the draft.
    pub point_id: String,
    /// Speaker the sweep plays on.
    pub channel: CaptureChannel,
    /// Label stored with the recording.
    pub label: String,
    /// Output channels carrying the sweep.
    pub output_route: Vec<u16>,
    /// Keep the live correction running, for the verification sweep.
    pub keep_live_processing: bool,
}

/// A phone recording stored for a [`CaptureAsk`].
#[derive(Debug, Clone, PartialEq)]
pub struct PhoneCaptureDone {
    /// The stored capture, handle `draft/spot/channel`.
    pub summary: CaptureSummary,
    /// Per-band SNR of the impulse response.
    pub band_snr: Option<BandSnr>,
    /// Peak of the raw recording.
    pub peak_dbfs: f64,
    /// The raw recording reached full scale.
    pub clipped: bool,
    /// The raw recording stayed below [`MIN_PEAK_DBFS`].
    pub too_quiet: bool,
    /// Phone/desktop clock drift, when measurable.
    pub drift_ppm: Option<f64>,
    /// Drift accumulated over the sweep, in milliseconds.
    pub drift_ms: Option<f64>,
    /// Sweep onset relative to the first recorded sample.
    pub onset_delay_samples: f64,
    /// Non-fatal quality warning.
    pub warning: Option<String>,
}

/// Where the requested capture's outcome arrives.
pub type CaptureReply = Receiver<Result<PhoneCaptureDone, SurveyError>>;

/// The one capture the desktop is waiting for.
struct PendingCapture {
    /// `pointId` on the wire, unique per request.
    request_id: String,
    ask: CaptureAsk,
    sweep: SweepSettings,
    phase: CapturePhase,
    reply: SyncSender<Result<PhoneCaptureDone, SurveyError>>,
    /// Stops this request's sweep if it is still playing.
    stop: SweepStop,
}

impl PendingCapture {
    fn finish(self, outcome: Result<PhoneCaptureDone, SurveyError>) {
        // The command may have given up waiting already.
        let _ = self.reply.send(outcome);
    }
}

/// Width and height of the phone's schematic room map, in map metres (§8.1).
pub const MAP_SIZE_M: [f64; 2] = [6.0, 4.0];
/// Left and right speakers on the phone's map, in map metres.
pub const MAP_SPEAKERS_M: [[f64; 2]; 2] = [[1.1, 0.7], [4.9, 0.7]];
/// The listening seat on the phone's map, in map metres.
pub const MAP_SEAT_M: [f64; 2] = [3.0, 2.9];

/// Sweep parameters the phone records and the desktop deconvolves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepSettings {
    /// Lowest sweep frequency.
    pub start_hz: f64,
    /// Highest sweep frequency.
    pub end_hz: f64,
    /// Sweep duration, excluding the capture tail.
    pub duration_s: f64,
    /// Half-Hann fade at each end.
    pub fade_s: f64,
    /// Fixed capture rate.
    pub sample_rate_hz: u32,
    /// Extra recording time after the sweep.
    pub tail_ms: u32,
    /// Zero-based output channels carrying the sweep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_route: Option<Vec<u16>>,
}

impl Default for SweepSettings {
    fn default() -> Self {
        Self {
            start_hz: DEFAULT_SWEEP_START_HZ,
            end_hz: DEFAULT_SWEEP_END_HZ,
            duration_s: DEFAULT_SWEEP_DURATION_S,
            fade_s: DEFAULT_SWEEP_FADE_S,
            sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
            tail_ms: DEFAULT_CAPTURE_TAIL_MS,
            output_route: None,
        }
    }
}

impl SweepSettings {
    /// Validate the frequency/duration envelope before the survey starts.
    pub fn validate(&self) -> Result<(), SurveyError> {
        if self.output_route.as_ref().is_some_and(|route| {
            route.is_empty() || route.len() > 1024 || route.iter().any(|&channel| channel >= 1024)
        }) {
            return Err(SurveyError::InvalidSweep(
                "output route must contain 1..=1024 channels below 1024".to_string(),
            ));
        }
        let spec = self.spec();
        spec.validate().map_err(SurveyError::Sweep)?;
        if self.sample_rate_hz != CAPTURE_SAMPLE_RATE_HZ {
            return Err(SurveyError::InvalidSweep(
                "the protocol fixes the capture sample rate at 48000 Hz".to_string(),
            ));
        }
        let duration = self.capture_duration_ms();
        if !(1_000..=30_000).contains(&duration) {
            return Err(SurveyError::InvalidSweep(
                "capture duration must be 1..=30 seconds".to_string(),
            ));
        }
        Ok(())
    }

    /// Duration the phone records: the sweep, the room tail and an unknown
    /// start-time margin. The start-time margin is why the desktop never trusts
    /// the phone's first sample as the sweep onset. It includes the timing
    /// marks the desktop plays around the sweep.
    pub fn capture_duration_ms(&self) -> u32 {
        (self.duration_s * 1_000.0).round() as u32
            + self.tail_ms
            + DEFAULT_SYNC_MARGIN_MS
            + TIMING_MARKS_MS
    }

    fn spec(&self) -> SweepSpec {
        SweepSpec {
            start_hz: self.start_hz,
            end_hz: self.end_hz,
            duration_s: self.duration_s,
            sample_rate: self.sample_rate_hz,
            fade_s: self.fade_s,
        }
    }
}

/// Capture state of one position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurveyPointStatus {
    /// Not captured yet.
    Pending,
    /// The point the phone should capture now.
    Current,
    /// Captured and stored.
    Captured,
}

/// A capture that reached the desktop and was deconvolved to an IR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRecord {
    /// Point id.
    pub point_id: String,
    /// Number of f32 samples received.
    pub sample_count: usize,
    /// SHA-256 of all received little-endian bytes.
    pub sha256: String,
    /// Estimated SNR of the IR, when analysis succeeded.
    pub snr_db: Option<f64>,
    /// Direct-arrival delay in the windowed IR, when analysis succeeded.
    pub direct_delay_samples: Option<f64>,
    /// Sweep onset relative to the first recorded sample, when located.
    pub onset_delay_samples: Option<f64>,
    /// Estimated phone/desktop clock drift, when measurable.
    pub drift_ppm: Option<f64>,
    /// Accumulated drift over the sweep, in milliseconds.
    pub drift_ms: Option<f64>,
    /// Non-fatal quality warning shown in the capture result.
    pub warning: Option<String>,
    /// Host time of the desktop's first played sweep sample, when reported.
    pub playback_start_host_time_ns: Option<u64>,
    /// App-data-relative path of the mono float WAV impulse response.
    pub ir_path: Option<String>,
    /// SHA-256 of the WAV sidecar.
    pub ir_sha256: Option<String>,
    /// Analysis cache id, when the shell registered the IR.
    pub analysis_id: Option<String>,
    /// Desktop clock when the capture was accepted.
    pub captured_at_ms: u64,
}

/// Per-position capture phase shown in the desktop hand-off sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapturePhase {
    /// Not this position's turn yet.
    Pending,
    /// The phone has the request and may start recording.
    Ready,
    /// The desktop is playing the sweep.
    Playing,
    /// Playback finished; the phone is recording/uploading.
    Uploading,
    /// The point was accepted and converted to an IR.
    Captured,
    /// Playback or ingest failed; the point can be retried.
    Failed,
}

/// One position in the survey.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyPointView {
    /// Protocol point id.
    pub id: String,
    /// Short label.
    pub label: String,
    /// X position in metres.
    pub x_m: f64,
    /// Y position in metres.
    pub y_m: f64,
    /// Human-readable placement note.
    pub note: String,
    /// Capture state.
    pub status: SurveyPointStatus,
    /// Whether this point has an accepted capture.
    pub captured: bool,
    /// Capture-handshake phase.
    pub phase: CapturePhase,
    /// Desktop host time of the first played sweep sample, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback_start_host_time_ns: Option<u64>,
    /// Capture details when captured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<CaptureRecord>,
}

/// Serializable survey state for the phone-hand-off UI and diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveySnapshot {
    /// Stable survey id.
    pub survey_id: String,
    /// Display name.
    pub name: String,
    /// 1-based current point number.
    pub point_index: u32,
    /// Total points.
    pub point_count: u32,
    /// Whether a phone has joined as a measurement mic.
    pub phone_joined: bool,
    /// Whether every point has been captured.
    pub completed: bool,
    /// Unix milliseconds when the survey started.
    pub started_at_ms: u64,
    /// Sweep and capture parameters.
    pub sweep: SweepSettings,
    /// Every position with its status.
    pub points: Vec<SurveyPointView>,
    /// Accepted captures in point order.
    pub captures: Vec<CaptureRecord>,
    /// Restored from a saved link after a desktop restart.
    #[serde(default)]
    pub resumed: bool,
    /// Why the last phone join was refused, when it was.
    #[serde(default)]
    pub join_rejection: Option<String>,
}

/// Events the desktop shell publishes for the phone hand-off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SurveyEvent {
    /// A phone joined the active survey.
    PhoneJoined {
        /// Survey id.
        survey_id: String,
        /// Current 1-based point.
        point_index: u32,
        /// Total points.
        point_count: u32,
    },
    /// A requested capture was stored.
    CaptureReceived {
        /// Survey id.
        survey_id: String,
        /// Spot id in the draft.
        point_id: String,
        /// Speaker the sweep played on.
        channel: CaptureChannel,
        /// Estimated SNR, when available.
        snr_db: Option<f64>,
    },
    /// The phone is recording and the sweep for a requested capture started.
    SweepStarted {
        /// Survey id.
        survey_id: String,
        /// Spot id in the draft.
        point_id: String,
        /// Expected recording length in milliseconds.
        duration_ms: u32,
    },
    /// The survey stopped for any reason.
    SurveyEnded {
        /// Survey id.
        survey_id: String,
        /// Why it ended.
        reason: SurveyEndReason,
    },
}

impl SurveyEvent {
    /// Stable Tauri event name for this value.
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::PhoneJoined { .. } => "remote-survey:phone-joined",
            Self::CaptureReceived { .. } => "remote-survey:capture-received",
            Self::SweepStarted { .. } => "remote-survey:sweep-started",
            Self::SurveyEnded { .. } => "remote-survey:ended",
        }
    }
}

/// Survey session failures before they are mapped onto NFRP errors.
#[derive(Debug, thiserror::Error)]
pub enum SurveyError {
    /// Only one survey can run at a time.
    #[error("a room survey is already active")]
    AlreadyActive,
    /// No survey is running.
    #[error("no room survey is active")]
    NotActive,
    /// The requested survey id is not the active one.
    #[error("survey `{0}` is not active")]
    WrongSurvey(String),
    /// The point is not the current capture point.
    #[error("point `{0}` is not the current capture point")]
    WrongPoint(String),
    /// The point was already captured.
    #[error("point `{0}` has already been captured")]
    PointAlreadyCaptured(String),
    /// The capture contained no samples.
    #[error("the capture contains no samples")]
    EmptyCapture,
    /// Playback could not start or finish.
    #[error("sweep playback failed: {0}")]
    Playback(String),
    /// The capture had a NaN or infinity.
    #[error("the capture contains a non-finite sample")]
    NonFiniteCapture,
    /// Sweep configuration was invalid.
    #[error("invalid sweep: {0}")]
    InvalidSweep(String),
    /// Sweep construction/deconvolution failed.
    #[error("sweep processing failed: {0}")]
    Sweep(#[from] SweepError),
    /// IR analysis failed.
    #[error("room analysis failed: {0}")]
    Analysis(#[from] AnalysisError),
    /// WAV sidecar failure.
    #[error("impulse response sidecar: {0}")]
    Sidecar(String),
    /// Filesystem failure.
    #[error("room survey I/O: {0}")]
    Io(#[from] io::Error),
    /// The survey lock is poisoned.
    #[error("room survey state is unavailable")]
    Locked,
    /// The saved phone link cannot be resumed.
    #[error("{0}")]
    Link(#[from] LinkError),
    /// The phone is already recording a capture.
    #[error("the phone is already recording; wait for it to finish")]
    CaptureBusy,
    /// The capture was cancelled on the desktop.
    #[error("Measurement cancelled. Nothing was saved for this spot.")]
    CaptureCancelled,
    /// The phone disconnected before its recording arrived.
    #[error("The phone disconnected before the recording arrived. Reconnect it and measure this spot again.")]
    PhoneLeft,
    /// The phone's recording did not arrive in time.
    #[error("The phone did not send the recording in time. Check that Neutrafi is open on the phone, then measure this spot again.")]
    CaptureTimeout,
    /// The phone's recording could not be used.
    #[error("{0}")]
    CaptureFailed(String),
    /// Another survey is running, so the saved one cannot be resumed.
    #[error("a room survey is already active; stop it before resuming")]
    ResumeBlocked,
}

/// One active survey.
pub struct ActiveSurvey {
    survey_id: String,
    name: String,
    data_dir: PathBuf,
    sweep: SweepSettings,
    started_at_ms: u64,
    points: Vec<SurveyPoint>,
    current: usize,
    completed: bool,
    phone_joined: bool,
    event_sink: Option<SurveyEventSink>,
    capture_sink: Option<PhoneCaptureSink>,
    playback_sink: Option<SweepPlaybackSink>,
    /// The capture the desktop asked for and is waiting on.
    pending: Option<PendingCapture>,
    /// Number of the next capture request, for unique wire point ids.
    next_request: u64,
    /// Phone association persisted under the survey's recordings directory.
    link: SurveyLink,
    /// Whether changes are written to disk (live surveys started by the hub).
    persist_links: bool,
    /// Restored from a saved link after a desktop restart.
    resumed: bool,
    /// Why the last phone join was refused, shown on the desktop.
    join_rejection: Option<String>,
}

#[derive(Debug, Clone)]
struct SurveyPoint {
    id: String,
    label: String,
    x_m: f64,
    y_m: f64,
    note: String,
    captured: bool,
    phase: CapturePhase,
    playback_start_host_time_ns: Option<u64>,
    capture: Option<CaptureRecord>,
}

const POSITIONS: [(f64, f64, &str); MAX_POINT_COUNT] = [
    (3.0, 2.76, "Seat centre"),
    (2.05, 2.52, "Left of seat"),
    (3.92, 2.58, "Right of seat"),
    (2.32, 2.16, "Front left"),
    (3.62, 2.1, "Front right"),
    (2.2, 3.4, "Back left"),
    (3.8, 3.42, "Back right"),
    (3.0, 1.72, "Front centre"),
    (3.0, 3.5, "Back centre"),
    (1.55, 2.95, "Far left"),
    (4.5, 2.98, "Far right"),
    (2.4, 1.35, "Front far left"),
    (3.6, 1.35, "Front far right"),
    (2.4, 3.9, "Rear far left"),
    (3.6, 3.9, "Rear far right"),
];

impl ActiveSurvey {
    /// Start one survey. The caller owns the returned value.
    pub fn new(
        data_dir: impl Into<PathBuf>,
        name: impl Into<String>,
        point_count: usize,
        sweep: SweepSettings,
        event_sink: Option<SurveyEventSink>,
        playback_sink: Option<SweepPlaybackSink>,
    ) -> Result<Self, SurveyError> {
        sweep.validate()?;
        let name = name.into();
        let count = point_count.clamp(MIN_POINT_COUNT, MAX_POINT_COUNT);
        let sequence = NEXT_SURVEY.fetch_add(1, Ordering::Relaxed);
        let survey_id = format!("srv_{:x}_{sequence:x}", unix_ms());
        let points = POSITIONS
            .iter()
            .take(count)
            .enumerate()
            .map(|(index, (x_m, y_m, note))| SurveyPoint {
                id: format!("pt_{:03}", index + 1),
                label: (index + 1).to_string(),
                x_m: *x_m,
                y_m: *y_m,
                note: (*note).to_string(),
                captured: false,
                phase: if index == 0 {
                    CapturePhase::Ready
                } else {
                    CapturePhase::Pending
                },
                playback_start_host_time_ns: None,
                capture: None,
            })
            .collect();
        let link = SurveyLink::new(
            survey_id.clone(),
            name.clone(),
            count,
            sweep.clone(),
            survey_link::now_ms(),
        );
        Ok(Self {
            survey_id,
            name,
            data_dir: data_dir.into(),
            sweep,
            started_at_ms: unix_ms(),
            points,
            current: 0,
            completed: false,
            phone_joined: false,
            event_sink,
            capture_sink: None,
            playback_sink,
            pending: None,
            next_request: 1,
            link,
            persist_links: false,
            resumed: false,
            join_rejection: None,
        })
    }

    /// Stable survey id.
    pub fn survey_id(&self) -> &str {
        &self.survey_id
    }

    /// Whether every point is captured.
    pub fn completed(&self) -> bool {
        self.completed
    }

    /// Current protocol status.
    pub fn status(&self) -> SurveyStatus {
        let point_count = self.points.len().max(1) as u32;
        let point_index = if self.completed {
            point_count
        } else {
            (self.current + 1).min(self.points.len()) as u32
        };
        SurveyStatus {
            survey_id: self.survey_id.clone(),
            point_index,
            point_count,
            role: SurveyRole::PhoneMic,
        }
    }

    /// Serializable snapshot for the hand-off UI.
    pub fn snapshot(&self) -> SurveySnapshot {
        let point_index = if self.completed {
            self.points.len()
        } else {
            self.current + 1
        } as u32;
        let points: Vec<SurveyPointView> = self
            .points
            .iter()
            .enumerate()
            .map(|(index, point)| SurveyPointView {
                id: point.id.clone(),
                label: point.label.clone(),
                x_m: point.x_m,
                y_m: point.y_m,
                note: point.note.clone(),
                status: if point.captured {
                    SurveyPointStatus::Captured
                } else if !self.completed && index == self.current {
                    SurveyPointStatus::Current
                } else {
                    SurveyPointStatus::Pending
                },
                captured: point.captured,
                phase: point.phase,
                playback_start_host_time_ns: point.playback_start_host_time_ns,
                capture: point.capture.clone(),
            })
            .collect();
        let captures = points
            .iter()
            .filter_map(|point| point.capture.clone())
            .collect();
        SurveySnapshot {
            survey_id: self.survey_id.clone(),
            name: self.name.clone(),
            point_index,
            point_count: points.len() as u32,
            phone_joined: self.phone_joined,
            completed: self.completed,
            started_at_ms: self.started_at_ms,
            sweep: self.sweep.clone(),
            points,
            captures,
            resumed: self.resumed,
            join_rejection: self.join_rejection.clone(),
        }
    }

    /// First position guidance event.
    pub fn guidance(&self) -> PositionGuidance {
        let index = if self.completed {
            self.points.len().saturating_sub(1)
        } else {
            self.current.min(self.points.len().saturating_sub(1))
        };
        let point = &self.points[index];
        let previous = if index == 0 {
            point
        } else {
            &self.points[index - 1]
        };
        let dx = point.x_m - previous.x_m;
        let dy = point.y_m - previous.y_m;
        let distance_m = (dx * dx + dy * dy).sqrt();
        let direction_deg = ((dx.atan2(-dy).to_degrees()) + 360.0) % 360.0;
        let guidance = if self.completed {
            Guidance {
                action: GuidanceAction::Done,
                direction_deg: None,
                distance_m: None,
                text: "Survey complete. Review the room profile on the desktop.".to_string(),
            }
        } else if distance_m < 0.05 {
            Guidance {
                action: GuidanceAction::Hold,
                direction_deg: None,
                distance_m: None,
                text: "Place the phone at the seat at ear height and hold still.".to_string(),
            }
        } else {
            let centimeters = (distance_m * 100.0).round().max(10.0) as u32;
            Guidance {
                action: GuidanceAction::Move,
                direction_deg: Some(direction_deg),
                distance_m: Some(distance_m),
                text: format!("Move {centimeters} cm {}", cardinal(direction_deg)),
            }
        };
        let map_points = self
            .points
            .iter()
            .enumerate()
            .map(|(point_index, map_point)| MapPoint {
                id: map_point.id.clone(),
                label: map_point.label.clone(),
                x_m: map_point.x_m,
                y_m: map_point.y_m,
                status: if map_point.captured {
                    PointStatus::Captured
                } else if !self.completed && point_index == self.current {
                    PointStatus::Current
                } else {
                    PointStatus::Pending
                },
                uncertainty_radius_m: Some(if map_point.captured { 0.08 } else { 0.25 }),
            })
            .collect();
        let captured = self.points.iter().filter(|point| point.captured).count();
        let radius_m = (0.25 - 0.02 * captured as f64).max(0.08);
        PositionGuidance {
            survey_id: self.survey_id.clone(),
            point_index: (index + 1) as u32,
            point_count: self.points.len() as u32,
            next_point: MapPoint {
                id: point.id.clone(),
                label: point.label.clone(),
                x_m: point.x_m,
                y_m: point.y_m,
                status: if self.completed {
                    PointStatus::Captured
                } else {
                    PointStatus::Current
                },
                uncertainty_radius_m: Some(radius_m),
            },
            map: SurveyMap {
                width_m: MAP_SIZE_M[0],
                height_m: MAP_SIZE_M[1],
                speakers: vec![
                    MapSpeaker {
                        id: "spk_l".to_string(),
                        label: "L".to_string(),
                        x_m: MAP_SPEAKERS_M[0][0],
                        y_m: MAP_SPEAKERS_M[0][1],
                    },
                    MapSpeaker {
                        id: "spk_r".to_string(),
                        label: "R".to_string(),
                        x_m: MAP_SPEAKERS_M[1][0],
                        y_m: MAP_SPEAKERS_M[1][1],
                    },
                ],
                seat: MapSeat {
                    x_m: MAP_SEAT_M[0],
                    y_m: MAP_SEAT_M[1],
                },
                points: map_points,
            },
            uncertainty: Uncertainty {
                radius_m,
                improved_pct: None,
            },
            guidance,
            level: None,
        }
    }

    /// Ask the joined phone for one capture. Returns the wire request and
    /// where its outcome arrives. One request at a time.
    pub fn request(
        &mut self,
        ask: CaptureAsk,
    ) -> Result<(CaptureRequest, CaptureReply), SurveyError> {
        if self.completed {
            return Err(SurveyError::NotActive);
        }
        if self.pending.is_some() {
            return Err(SurveyError::CaptureBusy);
        }
        let sweep = SweepSettings {
            output_route: Some(ask.output_route.clone()),
            ..self.sweep.clone()
        };
        sweep.validate()?;
        let request_id = format!(
            "{}.{}.{}",
            ask.point_id,
            ask.channel.as_str(),
            self.next_request
        );
        let request = CaptureRequest {
            survey_id: self.survey_id.clone(),
            point_id: request_id.clone(),
            duration_ms: sweep.capture_duration_ms(),
            sample_rate_hz: sweep.sample_rate_hz,
            channels: 1,
            encoding: SampleEncoding::F32le,
            max_chunk_bytes: CAPTURE_MAX_CHUNK_BYTES,
            output_route: sweep.output_route.clone(),
        };
        nf_remote_proto::Message::new(
            "s-check",
            nf_remote_proto::MessageBody::CaptureRequest(request.clone()),
        )
        .validate()
        .map_err(|error| SurveyError::InvalidSweep(error.to_string()))?;
        self.next_request += 1;
        let (reply, outcome) = sync_channel(1);
        self.pending = Some(PendingCapture {
            request_id,
            ask,
            sweep,
            phase: CapturePhase::Ready,
            reply,
            stop: SweepStop::default(),
        });
        Ok((request, outcome))
    }

    /// Stop waiting for the requested capture with `error`, and stop its
    /// sweep if one is playing. Returns the wire point id of the request that
    /// was waiting, if any.
    pub fn cancel_pending(&mut self, error: SurveyError) -> Option<String> {
        let pending = self.pending.take()?;
        pending.stop.stop();
        let request_id = pending.request_id.clone();
        pending.finish(Err(error));
        Some(request_id)
    }

    /// Whether `device_id` may take part in this survey right now.
    fn authorize_phone(&self, device_id: &str) -> Result<(), BackendError> {
        if self.resumed && self.link.expired(survey_link::now_ms()) {
            return Err(BackendError::new(
                ErrorCode::SurveyNotActive,
                LinkError::Expired.to_string(),
                false,
            ));
        }
        if self.resumed
            && !self.link.paired_device_ids.is_empty()
            && !self.link.is_paired_to(device_id)
        {
            return Err(BackendError::permission_denied(
                "This phone is not paired with the resumed survey. Pair it again from the desktop's hand-off sheet.",
            ));
        }
        Ok(())
    }

    /// Record that `device_id` joined, then persist the association.
    fn bind_phone(&mut self, device_id: &str) -> Result<(), BackendError> {
        self.link.bind_device(device_id, survey_link::now_ms());
        self.persist_link().map_err(|error| {
            tracing::error!("The phone pairing could not be saved: {error}");
            BackendError::internal("The desktop could not save the phone pairing. Try again.")
        })
    }

    fn persist_link(&self) -> io::Result<()> {
        if !self.persist_links {
            return Ok(());
        }
        survey_link::save(&self.data_dir, &self.link)
    }

    /// What `auth_ok` tells a phone about this live survey.
    fn resume_hint(&self, device_id: &str) -> Option<SurveyResume> {
        if self.completed || self.authorize_phone(device_id).is_err() {
            return None;
        }
        Some(resume_hint_for(&self.survey_id, &self.points, true))
    }

    /// Rebuild the per-position state from restored recordings. A restored
    /// position is captured, so it is never requested from the phone again.
    fn restore_positions(&mut self, restored: &[CaptureSummary]) {
        for point in self.points.iter_mut() {
            match restored.iter().find(|summary| summary.point_id == point.id) {
                Some(summary) => {
                    point.captured = true;
                    point.phase = CapturePhase::Captured;
                    point.capture = Some(capture_record_from_summary(summary, &self.survey_id));
                }
                None => {
                    point.captured = false;
                    point.phase = CapturePhase::Pending;
                    point.capture = None;
                }
            }
        }
        self.current = self
            .points
            .iter()
            .position(|point| !point.captured)
            .unwrap_or(self.points.len().saturating_sub(1));
        self.completed = self.points.iter().all(|point| point.captured);
        if !self.completed {
            self.points[self.current].phase = CapturePhase::Ready;
        }
        self.link.captured_point_ids = self
            .points
            .iter()
            .filter(|point| point.captured)
            .map(|point| point.id.clone())
            .collect();
    }

    /// Join this survey as the phone microphone, as the paired phone `device_id`.
    pub fn join(
        &mut self,
        device_id: &str,
        survey_id: Option<&str>,
        role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        let result = self.try_join(device_id, survey_id, role);
        self.join_rejection = result.as_ref().err().map(|error| error.message.clone());
        result
    }

    fn try_join(
        &mut self,
        device_id: &str,
        survey_id: Option<&str>,
        _role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        if self.completed {
            return Err(BackendError::survey_not_active());
        }
        if let Some(requested) = survey_id {
            if requested != self.survey_id {
                return Err(BackendError::survey_not_active());
            }
        }
        self.authorize_phone(device_id)?;
        self.bind_phone(device_id)?;
        let first_join = !self.phone_joined;
        self.phone_joined = true;
        if first_join {
            if let Some(sink) = &self.event_sink {
                sink(SurveyEvent::PhoneJoined {
                    survey_id: self.survey_id.clone(),
                    point_index: self.status().point_index,
                    point_count: self.points.len() as u32,
                });
            }
        }
        // The desktop leads: joining never starts a capture.
        Ok(SurveySession {
            status: self.status(),
            guidance: self.guidance(),
            capture_request: None,
        })
    }

    /// The phone has started recording the requested capture: play the sweep.
    /// Returns the sweep, whether the live correction stays on, and the flag
    /// that stops it.
    ///
    /// Idempotent while playback/upload is already in flight, so a retried
    /// `capture_ready` does not start a second sweep.
    fn capture_ready(
        &mut self,
        survey_id: &str,
        point_id: &str,
    ) -> Result<Option<(SweepSettings, bool, SweepStop)>, BackendError> {
        if survey_id != self.survey_id || self.completed {
            return Err(BackendError::survey_not_active());
        }
        let Some(pending) = self
            .pending
            .as_mut()
            .filter(|pending| pending.request_id == point_id)
        else {
            return Err(BackendError::capture_rejected(
                "The desktop is not waiting for that capture.",
            ));
        };
        if matches!(
            pending.phase,
            CapturePhase::Playing | CapturePhase::Uploading
        ) {
            return Ok(None);
        }
        pending.phase = CapturePhase::Playing;
        if let Some(sink) = &self.event_sink {
            sink(SurveyEvent::SweepStarted {
                survey_id: self.survey_id.clone(),
                point_id: pending.ask.point_id.clone(),
                duration_ms: pending.sweep.capture_duration_ms(),
            });
        }
        Ok(Some((
            pending.sweep.clone(),
            pending.ask.keep_live_processing,
            pending.stop.clone(),
        )))
    }

    /// Playback worker result: wait for the upload, or fail the request.
    fn playback_finished(&mut self, point_id: &str, result: Result<PlaybackReport, String>) {
        let matches = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.request_id == point_id);
        if !matches {
            return;
        }
        match result {
            Ok(_) => {
                if let Some(pending) = self.pending.as_mut() {
                    pending.phase = CapturePhase::Uploading;
                }
            }
            Err(message) => {
                // The recording would hold no sweep, so the upload is not awaited.
                self.cancel_pending(SurveyError::Playback(message));
            }
        }
    }

    /// Accept a complete, hash-verified phone capture for the pending request.
    pub fn capture_complete(
        &mut self,
        capture: CapturedPoint,
    ) -> Result<CaptureOutcome, BackendError> {
        if capture.survey_id != self.survey_id || self.completed {
            return Err(BackendError::survey_not_active());
        }
        let pending = match self.pending.take() {
            Some(pending) if pending.request_id == capture.point_id => pending,
            other => {
                self.pending = other;
                return Err(BackendError::capture_rejected(
                    "The desktop is not waiting for that capture.",
                ));
            }
        };
        match self.ingest(&pending, &capture) {
            Ok((result, done)) => {
                if let Some(sink) = &self.event_sink {
                    sink(SurveyEvent::CaptureReceived {
                        survey_id: self.survey_id.clone(),
                        point_id: pending.ask.point_id.clone(),
                        channel: pending.ask.channel,
                        snr_db: done.summary.snr_db,
                    });
                }
                pending.finish(Ok(done));
                Ok(CaptureOutcome {
                    result,
                    guidance: None,
                    capture_request: None,
                    ended: None,
                })
            }
            Err(error) => {
                pending.finish(Err(SurveyError::CaptureFailed(error.message.clone())));
                Err(error)
            }
        }
    }

    /// Deconvolve, correct drift and store one recording.
    fn ingest(
        &self,
        pending: &PendingCapture,
        capture: &CapturedPoint,
    ) -> Result<(CaptureResult, PhoneCaptureDone), BackendError> {
        if capture.sample_rate_hz != CAPTURE_SAMPLE_RATE_HZ {
            return Err(BackendError::capture_rejected(
                "The capture must be 48 kHz mono audio.",
            ));
        }
        if capture.samples.is_empty() {
            return Err(BackendError::capture_rejected(
                "The capture arrived with no audio samples.",
            ));
        }
        if capture.samples.iter().any(|sample| !sample.is_finite()) {
            return Err(BackendError::capture_rejected(
                "The capture contained a non-finite sample.",
            ));
        }
        let peak = capture
            .samples
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        let clipped = peak >= CLIP_LEVEL;
        let peak_dbfs = 20.0 * f64::from(peak).max(1e-12).log10();

        let recording: Vec<f64> = capture
            .samples
            .iter()
            .map(|sample| f64::from(*sample))
            .collect();
        let sweep = Sweep::new(pending.sweep.spec()).map_err(|error| {
            BackendError::capture_rejected(format!("Sweep setup failed: {error}."))
        })?;
        let deconvolution = sweep.deconvolve(&recording).map_err(|error| {
            BackendError::capture_rejected(format!(
                "The phone capture could not be deconvolved: {error}."
            ))
        })?;
        let located = locate_response(deconvolution.aligned(), CAPTURE_SAMPLE_RATE_HZ)
            .map_err(BackendError::capture_rejected)?;
        // Timing marks around the sweep give the phone's clock drift; undo it
        // and measure again. Without marks, fall back to the sweep estimate.
        let marked = nf_room::timing::marked_sweep(&sweep);
        let corrected = nf_room::timing::mark_drift(
            &recording,
            &marked,
            located.peak_delay_samples,
            CAPTURE_SAMPLE_RATE_HZ,
        )
        .and_then(|found| {
            let resampled = nf_room::timing::undo_clock_drift(&recording, found.ppm)?;
            let deconvolution = sweep.deconvolve(&resampled).ok()?;
            let located = locate_response(deconvolution.aligned(), CAPTURE_SAMPLE_RATE_HZ).ok()?;
            let nominal = (marked.mark_starts[1] - marked.mark_starts[0]) as f64;
            Some((
                located,
                CaptureDrift {
                    ppm: found.ppm,
                    measured_span_samples: nominal * found.clock_ratio,
                    nominal_span_samples: nominal,
                },
            ))
        });
        let drift_corrected = corrected.is_some();
        let (located, drift) = match corrected {
            Some((located, drift)) => (located, Some(drift)),
            None => {
                let drift = estimate_capture_drift(
                    &recording,
                    &sweep,
                    located.peak_delay_samples,
                    CAPTURE_SAMPLE_RATE_HZ,
                );
                (located, drift)
            }
        };
        let ir = located.ir.clone();
        let drift_ppm = drift.map(|drift| drift.ppm);
        let drift_ms = drift.map(|drift| drift.drift_ms(pending.sweep.duration_s));
        // A drift the marks corrected no longer costs timing or phase.
        let warning = drift
            .filter(|drift| !drift_corrected && drift.is_high())
            .map(|drift| {
                format!(
                    "Clock drift {:.0} ppm is above the {:.0} ppm threshold; timing and phase may be less accurate.",
                    drift.ppm, DRIFT_WARN_PPM
                )
            });
        let sink = self
            .capture_sink
            .as_ref()
            .ok_or_else(|| BackendError::internal("The desktop cannot store captures."))?;
        let summary = sink(PhoneCapture {
            survey_id: &pending.ask.draft_id,
            point_id: &pending.ask.point_id,
            label: &pending.ask.label,
            channel: pending.ask.channel,
            samples: &ir,
            clipped,
            sweep: &pending.sweep,
            drift_ppm,
            warning: warning.clone(),
            upload_sha256: &capture.sha256,
            captured_at_ms: unix_ms(),
        })
        .map_err(BackendError::internal)?;
        let analysis = analyze(&ir, CAPTURE_SAMPLE_RATE_HZ).ok();
        let radius_m = self.guidance().uncertainty.radius_m;
        let result = CaptureResult {
            survey_id: self.survey_id.clone(),
            point_id: capture.point_id.clone(),
            accepted: true,
            reason: None,
            warning: warning.clone(),
            metrics: CaptureMetrics {
                snr_db: summary.snr_db.unwrap_or(40.0).clamp(0.0, 120.0),
                drift_ms: drift_ms.unwrap_or(0.0),
                drift_ppm,
                position_uncertainty_m: radius_m,
            },
            // Positions guide only; a capture never changes them.
            uncertainty: UncertaintyDelta {
                before_radius_m: radius_m,
                after_radius_m: radius_m,
                improved_pct: 0.0,
            },
            response_preview: response_preview(analysis.as_ref().map(|a| &a.magnitude)),
        };
        let done = PhoneCaptureDone {
            band_snr: nf_room::band_snr(&ir, CAPTURE_SAMPLE_RATE_HZ),
            summary,
            peak_dbfs,
            clipped,
            too_quiet: peak_dbfs < MIN_PEAK_DBFS,
            drift_ppm,
            drift_ms,
            onset_delay_samples: located.peak_delay_samples,
            warning,
        };
        Ok((result, done))
    }
}

/// Shared owner of the current survey.
pub struct SurveyHub {
    data_dir: PathBuf,
    current: Mutex<Option<ActiveSurvey>>,
    event_sink: Mutex<Option<SurveyEventSink>>,
    capture_sink: Mutex<Option<PhoneCaptureSink>>,
    playback_sink: Mutex<Option<SweepPlaybackSink>>,
    /// Held while a sweep plays, so a sweep for a new request waits until a
    /// cancelled one has stopped and restored live processing.
    sweeping: Arc<Mutex<()>>,
}

impl std::fmt::Debug for SurveyHub {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SurveyHub")
            .field("data_dir", &self.data_dir)
            .field("active", &self.is_active())
            .finish_non_exhaustive()
    }
}

impl SurveyHub {
    /// Create a hub that stores IR sidecars under `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            data_dir: data_dir.into(),
            current: Mutex::new(None),
            event_sink: Mutex::new(None),
            capture_sink: Mutex::new(None),
            playback_sink: Mutex::new(None),
            sweeping: Arc::new(Mutex::new(())),
        })
    }

    /// Install the shell event sink.
    pub fn set_event_sink(&self, sink: SurveyEventSink) {
        if let Ok(mut slot) = self.event_sink.lock() {
            *slot = Some(sink);
        }
    }

    /// Install the durable capture sink.
    pub fn set_capture_sink(&self, sink: PhoneCaptureSink) {
        if let Ok(mut slot) = self.capture_sink.lock() {
            *slot = Some(sink);
        }
    }

    /// Install the output-side sweep player.
    pub fn set_playback_sink(&self, sink: SweepPlaybackSink) {
        if let Ok(mut slot) = self.playback_sink.lock() {
            *slot = Some(sink);
        }
    }

    /// Directory holding the survey recordings and links (the app data root).
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Draft id of the active survey, when it was started from the wizard.
    pub fn active_draft_id(&self) -> Option<String> {
        self.current.lock().ok().and_then(|slot| {
            slot.as_ref()
                .and_then(|survey| survey.link.draft_id.clone())
        })
    }

    /// Start a survey unless one is already active.
    pub fn start(
        &self,
        name: Option<String>,
        point_count: Option<usize>,
    ) -> Result<SurveySnapshot, SurveyError> {
        self.start_with_sweep(name, point_count, SweepSettings::default())
    }

    /// Start a survey with explicit sweep settings (tests and future UI).
    pub fn start_with_sweep(
        &self,
        name: Option<String>,
        point_count: Option<usize>,
        sweep: SweepSettings,
    ) -> Result<SurveySnapshot, SurveyError> {
        self.start_linked(name, point_count, sweep, None, None)
    }

    /// Start a survey whose phone association is saved, so a phone can rejoin
    /// it after a restart. `draft_id` ties it to the wizard draft and
    /// `desktop_pin` records the certificate the phone trusts.
    pub fn start_linked(
        &self,
        name: Option<String>,
        point_count: Option<usize>,
        sweep: SweepSettings,
        draft_id: Option<String>,
        desktop_pin: Option<String>,
    ) -> Result<SurveySnapshot, SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        if slot.is_some() {
            return Err(SurveyError::AlreadyActive);
        }
        let event_sink = self.event_sink.lock().ok().and_then(|slot| slot.clone());
        let playback_sink = self.playback_sink.lock().ok().and_then(|slot| slot.clone());
        let mut survey = ActiveSurvey::new(
            self.data_dir.clone(),
            name.unwrap_or_else(|| "Phone measurement".to_string()),
            point_count.unwrap_or(DEFAULT_POINT_COUNT),
            sweep,
            event_sink,
            playback_sink,
        )?;
        survey.capture_sink = self.capture_sink.lock().ok().and_then(|slot| slot.clone());
        survey.link.draft_id = draft_id;
        survey.link.desktop_pin = desktop_pin;
        survey.persist_links = true;
        survey.persist_link()?;
        let snapshot = survey.snapshot();
        *slot = Some(survey);
        Ok(snapshot)
    }

    /// Stop the active survey, if any.
    pub fn stop(&self, reason: SurveyEndReason) -> Result<Option<SurveySnapshot>, SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        let Some(mut survey) = slot.take() else {
            return Ok(None);
        };
        survey.cancel_pending(SurveyError::NotActive);
        survey.completed = true;
        let snapshot = survey.snapshot();
        if let Some(sink) = &survey.event_sink {
            sink(SurveyEvent::SurveyEnded {
                survey_id: survey.survey_id.clone(),
                reason,
            });
        }
        Ok(Some(snapshot))
    }

    /// Current snapshot, if a survey is active.
    pub fn snapshot(&self) -> Option<SurveySnapshot> {
        self.current
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(ActiveSurvey::snapshot))
    }

    /// Whether a survey is active.
    pub fn is_active(&self) -> bool {
        self.current
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }

    /// Reattach a saved survey after a restart. `restored` are the recordings
    /// reloaded from the capture store; their positions are not asked again.
    pub fn resume(
        &self,
        link: SurveyLink,
        restored: &[CaptureSummary],
        desktop_pin: &str,
    ) -> Result<SurveySnapshot, SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        if slot.is_some() {
            return Err(SurveyError::ResumeBlocked);
        }
        link.check_resumable(survey_link::now_ms(), desktop_pin)?;
        let event_sink = self.event_sink.lock().ok().and_then(|slot| slot.clone());
        let playback_sink = self.playback_sink.lock().ok().and_then(|slot| slot.clone());
        let mut survey = ActiveSurvey::new(
            self.data_dir.clone(),
            link.name.clone(),
            link.point_count,
            link.sweep.clone(),
            event_sink,
            playback_sink,
        )?;
        survey.capture_sink = self.capture_sink.lock().ok().and_then(|slot| slot.clone());
        survey.survey_id = link.survey_id.clone();
        survey.started_at_ms = link.created_at_ms;
        survey.link = link;
        survey.persist_links = true;
        survey.resumed = true;
        survey.restore_positions(restored);
        survey.persist_link()?;
        let snapshot = survey.snapshot();
        *slot = Some(survey);
        Ok(snapshot)
    }

    /// Resume hint for `auth_ok`: the live survey this phone may join, or else
    /// a saved, unexpired survey it was paired to (inactive until resumed).
    pub fn resume_hint(&self, device_id: &str) -> Option<SurveyResume> {
        if let Ok(slot) = self.current.lock() {
            if let Some(survey) = slot.as_ref() {
                return survey.resume_hint(device_id);
            }
        }
        let link = survey_link::find_for_device(&self.data_dir, device_id, survey_link::now_ms())?;
        let hint = SurveyResume {
            survey_id: link.survey_id.clone(),
            point_index: next_point_index(link.point_count, &link.captured_point_ids),
            point_count: link.point_count as u32,
            captured_point_ids: link.captured_point_ids.clone(),
            active: false,
        };
        Some(hint)
    }

    /// Join the active survey as the paired phone `device_id`.
    pub fn join(
        &self,
        device_id: &str,
        survey_id: Option<&str>,
        role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        let mut slot = self
            .current
            .lock()
            .map_err(|_| BackendError::internal("The room survey state is unavailable."))?;
        let survey = slot.as_mut().ok_or_else(BackendError::survey_not_active)?;
        survey.join(device_id, survey_id, role)
    }

    /// Ask the joined phone for one capture; see [`ActiveSurvey::request`].
    pub fn request_capture(
        &self,
        ask: CaptureAsk,
    ) -> Result<(CaptureRequest, CaptureReply), SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        slot.as_mut().ok_or(SurveyError::NotActive)?.request(ask)
    }

    /// Stop waiting for the requested capture with `error`. Returns the survey
    /// and wire point id of the request that was waiting, if any.
    pub fn cancel_capture(&self, error: SurveyError) -> Option<(String, String)> {
        let mut slot = self.current.lock().ok()?;
        let survey = slot.as_mut()?;
        let point_id = survey.cancel_pending(error)?;
        Some((survey.survey_id.clone(), point_id))
    }

    /// The last joined phone left `survey_id`: its requested capture cannot arrive.
    pub fn phone_left(&self, survey_id: &str) {
        if let Ok(mut slot) = self.current.lock() {
            if let Some(survey) = slot.as_mut().filter(|survey| survey.survey_id == survey_id) {
                survey.cancel_pending(SurveyError::PhoneLeft);
            }
        }
    }

    /// Phone is recording: start the sweep worker for the requested capture.
    ///
    /// The worker runs on its own thread because a sweep is seconds long and
    /// this call comes from the Tokio connection task.
    pub fn capture_ready(
        self: &Arc<Self>,
        survey_id: &str,
        point_id: &str,
    ) -> Result<(), BackendError> {
        let (started, playback_sink) = {
            let mut slot = self
                .current
                .lock()
                .map_err(|_| BackendError::internal("The room survey state is unavailable."))?;
            let survey = slot.as_mut().ok_or_else(BackendError::survey_not_active)?;
            (
                survey.capture_ready(survey_id, point_id)?,
                survey.playback_sink.clone(),
            )
        };
        let Some((sweep, keep_live_processing, stop)) = started else {
            return Ok(());
        };
        let hub = Arc::clone(self);
        let point_id = point_id.to_string();
        let finish = move |result: Result<PlaybackReport, String>| {
            if let Ok(mut slot) = hub.current.lock() {
                if let Some(survey) = slot.as_mut() {
                    survey.playback_finished(&point_id, result);
                }
            }
        };
        let Some(sink) = playback_sink else {
            // No output configured (tests or a non-macOS build): move straight
            // to uploading so the ingest path can still be exercised.
            finish(Ok(PlaybackReport {
                start_host_time_ns: None,
                started_at_ms: unix_ms(),
                duration_ms: sweep.capture_duration_ms(),
            }));
            return Ok(());
        };
        let sweeping = Arc::clone(&self.sweeping);
        std::thread::Builder::new()
            .name("nf-survey-sweep".to_string())
            .spawn(move || {
                let _one_at_a_time = sweeping.lock().unwrap_or_else(|poison| poison.into_inner());
                let result = if stop.is_stopped() {
                    Err("The desktop cancelled this capture.".to_string())
                } else {
                    sink(sweep, keep_live_processing, stop)
                };
                finish(result)
            })
            .map_err(|error| {
                BackendError::internal(format!("cannot start sweep playback: {error}"))
            })?;
        Ok(())
    }

    /// Accept a complete capture.
    pub fn capture_complete(&self, capture: CapturedPoint) -> Result<CaptureOutcome, BackendError> {
        let mut slot = self
            .current
            .lock()
            .map_err(|_| BackendError::internal("The room survey state is unavailable."))?;
        let survey = slot.as_mut().ok_or_else(BackendError::survey_not_active)?;
        survey.capture_complete(capture)
    }
}

/// Stable point id for the `index`th position (zero-based).
fn point_id(index: usize) -> String {
    format!("pt_{:03}", index + 1)
}

/// 1-based index of the first position without a recording (or the end).
fn next_point_index(point_count: usize, captured: &[String]) -> u32 {
    (0..point_count)
        .find(|&index| !captured.iter().any(|id| *id == point_id(index)))
        .map_or(point_count, |index| index + 1) as u32
}

fn resume_hint_for(survey_id: &str, points: &[SurveyPoint], active: bool) -> SurveyResume {
    let captured_point_ids: Vec<String> = points
        .iter()
        .filter(|point| point.captured)
        .map(|point| point.id.clone())
        .collect();
    SurveyResume {
        survey_id: survey_id.to_string(),
        point_index: next_point_index(points.len(), &captured_point_ids),
        point_count: points.len() as u32,
        captured_point_ids,
        active,
    }
}

/// Position summary rebuilt from a restored recording. The upload SHA-256 and
/// capture time come from the sidecar when it has them; older recordings
/// leave them empty.
fn capture_record_from_summary(summary: &CaptureSummary, survey_id: &str) -> CaptureRecord {
    CaptureRecord {
        point_id: summary.point_id.clone(),
        sample_count: summary.samples,
        sha256: summary.upload_sha256.clone().unwrap_or_default(),
        snr_db: summary.snr_db,
        direct_delay_samples: summary
            .direct_delay_ms
            .map(|ms| ms * f64::from(summary.sample_rate) / 1_000.0),
        onset_delay_samples: None,
        drift_ppm: summary.drift_ppm,
        drift_ms: None,
        warning: summary.drift_warning.clone(),
        playback_start_host_time_ns: None,
        ir_path: Some(format!("room/{survey_id}/ir/{}.wav", summary.point_id)),
        ir_sha256: None,
        analysis_id: None,
        captured_at_ms: summary.captured_at_ms.unwrap_or(0),
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

fn cardinal(direction_deg: f64) -> &'static str {
    match (((direction_deg + 45.0) / 90.0).floor() as i64).rem_euclid(4) {
        0 => "north",
        1 => "east",
        2 => "south",
        _ => "west",
    }
}

fn response_preview(spectrum: Option<&MagnitudeSpectrum>) -> Option<Vec<ResponsePoint>> {
    let spectrum = spectrum?;
    let curve = spectrum.normalized_log_curve(60.0, 16_000.0, 24, 1_000.0)?;
    let points: Vec<ResponsePoint> = curve
        .into_iter()
        .map(|(frequency_hz, spl_db)| ResponsePoint {
            frequency_hz,
            spl_db: spl_db.clamp(-160.0, 160.0),
        })
        .collect();
    (!points.is_empty()).then_some(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn sweep_settings_request_the_protocol_duration() {
        let sweep = SweepSettings::default();
        sweep.validate().unwrap();
        assert_eq!(sweep.capture_duration_ms(), 9_520);
    }

    #[test]
    fn guidance_is_valid_for_every_point_and_completion() {
        let mut survey = ActiveSurvey::new(
            std::env::temp_dir().join("nf-survey-guidance"),
            "Test",
            9,
            SweepSettings::default(),
            None,
            None,
        )
        .unwrap();
        for index in 0..9 {
            assert_eq!(survey.status().point_index, index + 1);
            let guidance = survey.guidance();
            assert_eq!(guidance.point_index, index + 1);
            assert_eq!(guidance.point_count, 9);
            assert!(!guidance.guidance.text.is_empty());
            assert!(guidance.guidance.text.len() <= 160);
            assert!(guidance.next_point.id.starts_with("pt_"));
            assert!(guidance.map.points.len() == 9);
            survey.current += 1;
        }
        survey.current = 8;
        survey.completed = true;
        let guidance = survey.guidance();
        assert_eq!(guidance.guidance.action, GuidanceAction::Done);
        assert!(matches!(
            survey.request(ask("p0", CaptureChannel::Left)),
            Err(SurveyError::NotActive)
        ));
    }

    fn ask(point_id: &str, channel: CaptureChannel) -> CaptureAsk {
        CaptureAsk {
            draft_id: "draft-test".to_string(),
            point_id: point_id.to_string(),
            channel,
            label: format!("Spot {point_id}"),
            output_route: vec![0],
            keep_live_processing: false,
        }
    }

    fn storing(survey: &mut ActiveSurvey, root: &Path) {
        let store = Arc::new(crate::capture_store::CaptureStore::with_root(root));
        survey.capture_sink = Some(Arc::new(move |capture| {
            crate::capture_store::store_phone_capture(&store, capture)
        }));
    }

    #[test]
    fn joining_offers_no_capture_and_requests_go_one_at_a_time() {
        let root = restart_root("lead");
        let mut survey =
            ActiveSurvey::new(&root, "Lead", 3, SweepSettings::default(), None, None).unwrap();
        let session = survey
            .join("phone", None, SurveyRole::PhoneMic)
            .expect("join");
        assert!(session.capture_request.is_none(), "the desktop leads");
        let (request, reply) = survey.request(ask("p0", CaptureChannel::Right)).unwrap();
        assert_eq!(request.point_id, "p0.right.1");
        assert_eq!(request.output_route, Some(vec![0]));
        assert!(matches!(
            survey.request(ask("p1", CaptureChannel::Left)),
            Err(SurveyError::CaptureBusy)
        ));
        assert_eq!(
            survey.cancel_pending(SurveyError::CaptureCancelled),
            Some(request.point_id.clone())
        );
        assert!(matches!(
            reply.recv().unwrap(),
            Err(SurveyError::CaptureCancelled)
        ));
        // A cancelled request's late upload is refused.
        let late = CapturedPoint {
            survey_id: request.survey_id.clone(),
            point_id: request.point_id,
            sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
            samples: vec![0.0; 16],
            sha256: "0".repeat(64),
        };
        assert_eq!(
            survey.capture_complete(late).unwrap_err().code,
            ErrorCode::CaptureRejected
        );
        // The same spot can be asked for again, under a new wire id.
        let (again, _) = survey.request(ask("p0", CaptureChannel::Right)).unwrap();
        assert_eq!(again.point_id, "p0.right.2");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn events_serialize_camel_case_for_the_tauri_ui() {
        let event = SurveyEvent::PhoneJoined {
            survey_id: "srv_test".to_string(),
            point_index: 1,
            point_count: 9,
        };
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["type"], "phoneJoined");
        assert_eq!(value["surveyId"], "srv_test");
        assert_eq!(value["pointCount"], 9);
    }

    #[test]
    fn sweep_started_serializes_for_the_tauri_ui() {
        let event = SurveyEvent::SweepStarted {
            survey_id: "srv_test".to_string(),
            point_id: "p0".to_string(),
            duration_ms: 6_020,
        };
        assert_eq!(event.event_name(), "remote-survey:sweep-started");
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["type"], "sweepStarted");
        assert_eq!(value["pointId"], "p0");
        assert_eq!(value["durationMs"], 6_020);
    }

    fn simulate_phone_capture(
        samples: &[f64],
        duration_ms: u32,
        latency_ms: f64,
        drift_ppm: f64,
        seed: u64,
    ) -> Vec<f32> {
        let sample_rate = CAPTURE_SAMPLE_RATE_HZ as usize;
        let total = duration_ms as usize * sample_rate / 1_000;
        let scale = 1.0 + drift_ppm / 1_000_000.0;
        let latency = latency_ms * sample_rate as f64 / 1_000.0;
        let mut state = seed.max(1);
        let mut next_noise = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state as f64 / u64::MAX as f64) * 2.0 - 1.0
        };
        let mut recording = vec![0.0_f32; total];
        for (index, slot) in recording.iter_mut().enumerate() {
            let position = (index as f64 - latency) / scale;
            let signal = if position >= 0.0 && position < (samples.len() - 1) as f64 {
                let left = position.floor() as usize;
                let fraction = position - left as f64;
                0.3 * (samples[left] * (1.0 - fraction) + samples[left + 1] * fraction)
            } else {
                0.0
            };
            *slot = (signal + 0.0015 * next_noise()) as f32;
        }
        recording
    }

    #[test]
    fn phone_capture_with_latency_drift_and_noise_recovers_the_ir() {
        let root = std::env::temp_dir().join(format!(
            "nf-survey-ingest-{}-{}",
            std::process::id(),
            unix_ms()
        ));
        let settings = SweepSettings {
            duration_s: 1.0,
            fade_s: 0.005,
            tail_ms: 500,
            ..SweepSettings::default()
        };
        let mut survey =
            ActiveSurvey::new(&root, "Phone ingest", 4, settings.clone(), None, None).unwrap();
        storing(&mut survey, &root);
        let sweep = Sweep::new(settings.spec()).unwrap();
        // Deterministic pseudo-random latency in 0..800 ms per case, plus the
        // boundary cases; nothing in the ingest path may trust the timestamp.
        let mut latency_state = 0x5eed_1234_u64;
        let mut next_latency_ms = || {
            latency_state ^= latency_state << 13;
            latency_state ^= latency_state >> 7;
            latency_state ^= latency_state << 17;
            (latency_state % 800_000) as f64 / 1_000.0
        };
        let cases = [
            (0.0, 0.0),
            (next_latency_ms(), 40.0),
            (next_latency_ms(), 25.0),
            (799.9, 140.0),
        ];
        for (case, (latency_ms, drift_ppm)) in cases.into_iter().enumerate() {
            let (request, reply) = survey
                .request(ask(&format!("p{case}"), CaptureChannel::Left))
                .unwrap();
            assert_eq!(request.duration_ms, 6_020);
            let recording = simulate_phone_capture(
                sweep.samples(),
                request.duration_ms,
                latency_ms,
                drift_ppm,
                0x5eed + case as u64,
            );
            let capture = CapturedPoint {
                survey_id: request.survey_id.clone(),
                point_id: request.point_id.clone(),
                sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
                samples: recording,
                sha256: "0".repeat(64),
            };
            let outcome = survey.capture_complete(capture).expect("capture accepted");
            assert!(outcome.result.accepted);
            assert!(
                outcome.capture_request.is_none(),
                "no capture follows on its own"
            );
            let done = reply.recv().unwrap().expect("stored capture");
            assert_eq!(done.summary.handle, format!("draft-test/p{case}/left"));
            let store = crate::capture_store::CaptureStore::with_root(&root);
            let restored = store.load_survey("draft-test").unwrap();
            assert_eq!(restored.restored.len(), case + 1);
            assert!(restored.failures.is_empty());
            assert!(
                outcome.result.metrics.snr_db > 12.0,
                "case {case} snr {}",
                outcome.result.metrics.snr_db
            );
            if drift_ppm > 100.0 {
                assert!(outcome.result.warning.is_some(), "expected a drift warning");
                let ppm = outcome.result.metrics.drift_ppm.expect("drift ppm");
                assert!((ppm - drift_ppm).abs() < 30.0, "case {case} drift {ppm}");
            }
            let onset = done.onset_delay_samples;
            let expected_onset = latency_ms * 48.0;
            assert!(
                (onset - expected_onset).abs() < 24.0,
                "case {case}: onset {onset} expected {expected_onset}"
            );
            let ir = store
                .resolve("draft-test", std::slice::from_ref(&done.summary.handle))
                .unwrap()
                .remove(0);
            let (peak, _) = ir.samples.iter().enumerate().fold(
                (0_usize, 0.0_f64),
                |(best, value), (index, sample)| {
                    if sample.abs() > value {
                        (index, sample.abs())
                    } else {
                        (best, value)
                    }
                },
            );
            let expected_peak = expected_onset.min(480.0);
            assert!(
                (peak as f64 - expected_peak).abs() < 20.0,
                "case {case}: windowed IR peak {peak} expected {expected_peak}"
            );
        }
        assert!(!survey.completed(), "only the desktop ends the survey");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn timing_marks_correct_phone_drift() {
        let root = std::env::temp_dir().join(format!(
            "nf-survey-marks-{}-{}",
            std::process::id(),
            unix_ms()
        ));
        let settings = SweepSettings {
            duration_s: 1.0,
            fade_s: 0.005,
            tail_ms: 500,
            ..SweepSettings::default()
        };
        let mut survey =
            ActiveSurvey::new(&root, "Phone marks", 4, settings.clone(), None, None).unwrap();
        storing(&mut survey, &root);
        let sweep = Sweep::new(settings.spec()).unwrap();
        let marked = nf_room::timing::marked_sweep(&sweep);
        for (case, drift_ppm) in [140.0, -45.0].into_iter().enumerate() {
            let (request, reply) = survey
                .request(ask(&format!("p{case}"), CaptureChannel::Both))
                .unwrap();
            assert_eq!(request.duration_ms, 6_020);
            let latency_ms = 120.0;
            let recording = simulate_phone_capture(
                &marked.samples,
                request.duration_ms,
                latency_ms,
                drift_ppm,
                0x3a7c + case as u64,
            );
            let capture = CapturedPoint {
                survey_id: request.survey_id.clone(),
                point_id: request.point_id.clone(),
                sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
                samples: recording,
                sha256: "0".repeat(64),
            };
            let outcome = survey.capture_complete(capture).expect("capture accepted");
            assert!(outcome.result.accepted);
            let ppm = outcome.result.metrics.drift_ppm.expect("drift ppm");
            assert!(
                (ppm - drift_ppm).abs() < 2.0,
                "case {case}: drift {ppm}, expected {drift_ppm}"
            );
            assert!(
                outcome.result.warning.is_none(),
                "corrected drift must not warn"
            );
            let onset = reply.recv().unwrap().expect("stored").onset_delay_samples;
            // After correction the sweep starts where the playback clock put it.
            let expected = latency_ms * 48.0 / (1.0 + drift_ppm * 1e-6) + marked.sweep_start as f64;
            assert!(
                (onset - expected).abs() < 24.0,
                "case {case}: onset {onset} expected {expected}"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn capture_ready_runs_the_playback_sink_and_reaches_uploading() {
        let root = std::env::temp_dir().join(format!(
            "nf-survey-playback-{}-{}",
            std::process::id(),
            unix_ms()
        ));
        let hub = SurveyHub::new(&root);
        let played = Arc::new(AtomicUsize::new(0));
        let play_count = Arc::clone(&played);
        hub.set_playback_sink(Arc::new(move |settings, keep_live, _stop| {
            assert_eq!(settings.output_route, Some(vec![3]));
            assert!(keep_live, "a verification sweep keeps the new filter on");
            play_count.fetch_add(1, Ordering::SeqCst);
            Ok(PlaybackReport {
                start_host_time_ns: Some(42_000_000),
                started_at_ms: unix_ms(),
                duration_ms: settings.capture_duration_ms(),
            })
        }));
        let snapshot = hub
            .start_with_sweep(
                Some("Playback".to_string()),
                Some(3),
                SweepSettings {
                    output_route: Some(vec![2, 3]),
                    ..SweepSettings::default()
                },
            )
            .unwrap();
        let session = hub.join("phone-test", None, SurveyRole::PhoneMic).unwrap();
        assert!(session.capture_request.is_none());
        let (request, _reply) = hub
            .request_capture(CaptureAsk {
                output_route: vec![3],
                keep_live_processing: true,
                ..ask("p0-verify", CaptureChannel::Right)
            })
            .unwrap();
        assert_eq!(request.output_route, Some(vec![3]));
        hub.capture_ready(&snapshot.survey_id, &request.point_id)
            .unwrap();
        // A retried capture_ready does not play a second sweep.
        hub.capture_ready(&snapshot.survey_id, &request.point_id)
            .unwrap();
        let phase = || {
            hub.current
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|survey| survey.pending.as_ref().map(|pending| pending.phase))
        };
        for _ in 0..200 {
            if phase() == Some(CapturePhase::Uploading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(phase(), Some(CapturePhase::Uploading));
        assert_eq!(played.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn cancelling_stops_the_playing_sweep_before_the_next_one_starts() {
        let root = restart_root("cancel-sweep");
        let hub = SurveyHub::new(&root);
        // Each sweep runs until it is stopped; the log records start and end.
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink_log = Arc::clone(&log);
        hub.set_playback_sink(Arc::new(move |settings, _keep_live, stop| {
            sink_log.lock().unwrap().push("start".to_string());
            for _ in 0..400 {
                if stop.is_stopped() {
                    sink_log.lock().unwrap().push("stopped".to_string());
                    return Err("cancelled".to_string());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            sink_log.lock().unwrap().push("finished".to_string());
            Ok(PlaybackReport {
                start_host_time_ns: None,
                started_at_ms: unix_ms(),
                duration_ms: settings.capture_duration_ms(),
            })
        }));
        let snapshot = hub
            .start_with_sweep(
                Some("Cancel".to_string()),
                Some(3),
                SweepSettings::default(),
            )
            .unwrap();
        hub.join("phone-test", None, SurveyRole::PhoneMic).unwrap();
        let wait_for = |entries: usize| {
            for _ in 0..400 {
                if log.lock().unwrap().len() >= entries {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            log.lock().unwrap().clone()
        };

        let (first, first_reply) = hub
            .request_capture(ask("p0", CaptureChannel::Left))
            .unwrap();
        hub.capture_ready(&snapshot.survey_id, &first.point_id)
            .unwrap();
        assert_eq!(wait_for(1), ["start"]);
        assert_eq!(
            hub.cancel_capture(SurveyError::CaptureCancelled),
            Some((snapshot.survey_id.clone(), first.point_id.clone()))
        );
        assert!(matches!(
            first_reply.recv().unwrap(),
            Err(SurveyError::CaptureCancelled)
        ));

        // The next request's sweep starts only after the cancelled one stopped.
        let (second, _second_reply) = hub
            .request_capture(ask("p0", CaptureChannel::Left))
            .unwrap();
        assert_ne!(second.point_id, first.point_id);
        hub.capture_ready(&snapshot.survey_id, &second.point_id)
            .unwrap();
        assert_eq!(wait_for(3), ["start", "stopped", "start"]);

        // Stopping the survey stops the sweep that is playing.
        hub.stop(SurveyEndReason::DesktopEnded).unwrap();
        assert_eq!(wait_for(4), ["start", "stopped", "start", "stopped"]);
        let _ = std::fs::remove_dir_all(root);
    }

    fn restart_root(label: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "nf-survey-resume-{label}-{}-{}",
            std::process::id(),
            unix_ms()
        ))
    }

    fn restored_point(survey_id: &str, point_id: &str) -> CaptureSummary {
        use crate::capture_store::CaptureChannel;
        CaptureSummary {
            handle: format!("{survey_id}/{point_id}/both"),
            survey_id: survey_id.to_string(),
            point_id: point_id.to_string(),
            channel: CaptureChannel::Both,
            label: point_id.to_string(),
            sample_rate: CAPTURE_SAMPLE_RATE_HZ,
            samples: 4_096,
            peak_db: -6.0,
            level_db: -30.0,
            snr_db: Some(40.0),
            rt60_s: None,
            direct_delay_ms: Some(2.0),
            clipped: false,
            drift_ppm: None,
            drift_warning: None,
            preview: Vec::new(),
            upload_sha256: None,
            captured_at_ms: None,
        }
    }

    const PIN: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

    #[test]
    fn paired_phone_reconnects_to_the_resumed_survey_at_the_next_position() {
        let root = restart_root("bind");
        let hub = SurveyHub::new(&root);
        let started = hub
            .start_linked(
                Some("Living room".into()),
                Some(3),
                SweepSettings::default(),
                Some("draft-1".into()),
                Some(PIN.into()),
            )
            .unwrap();
        let survey_id = started.survey_id.clone();
        hub.join("dev_paired", None, SurveyRole::PhoneMic).unwrap();
        // Desktop restarts: the live hub is gone, only the saved link remains.
        drop(hub);

        let hub = SurveyHub::new(&root);
        let hint = hub
            .resume_hint("dev_paired")
            .expect("saved survey for this phone");
        assert_eq!(hint.survey_id, survey_id);
        assert_eq!(hint.point_index, 1);
        assert!(!hint.active, "not live until the wizard resumes it");
        assert!(hub.resume_hint("dev_stranger").is_none());
        assert!(hub.join("dev_paired", None, SurveyRole::PhoneMic).is_err());

        let link = survey_link::find_for_draft(&root, "draft-1").expect("link by draft");
        assert_eq!(link.survey_id, survey_id);
        let resumed = hub
            .resume(link, &[restored_point(&survey_id, "pt_001")], PIN)
            .unwrap();
        assert!(resumed.resumed);
        assert!(resumed.points[0].captured);
        assert!(!resumed.points[1].captured);

        let session = hub.join("dev_paired", None, SurveyRole::PhoneMic).unwrap();
        assert!(
            session.capture_request.is_none(),
            "a rejoin waits for the desktop"
        );
        let snapshot = hub.snapshot().unwrap();
        assert!(snapshot.phone_joined);
        assert_eq!(snapshot.join_rejection, None);
        assert_eq!(snapshot.point_index, 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unpaired_phone_is_refused_with_a_reason_on_a_resumed_survey() {
        let root = restart_root("refuse");
        let hub = SurveyHub::new(&root);
        let started = hub
            .start_linked(
                None,
                Some(3),
                SweepSettings::default(),
                Some("draft-2".into()),
                Some(PIN.into()),
            )
            .unwrap();
        hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
        drop(hub);

        let hub = SurveyHub::new(&root);
        let link = survey_link::find_for_draft(&root, "draft-2").unwrap();
        hub.resume(link, &[], PIN).unwrap();
        let error = hub
            .join("dev_other", None, SurveyRole::PhoneMic)
            .expect_err("a different phone must not join a resumed survey");
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        assert!(error.message.contains("not paired"), "{}", error.message);
        let snapshot = hub.snapshot().unwrap();
        assert_eq!(
            snapshot.join_rejection.as_deref(),
            Some(error.message.as_str())
        );
        assert!(!snapshot.phone_joined);
        assert_eq!(snapshot.survey_id, started.survey_id);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn expired_and_re_keyed_links_are_refused_before_any_restore() {
        let root = restart_root("expired");
        let hub = SurveyHub::new(&root);
        let started = hub
            .start_linked(
                None,
                Some(3),
                SweepSettings::default(),
                Some("draft-3".into()),
                Some(PIN.into()),
            )
            .unwrap();
        hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
        drop(hub);

        let mut link = survey_link::load(&root, &started.survey_id)
            .unwrap()
            .unwrap();
        let hub = SurveyHub::new(&root);
        let other_pin = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
        assert!(matches!(
            hub.resume(link.clone(), &[], other_pin),
            Err(SurveyError::Link(LinkError::PinChanged))
        ));
        link.updated_at_ms = 0;
        let refused = hub.resume(link, &[], PIN).expect_err("stale link");
        assert!(matches!(refused, SurveyError::Link(LinkError::Expired)));
        assert!(refused.to_string().contains("expired"));
        assert!(hub.snapshot().is_none(), "nothing is armed after a refusal");
        let _ = std::fs::remove_dir_all(root);
    }
}
