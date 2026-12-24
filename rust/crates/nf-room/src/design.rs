//! R1-preview minimum-phase peaking-IIR designer.
//!
//! The designer fits up to 16 peaking biquads from [`nf_eq`] to the difference
//! between an already-smoothed measured response and a target curve. It adds the
//! most useful band and fits the gains of all bands together, again and again. A
//! second design with gains fitted one at a time takes over where that ends up
//! nearer to the target. There is no FIR/all-pass stage.
//!
//! Hard constraints:
//!
//! * only peaking bands, so the result is causal and stable;
//! * per-band gain in `[-max_cut, +max_boost]` (default −12…+6 dB);
//! * the **summed** correction never exceeds the boost/cut caps;
//! * outside the design range, from 5 Hz to half the sample rate, the correction
//!   adds at most [`SKIRT_BOOST_DB`];
//! * a narrow, deep null in the measurement is never filled: the skirts of the
//!   bands beside it add at most [`SKIRT_BOOST_DB`] there. The smoothing hides
//!   most nulls, so the caller finds them on a finer curve of the same
//!   measurement with [`narrow_nulls`].
//!
//! The last three hold at every frequency, not only at those of the request, to
//! within 0.1 dB.
//!
//! The designer is deliberately fed a smoothed response: fitting a raw
//! 1/48-octave room curve would chase reflection combing. `design_filter` does
//! not smooth for you, because measurement and target must be smoothed
//! consistently and that choice belongs to the caller.
use crate::analysis::AnalysisError;

/// Default maximum number of bands.
pub const DEFAULT_MAX_BANDS: usize = 16;
/// Default boost cap in dB.
pub const DEFAULT_MAX_BOOST_DB: f64 = 6.0;
/// Default cut cap in dB (positive magnitude).
pub const DEFAULT_MAX_CUT_DB: f64 = 12.0;
/// The most the summed correction may add where it must not boost, in dB: outside
/// its design range and in a protected null. A band always reaches a little past
/// its centre, so zero would forbid every boost nearby; a quarter of a dB is too
/// little to hear.
pub const SKIRT_BOOST_DB: f64 = 0.25;
/// Default deepest narrow null that must not be filled.
pub const DEFAULT_NULL_DEPTH_DB: f64 = 6.0;
/// Default widest dip still treated as a narrow null, in octaves.
pub const DEFAULT_NULL_WIDTH_OCTAVES: f64 = 1.0 / 6.0;

/// Design constraints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterCaps {
    /// Maximum positive gain in dB.
    pub max_boost_db: f64,
    /// Maximum cut magnitude in dB.
    pub max_cut_db: f64,
    /// Maximum number of peaking bands.
    pub max_bands: usize,
    /// Lowest design frequency in Hz.
    pub min_frequency_hz: f64,
    /// Highest design frequency in Hz.
    pub max_frequency_hz: f64,
    /// Minimum prominence for a dip to count as a null.
    pub null_depth_db: f64,
    /// Maximum width of a protected null, in octaves.
    pub null_width_octaves: f64,
    /// Maximum Q used by the candidate grid.
    pub max_q: f64,
}

impl Default for FilterCaps {
    fn default() -> Self {
        Self {
            max_boost_db: DEFAULT_MAX_BOOST_DB,
            max_cut_db: DEFAULT_MAX_CUT_DB,
            max_bands: DEFAULT_MAX_BANDS,
            min_frequency_hz: 20.0,
            max_frequency_hz: 10_000.0,
            null_depth_db: DEFAULT_NULL_DEPTH_DB,
            null_width_octaves: DEFAULT_NULL_WIDTH_OCTAVES,
            max_q: 18.0,
        }
    }
}

impl FilterCaps {
    pub(crate) fn validate(&self) -> Result<(), DesignError> {
        if !self.max_boost_db.is_finite() || !(0.0..=24.0).contains(&self.max_boost_db) {
            return Err(DesignError::InvalidCaps);
        }
        if !self.max_cut_db.is_finite() || !(0.0..=24.0).contains(&self.max_cut_db) {
            return Err(DesignError::InvalidCaps);
        }
        if self.max_bands == 0 || self.max_bands > DEFAULT_MAX_BANDS {
            return Err(DesignError::InvalidCaps);
        }
        if !self.min_frequency_hz.is_finite()
            || !self.max_frequency_hz.is_finite()
            || self.min_frequency_hz <= 0.0
            || self.max_frequency_hz <= self.min_frequency_hz
        {
            return Err(DesignError::InvalidCaps);
        }
        if !self.null_depth_db.is_finite()
            || self.null_depth_db < 0.0
            || !self.null_width_octaves.is_finite()
            || self.null_width_octaves <= 0.0
        {
            return Err(DesignError::InvalidCaps);
        }
        if !self.max_q.is_finite() || !(0.1..=18.0).contains(&self.max_q) {
            return Err(DesignError::InvalidCaps);
        }
        Ok(())
    }
}

/// One designed peaking band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomBand {
    /// Centre frequency in Hz.
    pub frequency_hz: f64,
    /// Gain in dB.
    pub gain_db: f64,
    /// Q.
    pub q: f64,
}

/// Input to [`design_filter`].
#[derive(Clone, Copy, Debug)]
pub struct DesignRequest<'a> {
    /// Frequency grid (strictly increasing, Hz).
    pub frequencies_hz: &'a [f64],
    /// Smoothed measured magnitude in dB.
    pub measured_db: &'a [f64],
    /// Target magnitude in dB on the same grid.
    pub target_db: &'a [f64],
    /// Sample rate the IIR filter will run at.
    pub sample_rate: u32,
    /// Design constraints.
    pub caps: FilterCaps,
    /// The nulls of the measurement, as ranges in Hz. `None` when there is no
    /// finer curve to find them on: then [`smeared_nulls`] looks for them in
    /// `measured_db`.
    pub nulls: Option<&'a [(f64, f64)]>,
}

impl<'a> DesignRequest<'a> {
    /// Build a request with the default caps.
    pub fn new(
        frequencies_hz: &'a [f64],
        measured_db: &'a [f64],
        target_db: &'a [f64],
        sample_rate: u32,
    ) -> Self {
        Self {
            frequencies_hz,
            measured_db,
            target_db,
            sample_rate,
            caps: FilterCaps::default(),
            nulls: None,
        }
    }
}

/// RMS deviation metrics after 1/3-octave smoothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeviationMetrics {
    /// 1/3-octave RMS deviation from target, 20–200 Hz.
    pub rms_20_200_db: f64,
    /// 1/3-octave RMS deviation from target, 200 Hz–10 kHz.
    pub rms_200_10k_db: f64,
    /// 1/3-octave RMS deviation from target, 100–300 Hz.
    pub rms_100_300_db: f64,
    /// Largest smoothed absolute deviation over the design range.
    pub max_abs_db: f64,
}

/// Result of the designer.
#[derive(Clone, Debug)]
pub struct FilterDesign {
    /// Designed peaking bands.
    pub bands: Vec<RoomBand>,
    /// Suggested headroom cut (negative of the largest positive correction).
    pub preamp_db: f64,
    /// Predicted corrected response (`measured + correction`, no preamp) at the
    /// request frequencies.
    pub predicted_db: Vec<f64>,
    /// Predicted total correction in dB at the request frequencies.
    pub correction_db: Vec<f64>,
    /// Post-design deviation metrics.
    pub deviation: DeviationMetrics,
}

/// Errors from filter design.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum DesignError {
    #[error("invalid design caps")]
    InvalidCaps,
    #[error("sample rate must be between 8000 and 384000 Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("expected {frequencies} frequencies, {measured} measured and {target} target values")]
    MismatchedLengths {
        frequencies: usize,
        measured: usize,
        target: usize,
    },
    #[error("need at least 8 usable design points (got {0})")]
    TooFewPoints(usize),
    #[error("frequencies must be strictly increasing and positive")]
    NonIncreasingFrequencies,
    #[error("response contains a non-finite value")]
    NonFiniteResponse,
    #[error("band is invalid")]
    InvalidBand,
    #[error("{0}")]
    Analysis(#[from] AnalysisError),
}

mod candidates;
mod filter;
mod metrics;
mod nulls;
#[cfg(test)]
mod tests;
mod together;
use candidates::{
    build_candidates, dot, enforce_caps, refine_gains, residual, Candidate, PlacedBand,
};
use together::fit_together;

pub use filter::design_filter;
pub use metrics::{band_poles_inside_unit_circle, deviation_metrics, predicted_correction_db};
pub use nulls::{narrow_nulls, smeared_nulls};
