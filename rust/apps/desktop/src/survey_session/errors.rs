//! Survey session failures.

#[allow(clippy::wildcard_imports)]
use super::*;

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
    /// Playback could not start or finish, with the code a wired sweep gives.
    #[error("{message}")]
    Playback { code: String, message: String },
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
