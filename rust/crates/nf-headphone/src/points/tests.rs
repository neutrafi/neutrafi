//! Response-point guards: frequency range, ordering, gain caps and interpolation.

use super::*;
use nf_profile::ResponsePoint;

fn point(hz: f32, db: f32) -> ResponsePoint {
    ResponsePoint { hz, db }
}

fn message_of(error: &ImportError) -> String {
    error.to_string()
}

#[test]
fn push_point_accepts_in_range_points_and_records_the_line() {
    let mut points = Vec::new();
    let mut lines = Vec::new();
    push_point(&mut points, &mut lines, 3, 100.0, -3.0).unwrap();
    push_point(&mut points, &mut lines, 4, 1_000.0, 0.0).unwrap();
    assert_eq!(points, vec![point(100.0, -3.0), point(1_000.0, 0.0)]);
    assert_eq!(lines, vec![3, 4]);
}

#[test]
fn push_point_rejects_frequencies_outside_the_response_range() {
    let below = MIN_RESPONSE_FREQ_HZ as f64 - 0.5;
    let above = MAX_RESPONSE_FREQ_HZ as f64 + 1.0;
    for frequency in [below, above, 0.0, -10.0] {
        let mut points = Vec::new();
        let mut lines = Vec::new();
        let error = push_point(&mut points, &mut lines, 7, frequency, 0.0)
            .expect_err("frequency out of range");
        let text = message_of(&error);
        assert!(text.starts_with("line 7:"), "{text}");
        assert!(text.contains("is outside"), "{text}");
        assert!(points.is_empty() && lines.is_empty(), "nothing recorded");
    }
}

#[test]
fn push_point_requires_strictly_increasing_frequencies() {
    let mut points = vec![point(200.0, 0.0)];
    let mut lines = vec![1];
    for frequency in [200.0, 150.0] {
        let error =
            push_point(&mut points, &mut lines, 2, frequency, 0.0).expect_err("not increasing");
        assert!(message_of(&error).contains("strictly increasing"));
    }
    assert_eq!(points.len(), 1);
    assert_eq!(lines, vec![1]);
}

#[test]
fn push_point_applies_the_boost_and_cut_caps() {
    let cases: &[(f64, &str)] = &[
        (
            CorrectionGainCap::Headphone.max_db() as f64 + 0.5,
            "headphone correction range",
        ),
        (
            CorrectionGainCap::Headphone.min_db() as f64 - 0.5,
            "headphone correction range",
        ),
    ];
    for (gain, want) in cases {
        let mut points = Vec::new();
        let mut lines = Vec::new();
        let error =
            push_point(&mut points, &mut lines, 9, 500.0, *gain).expect_err("gain over the cap");
        let text = message_of(&error);
        assert!(text.contains(want), "{text}");
        assert!(text.starts_with("line 9:"), "{text}");
    }
    let mut points = Vec::new();
    let mut lines = Vec::new();
    push_point(
        &mut points,
        &mut lines,
        1,
        500.0,
        CorrectionGainCap::Headphone.max_db() as f64,
    )
    .unwrap();
    push_point(
        &mut points,
        &mut lines,
        2,
        600.0,
        CorrectionGainCap::Headphone.min_db() as f64,
    )
    .unwrap();
}

#[test]
fn push_point_allow_raw_skips_the_gain_caps_but_not_the_frequency_checks() {
    let mut points = Vec::new();
    let mut lines = Vec::new();
    push_point_allow_raw(&mut points, &mut lines, 1, 100.0, 40.0).unwrap();
    push_point_allow_raw(&mut points, &mut lines, 2, 200.0, -60.0).unwrap();
    assert_eq!(points.len(), 2);
    let error = push_point_allow_raw(&mut points, &mut lines, 3, 0.5, 0.0)
        .expect_err("frequency still checked");
    assert!(message_of(&error).contains("is outside"));
}

#[test]
fn validate_points_needs_between_two_and_the_maximum_count() {
    let lines = |count: usize| vec![1; count];
    let too_many: Vec<ResponsePoint> = (0..=MAX_CORRECTION_POINTS)
        .map(|index| point(index as f32 + 1.0, 0.0))
        .collect();
    let cases: Vec<(Vec<ResponsePoint>, usize)> = vec![
        (vec![], 0),
        (vec![point(100.0, 0.0)], 1),
        (too_many.clone(), too_many.len()),
    ];
    for (points, count) in cases {
        let error = validate_points(&points, &lines(count)).expect_err("count out of range");
        assert!(message_of(&error).contains("response table needs between 2 and"));
    }
    validate_points(&[point(100.0, 0.0), point(200.0, 0.0)], &lines(2)).unwrap();
}

#[test]
fn validate_points_reports_the_source_line_of_a_bad_gain() {
    let points = vec![point(100.0, 0.0), point(200.0, 21.0)];
    let error = validate_points(&points, &[4, 12]).expect_err("boost over cap");
    let text = message_of(&error);
    assert!(text.starts_with("line 12:"), "{text}");
    assert!(text.contains("headphone correction range"), "{text}");

    let points = vec![point(100.0, -21.0), point(200.0, 0.0)];
    let error = validate_points(&points, &[]).expect_err("cut over cap");
    let text = message_of(&error);
    assert!(
        text.starts_with("line 1:"),
        "missing line falls back to 1: {text}"
    );
    assert!(text.contains("headphone correction range"), "{text}");
}

#[test]
fn validate_points_rejects_non_finite_gain() {
    for bad in [f32::NAN, f32::INFINITY] {
        let points = vec![point(100.0, 0.0), point(200.0, bad)];
        let error = validate_points(&points, &[1, 2]).expect_err("not finite");
        let text = message_of(&error);
        assert!(text.contains("is not finite"), "{text}");
    }
}

#[test]
fn interpolate_is_exact_at_knots_and_log_linear_between_them() {
    let points = vec![point(100.0, 0.0), point(1_000.0, 10.0)];
    assert_eq!(interpolate_points(&points, 100.0), Some(0.0));
    assert_eq!(interpolate_points(&points, 1_000.0), Some(10.0));
    let mid = interpolate_points(&points, 316.227_766).unwrap();
    assert!(
        (mid - 5.0).abs() < 1e-3,
        "geometric midpoint is halfway in dB: {mid}"
    );
}

#[test]
fn interpolate_returns_none_outside_the_table_or_with_too_few_points() {
    let points = vec![point(100.0, 0.0), point(1_000.0, 10.0)];
    for frequency in [99.0, 1_001.0, 0.0] {
        assert_eq!(interpolate_points(&points, frequency), None, "{frequency}");
    }
    assert_eq!(interpolate_points(&[], 500.0), None);
    assert_eq!(interpolate_points(&[point(100.0, 1.0)], 100.0), None);
}

#[test]
fn interpolate_uses_the_segment_that_contains_the_frequency() {
    let points = vec![point(100.0, 0.0), point(200.0, 4.0), point(400.0, -4.0)];
    // Log-linear: t = ln(300/200) / ln(400/200) = ln(1.5) / ln(2).
    let want = 4.0 - 8.0 * (1.5_f64.ln() / 2.0_f64.ln());
    let on_second = interpolate_points(&points, 300.0).unwrap();
    assert!((on_second - want).abs() < 1e-6, "{on_second} vs {want}");
    assert_eq!(interpolate_points(&points, 400.0), Some(-4.0));
}
