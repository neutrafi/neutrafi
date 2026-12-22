use super::CAPTURE_CHUNKS_PER_SEC;
use crate::live::{LiveConnections, LiveGuard};
use crate::rate::{SlidingWindow, TokenBucket};
use nf_remote_proto::{Capability, CaptureRequest, StreamPurpose, SurveyEndReason, SurveyStatus};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HandleOutcome {
    Continue,
    Close,
}

/// Desktop-side commands for the phone, broadcast to every connection; only
/// the connection joined to the survey acts on them.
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
    pub(crate) last_frame: Instant,
}

pub(crate) struct JoinedSurvey {
    pub(crate) status: SurveyStatus,
    pub(crate) max_chunk_bytes: u32,
    pub(crate) duration_ms: u32,
}

#[derive(Default)]
pub(crate) struct PendingUpload {
    pub(crate) bytes: Vec<u8>,
    pub(crate) sample_count: u64,
}

pub(crate) struct ConnectionState {
    pub(crate) hello_seen: bool,
    device_id: Option<String>,
    /// Held from a successful `auth` until this connection state is dropped.
    live: Option<LiveGuard>,
    pub(crate) joined: Option<JoinedSurvey>,
    pub(crate) client_capabilities: Vec<Capability>,
    pub(crate) stream: Option<OpenStream>,
    /// A remote view is waiting for the next send slot.
    pub(crate) view_pending: bool,
    /// A live position is waiting for the next send slot.
    pub(crate) position_pending: bool,
    /// This connection started the desktop's bypass; closing releases it.
    pub(crate) bypass_held: bool,
    pub(crate) uploads: HashMap<(String, String), PendingUpload>,
    pub(crate) upload_hashes: HashMap<(String, String), HashMap<u64, String>>,
    pub(crate) next_sequences: HashMap<(String, String), u64>,
    pub(crate) control: TokenBucket,
    pub(crate) capture: TokenBucket,
    pub(crate) survey_join: SlidingWindow,
}

impl ConnectionState {
    pub(crate) fn new() -> Self {
        Self {
            hello_seen: false,
            device_id: None,
            live: None,
            joined: None,
            client_capabilities: Vec::new(),
            stream: None,
            view_pending: false,
            position_pending: false,
            bypass_held: false,
            uploads: HashMap::new(),
            upload_hashes: HashMap::new(),
            next_sequences: HashMap::new(),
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

    pub(crate) fn authenticate(&mut self, device_id: &str, registry: &Arc<LiveConnections>) {
        self.device_id = Some(device_id.to_string());
        self.live = Some(LiveGuard::new(registry, device_id));
    }

    pub(crate) fn joined_status(&self) -> Option<SurveyStatus> {
        self.joined.as_ref().map(|joined| joined.status.clone())
    }

    pub(crate) fn next_sequence(&self, key: &(String, String)) -> u64 {
        self.next_sequences.get(key).copied().unwrap_or(0)
    }

    /// Forget one capture's chunks, hashes and sequence, so its next chunk
    /// must start again at 0.
    pub(crate) fn drop_upload(&mut self, key: &(String, String)) -> PendingUpload {
        self.upload_hashes.remove(key);
        self.next_sequences.remove(key);
        self.uploads.remove(key).unwrap_or_default()
    }
}
