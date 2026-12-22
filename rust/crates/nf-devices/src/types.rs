//! Shared device model. Everything here is platform-neutral and serialisable
//! so the Tauri command layer can return it to the UI unchanged.

use serde::{Deserialize, Serialize};

/// Desktop platform the backend is running on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Mac,
    Win,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::Mac
        }
        #[cfg(target_os = "windows")]
        {
            Self::Win
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self::Linux
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Win => "win",
            Self::Linux => "linux",
        }
    }
}

/// How a device reaches the machine. The UI only needs a label, but the
/// catalogue keeps the distinction so platform notes can be specific.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transport {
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

impl Transport {
    /// Stable code used between the Objective-C shim and Rust.
    pub fn from_code(code: u32) -> Self {
        match code {
            0 => Self::BuiltIn,
            1 => Self::Usb,
            2 => Self::Bluetooth,
            3 => Self::Virtual,
            4 => Self::Aggregate,
            5 => Self::Hdmi,
            6 => Self::DisplayPort,
            7 => Self::AirPlay,
            8 => Self::Thunderbolt,
            9 => Self::FireWire,
            10 => Self::Pci,
            _ => Self::Unknown,
        }
    }

    /// The transport of a Windows endpoint from the bus that enumerated its
    /// device. `display` marks a monitor's sound: Windows does not say whether
    /// it uses HDMI or DisplayPort, so that stays unknown.
    pub fn from_windows_bus(enumerator: &str, display: bool) -> Self {
        let bus = enumerator.trim().to_ascii_uppercase();
        match bus.as_str() {
            _ if display => Self::Unknown,
            "HDAUDIO" | "INTELAUDIO" => Self::BuiltIn,
            "USB" => Self::Usb,
            // BTHENUM for classic Bluetooth, BTHLEDEVICE and BTHLEENUM for LE.
            _ if bus.starts_with("BTH") => Self::Bluetooth,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Output,
    Input,
}

/// Current master level of one output, plus whether this backend may write it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceVolume {
    /// 0.0–1.0.
    pub level: f32,
    /// True only when the device advertises a settable master volume.
    pub writable: bool,
    /// `hardware` when the property belongs to the device; `virtualMain` when
    /// it is the HAL virtual-main aggregate; `system` when the OS mixer
    /// (Windows audio engine, PipeWire or PulseAudio) scales the output.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceMute {
    pub muted: bool,
    pub writable: bool,
}

/// Inclusive buffer-size bounds in frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameRange {
    pub min: u32,
    pub max: u32,
}

/// The output format a backend can read. A `None` field is a value the
/// backend cannot read; `*_writable` says whether `set_*` may change it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputFormat {
    pub channels: u32,
    pub buffer_frames: Option<u32>,
    pub buffer_frames_range: Option<FrameRange>,
    pub buffer_writable: bool,
    /// Bits per channel the device receives (its physical format).
    pub bit_depth: Option<u32>,
    pub available_bit_depths: Vec<u32>,
    pub bit_depth_writable: bool,
    /// Why the buffer and bit depth cannot be written, when a backend that can
    /// read them still refuses writes for this output. `None` when they can be written.
    pub read_only_reason: Option<String>,
}

impl OutputFormat {
    /// What a backend reports when it cannot read the buffer or bit depth.
    pub fn unreported(channels: u32) -> Self {
        Self {
            channels,
            buffer_frames: None,
            buffer_frames_range: None,
            buffer_writable: false,
            bit_depth: None,
            available_bit_depths: Vec::new(),
            bit_depth_writable: false,
            read_only_reason: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub uid: String,
    pub name: String,
    pub kind: DeviceKind,
    pub transport: Transport,
    pub output_channels: u32,
    pub input_channels: u32,
    pub nominal_sample_rate: f64,
    pub available_sample_rates: Vec<f64>,
    /// Why Neutrafi cannot change this device's sample rate. `None` when it can.
    #[serde(default)]
    pub sample_rate_reason: Option<String>,
    pub is_default_output: bool,
    pub is_default_input: bool,
    pub alive: bool,
    /// `None` means the device exposes no volume control at all. A present
    /// value with `writable: false` is a read-only observation.
    pub volume: Option<DeviceVolume>,
    pub mute: Option<DeviceMute>,
}

impl AudioDevice {
    pub fn is_output(&self) -> bool {
        self.output_channels > 0
    }

    pub fn is_input(&self) -> bool {
        self.input_channels > 0
    }
}

/// One CoreAudio process object currently connected to the HAL.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioProcess {
    pub pid: i32,
    pub bundle_id: String,
    pub name: String,
    pub running_output: bool,
    pub running_input: bool,
    /// CoreAudio process object ID, used to exclude this process from a tap.
    /// Zero means the backend could not read one (for example a fake list).
    #[serde(default)]
    pub object_id: u32,
    /// Level in percent and mute from the system's own per-app mixer, where
    /// the system has one. `None` when Neutrafi's engine holds them instead.
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub muted: Option<bool>,
}

impl AudioProcess {
    pub fn key(&self) -> &str {
        &self.bundle_id
    }
}

/// What the host can honestly do for per-app audio.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessAudioCapability {
    pub list_processes: bool,
    pub per_app_volume: bool,
    pub per_app_mute: bool,
    /// True when the live tap can omit a process from its capture, so an
    /// excluded app keeps its direct output path.
    pub exclusions: bool,
    /// True when per-app peaks can lower other apps while a call app speaks.
    #[serde(default)]
    pub ducking: bool,
    /// True when levels and mute live in the system's own per-app mixer and
    /// are set through the backend, with or without Neutrafi's engine. Always
    /// equal to `DeviceBackend::app_mixer().is_some()`.
    #[serde(default)]
    pub system_mixer: bool,
    /// Highest level in percent; above 100 makes an app louder.
    #[serde(default = "unity_percent")]
    pub max_level: u32,
    pub detail: Option<String>,
}

fn unity_percent() -> u32 {
    100
}

impl ProcessAudioCapability {
    pub fn unsupported(detail: impl Into<String>) -> Self {
        Self {
            list_processes: false,
            per_app_volume: false,
            per_app_mute: false,
            exclusions: false,
            ducking: false,
            system_mixer: false,
            max_level: 100,
            detail: Some(detail.into()),
        }
    }

    /// Listing works, but the live engine has no per-process gain.
    pub fn listing_only(detail: impl Into<String>) -> Self {
        Self {
            list_processes: true,
            per_app_volume: false,
            per_app_mute: false,
            exclusions: false,
            ducking: false,
            system_mixer: false,
            max_level: 100,
            detail: Some(detail.into()),
        }
    }

    /// The live tap can exclude processes but has no per-process gain.
    pub fn listing_with_exclusions(detail: impl Into<String>) -> Self {
        Self {
            list_processes: true,
            per_app_volume: false,
            per_app_mute: false,
            exclusions: true,
            ducking: false,
            system_mixer: false,
            max_level: 100,
            detail: Some(detail.into()),
        }
    }

    /// The system has its own per-app mixer: level and mute, nothing else.
    pub fn system_mixer(max_level: u32, detail: impl Into<String>) -> Self {
        Self {
            list_processes: true,
            per_app_volume: true,
            per_app_mute: true,
            exclusions: false,
            ducking: false,
            system_mixer: true,
            max_level,
            detail: Some(detail.into()),
        }
    }

    /// Private per-app taps: exclusions, per-app level and mute, and ducking.
    pub fn per_app(detail: impl Into<String>) -> Self {
        Self {
            list_processes: true,
            per_app_volume: true,
            per_app_mute: true,
            exclusions: true,
            ducking: true,
            system_mixer: false,
            max_level: 200,
            detail: Some(detail.into()),
        }
    }
}

/// Change notification from the platform listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum DeviceEvent {
    Devices,
    DefaultOutput,
    DefaultInput,
    /// Level or mute of the default output changed.
    Volume,
}

/// Every failure a backend can report. The UI shows `to_string()` and the
/// command layer keeps `code()` for structured handling.
#[derive(Clone, Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("{0}")]
    Unsupported(String),
    #[error("audio device `{0}` was not found")]
    NotFound(String),
    #[error("app `{0}` is not playing")]
    AppNotFound(String),
    #[error("Core Audio: {0}")]
    CoreAudio(String),
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("I/O error: {0}")]
    Io(String),
}

impl DeviceError {
    /// A capability this platform does not have. The message names the
    /// platform first, so the user reads why the control is missing.
    pub fn platform_unsupported(detail: impl std::fmt::Display) -> Self {
        Self::Unsupported(format!(
            "this platform cannot control audio devices: {detail}"
        ))
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Unsupported(_) => "devices.unsupported",
            Self::NotFound(_) => "devices.not_found",
            Self::AppNotFound(_) => "apps.not_found",
            Self::CoreAudio(_) => "devices.core_audio",
            Self::Invalid(_) => "devices.invalid",
            Self::Io(_) => "devices.io",
        }
    }

    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_and_transport_codes_are_stable() {
        assert_eq!(Transport::from_code(0), Transport::BuiltIn);
        assert_eq!(Transport::from_code(1), Transport::Usb);
        assert_eq!(Transport::from_code(5), Transport::Hdmi);
        assert_eq!(Transport::from_code(99), Transport::Unknown);
        assert_eq!(Platform::current().as_str(), Platform::current().as_str());
    }

    #[test]
    fn a_windows_output_is_named_after_its_bus() {
        let of = |bus| Transport::from_windows_bus(bus, false);
        assert_eq!(of("HDAUDIO"), Transport::BuiltIn);
        assert_eq!(of("INTELAUDIO"), Transport::BuiltIn);
        assert_eq!(of("USB"), Transport::Usb);
        assert_eq!(of("BTHENUM"), Transport::Bluetooth);
        assert_eq!(of("BTHLEDEVICE"), Transport::Bluetooth);
        assert_eq!(of("ROOT"), Transport::Unknown);
        assert_eq!(of(""), Transport::Unknown);
        // A monitor hangs off the same HD Audio bus as the speakers.
        assert_eq!(
            Transport::from_windows_bus("HDAUDIO", true),
            Transport::Unknown
        );
    }

    #[test]
    fn error_codes_are_stable_for_the_ui() {
        assert_eq!(
            DeviceError::Unsupported("x".into()).code(),
            "devices.unsupported"
        );
        assert!(DeviceError::Unsupported("x".into()).is_unsupported());
        assert_eq!(
            DeviceError::platform_unsupported("x").to_string(),
            "this platform cannot control audio devices: x"
        );
        assert_eq!(DeviceError::Unsupported("x".into()).to_string(), "x");
    }
}

#[cfg(test)]
#[path = "types/tests/more.rs"]
mod more;
