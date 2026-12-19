//! Parameters of one measurement.

use super::MeasureError;
use super::DEFAULT_GAP_S;
use super::DEFAULT_LEVEL_DBFS;
use super::DEFAULT_PRE_ROLL_S;
use super::DEFAULT_SAMPLE_RATE;
use super::DEFAULT_TAIL_S;
use nf_room::sweep::SweepSpec;

/// Parameters of one measurement.
#[derive(Clone, Debug)]
pub struct MeasureConfig {
    /// Core Audio UID of the playback device.
    pub output_uid: String,
    /// Zero-based channel of the playback device that carries the sweep.
    pub output_channel: u32,
    /// Core Audio UID of the recording device.
    pub input_uid: String,
    /// Zero-based input channel that carries the microphone.
    pub input_channel: u32,
    /// Optional input channel carrying an electrical loopback of the output.
    pub loopback_channel: Option<u32>,
    /// Capture sample rate; must match `sweep_spec.sample_rate`.
    pub sample_rate: u32,
    /// ESS parameters from `nf-room`.
    pub sweep_spec: SweepSpec,
    /// Excitation level relative to full scale.
    pub level_dbfs: f32,
    /// Number of sweeps; must be at least one.
    pub repeats: u16,
    /// Silence before the first sweep.
    pub pre_roll_s: f64,
    /// Silence after the last sweep.
    pub tail_s: f64,
    /// Silence between sweeps.
    pub gap_s: f64,
}

impl Default for MeasureConfig {
    fn default() -> Self {
        Self {
            output_uid: String::new(),
            output_channel: 0,
            input_uid: String::new(),
            input_channel: 0,
            loopback_channel: None,
            sample_rate: DEFAULT_SAMPLE_RATE,
            sweep_spec: SweepSpec {
                sample_rate: DEFAULT_SAMPLE_RATE,
                ..SweepSpec::default()
            },
            level_dbfs: DEFAULT_LEVEL_DBFS,
            repeats: 1,
            pre_roll_s: DEFAULT_PRE_ROLL_S,
            tail_s: DEFAULT_TAIL_S,
            gap_s: DEFAULT_GAP_S,
        }
    }
}

impl MeasureConfig {
    /// Validate all fields before touching a device.
    pub fn validate(&self) -> Result<(), MeasureError> {
        if self.output_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "output device UID must not be empty".to_string(),
            ));
        }
        if self.input_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "input device UID must not be empty".to_string(),
            ));
        }
        if self.output_channel >= 1024 {
            return Err(MeasureError::InvalidConfig(format!(
                "output channel {} is out of range",
                self.output_channel
            )));
        }
        if self.input_channel >= 1024 {
            return Err(MeasureError::InvalidConfig(format!(
                "input channel {} is out of range",
                self.input_channel
            )));
        }
        if self.loopback_channel.is_some_and(|channel| channel >= 1024) {
            return Err(MeasureError::InvalidConfig(
                "loopback channel is out of range".to_string(),
            ));
        }
        if self.loopback_channel == Some(self.input_channel) {
            return Err(MeasureError::InvalidConfig(
                "loopback channel and microphone channel must differ".to_string(),
            ));
        }
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(MeasureError::InvalidConfig(format!(
                "sample rate {} is outside 8000-384000 Hz",
                self.sample_rate
            )));
        }
        if self.sweep_spec.sample_rate != self.sample_rate {
            return Err(MeasureError::InvalidConfig(format!(
                "sweep rate {} does not match capture rate {}",
                self.sweep_spec.sample_rate, self.sample_rate
            )));
        }
        self.sweep_spec.validate()?;
        if !self.level_dbfs.is_finite() || !(-60.0..=0.0).contains(&self.level_dbfs) {
            return Err(MeasureError::InvalidConfig(format!(
                "level {} dBFS is outside -60..0 dBFS",
                self.level_dbfs
            )));
        }
        if !(1..=16).contains(&self.repeats) {
            return Err(MeasureError::InvalidConfig(format!(
                "repeats {} is outside 1-16",
                self.repeats
            )));
        }
        for (name, value) in [
            ("pre-roll", self.pre_roll_s),
            ("tail", self.tail_s),
            ("gap", self.gap_s),
        ] {
            if !(0.0..=60.0).contains(&value) {
                return Err(MeasureError::InvalidConfig(format!(
                    "{name} must be finite and between 0 and 60 s"
                )));
            }
        }
        Ok(())
    }

    pub(super) fn amplitude(&self) -> f32 {
        10.0_f32.powf(self.level_dbfs / 20.0)
    }
}
