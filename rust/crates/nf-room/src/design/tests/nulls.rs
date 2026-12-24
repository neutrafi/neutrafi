use super::*;

/// The most boost at `null_hz`, where a speaker and one reflection of `gain`
/// cancel each other, in the correction to a flat response.
fn boost_at(null_hz: f64, gain: f64, with_fine_curve: bool) -> f64 {
    let mut impulse = vec![0.0; 48_000];
    impulse[100] = 1.0;
    let lag = 24_000.0 / null_hz;
    impulse[100 + lag as usize] += gain * (1.0 - lag.fract());
    impulse[101 + lag as usize] += gain * lag.fract();
    let spectrum = magnitude_spectrum(&impulse, 48_000).unwrap();
    // The curves of the app: one to design on and one to find dips on.
    let curve = |points, fraction| -> (Vec<f64>, Vec<f64>) {
        let curve = spectrum.smoothed_log_curve(20.0, 20_000.0, points, fraction);
        curve.unwrap().into_iter().unzip()
    };
    let (frequencies, measured) = curve(192, 6.0);
    let (close, fine) = curve(480, 24.0);
    let nulls = narrow_nulls(&close, &fine, &FilterCaps::default());
    let target = vec![0.0; frequencies.len()];
    let mut request = DesignRequest::new(&frequencies, &measured, &target, 48_000);
    request.caps.max_frequency_hz = 350.0;
    request.nulls = with_fine_curve.then_some(&nulls[..]);
    let bands = design_filter(&request).unwrap().bands;
    let around: Vec<f64> = (-20..=20)
        .map(|step| null_hz * 2.0_f64.powf(f64::from(step) / 1_000.0))
        .collect();
    let boost = predicted_correction_db(&bands, 48_000, &around).unwrap();
    boost.into_iter().fold(f64::MIN, f64::max)
}

#[test]
fn a_cancellation_is_not_filled_although_the_design_curve_hides_it() {
    for null_hz in [50.0, 80.0, 110.0, 150.0, 200.0] {
        let boost = boost_at(null_hz, 0.95, true);
        assert!(
            boost <= SKIRT_BOOST_DB + TOLERANCE_DB,
            "{null_hz} Hz got {boost:.2} dB of boost"
        );
    }
}

#[test]
fn a_deep_cancellation_is_not_filled_without_a_finer_curve() {
    let boost = boost_at(80.0, 0.99, false);
    assert!(
        boost <= SKIRT_BOOST_DB + TOLERANCE_DB,
        "got {boost:.2} dB of boost"
    );
}

#[test]
fn a_null_is_as_wide_as_the_lower_half_of_its_rise() {
    let frequencies: Vec<f64> = (0..=96)
        .map(|step| 50.0 * 2.0_f64.powf(f64::from(step) / 48.0))
        .collect();
    // 12 dB down in a straight line over this many octaves on each side.
    let found = |octaves: f64| {
        let dip: Vec<f64> = (frequencies.iter())
            .map(|hz| 12.0 * ((hz / 100.0).log2().abs() / octaves).min(1.0) - 12.0)
            .collect();
        narrow_nulls(&frequencies, &dip, &FilterCaps::default())
    };
    let narrow = found(1.0 / 24.0);
    assert_eq!(narrow.len(), 1, "{narrow:?}");
    for (edge, octaves) in [(narrow[0].0, -1.0 / 48.0), (narrow[0].1, 1.0 / 48.0)] {
        assert!(((edge / 100.0).log2() - octaves).abs() < 1e-9, "{edge}");
    }
    // A wide dip is part of the room's response and can be filled.
    assert_eq!(found(1.0 / 3.0), []);
}
