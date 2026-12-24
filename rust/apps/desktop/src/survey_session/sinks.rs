//! Callbacks the desktop shell installs: events, phone captures and sweep playback.

#[allow(clippy::wildcard_imports)]
use super::*;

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
/// The ask names the output, the level and whether the live correction stays
/// on. The sink stops early once the [`SweepStop`] is set.
///
/// [`SurveyHub`] runs it on a worker thread, so the remote protocol task never
/// blocks for the sweep duration. It never runs two sweeps at once.
pub type SweepPlaybackSink = Arc<
    dyn Fn(SweepSettings, &CaptureAsk, SweepStop) -> Result<PlaybackReport, SurveyError>
        + Send
        + Sync,
>;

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
