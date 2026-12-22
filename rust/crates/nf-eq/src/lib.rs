//! Neutrafi global equalizer.
//!
//! The filter set mirrors Equalizer APO's common IIR vocabulary:
//! peaking, low/high shelf, low/high pass, notch, band-pass and all-pass.
//! The engine is sample-rate aware, multichannel, and allocation-free after
//! construction. It is deliberately a pure DSP crate: no Core Audio, WASAPI,
//! PipeWire or UI dependencies.

use serde::{Deserialize, Serialize};

mod biquad;
mod engine;
pub mod headroom;
#[cfg(test)]
mod tests;

pub use biquad::BiquadCoeffs;
pub use engine::EqEngine;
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

/// Q of every graphic band.
pub const GRAPHIC_Q: f32 = 1.0;

/// Band gains that make the ten graphic filters together read `wanted_db` at
/// their centres, each kept within ±`limit_db`.
///
/// Neighbouring bands overlap: ten bands at -6 dB play as about -11 dB. A curve
/// read from a file therefore cannot be used as band gains directly. Not for
/// the audio thread.
pub fn graphic_gains_for_curve(
    wanted_db: [f32; GRAPHIC_BAND_COUNT],
    limit_db: f32,
) -> [f32; GRAPHIC_BAND_COUNT] {
    // shortcut: solved at 48 kHz, so the 16 kHz band is slightly off at other
    // rates; solve per device rate if that is ever measured to matter.
    const RATE: f32 = 48_000.0;
    let mut gains = wanted_db;
    // Each pass corrects one band after the other for what the others add. The
    // error shrinks by more than half per pass, so 24 passes reach f32 noise.
    for _ in 0..24 {
        for index in 0..GRAPHIC_BAND_COUNT {
            let played: f32 = GRAPHIC_FREQUENCIES_HZ
                .iter()
                .zip(gains)
                .map(|(centre, gain)| {
                    BiquadCoeffs::new(FilterKind::Peaking, RATE, *centre, gain, GRAPHIC_Q)
                        .response_db(GRAPHIC_FREQUENCIES_HZ[index], RATE)
                })
                .sum();
            gains[index] = (gains[index] + wanted_db[index] - played).clamp(-limit_db, limit_db);
        }
    }
    gains
}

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
