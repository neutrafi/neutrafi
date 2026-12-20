#[cfg(target_os = "macos")]
use super::job::measure_error;
#[cfg(target_os = "macos")]
use crate::capture_store::CaptureChannel;
#[cfg(target_os = "macos")]
use crate::CommandError;
#[cfg(target_os = "macos")]
use nf_audio_macos::SweepSpec;
#[cfg(target_os = "macos")]
use nf_measure::{
    InputDevice, LevelCheckConfig, LevelCheckResult, MeasureConfig, PermissionStatus,
};

use super::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct StartRequest {
    pub output_uid: String,
    #[serde(default)]
    pub output_channel: u32,
    #[serde(default)]
    pub output_route: Option<Vec<u16>>,
    pub input_uid: String,
    #[serde(default)]
    pub input_channel: u32,
    #[serde(default)]
    pub loopback_channel: Option<u32>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub start_hz: Option<f64>,
    #[serde(default)]
    pub end_hz: Option<f64>,
    #[serde(default)]
    pub duration_s: Option<f64>,
    #[serde(default)]
    pub level_dbfs: Option<f32>,
    #[serde(default)]
    pub repeats: Option<u16>,
    /// Verification sweeps keep the live correction running instead of
    /// suspending it, so the measured response includes the applied filter.
    #[serde(default)]
    pub keep_live_processing: bool,
    /// Where to store the extracted IR on the desktop side. When present the
    /// capture never crosses IPC: only a handle and small metrics come back.
    #[serde(default)]
    pub capture: Option<CaptureTargetRequest>,
}

/// Survey position/channel a measurement belongs to.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct CaptureTargetRequest {
    pub survey_id: String,
    pub point_id: String,
    #[serde(default)]
    pub label: Option<String>,
    /// `left`, `right` or `both`.
    pub channel: String,
}

#[cfg(target_os = "macos")]
impl CaptureTargetRequest {
    pub(super) fn validate(&self) -> Result<(), CommandError> {
        if self.survey_id.trim().is_empty() || self.point_id.trim().is_empty() {
            return Err(CommandError::new(
                "measure.invalid_config",
                "capture target needs a survey id and a position id",
            ));
        }
        CaptureChannel::parse(&self.channel).ok_or_else(|| {
            CommandError::new(
                "measure.invalid_config",
                format!("unknown capture channel {:?}", self.channel),
            )
        })?;
        Ok(())
    }

    pub(super) fn channel(&self) -> CaptureChannel {
        CaptureChannel::parse(&self.channel).unwrap_or(CaptureChannel::Both)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct LevelCheckRequest {
    pub output_uid: String,
    #[serde(default)]
    pub output_channel: u32,
    pub input_uid: String,
    #[serde(default)]
    pub input_channel: u32,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub level_dbfs: Option<f32>,
    #[serde(default)]
    pub burst_s: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartResponse {
    pub job_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultOutputDto {
    pub uid: String,
    pub output_channels: u32,
    /// The device's name, so the survey can say which output it lost.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelResponse {
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionDto {
    pub status: String,
    pub authorized: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDeviceDto {
    pub uid: String,
    pub name: String,
    pub input_channels: u32,
    pub output_channels: u32,
    pub transport: String,
    pub nominal_sample_rate: f64,
    pub available_sample_rates: Vec<f64>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelCheckDto {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub noise_floor_dbfs: Option<f32>,
    pub snr_db: Option<f32>,
    pub clipped: bool,
    pub bands: nf_room::BandLevels,
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressDto {
    pub job_id: String,
    pub stage: String,
    pub fraction: f32,
    pub recorded_frames: usize,
    pub total_frames: usize,
    pub message: String,
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelDto {
    pub job_id: String,
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub clipped: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpectrumPointDto {
    pub hz: f32,
    pub db: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BandSnrDto {
    pub low_db: f64,
    pub mid_db: f64,
    pub high_db: f64,
    /// Every band meets the capture thresholds (20, 15 and 10 dB).
    pub passes: bool,
    /// The 30–300 Hz band falls short.
    pub bass_fails: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeDto {
    pub index: u16,
    pub direct_delay_samples: f64,
    pub ir_offset_samples: usize,
    pub peak_index: usize,
    pub onset_index: usize,
    pub delay_samples: f64,
    pub peak_amplitude: f64,
    pub peak_db: f64,
    pub rt60_s: Option<f64>,
    pub t20_s: Option<f64>,
    pub t30_s: Option<f64>,
    pub snr_db: Option<f64>,
    /// Per-band SNR of the take's IR; `None` when the IR is too short.
    pub band_snr: Option<BandSnrDto>,
    pub loopback_delay_samples: Option<f64>,
    pub magnitude: Vec<SpectrumPointDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WarningDto {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoneDto {
    pub job_id: String,
    pub sample_rate: u32,
    pub takes: Vec<TakeDto>,
    /// Handle + small metrics for the stored IR; the IR itself stays desktop-side.
    pub capture: Option<CaptureSummaryDto>,
    pub drift_ppm: Option<f64>,
    pub drift_samples: Option<f64>,
    pub drift_span_seconds: Option<f64>,
    pub noise_floor_dbfs: Option<f32>,
    pub peak_dbfs: f32,
    pub clipped: bool,
    pub too_quiet: bool,
    pub warnings: Vec<WarningDto>,
    /// Per-band SNR of a phone capture, which has no takes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band_snr: Option<BandSnrDto>,
}

/// Small capture payload returned to the UI after a stored measurement.
pub type CaptureSummaryDto = crate::capture_store::CaptureSummary;

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorDto {
    pub job_id: String,
    pub code: String,
    pub message: String,
}

// ---------------------------------------------------------------------------
// Command implementations
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
impl StartRequest {
    pub(super) fn into_config(self) -> Result<MeasureConfig, CommandError> {
        let sample_rate = self.sample_rate.unwrap_or(48_000);
        let mut sweep_spec = SweepSpec {
            sample_rate,
            ..SweepSpec::default()
        };
        if let Some(start_hz) = self.start_hz {
            sweep_spec.start_hz = start_hz;
        }
        if let Some(end_hz) = self.end_hz {
            sweep_spec.end_hz = end_hz;
        }
        if let Some(duration_s) = self.duration_s {
            sweep_spec.duration_s = duration_s;
        }
        let config = MeasureConfig {
            output_uid: self.output_uid,
            output_channel: self.output_channel,
            input_uid: self.input_uid,
            input_channel: self.input_channel,
            loopback_channel: self.loopback_channel,
            sample_rate,
            sweep_spec,
            level_dbfs: self.level_dbfs.unwrap_or(-20.0),
            repeats: self.repeats.unwrap_or(1),
            ..MeasureConfig::default()
        };
        config.validate().map_err(measure_error)?;
        Ok(config)
    }
}

#[cfg(target_os = "macos")]
impl LevelCheckRequest {
    pub(super) fn into_config(self) -> Result<LevelCheckConfig, CommandError> {
        let config = LevelCheckConfig {
            output_uid: self.output_uid,
            output_channel: self.output_channel,
            input_uid: self.input_uid,
            input_channel: self.input_channel,
            sample_rate: self.sample_rate.unwrap_or(48_000),
            level_dbfs: self.level_dbfs.unwrap_or(-20.0),
            burst_s: self.burst_s.unwrap_or(2.0),
        };
        config.validate().map_err(measure_error)?;
        Ok(config)
    }
}

#[cfg(target_os = "macos")]
impl From<InputDevice> for InputDeviceDto {
    fn from(device: InputDevice) -> Self {
        Self {
            uid: device.uid,
            name: device.name,
            input_channels: device.input_channels,
            output_channels: device.output_channels,
            transport: device.transport.as_str().to_string(),
            nominal_sample_rate: device.nominal_sample_rate,
            available_sample_rates: device.available_sample_rates,
            is_default: device.is_default,
        }
    }
}

#[cfg(target_os = "macos")]
impl From<PermissionStatus> for PermissionDto {
    fn from(status: PermissionStatus) -> Self {
        Self {
            status: status.as_str().to_string(),
            authorized: status.is_authorized(),
        }
    }
}

#[cfg(target_os = "macos")]
impl From<LevelCheckResult> for LevelCheckDto {
    fn from(result: LevelCheckResult) -> Self {
        Self {
            rms_dbfs: result.rms_dbfs,
            peak_dbfs: result.peak_dbfs,
            noise_floor_dbfs: result.noise_floor_dbfs,
            snr_db: result.snr_db,
            clipped: result.clipped,
            bands: result.bands,
        }
    }
}
