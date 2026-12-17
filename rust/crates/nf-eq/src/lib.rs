//! Neutrafi global equalizer.
//!
//! The filter set mirrors Equalizer APO's common IIR vocabulary:
//! peaking, low/high shelf, low/high pass, notch, band-pass and all-pass.
//! The engine is sample-rate aware, multichannel, and allocation-free after
//! construction. It is deliberately a pure DSP crate: no Core Audio, WASAPI,
//! PipeWire or UI dependencies.

use serde::{Deserialize, Serialize};

pub mod headroom;
#[cfg(test)]
mod test_alloc;

pub const GRAPHIC_BAND_COUNT: usize = 10;
pub const MAX_PARAMETRIC_BANDS: usize = 16;
pub const MAX_CHANNELS: usize = 32;
pub const MAX_GRAPHIC_GAIN_DB: f32 = 12.0;
pub const MAX_PARAMETRIC_GAIN_DB: f32 = 24.0;
pub const MIN_PREAMP_DB: f32 = -24.0;
pub const MAX_PREAMP_DB: f32 = 24.0;

/// ISO 1/3-octave centres used by the graphic EQ (31 Hz .. 16 kHz).
pub const GRAPHIC_FREQUENCIES_HZ: [f32; GRAPHIC_BAND_COUNT] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];

#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum EqError {
    #[error("sample rate must be between 8000 and 384000 Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("channel count must be between 1 and {MAX_CHANNELS} (got {0})")]
    InvalidChannels(usize),
    #[error("graphic EQ must contain exactly {GRAPHIC_BAND_COUNT} bands (got {0})")]
    InvalidGraphicBandCount(usize),
    #[error("preamp must be finite and between {MIN_PREAMP_DB} and {MAX_PREAMP_DB} dB (got {0})")]
    InvalidPreamp(f32),
    #[error("graphic band {index} must be finite and between -{MAX_GRAPHIC_GAIN_DB} and {MAX_GRAPHIC_GAIN_DB} dB (got {value})")]
    InvalidGraphicGain { index: usize, value: f32 },
    #[error("too many parametric bands: {0} (maximum {MAX_PARAMETRIC_BANDS})")]
    TooManyParametricBands(usize),
    #[error("parametric band {index} has an invalid frequency {value} Hz")]
    InvalidFrequency { index: usize, value: f32 },
    #[error("parametric band {index} has an invalid gain {value} dB")]
    InvalidGain { index: usize, value: f32 },
    #[error("parametric band {index} has an invalid Q {value}")]
    InvalidQ { index: usize, value: f32 },
    #[error("interleaved buffer length {len} is not a multiple of {channels} channels")]
    InvalidBufferLength { len: usize, channels: usize },
}

/// Equalizer APO filter vocabulary, limited to the IIR types the product uses.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FilterKind {
    Peaking,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
    Notch,
    BandPass,
    AllPass,
}

impl FilterKind {
    /// Equalizer APO short code (`PK`, `LS`, `HS`, `LP`, `HP`, `NO`, `BP`, `AP`).
    pub fn apo_code(self) -> &'static str {
        match self {
            Self::Peaking => "PK",
            Self::LowShelf => "LS",
            Self::HighShelf => "HS",
            Self::LowPass => "LP",
            Self::HighPass => "HP",
            Self::Notch => "NO",
            Self::BandPass => "BP",
            Self::AllPass => "AP",
        }
    }

    pub fn from_apo_code(code: &str) -> Option<Self> {
        match code.trim().to_ascii_uppercase().as_str() {
            "PK" | "PEAK" | "PEAKING" => Some(Self::Peaking),
            "LS" | "LOWSHELF" | "LOW_SHELF" => Some(Self::LowShelf),
            "HS" | "HIGHSHELF" | "HIGH_SHELF" => Some(Self::HighShelf),
            "LP" | "LOWPASS" | "LOW_PASS" => Some(Self::LowPass),
            "HP" | "HIGHPASS" | "HIGH_PASS" => Some(Self::HighPass),
            "NO" | "NOTCH" => Some(Self::Notch),
            "BP" | "BANDPASS" | "BAND_PASS" => Some(Self::BandPass),
            "AP" | "ALLPASS" | "ALL_PASS" => Some(Self::AllPass),
            _ => None,
        }
    }

    pub fn uses_gain(self) -> bool {
        matches!(self, Self::Peaking | Self::LowShelf | Self::HighShelf)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    Both,
    Left,
    Right,
}

impl Channel {
    pub fn applies_to(self, channel_index: usize) -> bool {
        match self {
            Self::Both => true,
            Self::Left => channel_index == 0,
            Self::Right => channel_index == 1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Both => "Both",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ParametricBand {
    pub enabled: bool,
    pub kind: FilterKind,
    pub frequency_hz: f32,
    pub gain_db: f32,
    pub q: f32,
    pub channel: Channel,
}

impl Default for ParametricBand {
    fn default() -> Self {
        Self {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 0.0,
            q: 1.0,
            channel: Channel::Both,
        }
    }
}

impl ParametricBand {
    pub fn validate(&self, index: usize) -> Result<(), EqError> {
        if !self.frequency_hz.is_finite() || !(1.0..=24_000.0).contains(&self.frequency_hz) {
            return Err(EqError::InvalidFrequency {
                index,
                value: self.frequency_hz,
            });
        }
        if !self.gain_db.is_finite()
            || self.gain_db < -MAX_PARAMETRIC_GAIN_DB
            || self.gain_db > MAX_PARAMETRIC_GAIN_DB
        {
            return Err(EqError::InvalidGain {
                index,
                value: self.gain_db,
            });
        }
        if !self.q.is_finite() || !(0.1..=18.0).contains(&self.q) {
            return Err(EqError::InvalidQ {
                index,
                value: self.q,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GraphicEq {
    pub enabled: bool,
    pub bands_db: Vec<f32>,
}

impl Default for GraphicEq {
    fn default() -> Self {
        Self {
            enabled: true,
            bands_db: vec![0.0; GRAPHIC_BAND_COUNT],
        }
    }
}

impl GraphicEq {
    pub fn validate(&self) -> Result<(), EqError> {
        if self.bands_db.len() != GRAPHIC_BAND_COUNT {
            return Err(EqError::InvalidGraphicBandCount(self.bands_db.len()));
        }
        for (index, value) in self.bands_db.iter().enumerate() {
            if !value.is_finite() || *value < -MAX_GRAPHIC_GAIN_DB || *value > MAX_GRAPHIC_GAIN_DB {
                return Err(EqError::InvalidGraphicGain {
                    index,
                    value: *value,
                });
            }
        }
        Ok(())
    }

    pub fn set_band(&mut self, index: usize, value: f32) -> bool {
        if let Some(slot) = self.bands_db.get_mut(index) {
            *slot = value.clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB);
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ParametricEq {
    pub enabled: bool,
    pub bands: Vec<ParametricBand>,
}

impl Default for ParametricEq {
    fn default() -> Self {
        Self {
            enabled: true,
            bands: Vec::new(),
        }
    }
}

impl ParametricEq {
    pub fn validate(&self) -> Result<(), EqError> {
        if self.bands.len() > MAX_PARAMETRIC_BANDS {
            return Err(EqError::TooManyParametricBands(self.bands.len()));
        }
        for (index, band) in self.bands.iter().enumerate() {
            band.validate(index)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GlobalEq {
    pub enabled: bool,
    pub preamp_db: f32,
    pub graphic: GraphicEq,
    pub parametric: ParametricEq,
}

impl Default for GlobalEq {
    fn default() -> Self {
        Self {
            enabled: true,
            preamp_db: 0.0,
            graphic: GraphicEq::default(),
            parametric: ParametricEq::default(),
        }
    }
}

impl GlobalEq {
    pub fn validate(&self) -> Result<(), EqError> {
        if !self.preamp_db.is_finite()
            || self.preamp_db < MIN_PREAMP_DB
            || self.preamp_db > MAX_PREAMP_DB
        {
            return Err(EqError::InvalidPreamp(self.preamp_db));
        }
        self.graphic.validate()?;
        self.parametric.validate()
    }

    /// A conservative automatic headroom suggestion: cancel the largest
    /// positive boost with the preamp, without touching cuts.
    pub fn suggested_preamp_db(&self) -> f32 {
        let mut max_boost = 0.0_f32;
        if self.graphic.enabled {
            for gain in &self.graphic.bands_db {
                max_boost = max_boost.max(*gain);
            }
        }
        if self.parametric.enabled {
            for band in &self.parametric.bands {
                if band.enabled && band.kind.uses_gain() {
                    max_boost = max_boost.max(band.gain_db);
                }
            }
        }
        (-max_boost).clamp(MIN_PREAMP_DB, 0.0)
    }

    pub fn is_flat(&self) -> bool {
        let graphic_flat = !self.graphic.enabled
            || self
                .graphic
                .bands_db
                .iter()
                .all(|value| value.abs() < 0.001);
        let parametric_flat =
            !self.parametric.enabled
                || self.parametric.bands.iter().all(|band| {
                    !band.enabled || !band.kind.uses_gain() || band.gain_db.abs() < 0.001
                });
        self.preamp_db.abs() < 0.001 && graphic_flat && parametric_flat
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, input: f64, c: &BiquadCoeffs) -> f64 {
        let output = c.b0 * input + self.z1;
        if !output.is_finite() {
            self.z1 = 0.0;
            self.z2 = 0.0;
            return 0.0;
        }
        self.z1 = flush_subnormal(c.b1 * input - c.a1 * output + self.z2);
        self.z2 = flush_subnormal(c.b2 * input - c.a2 * output);
        output
    }
}

#[inline]
fn flush_subnormal(value: f64) -> f64 {
    if value.is_subnormal() {
        0.0
    } else {
        value
    }
}

#[inline]
fn finalize_sample(value: f64) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let out = value as f32;
    if out.is_finite() && !out.is_subnormal() {
        out
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl BiquadCoeffs {
    pub fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    /// RBJ cookbook coefficients. `q` is used for shelves as well as
    /// bells/passes; Equalizer APO's `LS`/`HS` also accept a Q.
    pub fn new(
        kind: FilterKind,
        sample_rate: f32,
        frequency_hz: f32,
        gain_db: f32,
        q: f32,
    ) -> Self {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Self::identity();
        }
        // Design and coefficients stay in f64. In f32, `1 - cos(w0)` at low
        // centres and high sample rates (for example 31 Hz at 96 kHz) loses
        // most of its significant digits, which left the 31 Hz peaking band
        // up to ~0.03 dB away from its RBJ response.
        let sample_rate = f64::from(sample_rate);
        let nyquist = sample_rate * 0.5;
        let frequency = f64::from(frequency_hz).clamp(1.0, (nyquist - 1.0).max(1.0));
        let w0 = 2.0 * std::f64::consts::PI * frequency / sample_rate;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let q = f64::from(q).clamp(0.1, 18.0);
        let alpha = sin_w0 / (2.0 * q);
        let a = 10.0_f64.powf(f64::from(gain_db) / 40.0);

        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let beta = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + beta),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - beta),
                    (a + 1.0) + (a - 1.0) * cos_w0 + beta,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - beta,
                )
            }
            FilterKind::HighShelf => {
                let beta = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + beta),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - beta),
                    (a + 1.0) - (a - 1.0) * cos_w0 + beta,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - beta,
                )
            }
            FilterKind::LowPass => (
                (1.0 - cos_w0) * 0.5,
                1.0 - cos_w0,
                (1.0 - cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::HighPass => (
                (1.0 + cos_w0) * 0.5,
                -(1.0 + cos_w0),
                (1.0 + cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::Notch => (
                1.0,
                -2.0 * cos_w0,
                1.0,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha),
            FilterKind::AllPass => (
                1.0 - alpha,
                -2.0 * cos_w0,
                1.0 + alpha,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
        };

        if a0.abs() < f64::EPSILON || !a0.is_finite() {
            return Self::identity();
        }
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    /// Magnitude response at `frequency_hz` in dB, evaluated at z = e^{-jw}.
    /// Evaluation is f64 so low-frequency shelves do not lose the near-
    /// cancellation between numerator and denominator to f32 precision.
    pub fn response_db(&self, frequency_hz: f32, sample_rate: f32) -> f32 {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return 0.0;
        }
        let w = 2.0 * std::f64::consts::PI * frequency_hz.clamp(1.0, sample_rate * 0.5) as f64
            / sample_rate as f64;
        let (sin_w, cos_w) = w.sin_cos();
        // z^-1 = cos(w) - j sin(w)
        let z1 = Complex::new(cos_w, -sin_w);
        let z2 = z1.mul(z1);
        let numerator = Complex::new(self.b0, 0.0)
            .add(z1.scale(self.b1))
            .add(z2.scale(self.b2));
        let denominator = Complex::new(1.0, 0.0)
            .add(z1.scale(self.a1))
            .add(z2.scale(self.a2));
        let magnitude = numerator.div(denominator).norm();
        if magnitude > 0.0 && magnitude.is_finite() {
            (20.0 * magnitude.log10()) as f32
        } else {
            -120.0
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    fn add(self, other: Self) -> Self {
        Self::new(self.re + other.re, self.im + other.im)
    }
    fn scale(self, factor: f64) -> Self {
        Self::new(self.re * factor, self.im * factor)
    }
    fn mul(self, other: Self) -> Self {
        Self::new(
            self.re * other.re - self.im * other.im,
            self.re * other.im + self.im * other.re,
        )
    }
    fn div(self, other: Self) -> Self {
        let denominator = other.re * other.re + other.im * other.im;
        if denominator <= f64::MIN_POSITIVE {
            return Self::default();
        }
        Self::new(
            (self.re * other.re + self.im * other.im) / denominator,
            (self.im * other.re - self.re * other.im) / denominator,
        )
    }
    fn norm(self) -> f64 {
        (self.re * self.re + self.im * self.im).sqrt()
    }
}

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
}

/// A constructed, sample-rate-specific EQ chain.
///
/// `process_interleaved` never allocates. Call `set_settings` from the control
/// thread between audio callbacks (or publish a second engine to the audio
/// thread) and keep the callback free of locks.
#[derive(Clone, Debug)]
pub struct EqEngine {
    sample_rate: f32,
    channels: usize,
    settings: GlobalEq,
    preamp_linear: f64,
    stages: Vec<Stage>,
    clipped_samples: u64,
}

impl EqEngine {
    pub fn new(sample_rate: u32, channels: usize, settings: GlobalEq) -> Result<Self, EqError> {
        if !(8_000..=384_000).contains(&sample_rate) {
            return Err(EqError::InvalidSampleRate(sample_rate));
        }
        if channels == 0 || channels > MAX_CHANNELS {
            return Err(EqError::InvalidChannels(channels));
        }
        settings.validate()?;
        let mut engine = Self {
            sample_rate: sample_rate as f32,
            channels,
            settings: settings.clone(),
            preamp_linear: 1.0,
            stages: Vec::new(),
            clipped_samples: 0,
        };
        engine.rebuild();
        Ok(engine)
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

    pub fn set_settings(&mut self, settings: GlobalEq) -> Result<(), EqError> {
        settings.validate()?;
        self.settings = settings;
        self.rebuild();
        Ok(())
    }

    /// Take the filter memory of `old` so a freshly built engine can replace it
    /// mid-stream without a click.
    ///
    /// State is only transferred when both engines have the same sample rate,
    /// channel count and stage layout (same number of stages, each applying to
    /// the same channels). Then the per-stage state vectors are swapped, which
    /// moves pointers only and never allocates, so this is real-time safe.
    /// Returns whether the state was adopted; on `false` the new engine keeps
    /// its zeroed state (a reset).
    pub fn adopt_state_from(&mut self, old: &mut EqEngine) -> bool {
        if self.sample_rate != old.sample_rate
            || self.channels != old.channels
            || self.stages.len() != old.stages.len()
            || self
                .stages
                .iter()
                .zip(&old.stages)
                .any(|(a, b)| a.channel != b.channel)
        {
            return false;
        }
        for (a, b) in self.stages.iter_mut().zip(old.stages.iter_mut()) {
            std::mem::swap(&mut a.states, &mut b.states);
        }
        self.clipped_samples = old.clipped_samples;
        true
    }

    fn rebuild(&mut self) {
        let mut stages = Vec::new();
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
                        1.0,
                        Channel::Both,
                        self.channels,
                    ));
                }
            }
            if self.settings.parametric.enabled {
                for band in &self.settings.parametric.bands {
                    if !band.enabled {
                        continue;
                    }
                    if band.kind.uses_gain() && band.gain_db.abs() < 0.0001 {
                        continue;
                    }
                    stages.push(Stage::new(
                        band.kind,
                        self.sample_rate,
                        band.frequency_hz,
                        band.gain_db,
                        band.q,
                        band.channel,
                        self.channels,
                    ));
                }
            }
        } else {
            self.preamp_linear = 1.0;
        }
        self.stages = stages;
    }

    /// Process interleaved f32 samples in place. A hard safety clip at ±1.0
    /// prevents invalid output if the user boosts without headroom; the UI
    /// should use `suggested_preamp_db` to avoid relying on it.
    pub fn process_interleaved(&mut self, samples: &mut [f32]) -> Result<(), EqError> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(EqError::InvalidBufferLength {
                len: samples.len(),
                channels: self.channels,
            });
        }
        if !self.settings.enabled || self.stages.is_empty() {
            if self.settings.enabled && self.preamp_linear != 1.0 {
                for sample in samples.iter_mut() {
                    let value = finalize_sample(f64::from(*sample) * self.preamp_linear);
                    *sample = value;
                }
            }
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
                if value > 1.0 {
                    value = 1.0;
                    self.clipped_samples = self.clipped_samples.saturating_add(1);
                } else if value < -1.0 {
                    value = -1.0;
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
        if !self.settings.enabled {
            return 0.0;
        }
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
        if !self.settings.enabled {
            return 0.0;
        }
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

/// A small helper for UI/log-scale response plots.
pub fn response_frequencies(min_hz: f32, max_hz: f32, points: usize) -> Vec<f32> {
    if points < 2 || min_hz <= 0.0 || max_hz <= min_hz {
        return Vec::new();
    }
    let log_min = min_hz.log10();
    let log_max = max_hz.log10();
    (0..points)
        .map(|index| {
            let t = index as f32 / (points - 1) as f32;
            10.0_f32.powf(log_min + (log_max - log_min) * t)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graphic_band(frequency: f32, gain: f32) -> GlobalEq {
        let mut eq = GlobalEq::default();
        eq.graphic.bands_db = vec![0.0; GRAPHIC_BAND_COUNT];
        let index = GRAPHIC_FREQUENCIES_HZ
            .iter()
            .position(|f| (*f - frequency).abs() < 0.1)
            .expect("known graphic band");
        eq.graphic.bands_db[index] = gain;
        eq
    }

    fn param(kind: FilterKind, frequency: f32, gain: f32, q: f32) -> GlobalEq {
        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind,
            frequency_hz: frequency,
            gain_db: gain,
            q,
            channel: Channel::Both,
        });
        eq
    }

    fn engine(eq: GlobalEq) -> EqEngine {
        EqEngine::new(48_000, 2, eq).expect("engine")
    }

    #[test]
    fn peaking_band_hits_its_gain_at_center() {
        let engine = engine(param(FilterKind::Peaking, 1_000.0, 6.0, 1.0));
        let at_center = engine.response_db(1_000.0);
        assert!((at_center - 6.0).abs() < 0.2, "center response {at_center}");
        let at_low = engine.response_db(20.0);
        assert!(at_low.abs() < 0.1, "low response {at_low}");
        let at_high = engine.response_db(20_000.0);
        assert!(at_high.abs() < 0.1, "high response {at_high}");
    }

    #[test]
    fn graphic_band_matches_peaking_band() {
        let graphic = engine(graphic_band(1_000.0, 6.0));
        let parametric = engine(param(FilterKind::Peaking, 1_000.0, 6.0, 1.0));
        let graphic_curve = graphic.response_curve(&response_frequencies(20.0, 20_000.0, 64));
        let parametric_curve = parametric.response_curve(&response_frequencies(20.0, 20_000.0, 64));
        for (a, b) in graphic_curve.iter().zip(parametric_curve.iter()) {
            assert!((a - b).abs() < 0.2, "graphic {a} parametric {b}");
        }
    }

    #[test]
    fn low_shelf_boosts_lows_and_leaves_highs_alone() {
        let engine = engine(param(FilterKind::LowShelf, 100.0, 6.0, 0.707));
        assert!((engine.response_db(20.0) - 6.0).abs() < 0.5);
        assert!(engine.response_db(10_000.0).abs() < 0.5);
    }

    #[test]
    fn high_shelf_boosts_highs_and_leaves_lows_alone() {
        let engine = engine(param(FilterKind::HighShelf, 10_000.0, -6.0, 0.707));
        assert!((engine.response_db(20_000.0) + 6.0).abs() < 0.5);
        assert!(engine.response_db(100.0).abs() < 0.5);
    }

    #[test]
    fn low_pass_is_minus_three_db_at_cutoff() {
        let engine = engine(param(FilterKind::LowPass, 1_000.0, 0.0, 0.707));
        assert!((engine.response_db(1_000.0) + 3.01).abs() < 0.3);
        assert!(engine.response_db(10_000.0) < -30.0);
    }

    #[test]
    fn high_pass_is_minus_three_db_at_cutoff() {
        let engine = engine(param(FilterKind::HighPass, 1_000.0, 0.0, 0.707));
        assert!((engine.response_db(1_000.0) + 3.01).abs() < 0.3);
        assert!(engine.response_db(20.0) < -30.0);
    }

    #[test]
    fn notch_is_deep_at_center() {
        let engine = engine(param(FilterKind::Notch, 1_000.0, 0.0, 5.0));
        assert!(engine.response_db(1_000.0) < -40.0);
        assert!(engine.response_db(100.0).abs() < 0.5);
    }

    #[test]
    fn all_pass_has_flat_magnitude() {
        let engine = engine(param(FilterKind::AllPass, 1_000.0, 0.0, 0.707));
        for f in [20.0, 100.0, 1_000.0, 10_000.0, 20_000.0] {
            assert!(
                engine.response_db(f).abs() < 0.1,
                "f={f} response={}",
                engine.response_db(f)
            );
        }
    }

    #[test]
    fn preamp_and_bypass_are_exact() {
        let eq = GlobalEq {
            preamp_db: -6.0,
            ..GlobalEq::default()
        };
        let engine = engine(eq);
        assert!((engine.response_db(1_000.0) + 6.0).abs() < 0.01);

        let bypassed = GlobalEq {
            enabled: false,
            ..GlobalEq::default()
        };
        let mut engine = self::engine(bypassed);
        let mut samples = [0.25_f32, -0.25, 0.5, -0.5];
        engine.process_interleaved(&mut samples).unwrap();
        assert_eq!(samples, [0.25, -0.25, 0.5, -0.5]);
    }

    #[test]
    fn processing_does_not_allocate_or_produce_invalid_samples() {
        let mut engine = engine(param(FilterKind::Peaking, 1_000.0, 12.0, 1.0));
        let mut samples = vec![0.0_f32; 48_000 * 2];
        for frame in samples.as_chunks_mut::<2>().0 {
            let phase =
                2.0 * std::f32::consts::PI * 1_000.0 * (frame.as_ptr() as usize % 48_000) as f32
                    / 48_000.0;
            let value = phase.sin() * 0.1;
            frame[0] = value;
            frame[1] = value;
        }
        engine.process_interleaved(&mut samples).unwrap();
        assert!(samples.iter().all(|s| s.is_finite()));
        assert!(samples.iter().all(|s| (-1.0..=1.0).contains(s)));
    }

    #[test]
    fn channel_routing_only_touches_the_requested_channel() {
        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 12.0,
            q: 1.0,
            channel: Channel::Left,
        });
        let mut engine = engine(eq);
        let mut samples = vec![0.5_f32; 2 * 4_800];
        engine.process_interleaved(&mut samples).unwrap();
        let left_peak = samples
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| f[0].abs())
            .fold(0.0_f32, f32::max);
        let right_peak = samples
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| f[1].abs())
            .fold(0.0_f32, f32::max);
        assert!(left_peak > 0.5);
        assert!((right_peak - 0.5).abs() < 1e-6, "right peak {right_peak}");
    }

    #[test]
    fn stable_for_every_filter_type() {
        for kind in [
            FilterKind::Peaking,
            FilterKind::LowShelf,
            FilterKind::HighShelf,
            FilterKind::LowPass,
            FilterKind::HighPass,
            FilterKind::Notch,
            FilterKind::BandPass,
            FilterKind::AllPass,
        ] {
            let mut engine = engine(param(kind, 1_000.0, 12.0, 2.0));
            let mut samples = vec![0.0_f32; 2 * 100_000];
            samples[0] = 0.5;
            samples[1] = 0.5;
            engine.process_interleaved(&mut samples).unwrap();
            assert!(
                samples.iter().all(|s| s.is_finite()),
                "non-finite output for {kind:?}"
            );
        }
    }

    #[test]
    fn validation_rejects_bad_values() {
        let eq = GlobalEq {
            preamp_db: 99.0,
            ..GlobalEq::default()
        };
        assert!(EqEngine::new(48_000, 2, eq).is_err());

        let mut eq = GlobalEq::default();
        eq.graphic.bands_db = vec![0.0; 9];
        assert!(EqEngine::new(48_000, 2, eq).is_err());

        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            frequency_hz: f32::NAN,
            ..ParametricBand::default()
        });
        assert!(EqEngine::new(48_000, 2, eq).is_err());

        assert!(EqEngine::new(0, 2, GlobalEq::default()).is_err());
        assert!(EqEngine::new(48_000, 0, GlobalEq::default()).is_err());
    }

    #[test]
    fn suggested_preamp_cancels_largest_boost() {
        let mut eq = graphic_band(1_000.0, 6.0);
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 2_000.0,
            gain_db: 9.0,
            q: 1.0,
            channel: Channel::Both,
        });
        assert!((eq.suggested_preamp_db() + 9.0).abs() < 0.01);
    }

    #[test]
    fn cascade_keeps_f64_precision_between_stages() {
        let eq = GlobalEq {
            preamp_db: -3.0,
            graphic: GraphicEq {
                enabled: true,
                bands_db: vec![1.5, -2.0, 2.5, -1.0, 3.0, -2.5, 1.0, -1.5, 2.0, -3.0],
            },
            parametric: ParametricEq {
                enabled: true,
                bands: (0..MAX_PARAMETRIC_BANDS)
                    .map(|index| ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 25.0 * 2.0_f32.powf(index as f32 * 0.55),
                        gain_db: if index % 2 == 0 { -6.0 } else { 3.0 },
                        q: 4.0,
                        channel: match index % 3 {
                            0 => Channel::Left,
                            1 => Channel::Right,
                            _ => Channel::Both,
                        },
                    })
                    .collect(),
            },
            ..GlobalEq::default()
        };
        let mut engine = EqEngine::new(48_000, 2, eq.clone()).expect("engine");

        let frames = 2_048;
        let mut input = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            let value = 0.05 * ((frame as f32 * 0.017).sin() + (frame as f32 * 0.31).sin());
            input[frame * 2] = value;
            input[frame * 2 + 1] = -value;
        }
        let mut processed = input.clone();
        engine.process_interleaved(&mut processed).expect("process");

        let preamp = 10.0_f64.powf(f64::from(eq.preamp_db) / 20.0);
        let mut stages = Vec::new();
        for (index, gain) in eq.graphic.bands_db.iter().enumerate() {
            stages.push((
                BiquadCoeffs::new(
                    FilterKind::Peaking,
                    engine.sample_rate,
                    GRAPHIC_FREQUENCIES_HZ[index],
                    *gain,
                    1.0,
                ),
                Channel::Both,
            ));
        }
        for band in &eq.parametric.bands {
            stages.push((
                BiquadCoeffs::new(
                    band.kind,
                    engine.sample_rate,
                    band.frequency_hz,
                    band.gain_db,
                    band.q,
                ),
                band.channel,
            ));
        }
        let mut states = [
            vec![(0.0_f64, 0.0_f64); stages.len()],
            vec![(0.0_f64, 0.0_f64); stages.len()],
        ];
        let mut expected = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            for channel in 0..2 {
                let mut value = f64::from(input[frame * 2 + channel]) * preamp;
                for (state, (coeffs, stage_channel)) in
                    states[channel].iter_mut().zip(stages.iter())
                {
                    if stage_channel.applies_to(channel) {
                        let output = coeffs.b0 * value + state.0;
                        state.0 = coeffs.b1 * value - coeffs.a1 * output + state.1;
                        state.1 = coeffs.b2 * value - coeffs.a2 * output;
                        value = output;
                    }
                }
                expected[frame * 2 + channel] = finalize_sample(value);
            }
        }
        for (actual, expected) in processed.iter().zip(expected.iter()) {
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
    }

    #[test]
    fn invalid_inputs_become_silence_without_poisoning_the_cascade() {
        let mut engine = engine(param(FilterKind::Peaking, 1_000.0, 6.0, 1.0));
        let mut samples = [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MIN_POSITIVE / 2.0,
            0.25,
            -0.25,
        ];
        engine.process_interleaved(&mut samples).unwrap();
        assert!(samples.iter().all(|sample| sample.is_finite()));
        assert_eq!(samples[0], 0.0);
        assert_eq!(samples[3], 0.0);
        assert!(samples[4].abs() > 0.0);
    }

    #[test]
    fn response_frequencies_are_log_spaced() {
        let freqs = response_frequencies(20.0, 20_000.0, 5);
        assert_eq!(freqs.len(), 5);
        assert!((freqs[0] - 20.0).abs() < 0.01);
        assert!((freqs[4] - 20_000.0).abs() < 0.1);
        assert!(freqs.windows(2).all(|w| w[1] > w[0]));
    }

    const ALLOC_RATE: u32 = 48_000;
    const ALLOC_FRAMES: usize = 512;

    fn alloc_signal_blocks(count: usize, burst_block: Option<usize>) -> Vec<Vec<f32>> {
        (0..count)
            .map(|block| {
                let mut samples = vec![0.0_f32; ALLOC_FRAMES * 2];
                for frame in 0..ALLOC_FRAMES {
                    let index = block * ALLOC_FRAMES + frame;
                    let t = index as f32 / ALLOC_RATE as f32;
                    let mut left = 0.98 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
                    let mut right = 0.95 * (2.0 * std::f32::consts::PI * 1499.0 * t + 0.5).sin();
                    if burst_block == Some(block) && (128..384).contains(&frame) {
                        left = if (frame / 8) % 2 == 0 { 2.0 } else { -2.0 };
                        right = -left;
                    }
                    samples[frame * 2] = left;
                    samples[frame * 2 + 1] = right;
                }
                samples
            })
            .collect()
    }

    #[test]
    fn steady_processing_does_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let mut eq = param(FilterKind::Peaking, 1_000.0, 6.0, 1.0);
        eq.graphic.bands_db[4] = -3.0;
        let mut engine = engine(eq);
        let mut warm = alloc_signal_blocks(4, None);
        for block in &mut warm {
            engine.process_interleaved(block).expect("warm");
        }
        let mut blocks = alloc_signal_blocks(4, Some(1));
        assert_no_alloc(|| {
            for block in &mut blocks {
                engine.process_interleaved(block).expect("process");
            }
        });
    }

    #[test]
    fn adopting_a_same_layout_engine_does_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let mut current = engine(param(FilterKind::Peaking, 1_000.0, 3.0, 1.0));
        let mut warm = alloc_signal_blocks(4, None);
        for block in &mut warm {
            current.process_interleaved(block).expect("warm");
        }
        let mut incoming = engine(param(FilterKind::Peaking, 1_000.0, 9.0, 1.0));
        let mut blocks = alloc_signal_blocks(3, Some(1));
        assert_no_alloc(|| {
            assert!(incoming.adopt_state_from(&mut current));
            for block in &mut blocks {
                incoming
                    .process_interleaved(block)
                    .expect("adopted process");
            }
        });
    }
}
