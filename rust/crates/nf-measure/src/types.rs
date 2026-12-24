//! Error, device and status types shared by the measurement backend.

use nf_room::{AnalysisError, SweepError};

/// Everything that can stop a measurement.
#[derive(Clone, Debug, thiserror::Error)]
pub enum MeasureError {
    #[error("measurement configuration: {0}")]
    InvalidConfig(String),
    #[error("Core Audio: {0}")]
    CoreAudio(String),
    #[error("microphone permission is not granted")]
    PermissionDenied,
    #[error("another measurement is already running")]
    AlreadyRunning,
    #[error("measurement cancelled")]
    Cancelled,
    #[error("capture lost frames: recorded {recorded}, expected {expected}")]
    CaptureTooShort { recorded: usize, expected: usize },
    #[error("capture ring buffer overflowed")]
    RingOverflow,
    #[error("no direct sound detected; check the input and level")]
    NoSignal,
    #[error("This output plays more than a second late, so the end of the sweep was not recorded. Choose another output, or connect the speakers with a cable.")]
    OutputLate,
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("backend: {0}")]
    Backend(String),
    /// Live audio would not let the sound of the measurement through unchanged.
    #[error("Neutrafi could not take itself out of the sound, so this measurement would be wrong. Stop all other sound and restart Neutrafi, then try again.")]
    StillCorrected,
    #[error(transparent)]
    Sweep(#[from] SweepError),
    #[error(transparent)]
    Analysis(#[from] AnalysisError),
}

impl MeasureError {
    /// Stable code for the Tauri command/event payload.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig(_) => "measure.invalid_config",
            Self::CoreAudio(_) => "measure.core_audio",
            Self::PermissionDenied => "measure.permission",
            Self::AlreadyRunning => "measure.busy",
            Self::Cancelled => "measure.cancelled",
            Self::CaptureTooShort { .. } => "measure.capture_short",
            Self::RingOverflow => "measure.overflow",
            Self::NoSignal => "measure.no_signal",
            Self::OutputLate => "measure.output_late",
            Self::Unsupported(_) => "measure.unsupported",
            Self::Backend(_) => "measure.backend",
            Self::StillCorrected => "measure.still_corrected",
            Self::Sweep(_) => "measure.sweep",
            Self::Analysis(_) => "measure.analysis",
        }
    }
}

/// How an input device reaches the Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportType {
    BuiltIn,
    Usb,
    Bluetooth,
    Virtual,
    Aggregate,
    Hdmi,
    DisplayPort,
    AirPlay,
    Thunderbolt,
    FireWire,
    Pci,
    Unknown,
}

impl TransportType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BuiltIn => "builtIn",
            Self::Usb => "usb",
            Self::Bluetooth => "bluetooth",
            Self::Virtual => "virtual",
            Self::Aggregate => "aggregate",
            Self::Hdmi => "hdmi",
            Self::DisplayPort => "displayPort",
            Self::AirPlay => "airPlay",
            Self::Thunderbolt => "thunderbolt",
            Self::FireWire => "fireWire",
            Self::Pci => "pci",
            Self::Unknown => "unknown",
        }
    }
}

impl TransportType {
    /// USB microphones and interfaces carry their own clock unless they share a
    /// word clock with the output.
    pub fn has_independent_clock(self) -> bool {
        matches!(
            self,
            Self::Usb | Self::Bluetooth | Self::AirPlay | Self::Unknown
        )
    }
}

/// One Core Audio device exposing input channels.
#[derive(Clone, Debug, PartialEq)]
pub struct InputDevice {
    pub uid: String,
    pub name: String,
    pub input_channels: u32,
    pub output_channels: u32,
    pub transport: TransportType,
    pub nominal_sample_rate: f64,
    pub available_sample_rates: Vec<f64>,
    pub is_default: bool,
}

/// Microphone TCC status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionStatus {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
    Unknown,
}

impl PermissionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotDetermined => "notDetermined",
            Self::Restricted => "restricted",
            Self::Denied => "denied",
            Self::Authorized => "authorized",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_authorized(self) -> bool {
        self == Self::Authorized
    }
}
