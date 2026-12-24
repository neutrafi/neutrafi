//! Analysis summaries, warnings, progress and session events.

use super::ClockDrift;
use super::LevelSnapshot;
use super::MeasureError;
use crate::diagnostics::CaptureDiagnostics;

/// A single extracted impulse response and its `nf-room` analysis.
#[derive(Clone, Debug)]
pub struct TakeResult {
    pub index: u16,
    /// Extracted IR, f32, starting `IR_PRE_ROLL_S` before the direct sound.
    pub ir: Vec<f32>,
    /// Delay from the sweep start to the direct sound, in samples. It includes
    /// the latency of the devices, which `loopback_delay_samples` measures.
    pub direct_delay_samples: f64,
    /// Index where the extracted IR starts in the full deconvolved buffer.
    pub ir_offset_samples: usize,
    /// `nf-room` analysis of `ir`.
    pub analysis: AnalysisSummary,
    /// Loopback arrival delay relative to the sweep start, when a reference is
    /// configured.
    pub loopback_delay_samples: Option<f64>,
}

/// Platform-neutral copy of the `nf-room` analysis summary.
#[derive(Clone, Debug)]
pub struct AnalysisSummary {
    pub peak_index: usize,
    pub onset_index: usize,
    pub delay_samples: f64,
    pub peak_amplitude: f64,
    pub peak_db: f64,
    pub rt60_s: Option<f64>,
    pub t20_s: Option<f64>,
    pub t30_s: Option<f64>,
    pub snr_db: Option<f64>,
    /// Magnitude in dB on a logarithmic 20 Hz-20 kHz grid.
    pub magnitude: Vec<SpectrumPoint>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectrumPoint {
    pub hz: f32,
    pub db: f32,
}

/// Non-fatal measurement problems the UI should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureWarning {
    Clipped,
    TooQuiet,
    NoisyRoom,
    DriftWithoutReference,
    DriftTooHigh,
    UsbMicWithoutReference,
    ReferenceMissing,
    /// The input delivers digital silence between sounds: a gate or suppressor.
    ProcessedMic,
    /// Equal sweeps came back with different levels or shapes.
    TakesDisagree,
    /// The system reports that it may process this input.
    ProcessedInput,
}

impl MeasureWarning {
    pub fn code(self) -> &'static str {
        match self {
            Self::Clipped => "measure.clipped",
            Self::TooQuiet => "measure.too_quiet",
            Self::NoisyRoom => "measure.noisy_room",
            Self::DriftWithoutReference => "measure.no_drift_reference",
            Self::DriftTooHigh => "measure.drift",
            Self::UsbMicWithoutReference => "measure.usb_mic_without_reference",
            Self::ReferenceMissing => "measure.reference_missing",
            Self::ProcessedMic => "measure.processed_mic",
            Self::TakesDisagree => "measure.takes_disagree",
            Self::ProcessedInput => "measure.processed_input",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Clipped => "The input clipped; lower the playback level and repeat.",
            Self::TooQuiet => {
                "The recorded sweep is too quiet; raise the level or check the input."
            }
            Self::NoisyRoom => "The pre-roll noise floor is high; phase and SNR are unreliable.",
            Self::DriftWithoutReference => {
                "Input and output use different clocks and no loopback reference was configured."
            }
            Self::DriftTooHigh => {
                "Clock drift is high for this sweep length; shorten the sweep or share a clock."
            }
            Self::UsbMicWithoutReference => {
                "A USB microphone has its own clock; use a loopback reference for phase work."
            }
            Self::ReferenceMissing => {
                "The loopback input did not record the sweep, so arrival times are unknown. Check the loopback cable and the level of that input."
            }
            Self::ProcessedMic => {
                "The microphone removes quiet sounds, so it cannot measure a room. Turn off noise suppression, echo cancellation and automatic gain for it, or use another microphone."
            }
            Self::TakesDisagree => {
                "Two equal sweeps came back different. Turn off noise suppression, echo cancellation and automatic gain for the microphone, leave the volume alone and measure again."
            }
            Self::ProcessedInput => {
                "The system may change this microphone's sound. Turn off its audio enhancements in the sound settings, or use another microphone."
            }
        }
    }
}

/// Everything one measurement produced.
#[derive(Clone, Debug)]
pub struct MeasurementResult {
    pub sample_rate: u32,
    pub takes: Vec<TakeResult>,
    pub drift: Option<ClockDrift>,
    pub diagnostics: CaptureDiagnostics,
    pub warnings: Vec<MeasureWarning>,
    /// Recorded microphone channel, one sample per frame.
    pub recorded_input: Vec<f32>,
    /// Recorded loopback reference, one sample per frame.
    pub recorded_loopback: Option<Vec<f32>>,
}

impl MeasurementResult {
    /// Convenience: the first take's IR.
    pub fn first_ir(&self) -> Option<&[f32]> {
        self.takes.first().map(|take| take.ir.as_slice())
    }
}

/// Progress stages reported through [`SessionEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureStage {
    Preparing,
    Recording,
    Deconvolving,
    Analyzing,
    Done,
}

impl MeasureStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Recording => "recording",
            Self::Deconvolving => "deconvolving",
            Self::Analyzing => "analyzing",
            Self::Done => "done",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProgressEvent {
    pub stage: MeasureStage,
    pub fraction: f32,
    pub recorded_frames: usize,
    pub total_frames: usize,
    pub message: String,
}

impl ProgressEvent {
    pub(super) fn new(stage: MeasureStage, fraction: f32, recorded: usize, total: usize) -> Self {
        Self {
            stage,
            fraction: fraction.clamp(0.0, 1.0),
            recorded_frames: recorded,
            total_frames: total,
            message: match stage {
                MeasureStage::Preparing => "Preparing devices".to_string(),
                MeasureStage::Recording => "Recording sweep".to_string(),
                MeasureStage::Deconvolving => "Deconvolving impulse response".to_string(),
                MeasureStage::Analyzing => "Analyzing impulse response".to_string(),
                MeasureStage::Done => "Measurement complete".to_string(),
            },
        }
    }
}

/// Events streamed to the control plane. The realtime callback never sends on
/// this channel; the capture worker does.
#[derive(Clone, Debug)]
pub enum SessionEvent {
    Progress(ProgressEvent),
    Level(LevelSnapshot),
    Done(MeasurementResult),
    Error(MeasureError),
}
