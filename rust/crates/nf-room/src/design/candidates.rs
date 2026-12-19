use super::{DesignError, FilterCaps};
use nf_eq::{BiquadCoeffs, FilterKind};

pub(crate) struct Candidate {
    pub(crate) frequency_hz: f64,
    pub(crate) frequency_index: usize,
    pub(crate) q: f64,
    pub(crate) response: Vec<f64>,
}

pub(crate) fn build_candidates(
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

pub(crate) fn optimal_gain(residual: &[f64], unit: &[f64]) -> f64 {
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

pub(crate) fn squared_error(values: &[f64]) -> f64 {
    values.iter().map(|value| value * value).sum()
}

pub(crate) fn enforce_caps(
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

pub(crate) fn refine_gains(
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
pub(crate) fn narrow_null_mask(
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
