use super::CAPTURE_CHUNKS_PER_SEC;
use crate::live::{LiveConnections, LiveGuard};
use crate::rate::{SlidingWindow, TokenBucket};
use nf_remote_proto::{Capability, CaptureRequest, StreamPurpose, SurveyEndReason, SurveyStatus};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HandleOutcome {
    Continue,
    Close,
}

/// Desktop-side commands for the phones; only a connection joined to the
/// survey acts on them.
#[derive(Debug, Clone)]
pub(crate) enum PhoneCommand {
    /// Record one capture (`capture_request`).
    Capture(CaptureRequest),
    /// Stop a requested capture.
    CancelCapture {
        survey_id: String,
        point_id: String,
    },
    Start {
        survey_id: String,
        stream_no: u32,
        purpose: StreamPurpose,
        frame_samples: u32,
        max_seconds: u32,
    },
    Stop {
        survey_id: String,
        stream_no: u32,
    },
    /// End the survey on every joined phone (`survey_ended`).
    EndSurvey {
        survey_id: String,
        reason: SurveyEndReason,
    },
}

/// The one mic stream a connection may have open.
pub(crate) struct OpenStream {
    pub(crate) survey_id: String,
    pub(crate) stream_no: u32,
    /// Id of the `mic_stream_request` the phone must answer.
    pub(crate) request_id: String,
    pub(crate) accepted: bool,
    pub(crate) requested_at: Instant,
    pub(crate) next_sample: u64,
    /// Samples the desktop asked for at most.
    pub(crate) max_samples: u64,
    pub(crate) last_frame: Instant,
}

pub(crate) struct JoinedSurvey {
    pub(crate) status: SurveyStatus,
    pub(crate) max_chunk_bytes: u32,
    pub(crate) duration_ms: u32,
}

/// The one capture a connection may be uploading.
pub(crate) struct PendingUpload {
    survey_id: String,
    point_id: String,
    pub(crate) bytes: Vec<u8>,
    /// SHA-256 of each chunk so far; its length is the next sequence.
    pub(crate) hashes: Vec<String>,
}

pub(crate) struct ConnectionState {
    /// Tells this connection from every other one of this server.
    pub(crate) no: u64,
    /// Woken when the same phone signs in on a newer connection.
    pub(crate) replaced: Arc<Notify>,
    pub(crate) hello_seen: bool,
    device_id: Option<String>,
    /// Held from a successful `auth` until this connection state is dropped.
    live: Option<LiveGuard>,
    pub(crate) joined: Option<JoinedSurvey>,
    pub(crate) client_capabilities: Vec<Capability>,
    pub(crate) stream: Option<OpenStream>,
    /// Number and request id of the last stream asked for. Its answer and
    /// frames can still be on their way when it ends.
    pub(crate) last_stream: Option<(u32, String)>,
    /// A remote view is waiting for the next send slot.
    pub(crate) view_pending: bool,
    /// A live position is waiting for the next send slot.
    pub(crate) position_pending: bool,
    pub(crate) upload: Option<PendingUpload>,
    pub(crate) control: TokenBucket,
    pub(crate) capture: TokenBucket,
    pub(crate) survey_join: SlidingWindow,
}

impl ConnectionState {
    pub(crate) fn new(no: u64) -> Self {
        Self {
            no,
            replaced: Arc::default(),
            hello_seen: false,
            device_id: None,
            live: None,
            joined: None,
            client_capabilities: Vec::new(),
            stream: None,
            last_stream: None,
            view_pending: false,
            position_pending: false,
            upload: None,
            control: TokenBucket::new(20.0, 40.0),
            capture: TokenBucket::new(CAPTURE_CHUNKS_PER_SEC, CAPTURE_CHUNKS_PER_SEC),
            survey_join: SlidingWindow::new(3, Duration::from_secs(60)),
        }
    }

    pub(crate) fn authenticated(&self) -> bool {
        self.device_id.is_some()
    }

    pub(crate) fn device_id(&self) -> Option<&str> {
        self.device_id.as_deref()
    }

    /// Sign in as `device_id`. Its older connections close.
    pub(crate) fn authenticate(&mut self, device_id: &str, registry: &Arc<LiveConnections>) {
        self.device_id = Some(device_id.to_string());
        self.live = Some(LiveGuard::new(registry, device_id, &self.replaced));
    }

    pub(crate) fn joined_status(&self) -> Option<SurveyStatus> {
        self.joined.as_ref().map(|joined| joined.status.clone())
    }

    /// The upload of this capture. A chunk for another capture starts anew:
    /// a phone records one point at a time.
    pub(crate) fn upload_for(&mut self, survey_id: &str, point_id: &str) -> &mut PendingUpload {
        self.upload
            .take_if(|upload| upload.survey_id != survey_id || upload.point_id != point_id);
        self.upload.get_or_insert_with(|| PendingUpload {
            survey_id: survey_id.to_string(),
            point_id: point_id.to_string(),
            bytes: Vec::new(),
            hashes: Vec::new(),
        })
    }
}
