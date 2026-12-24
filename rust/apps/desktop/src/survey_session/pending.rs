//! The one capture request the desktop waits for.

#[allow(clippy::wildcard_imports)]
use super::*;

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
    /// Output of the survey, which need not be the default output.
    pub output_uid: String,
    /// Output channels carrying the sweep.
    pub output_route: Vec<u16>,
    /// Sweep level, dBFS: the one the level check used.
    pub level_dbfs: f32,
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
pub(super) struct PendingCapture {
    /// `pointId` on the wire, unique per request.
    pub(super) request_id: String,
    pub(super) ask: CaptureAsk,
    pub(super) sweep: SweepSettings,
    pub(super) phase: CapturePhase,
    pub(super) reply: SyncSender<Result<PhoneCaptureDone, SurveyError>>,
    /// Stops this request's sweep if it is still playing.
    pub(super) stop: SweepStop,
}

impl PendingCapture {
    pub(super) fn finish(self, outcome: Result<PhoneCaptureDone, SurveyError>) {
        // The command may have given up waiting already.
        let _ = self.reply.send(outcome);
    }
}
