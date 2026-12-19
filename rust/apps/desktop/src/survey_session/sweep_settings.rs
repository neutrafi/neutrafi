//! Sweep parameters the phone records and the desktop deconvolves with.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Sweep parameters the phone records and the desktop deconvolves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepSettings {
    /// Lowest sweep frequency.
    pub start_hz: f64,
    /// Highest sweep frequency.
    pub end_hz: f64,
    /// Sweep duration, excluding the capture tail.
    pub duration_s: f64,
    /// Half-Hann fade at each end.
    pub fade_s: f64,
    /// Fixed capture rate.
    pub sample_rate_hz: u32,
    /// Extra recording time after the sweep.
    pub tail_ms: u32,
    /// Zero-based output channels carrying the sweep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_route: Option<Vec<u16>>,
}

impl Default for SweepSettings {
    fn default() -> Self {
        Self {
            start_hz: DEFAULT_SWEEP_START_HZ,
            end_hz: DEFAULT_SWEEP_END_HZ,
            duration_s: DEFAULT_SWEEP_DURATION_S,
            fade_s: DEFAULT_SWEEP_FADE_S,
            sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
            tail_ms: DEFAULT_CAPTURE_TAIL_MS,
            output_route: None,
        }
    }
}

impl SweepSettings {
    /// Validate the frequency/duration envelope before the survey starts.
    pub fn validate(&self) -> Result<(), SurveyError> {
        if self.output_route.as_ref().is_some_and(|route| {
            route.is_empty() || route.len() > 1024 || route.iter().any(|&channel| channel >= 1024)
        }) {
            return Err(SurveyError::InvalidSweep(
                "output route must contain 1..=1024 channels below 1024".to_string(),
            ));
        }
        let spec = self.spec();
        spec.validate().map_err(SurveyError::Sweep)?;
        if self.sample_rate_hz != CAPTURE_SAMPLE_RATE_HZ {
            return Err(SurveyError::InvalidSweep(
                "the protocol fixes the capture sample rate at 48000 Hz".to_string(),
            ));
        }
        let duration = self.capture_duration_ms();
        if !(1_000..=30_000).contains(&duration) {
            return Err(SurveyError::InvalidSweep(
                "capture duration must be 1..=30 seconds".to_string(),
            ));
        }
        Ok(())
    }

    /// Duration the phone records: the sweep, the room tail and an unknown
    /// start-time margin. The start-time margin is why the desktop never trusts
    /// the phone's first sample as the sweep onset. It includes the timing
    /// marks the desktop plays around the sweep.
    pub fn capture_duration_ms(&self) -> u32 {
        (self.duration_s * 1_000.0).round() as u32
            + self.tail_ms
            + DEFAULT_SYNC_MARGIN_MS
            + TIMING_MARKS_MS
    }

    pub(super) fn spec(&self) -> SweepSpec {
        SweepSpec {
            start_hz: self.start_hz,
            end_hz: self.end_hz,
            duration_s: self.duration_s,
            sample_rate: self.sample_rate_hz,
            fade_s: self.fade_s,
        }
    }
}
