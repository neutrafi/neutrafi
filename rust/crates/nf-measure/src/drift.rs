//! Clock-drift estimation from a loopback timing reference.
//!
//! When the ADC and DAC run on independent crystals, the captured loopback of
//! a repeated sweep arrives progressively earlier or later relative to the
//! output timeline. Comparing the measured arrival of the first and last
//! repeats gives `ppm = drift_samples / span_samples * 1e6`. This module is
//! pure arithmetic so it can be tested with synthetic peaks and never runs on
//! the realtime thread.

/// Estimated clock drift between output and input devices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriftEstimate {
    /// Signed drift in parts per million. Positive means captured repeats
    /// arrive later than the output timeline, i.e. the input clock is faster
    /// than the output clock and takes more samples in the same time.
    pub ppm: f64,
    /// Drift accumulated over the measured span, in samples.
    pub samples: f64,
    /// Time between the first and last reference, in seconds.
    pub span_seconds: f64,
}

/// Estimate drift from the measured arrival index of the first and last
/// loopback references and their expected output-timeline positions.
///
/// Both indices are in samples. Returns `None` when the span is too short or
/// any value is non-finite.
pub fn estimate_drift(
    first_measured: f64,
    first_expected: f64,
    last_measured: f64,
    last_expected: f64,
    sample_rate: u32,
) -> Option<DriftEstimate> {
    if sample_rate == 0 {
        return None;
    }
    if ![first_measured, first_expected, last_measured, last_expected]
        .iter()
        .all(|value| value.is_finite())
    {
        return None;
    }
    let span = last_expected - first_expected;
    if span < f64::from(sample_rate) * 0.1 {
        return None;
    }
    let drift = (last_measured - last_expected) - (first_measured - first_expected);
    let ppm = drift / span * 1_000_000.0;
    Some(DriftEstimate {
        ppm,
        samples: drift,
        span_seconds: span / f64::from(sample_rate),
    })
}

/// Find the largest absolute sample in `samples` (a closed-open index range)
/// and refine it by parabolic interpolation.
pub fn find_peak(samples: &[f64], start: usize, end: usize) -> Option<(usize, f64, f64)> {
    let end = end.min(samples.len());
    if start >= end {
        return None;
    }
    let mut index = start;
    let mut peak = samples[start].abs();
    for (offset, sample) in samples[start..end].iter().enumerate() {
        let value = sample.abs();
        if value > peak {
            peak = value;
            index = start + offset;
        }
    }
    if !peak.is_finite() || peak <= 0.0 {
        return None;
    }
    let refined = refine_peak(samples, index);
    Some((index, refined, peak))
}

/// Sub-sample peak position by parabolic interpolation of the magnitude. Falls
/// back to the integer index at the edges or for a flat peak.
fn refine_peak(samples: &[f64], index: usize) -> f64 {
    if index == 0 || index + 1 >= samples.len() {
        return index as f64;
    }
    let left = samples[index - 1].abs();
    let center = samples[index].abs();
    let right = samples[index + 1].abs();
    let denominator = left - 2.0 * center + right;
    if denominator.abs() < 1e-18 {
        return index as f64;
    }
    let offset = 0.5 * (left - right) / denominator;
    if !offset.is_finite() || offset.abs() > 0.5 {
        index as f64
    } else {
        index as f64 + offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    #[test]
    fn synthetic_drift_is_recovered() {
        // A 240000-sample span (5 s at 48 kHz) accumulating 12 samples equals
        // 50 ppm.
        let estimate = estimate_drift(100.0, 100.0, 240_112.0, 240_100.0, SR).unwrap();
        assert!((estimate.ppm - 50.0).abs() < 1e-9, "{estimate:?}");
        assert!((estimate.samples - 12.0).abs() < 1e-9);
        assert!((estimate.span_seconds - 5.0).abs() < 1e-9);
    }

    #[test]
    fn negative_drift_is_signed() {
        let estimate = estimate_drift(100.0, 100.0, 240_088.0, 240_100.0, SR).unwrap();
        assert!((estimate.ppm + 50.0).abs() < 1e-9);
    }

    #[test]
    fn drift_rejects_short_spans_and_non_finite_values() {
        assert!(estimate_drift(0.0, 0.0, 10.0, 10.0, SR).is_none());
        assert!(estimate_drift(f64::NAN, 0.0, 1.0, 1.0, SR).is_none());
        assert!(estimate_drift(0.0, 0.0, 1.0, 1.0, 0).is_none());
    }

    #[test]
    fn parabolic_peak_is_sub_sample() {
        let mut samples = vec![0.0; 32];
        samples[10] = 0.5;
        samples[11] = 1.0;
        samples[12] = 0.5;
        let (index, refined, peak) = find_peak(&samples, 0, 32).unwrap();
        assert_eq!(index, 11);
        assert!((refined - 11.0).abs() < 1e-9);
        assert!((peak - 1.0).abs() < 1e-12);

        samples[10] = 0.8;
        samples[12] = 0.4;
        let (_, refined, _) = find_peak(&samples, 0, 32).unwrap();
        assert!(refined > 10.7 && refined < 10.8, "{refined}");
    }

    #[test]
    fn silent_or_out_of_range_search_returns_none() {
        assert!(find_peak(&[0.0; 8], 0, 8).is_none());
        assert!(find_peak(&[1.0; 8], 8, 8).is_none());
        assert!(find_peak(&[1.0; 8], 4, 99).is_some());
    }
}
