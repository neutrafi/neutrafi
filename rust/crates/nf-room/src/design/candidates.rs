use super::{DesignError, FilterCaps};
use nf_eq::{BiquadCoeffs, FilterKind};

pub(crate) struct Candidate {
    pub(crate) frequency_hz: f64,
    pub(crate) frequency_index: usize,
    pub(crate) q: f64,
    /// Response at 1 dB of gain.
    pub(crate) response: Vec<f64>,
    /// Sum of the squared response over the designed frequencies.
    pub(crate) energy: f64,
}

/// sin(w/2)^2 at each frequency, where w is its angle for each sample.
fn half_sines_squared(frequencies: &[f64], sample_rate: u32) -> Vec<f64> {
    frequencies
        .iter()
        .map(|hz| {
            (std::f64::consts::PI * hz / f64::from(sample_rate))
                .sin()
                .powi(2)
        })
        .collect()
}

/// The dB response of one peaking band, in terms of `half_sines_squared`. The
/// designer needs about a million of these values. This way each one takes less
/// than half the time of `BiquadCoeffs::response_db`.
fn band_response(
    centre_hz: f64,
    gain_db: f64,
    q: f64,
    sample_rate: u32,
    squares: &[f64],
) -> Vec<f64> {
    let coefficients = BiquadCoeffs::new(
        FilterKind::Peaking,
        sample_rate as f32,
        centre_hz as f32,
        gain_db as f32,
        q as f32,
    );
    // |a + b/z + c/z^2|^2 is a parabola in sin(w/2)^2.
    let power = |a: f64, b: f64, c: f64| {
        let (flat, slope) = ((a + b + c).powi(2), -4.0 * (a * b + 4.0 * a * c + b * c));
        move |square: f64| flat + square * (slope + square * 16.0 * a * c)
    };
    let above = power(coefficients.b0, coefficients.b1, coefficients.b2);
    let below = power(1.0, coefficients.a1, coefficients.a2);
    squares
        .iter()
        .map(|square| 10.0 * (above(*square) / below(*square)).log10())
        .collect()
}

/// Bands centred on the first `designed` frequencies, evaluated at all of them.
pub(crate) fn build_candidates(
    frequencies: &[f64],
    designed: usize,
    sample_rate: u32,
    max_q: f64,
) -> Result<Vec<Candidate>, DesignError> {
    let ratio = 2.0_f64.powf(1.0 / 12.0);
    let low = frequencies[0].max(20.0);
    let high = frequencies[designed - 1];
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
    let squares = half_sines_squared(frequencies, sample_rate);
    let mut candidates = Vec::with_capacity(centers.len() * qs.len());
    for center in centers {
        let frequency_index = frequencies
            .iter()
            .position(|hz| *hz >= center)
            .unwrap_or(designed - 1);
        for q in &qs {
            let response = band_response(center, 1.0, *q, sample_rate, &squares);
            candidates.push(Candidate {
                frequency_hz: center,
                frequency_index,
                q: *q,
                energy: dot(&response[..designed], &response[..designed]),
                response,
            });
        }
    }
    Ok(candidates)
}

/// Sum of the products, over the length of the shorter one.
pub(crate) fn dot(left: &[f64], right: &[f64]) -> f64 {
    left.iter().zip(right).map(|(a, b)| a * b).sum()
}

/// A chosen band and the response it has at its gain. The skirts of a band do
/// not grow exactly with its gain, so a scaled 1 dB response is not enough to
/// keep a limit.
pub(crate) struct PlacedBand<'a> {
    pub(crate) candidate: &'a Candidate,
    pub(crate) gain_db: f64,
    pub(crate) response: Vec<f64>,
}

impl<'a> PlacedBand<'a> {
    pub(crate) fn new(
        candidate: &'a Candidate,
        gain_db: f64,
        sample_rate: u32,
        frequencies: &[f64],
    ) -> Self {
        Self {
            candidate,
            gain_db,
            response: band_response(
                candidate.frequency_hz,
                gain_db,
                candidate.q,
                sample_rate,
                &half_sines_squared(frequencies, sample_rate),
            ),
        }
    }

    /// The response for each dB of gain, near this gain.
    pub(crate) fn unit(&self) -> Vec<f64> {
        self.response.iter().map(|db| db / self.gain_db).collect()
    }

    /// Add this band to `predicted`, or take it out with a `sign` of -1.
    pub(crate) fn add_to(&self, predicted: &mut [f64], sign: f64) {
        for (slot, db) in predicted.iter_mut().zip(&self.response) {
            *slot += sign * db;
        }
    }
}

pub(crate) fn enforce_caps(
    predicted: &[f64],
    unit: &[f64],
    proposed: f64,
    caps: FilterCaps,
    max_boost_db: &[f64],
) -> f64 {
    // Solve -cut <= predicted + g*unit <= boost at every point. Each point
    // gives a lower and an upper bound on g; intersect them.
    let mut low = -caps.max_cut_db;
    let mut high = caps.max_boost_db;
    for (index, unit) in unit.iter().enumerate() {
        if unit.abs() <= 1e-12 {
            continue;
        }
        let boost_bound = (max_boost_db[index] - predicted[index]) / unit;
        let cut_bound = (-caps.max_cut_db - predicted[index]) / unit;
        if *unit > 0.0 {
            low = low.max(cut_bound);
            high = high.min(boost_bound);
        } else {
            high = high.min(cut_bound);
            low = low.max(boost_bound);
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

/// `goal` less `predicted` at the designed frequencies.
pub(crate) fn residual(goal: &[f64], predicted: &[f64]) -> Vec<f64> {
    goal.iter().zip(predicted).map(|(a, b)| a - b).collect()
}

pub(crate) fn refine_gains(
    selected: &mut [PlacedBand],
    goal: &[f64],
    predicted: &mut [f64],
    caps: FilterCaps,
    max_boost_db: &[f64],
    sample_rate: u32,
    frequencies: &[f64],
) {
    for _ in 0..3 {
        for band in selected.iter_mut() {
            band.add_to(predicted, -1.0);
            let wanted =
                dot(&residual(goal, predicted), &band.candidate.response) / band.candidate.energy;
            let gain = enforce_caps(predicted, &band.unit(), wanted, caps, max_boost_db);
            // Without a better gain the band stays: others may rely on its cut
            // to keep their boost inside the limits.
            if gain != 0.0 {
                *band = PlacedBand::new(band.candidate, gain, sample_rate, frequencies);
            }
            band.add_to(predicted, 1.0);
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
