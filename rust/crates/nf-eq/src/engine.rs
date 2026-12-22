//! The sample-rate-specific EQ chain: stages, the engine and its processing.

use crate::biquad::{finalize_sample, BiquadCoeffs, BiquadState};
use crate::{
    Channel, EqError, FilterKind, GlobalEq, ParametricBand, GRAPHIC_FREQUENCIES_HZ, GRAPHIC_Q,
    MAX_CHANNELS,
};

#[derive(Clone, Debug)]
struct Stage {
    coeffs: BiquadCoeffs,
    channel: Channel,
    states: Vec<BiquadState>,
}

impl Stage {
    fn new(
        kind: FilterKind,
        sample_rate: f32,
        frequency_hz: f32,
        gain_db: f32,
        q: f32,
        channel: Channel,
        channels: usize,
    ) -> Self {
        Self {
            coeffs: BiquadCoeffs::new(kind, sample_rate, frequency_hz, gain_db, q),
            channel,
            states: vec![BiquadState::default(); channels],
        }
    }

    /// The filter of a band, or `None` for a band that changes nothing.
    fn of_band(band: &ParametricBand, sample_rate: f32, channels: usize) -> Option<Self> {
        let changes = !band.kind.uses_gain() || band.gain_db.abs() >= 0.0001;
        (band.enabled && changes).then(|| {
            Self::new(
                band.kind,
                sample_rate,
                band.frequency_hz,
                band.gain_db,
                band.q,
                band.channel,
                channels,
            )
        })
    }
}

/// A constructed, sample-rate-specific EQ chain.
///
/// `process_interleaved` never allocates. Call `set_settings` from the control
/// thread between audio callbacks (or publish a second engine to the audio
/// thread) and keep the callback free of locks.
#[derive(Clone, Debug)]
pub struct EqEngine {
    pub(crate) sample_rate: f32,
    channels: usize,
    settings: GlobalEq,
    /// Filters ahead of the EQ that it does not own: the preference target.
    /// They play whether the EQ itself is on or off.
    target: Vec<ParametricBand>,
    preamp_linear: f64,
    stages: Vec<Stage>,
    clipped_samples: u64,
}

impl EqEngine {
    pub fn new(sample_rate: u32, channels: usize, settings: GlobalEq) -> Result<Self, EqError> {
        Self::with_target(sample_rate, channels, settings, Vec::new())
    }

    /// The EQ after the filters of a preference target, in one engine, so a
    /// change of either one crossfades and counts for the headroom together.
    pub fn with_target(
        sample_rate: u32,
        channels: usize,
        settings: GlobalEq,
        target: Vec<ParametricBand>,
    ) -> Result<Self, EqError> {
        if !(8_000..=384_000).contains(&sample_rate) {
            return Err(EqError::InvalidSampleRate(sample_rate));
        }
        if channels == 0 || channels > MAX_CHANNELS {
            return Err(EqError::InvalidChannels(channels));
        }
        settings.validate()?;
        for (index, band) in target.iter().enumerate() {
            band.validate(index)?;
        }
        let mut engine = Self {
            sample_rate: sample_rate as f32,
            channels,
            settings,
            target,
            preamp_linear: 1.0,
            stages: Vec::new(),
            clipped_samples: 0,
        };
        engine.rebuild();
        Ok(engine)
    }

    /// The same EQ and target, built for another rate.
    pub fn at_rate(&self, sample_rate: u32) -> Result<Self, EqError> {
        Self::with_target(
            sample_rate,
            self.channels,
            self.settings.clone(),
            self.target.clone(),
        )
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn settings(&self) -> &GlobalEq {
        &self.settings
    }

    pub fn clipped_samples(&self) -> u64 {
        self.clipped_samples
    }

    pub fn stage_count(&self) -> usize {
        self.stages.len()
    }

    /// Whether the engine has nothing to apply: the samples pass through
    /// bit-identical.
    pub fn is_transparent(&self) -> bool {
        self.stages.is_empty() && self.preamp_linear == 1.0
    }

    pub fn set_settings(&mut self, settings: GlobalEq) -> Result<(), EqError> {
        settings.validate()?;
        self.settings = settings;
        self.rebuild();
        Ok(())
    }

    /// Clear the filter memory and the clip count, keeping the coefficients.
    /// Real-time safe.
    pub fn reset_state(&mut self) {
        for stage in &mut self.stages {
            stage.states.fill(BiquadState::default());
        }
        self.clipped_samples = 0;
    }

    /// Copy the filter memory of `old` into a freshly built engine that takes
    /// over from it mid-stream, so a filter that barely changed starts warm.
    ///
    /// Each stage starts from the closest old stage on the same channels, or
    /// empty when none is close ([`BiquadCoeffs::closest_memory`]). The copy
    /// fills vectors that already have the right length and never allocates, so
    /// this is real-time safe. `old` keeps its state: the caller runs both
    /// engines through a crossfade, because new coefficients or a new preamp on
    /// old state still step the output. Engines at another rate or channel
    /// count copy nothing.
    pub fn adopt_state_from(&mut self, old: &EqEngine) {
        if self.sample_rate != old.sample_rate || self.channels != old.channels {
            return;
        }
        for stage in &mut self.stages {
            let candidates = old
                .stages
                .iter()
                .enumerate()
                .filter(|(_, old)| old.channel == stage.channel)
                .map(|(index, old)| (index, &old.coeffs));
            if let Some(index) = stage.coeffs.closest_memory(candidates) {
                stage.states.copy_from_slice(&old.stages[index].states);
            }
        }
    }

    fn rebuild(&mut self) {
        let mut stages: Vec<Stage> = self
            .target
            .iter()
            .filter_map(|band| Stage::of_band(band, self.sample_rate, self.channels))
            .collect();
        if self.settings.enabled {
            self.preamp_linear = 10.0_f64.powf(f64::from(self.settings.preamp_db) / 20.0);
            if self.settings.graphic.enabled {
                for (index, gain) in self.settings.graphic.bands_db.iter().enumerate() {
                    if gain.abs() < 0.0001 {
                        continue;
                    }
                    stages.push(Stage::new(
                        FilterKind::Peaking,
                        self.sample_rate,
                        GRAPHIC_FREQUENCIES_HZ[index],
                        *gain,
                        GRAPHIC_Q,
                        Channel::Both,
                        self.channels,
                    ));
                }
            }
            if self.settings.parametric.enabled {
                stages.extend(
                    self.settings
                        .parametric
                        .bands
                        .iter()
                        .filter_map(|band| Stage::of_band(band, self.sample_rate, self.channels)),
                );
            }
        } else {
            self.preamp_linear = 1.0;
        }
        self.stages = stages;
    }

    /// Process interleaved f32 samples in place. A hard safety clip at ±1.0
    /// prevents invalid output if the user boosts without headroom.
    pub fn process_interleaved(&mut self, samples: &mut [f32]) -> Result<(), EqError> {
        self.process(samples, true)
    }

    /// As [`process_interleaved`](Self::process_interleaved) without the safety
    /// clip, for a chain that ends in its own limiter: clipping here would
    /// distort a peak the limiter can turn down cleanly.
    pub fn process_interleaved_unclipped(&mut self, samples: &mut [f32]) -> Result<(), EqError> {
        self.process(samples, false)
    }

    fn process(&mut self, samples: &mut [f32], clip: bool) -> Result<(), EqError> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(EqError::InvalidBufferLength {
                len: samples.len(),
                channels: self.channels,
            });
        }
        if self.is_transparent() {
            return Ok(());
        }

        for frame in samples.chunks_exact_mut(self.channels) {
            for (channel_index, sample) in frame.iter_mut().enumerate() {
                let input = f64::from(*sample);
                let mut value = if input.is_finite() && !input.is_subnormal() {
                    input
                } else {
                    0.0
                };
                value *= self.preamp_linear;
                for stage in &mut self.stages {
                    if stage.channel.applies_to(channel_index) {
                        value = stage.states[channel_index].process(value, &stage.coeffs);
                    }
                }
                if !value.is_finite() {
                    value = 0.0;
                }
                if clip && value.abs() > 1.0 {
                    value = value.signum();
                    self.clipped_samples = self.clipped_samples.saturating_add(1);
                }
                let out = finalize_sample(value);
                *sample = out;
            }
        }
        Ok(())
    }

    /// Combined magnitude response in dB, including preamp.
    pub fn response_db(&self, frequency_hz: f32) -> f32 {
        let mut total = if self.preamp_linear > 0.0 {
            (20.0 * self.preamp_linear.log10()) as f32
        } else {
            -120.0
        };
        for stage in &self.stages {
            total += stage.coeffs.response_db(frequency_hz, self.sample_rate);
        }
        total
    }

    /// Response in dB for one channel: the preamp and the stages that play on
    /// that channel. The per-channel counterpart of `response_db`, used by the
    /// automatic headroom search. Control-thread only; `process_interleaved`
    /// never calls it.
    pub fn channel_response_db(&self, channel: usize, frequency_hz: f32) -> f32 {
        let mut total = if self.preamp_linear > 0.0 {
            (20.0 * self.preamp_linear.log10()) as f32
        } else {
            -120.0
        };
        for stage in &self.stages {
            if stage.channel.applies_to(channel) {
                total += stage.coeffs.response_db(frequency_hz, self.sample_rate);
            }
        }
        total
    }

    pub fn response_curve(&self, frequencies_hz: &[f32]) -> Vec<f32> {
        frequencies_hz
            .iter()
            .map(|f| self.response_db(*f))
            .collect()
    }
}
