//! R1-preview minimum-phase peaking-IIR designer.
//!
//! The designer fits up to 16 peaking biquads from [`nf_eq`] to the difference
//! between an already-smoothed measured response and a target curve. It is a
//! greedy matching pursuit followed by a few coordinate-descent passes; there is
//! no proprietary solver and no FIR/all-pass stage.
//!
//! Hard constraints:
//!
//! * only peaking bands, so the result is causal and stable;
//! * per-band gain in `[-max_cut, +max_boost]` (default −12…+6 dB);
//! * the **summed** predicted correction never exceeds the boost/cut caps;
//! * a narrow, deep null in the measurement is never boosted. The null detector
//!   runs on the measured curve and protects the affected frequencies from
//!   positive correction.
//!
//! The designer is deliberately fed a smoothed response: fitting a raw
//! 1/48-octave room curve would chase reflection combing. `design_filter` does
//! not smooth for you, because measurement and target must be smoothed
//! consistently and that choice belongs to the caller.

use crate::analysis::{fractional_octave_smoothing, AnalysisError};
use nf_eq::{BiquadCoeffs, FilterKind};

/// Default maximum number of bands.
pub const DEFAULT_MAX_BANDS: usize = 16;
/// Default boost cap in dB.
pub const DEFAULT_MAX_BOOST_DB: f64 = 6.0;
/// Default cut cap in dB (positive magnitude).
pub const DEFAULT_MAX_CUT_DB: f64 = 12.0;
/// Default deepest narrow null that must not be boosted.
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
    fn validate(&self) -> Result<(), DesignError> {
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

/// Fit peaking IIR bands to `target - measured` under the request's caps.
pub fn design_filter(request: &DesignRequest<'_>) -> Result<FilterDesign, DesignError> {
    let caps = request.caps;
    caps.validate()?;
    if !(8_000..=384_000).contains(&request.sample_rate) {
        return Err(DesignError::InvalidSampleRate(request.sample_rate));
    }
    let len = request.frequencies_hz.len();
    if len != request.measured_db.len() || len != request.target_db.len() {
        return Err(DesignError::MismatchedLengths {
            frequencies: len,
            measured: request.measured_db.len(),
            target: request.target_db.len(),
        });
    }
    if len < 8 {
        return Err(DesignError::TooFewPoints(len));
    }
    if request.frequencies_hz.windows(2).any(|pair| {
        !pair[0].is_finite() || !pair[1].is_finite() || pair[0] <= 0.0 || pair[1] <= pair[0]
    }) {
        return Err(DesignError::NonIncreasingFrequencies);
    }
    if request.measured_db.iter().any(|value| !value.is_finite())
        || request.target_db.iter().any(|value| !value.is_finite())
    {
        return Err(DesignError::NonFiniteResponse);
    }
    let nyquist = f64::from(request.sample_rate) * 0.5;
    let usable: Vec<usize> = (0..len)
        .filter(|index| {
            let hz = request.frequencies_hz[*index];
            hz >= caps.min_frequency_hz && hz <= caps.max_frequency_hz.min(nyquist * 0.95)
        })
        .collect();
    if usable.len() < 8 {
        return Err(DesignError::TooFewPoints(usable.len()));
    }
    let frequencies: Vec<f64> = usable
        .iter()
        .map(|index| request.frequencies_hz[*index])
        .collect();
    let measured: Vec<f64> = usable
        .iter()
        .map(|index| request.measured_db[*index])
        .collect();
    let target: Vec<f64> = usable
        .iter()
        .map(|index| request.target_db[*index])
        .collect();

    let null_mask = narrow_null_mask(
        &frequencies,
        &measured,
        caps.null_depth_db,
        caps.null_width_octaves,
    );

    // Total correction we are allowed to aim for. Clamping the goal first keeps
    // a single huge modal peak from dominating the fit.
    let goal: Vec<f64> = measured
        .iter()
        .zip(target.iter())
        .enumerate()
        .map(|(index, (measured, target))| {
            let mut value = (target - measured).clamp(-caps.max_cut_db, caps.max_boost_db);
            if null_mask[index] && value > 0.0 {
                value = 0.0;
            }
            value
        })
        .collect();

    let candidates = build_candidates(&frequencies, request.sample_rate, caps.max_q)?;
    if candidates.is_empty() {
        return Err(DesignError::TooFewPoints(frequencies.len()));
    }

    let mut selected: Vec<(usize, f64)> = Vec::new();
    let mut predicted = vec![0.0; frequencies.len()];
    let max_iterations = caps.max_bands.min(DEFAULT_MAX_BANDS);
    for _ in 0..max_iterations {
        let residual: Vec<f64> = goal
            .iter()
            .zip(predicted.iter())
            .map(|(goal, predicted)| goal - predicted)
            .collect();
        let mut best: Option<(usize, f64, f64)> = None; // candidate, gain, improvement
        for (candidate_index, candidate) in candidates.iter().enumerate() {
            if null_mask[candidate.frequency_index] {
                continue;
            }
            let gain = optimal_gain(&residual, &candidate.response);
            if gain.abs() < 0.05 {
                continue;
            }
            let gain = enforce_caps(&predicted, &candidate.response, gain, caps, &null_mask);
            if gain.abs() < 0.05 {
                continue;
            }
            let improvement = squared_error(&residual)
                - squared_error(
                    &residual
                        .iter()
                        .zip(candidate.response.iter())
                        .map(|(residual, response)| residual - gain * response)
                        .collect::<Vec<_>>(),
                );
            if improvement > 1e-6
                && best
                    .as_ref()
                    .is_none_or(|(_, _, best_improvement)| improvement > *best_improvement)
            {
                best = Some((candidate_index, gain, improvement));
            }
        }
        let Some((candidate_index, gain, _)) = best else {
            break;
        };
        let response = &candidates[candidate_index].response;
        for (slot, unit) in predicted.iter_mut().zip(response.iter()) {
            *slot += gain * unit;
        }
        selected.push((candidate_index, gain));
    }

    refine_gains(
        &mut selected,
        &candidates,
        &goal,
        &mut predicted,
        caps,
        &null_mask,
    );
    selected.retain(|(_, gain)| gain.abs() >= 0.05);

    let bands: Vec<RoomBand> = selected
        .iter()
        .map(|(candidate_index, gain)| {
            let candidate = &candidates[*candidate_index];
            RoomBand {
                frequency_hz: candidate.frequency_hz,
                gain_db: *gain,
                q: candidate.q,
            }
        })
        .collect();

    let correction_db = predicted.clone();
    let predicted_db: Vec<f64> = measured
        .iter()
        .zip(correction_db.iter())
        .map(|(measured, correction)| measured + correction)
        .collect();
    let deviation = deviation_metrics(&frequencies, &predicted_db, &target)?;
    let preamp_db = -correction_db
        .iter()
        .copied()
        .fold(0.0_f64, f64::max)
        .max(0.0);

    Ok(FilterDesign {
        bands,
        preamp_db,
        predicted_db,
        correction_db,
        deviation,
    })
}

/// Evaluate the summed peaking response of `bands` at `frequencies_hz`.
pub fn predicted_correction_db(
    bands: &[RoomBand],
    sample_rate: u32,
    frequencies_hz: &[f64],
) -> Result<Vec<f64>, DesignError> {
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(DesignError::InvalidSampleRate(sample_rate));
    }
    if frequencies_hz
        .iter()
        .any(|hz| !hz.is_finite() || *hz <= 0.0)
    {
        return Err(DesignError::NonIncreasingFrequencies);
    }
    let mut response = vec![0.0; frequencies_hz.len()];
    for band in bands {
        if !band.frequency_hz.is_finite()
            || band.frequency_hz <= 0.0
            || !band.gain_db.is_finite()
            || !band.q.is_finite()
            || band.q <= 0.0
        {
            return Err(DesignError::InvalidBand);
        }
        let coefficients = BiquadCoeffs::new(
            FilterKind::Peaking,
            sample_rate as f32,
            band.frequency_hz as f32,
            band.gain_db as f32,
            band.q as f32,
        );
        for (slot, hz) in response.iter_mut().zip(frequencies_hz.iter()) {
            *slot += f64::from(coefficients.response_db(*hz as f32, sample_rate as f32));
        }
    }
    Ok(response)
}

/// Whether both poles of a designed peaking band lie strictly inside the unit
/// circle.
///
/// The denominator is `1 + a1 z^-1 + a2 z^-2`, so the poles solve
/// `z^2 + a1 z + a2 = 0`.
pub fn band_poles_inside_unit_circle(band: &RoomBand, sample_rate: u32) -> bool {
    if !(8_000..=384_000).contains(&sample_rate)
        || !band.frequency_hz.is_finite()
        || !band.q.is_finite()
        || !band.gain_db.is_finite()
        || band.q <= 0.0
    {
        return false;
    }
    let coefficients = BiquadCoeffs::new(
        FilterKind::Peaking,
        sample_rate as f32,
        band.frequency_hz as f32,
        band.gain_db as f32,
        band.q as f32,
    );
    let a1 = f64::from(coefficients.a1);
    let a2 = f64::from(coefficients.a2);
    let discriminant = a1 * a1 - 4.0 * a2;
    if discriminant >= 0.0 {
        let root = discriminant.sqrt();
        let first = (-a1 + root) / 2.0;
        let second = (-a1 - root) / 2.0;
        first.abs() < 1.0 && second.abs() < 1.0
    } else {
        // Complex-conjugate poles: |z|^2 = a2.
        a2 > 0.0 && a2 < 1.0
    }
}

/// Compute 1/3-octave RMS deviation metrics for an arbitrary response.
pub fn deviation_metrics(
    frequencies_hz: &[f64],
    response_db: &[f64],
    target_db: &[f64],
) -> Result<DeviationMetrics, DesignError> {
    if frequencies_hz.len() != response_db.len() || frequencies_hz.len() != target_db.len() {
        return Err(DesignError::MismatchedLengths {
            frequencies: frequencies_hz.len(),
            measured: response_db.len(),
            target: target_db.len(),
        });
    }
    if frequencies_hz.len() < 2 {
        return Err(DesignError::TooFewPoints(frequencies_hz.len()));
    }
    let smoothed_response = fractional_octave_smoothing(frequencies_hz, response_db, 3.0)?;
    let smoothed_target = fractional_octave_smoothing(frequencies_hz, target_db, 3.0)?;
    let difference: Vec<f64> = smoothed_response
        .iter()
        .zip(smoothed_target.iter())
        .map(|(response, target)| response - target)
        .collect();
    let rms_20_200 = rms_in_band(frequencies_hz, &difference, 20.0, 200.0);
    let rms_200_10k = rms_in_band(frequencies_hz, &difference, 200.0, 10_000.0);
    let rms_100_300 = rms_in_band(frequencies_hz, &difference, 100.0, 300.0);
    let max_abs_db = difference
        .iter()
        .map(|value| value.abs())
        .fold(0.0_f64, f64::max);
    Ok(DeviationMetrics {
        rms_20_200_db: rms_20_200,
        rms_200_10k_db: rms_200_10k,
        rms_100_300_db: rms_100_300,
        max_abs_db,
    })
}

fn rms_in_band(frequencies_hz: &[f64], values: &[f64], low_hz: f64, high_hz: f64) -> f64 {
    let mut sum = 0.0;
    let mut count = 0_usize;
    for (hz, value) in frequencies_hz.iter().zip(values.iter()) {
        if *hz >= low_hz && *hz <= high_hz && value.is_finite() {
            sum += value * value;
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        (sum / count as f64).sqrt()
    }
}

struct Candidate {
    frequency_hz: f64,
    frequency_index: usize,
    q: f64,
    response: Vec<f64>,
}

fn build_candidates(
    frequencies: &[f64],
    sample_rate: u32,
    max_q: f64,
) -> Result<Vec<Candidate>, DesignError> {
    let ratio = 2.0_f64.powf(1.0 / 12.0);
    let low = frequencies[0].max(20.0);
    let high = *frequencies.last().unwrap_or(&low);
    let mut centers = Vec::new();
    let mut center = low;
    while center < high {
        centers.push(center);
        center *= ratio;
    }
    if centers.is_empty() {
        return Err(DesignError::TooFewPoints(0));
    }
    let qs = [0.5_f64, 1.0, 2.0, 4.0, 8.0, 16.0]
        .into_iter()
        .map(|q| q.min(max_q))
        .collect::<Vec<_>>();
    let mut candidates = Vec::with_capacity(centers.len() * qs.len());
    for center in centers {
        let frequency_index = frequencies
            .iter()
            .position(|hz| *hz >= center)
            .unwrap_or(frequencies.len() - 1);
        for q in &qs {
            let coefficients = BiquadCoeffs::new(
                FilterKind::Peaking,
                sample_rate as f32,
                center as f32,
                1.0,
                *q as f32,
            );
            let response = frequencies
                .iter()
                .map(|hz| f64::from(coefficients.response_db(*hz as f32, sample_rate as f32)))
                .collect();
            candidates.push(Candidate {
                frequency_hz: center,
                frequency_index,
                q: *q,
                response,
            });
        }
    }
    Ok(candidates)
}

fn optimal_gain(residual: &[f64], unit: &[f64]) -> f64 {
    let mut numerator = 0.0;
    let mut denominator = 0.0;
    for (residual, unit) in residual.iter().zip(unit.iter()) {
        numerator += residual * unit;
        denominator += unit * unit;
    }
    if denominator <= 1e-12 {
        0.0
    } else {
        numerator / denominator
    }
}

fn squared_error(values: &[f64]) -> f64 {
    values.iter().map(|value| value * value).sum()
}

fn enforce_caps(
    predicted: &[f64],
    unit: &[f64],
    proposed: f64,
    caps: FilterCaps,
    null_mask: &[bool],
) -> f64 {
    // Solve -cut <= predicted + g*unit <= boost at every point, plus the
    // narrower "never boost a protected null" constraint. Each point gives a
    // lower and an upper bound on g; intersect them.
    let mut low = -caps.max_cut_db;
    let mut high = caps.max_boost_db;
    for (index, unit) in unit.iter().enumerate() {
        if unit.abs() <= 1e-12 {
            continue;
        }
        let boost_bound = (caps.max_boost_db - predicted[index]) / unit;
        let cut_bound = (-caps.max_cut_db - predicted[index]) / unit;
        if *unit > 0.0 {
            low = low.max(cut_bound);
            high = high.min(boost_bound);
            if null_mask[index] {
                high = high.min(-predicted[index] / unit);
            }
        } else {
            high = high.min(cut_bound);
            low = low.max(boost_bound);
            if null_mask[index] {
                low = low.max(-predicted[index] / unit);
            }
        }
    }
    if low > high + 1e-9 {
        return 0.0;
    }
    let clamped = proposed.max(low).min(high);
    // Never flip a proposed boost into a cut (or vice versa) just because the
    // caps are already exhausted; skipping the band is safer.
    if (proposed > 0.0 && clamped <= 0.0) || (proposed < 0.0 && clamped >= 0.0) {
        return 0.0;
    }
    clamped
}

fn refine_gains(
    selected: &mut [(usize, f64)],
    candidates: &[Candidate],
    goal: &[f64],
    predicted: &mut [f64],
    caps: FilterCaps,
    null_mask: &[bool],
) {
    for _ in 0..3 {
        for (candidate_index, gain) in selected.iter_mut() {
            let candidate = &candidates[*candidate_index];
            if gain.abs() < 1e-9 {
                continue;
            }
            for (slot, unit) in predicted.iter_mut().zip(candidate.response.iter()) {
                *slot -= *gain * unit;
            }
            let residual: Vec<f64> = goal
                .iter()
                .zip(predicted.iter())
                .map(|(goal, predicted)| goal - predicted)
                .collect();
            let proposed = optimal_gain(&residual, &candidate.response);
            let new_gain = enforce_caps(predicted, &candidate.response, proposed, caps, null_mask);
            *gain = new_gain;
            for (slot, unit) in predicted.iter_mut().zip(candidate.response.iter()) {
                *slot += new_gain * unit;
            }
        }
    }
}

/// Mark frequencies inside narrow, deep dips in the measured response.
///
/// A dip is a local minimum whose prominence over the wider neighbourhood is at
/// least `depth_db` and whose half-prominence width is at most `width_octaves`.
/// These are the cancellation nulls that must not be boosted: EQ cannot fill
/// them without wasting headroom and adding ringing.
fn narrow_null_mask(
    frequencies_hz: &[f64],
    measured_db: &[f64],
    depth_db: f64,
    width_octaves: f64,
) -> Vec<bool> {
    let mut mask = vec![false; frequencies_hz.len()];
    if frequencies_hz.len() < 3 || depth_db <= 0.0 {
        return mask;
    }
    let half_width = width_octaves / 2.0;
    for index in 1..frequencies_hz.len() - 1 {
        let value = measured_db[index];
        if !(value < measured_db[index - 1] && value < measured_db[index + 1]) {
            continue;
        }
        let low_hz = frequencies_hz[index] / 2.0_f64.powf(half_width);
        let high_hz = frequencies_hz[index] * 2.0_f64.powf(half_width);
        let mut left_max = value;
        let mut right_max = value;
        let mut left_edge = index;
        let mut right_edge = index;
        for j in (0..index).rev() {
            if frequencies_hz[j] < low_hz {
                break;
            }
            left_max = left_max.max(measured_db[j]);
            left_edge = j;
        }
        for j in index + 1..frequencies_hz.len() {
            if frequencies_hz[j] > high_hz {
                break;
            }
            right_max = right_max.max(measured_db[j]);
            right_edge = j;
        }
        let prominence = left_max.min(right_max) - value;
        if prominence < depth_db {
            continue;
        }
        let half_level = value + prominence / 2.0;
        while left_edge < index && measured_db[left_edge] < half_level {
            left_edge += 1;
        }
        while right_edge > index && measured_db[right_edge] < half_level {
            right_edge -= 1;
        }
        let octaves = (frequencies_hz[right_edge] / frequencies_hz[left_edge]).log2();
        if octaves <= width_octaves {
            for slot in &mut mask[left_edge..=right_edge] {
                *slot = true;
            }
        }
    }
    mask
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{fractional_octave_smoothing, log_frequencies, magnitude_spectrum};
    use crate::image_source::{ShoeboxDimensions, ShoeboxRoom, Vec3};
    use nf_target::{response_db, TargetParams};
    use proptest::prelude::*;

    fn synthetic_room_response(fs: u32) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
        let room = ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(5.0, 4.0, 3.0),
            0.4,
            Vec3::new(1.5, 1.2, 1.1),
            Vec3::new(3.2, 2.4, 1.4),
            fs,
        )
        .unwrap();
        let ir = room.simulate().unwrap();
        let spectrum = magnitude_spectrum(&ir, fs).unwrap();
        let curve = spectrum
            .normalized_log_curve(20.0, 20_000.0, 480, 1_000.0)
            .unwrap();
        let freqs: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
        let raw: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();
        let measured = fractional_octave_smoothing(&freqs, &raw, 3.0).unwrap();
        let target_params = TargetParams {
            bass_db: 3.0,
            tilt_db_at_20k: -3.0,
            treble_db: 0.0,
        };
        let target: Vec<f64> = freqs
            .iter()
            .map(|hz| response_db(&target_params, *hz))
            .collect();
        (freqs, measured, target)
    }

    #[test]
    fn design_reduces_one_third_octave_deviation_by_thirty_percent() {
        let (freqs, measured, target) = synthetic_room_response(48_000);
        let before = deviation_metrics(&freqs, &measured, &target).unwrap();
        let request = DesignRequest::new(&freqs, &measured, &target, 48_000);
        let design = design_filter(&request).unwrap();
        let after = design.deviation;
        assert!(
            after.rms_100_300_db <= before.rms_100_300_db * 0.70,
            "before {:?} after {:?}",
            before.rms_100_300_db,
            after.rms_100_300_db
        );
        assert!(!design.bands.is_empty());
        assert!(design.bands.len() <= 16);
        for band in &design.bands {
            assert!(band.gain_db >= -12.0 - 1e-6 && band.gain_db <= 6.0 + 1e-6);
            assert!(band.q > 0.0 && band.q <= 18.0);
            assert!(band_poles_inside_unit_circle(band, 48_000));
        }
        let max = design
            .correction_db
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let min = design
            .correction_db
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        assert!(max <= 6.0 + 1e-6, "max correction {max}");
        assert!(min >= -12.0 - 1e-6, "min correction {min}");
        assert!(design.preamp_db <= 0.0);
    }

    #[test]
    fn narrow_null_is_not_boosted() {
        let freqs = log_frequencies(20.0, 4_000.0, 400);
        let mut measured = vec![0.0; freqs.len()];
        let null = freqs
            .iter()
            .position(|hz| (*hz - 150.0).abs() < 2.0)
            .unwrap();
        measured[null] = -30.0;
        let target = vec![0.0; freqs.len()];
        let design =
            design_filter(&DesignRequest::new(&freqs, &measured, &target, 48_000)).unwrap();
        let index = design
            .correction_db
            .iter()
            .enumerate()
            .min_by(|a, b| {
                (freqs[a.0] - 150.0)
                    .abs()
                    .partial_cmp(&(freqs[b.0] - 150.0).abs())
                    .unwrap()
            })
            .map(|(index, _)| index)
            .unwrap();
        assert!(
            design.correction_db[index] <= 1e-6,
            "null got {} dB of boost",
            design.correction_db[index]
        );
    }

    #[test]
    fn caps_limit_large_cuts_and_boosts() {
        let freqs = log_frequencies(20.0, 20_000.0, 400);
        let mut measured = vec![0.0; freqs.len()];
        let peak = freqs
            .iter()
            .position(|hz| (*hz - 100.0).abs() < 1.0)
            .unwrap();
        measured[peak] = 25.0;
        let target = vec![0.0; freqs.len()];
        let design =
            design_filter(&DesignRequest::new(&freqs, &measured, &target, 48_000)).unwrap();
        assert!(design
            .correction_db
            .iter()
            .all(|value| *value >= -12.0 - 1e-6 && *value <= 6.0 + 1e-6));
        assert!(design.bands.iter().all(|band| band.gain_db >= -12.0 - 1e-6));
    }

    #[test]
    fn predicted_curve_matches_band_sum() {
        let freqs = log_frequencies(20.0, 20_000.0, 120);
        let bands = [
            RoomBand {
                frequency_hz: 100.0,
                gain_db: -4.0,
                q: 4.0,
            },
            RoomBand {
                frequency_hz: 1_000.0,
                gain_db: 2.0,
                q: 1.0,
            },
        ];
        let direct = predicted_correction_db(&bands, 48_000, &freqs).unwrap();
        let manual: Vec<f64> = bands
            .iter()
            .flat_map(|band| {
                let coeffs = BiquadCoeffs::new(
                    FilterKind::Peaking,
                    48_000.0,
                    band.frequency_hz as f32,
                    band.gain_db as f32,
                    band.q as f32,
                );
                freqs
                    .iter()
                    .map(move |hz| f64::from(coeffs.response_db(*hz as f32, 48_000.0)))
            })
            .collect();
        let manual: Vec<f64> = freqs
            .iter()
            .enumerate()
            .map(|(index, _)| manual[index] + manual[index + freqs.len()])
            .collect();
        for (a, b) in direct.iter().zip(manual.iter()) {
            assert!((a - b).abs() < 1e-9);
        }
    }

    #[test]
    fn invalid_requests_return_errors() {
        let freqs = log_frequencies(20.0, 20_000.0, 100);
        let values = vec![0.0; 100];
        let request = DesignRequest::new(&freqs, &values[..99], &values, 48_000);
        assert!(design_filter(&request).is_err());
        let request = DesignRequest::new(&freqs, &values, &values, 0);
        assert!(design_filter(&request).is_err());
        let empty: [f64; 0] = [];
        let request = DesignRequest::new(&empty, &empty, &empty, 48_000);
        assert!(design_filter(&request).is_err());
        let mut bad_freqs = freqs.clone();
        bad_freqs.swap(0, 1);
        let request = DesignRequest::new(&bad_freqs, &values, &values, 48_000);
        assert!(design_filter(&request).is_err());
        let mut bad_values = values.clone();
        bad_values[0] = f64::NAN;
        let request = DesignRequest::new(&freqs, &bad_values, &values, 48_000);
        assert!(design_filter(&request).is_err());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        #[test]
        fn peaking_bands_are_always_stable(
            frequency in 20.0f64..20_000.0,
            gain in -12.0f64..6.0,
            q in 0.1f64..18.0,
            rate in prop::sample::select(vec![44_100u32, 48_000, 96_000]),
        ) {
            let band = RoomBand { frequency_hz: frequency.min(rate as f64 * 0.45), gain_db: gain, q };
            prop_assert!(band_poles_inside_unit_circle(&band, rate));
        }

        #[test]
        fn design_never_panics_on_random_curves(
            values in prop::collection::vec(-40.0f64..40.0, 48..64),
        ) {
            let freqs = log_frequencies(20.0, 20_000.0, values.len());
            let target: Vec<f64> = vec![0.0; values.len()];
            let request = DesignRequest::new(&freqs, &values, &target, 48_000);
            let _ = design_filter(&request);
        }
    }
}
