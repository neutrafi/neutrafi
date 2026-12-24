use super::{
    invalid, validate_finite, validate_hex_32, validate_message_id, validate_text, ProtocolError,
    SampleEncoding, CAPTURE_CHANNELS, CAPTURE_SAMPLE_RATE_HZ, MAX_CAPTURE_CHUNK_BYTES,
    MAX_CAPTURE_CHUNK_SAMPLES,
};
use serde::{Deserialize, Serialize};

/// `capture_request`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRequest {
    /// Survey id.
    pub survey_id: String,
    /// Point to capture.
    pub point_id: String,
    /// Capture duration.
    pub duration_ms: u32,
    /// Fixed 48 000 in v1.
    pub sample_rate_hz: u32,
    /// Fixed 1 in v1.
    pub channels: u16,
    /// Fixed `f32le` in v1.
    pub encoding: SampleEncoding,
    /// Per-chunk decoded byte cap.
    pub max_chunk_bytes: u32,
    /// Zero-based desktop output channels carrying the sweep; absent means channel 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_route: Option<Vec<u16>>,
}

impl CaptureRequest {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_message_id(&self.point_id)?;
        if let Some(route) = &self.output_route {
            if route.is_empty()
                || route.len() > 1024
                || route.iter().any(|&channel| channel >= 1024)
            {
                return Err(invalid(
                    "outputRoute",
                    "must contain 1..=1024 output channels in 0..=1023",
                ));
            }
        }
        if !(1_000..=30_000).contains(&self.duration_ms) {
            return Err(invalid("durationMs", "must be 1000..=30000"));
        }
        if self.sample_rate_hz != CAPTURE_SAMPLE_RATE_HZ {
            return Err(invalid("sampleRateHz", "must be 48000 in v1"));
        }
        if self.channels != CAPTURE_CHANNELS {
            return Err(invalid("channels", "must be 1 in v1"));
        }
        if !(4_096..=MAX_CAPTURE_CHUNK_BYTES).contains(&self.max_chunk_bytes) {
            return Err(invalid("maxChunkBytes", "must be 4096..=131072"));
        }
        Ok(())
    }
}

/// `capture_ready`: the phone has started recording and the desktop may play
/// the sweep. Additive in wire v1; old clients never send it, and servers that
/// do not know it answer `unknown_message` without breaking the capture flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureReady {
    /// Survey id.
    pub survey_id: String,
    /// Point id from `capture_request`.
    pub point_id: String,
    /// Phone clock timestamp, display/diagnostics only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured_at_ms: Option<i64>,
}

impl CaptureReady {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_message_id(&self.point_id)?;
        if let Some(ms) = self.captured_at_ms {
            if ms < 0 {
                return Err(invalid("capturedAtMs", "must be non-negative"));
            }
        }
        Ok(())
    }
}

/// `capture_upload` chunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureUpload {
    /// Survey id.
    pub survey_id: String,
    /// Point id.
    pub point_id: String,
    /// 0-based contiguous chunk number.
    pub sequence: u64,
    /// Number of f32 samples in this chunk.
    pub sample_count: u32,
    /// Standard base64 of little-endian f32 samples.
    pub pcm_base64: String,
    /// Lowercase hex SHA-256 of the decoded bytes.
    pub sha256: String,
    /// True on the final chunk of the point.
    #[serde(rename = "final")]
    pub final_chunk: bool,
    /// Optional phone clock timestamp.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured_at_ms: Option<i64>,
}

impl CaptureUpload {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_message_id(&self.point_id)?;
        if self.sequence > 1_000_000 {
            return Err(invalid("sequence", "must be 0..=1000000"));
        }
        if self.sample_count == 0 || self.sample_count > MAX_CAPTURE_CHUNK_SAMPLES {
            return Err(invalid("sampleCount", "must be 1..=32768"));
        }
        if self.pcm_base64.is_empty() || self.pcm_base64.len() > 200_000 {
            return Err(invalid("pcmBase64", "must be 1..=200000 characters"));
        }
        validate_hex_32("sha256", &self.sha256)?;
        if let Some(ms) = self.captured_at_ms {
            if ms < 0 {
                return Err(invalid("capturedAtMs", "must be non-negative"));
            }
        }
        Ok(())
    }
}

/// `capture_result`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureResult {
    /// Survey id.
    pub survey_id: String,
    /// Point id.
    pub point_id: String,
    /// Acoustic verdict.
    pub accepted: bool,
    /// Reason when rejected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Non-fatal quality warning; `accepted` may still be true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Capture metrics.
    pub metrics: CaptureMetrics,
    /// Uncertainty improvement.
    pub uncertainty: UncertaintyDelta,
    /// Optional response curve preview points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_preview: Option<Vec<ResponsePoint>>,
}

impl CaptureResult {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_message_id(&self.point_id)?;
        if let Some(reason) = &self.reason {
            validate_text("reason", reason, 200)?;
        }
        if let Some(warning) = &self.warning {
            validate_text("warning", warning, 200)?;
        }
        validate_finite("metrics.snrDb", self.metrics.snr_db, 0.0, 120.0)?;
        validate_finite("metrics.driftMs", self.metrics.drift_ms, -1000.0, 1000.0)?;
        if let Some(ppm) = self.metrics.drift_ppm {
            validate_finite("metrics.driftPpm", ppm, -10_000.0, 10_000.0)?;
        }
        validate_finite(
            "metrics.positionUncertaintyM",
            self.metrics.position_uncertainty_m,
            0.0,
            10.0,
        )?;
        validate_finite(
            "uncertainty.beforeRadiusM",
            self.uncertainty.before_radius_m,
            0.0,
            10.0,
        )?;
        validate_finite(
            "uncertainty.afterRadiusM",
            self.uncertainty.after_radius_m,
            0.0,
            10.0,
        )?;
        validate_finite(
            "uncertainty.improvedPct",
            self.uncertainty.improved_pct,
            -100.0,
            100.0,
        )?;
        if let Some(points) = &self.response_preview {
            if points.len() > 64 {
                return Err(invalid("responsePreview", "must have at most 64 points"));
            }
            for point in points {
                validate_finite(
                    "responsePreview.frequencyHz",
                    point.frequency_hz,
                    1.0,
                    100_000.0,
                )?;
                validate_finite("responsePreview.splDb", point.spl_db, -160.0, 160.0)?;
            }
        }
        Ok(())
    }
}

/// Capture quality metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureMetrics {
    /// Signal-to-noise estimate.
    pub snr_db: f64,
    /// Clock drift accumulated over the capture, in milliseconds.
    pub drift_ms: f64,
    /// Clock drift estimate in parts per million, when measurable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift_ppm: Option<f64>,
    /// Position uncertainty after the capture.
    pub position_uncertainty_m: f64,
}

/// Before/after uncertainty for one capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UncertaintyDelta {
    /// Radius before the capture.
    pub before_radius_m: f64,
    /// Radius after the capture.
    pub after_radius_m: f64,
    /// Improvement in percent.
    pub improved_pct: f64,
}

/// One point in a response curve preview.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponsePoint {
    /// Frequency in Hz.
    pub frequency_hz: f64,
    /// Level in dB SPL (display only).
    pub spl_db: f64,
}
