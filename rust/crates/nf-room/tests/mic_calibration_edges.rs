//! Microphone calibration files through the public API: rejected rows with
//! their line numbers, the reference-frequency rule, both polarities, log
//! interpolation, and correction of a measured response.

use nf_room::mic::{MicCalibration, MicError, MicPolarity};

const CAL: &str = "20 0\n1000 1\n2000 2\n";

#[test]
fn bad_rows_are_reported_with_their_line_number() {
    let table = [
        (
            "0 Hz row",
            "0 0\n1000 0\n2000 0\n",
            1,
            "frequency must be greater than 0 Hz",
        ),
        (
            "missing response",
            "20 0\n1000\n",
            2,
            "expected frequency and response columns",
        ),
        (
            "NaN response",
            "20 0\n1000 nan\n",
            2,
            "response is not a finite number",
        ),
        (
            "unordered",
            "20 0\n1000 0\n500 0\n",
            3,
            "frequencies must be strictly increasing",
        ),
    ];
    for (name, text, line, fragment) in table {
        match MicCalibration::parse(text) {
            Err(MicError::Line { line: got, message }) => {
                assert_eq!(got, line, "{name}");
                assert!(message.contains(fragment), "{name}: {message}");
            }
            other => panic!("{name}: unexpected {other:?}"),
        }
    }
}

#[test]
fn a_file_needs_two_points_that_bracket_one_kilohertz() {
    assert!(matches!(
        MicCalibration::parse("1000 0\n"),
        Err(MicError::TooFewPoints(1))
    ));
    assert!(matches!(
        MicCalibration::parse("20 0\n500 0\n"),
        Err(MicError::ReferenceOutOfRange)
    ));
    assert!(matches!(
        MicCalibration::parse("2000 0\n4000 0\n"),
        Err(MicError::ReferenceOutOfRange)
    ));
}

#[test]
fn range_reports_the_first_and_last_point() {
    let cal = MicCalibration::parse(CAL).unwrap();
    assert_eq!(cal.min_hz(), 20.0);
    assert_eq!(cal.max_hz(), 2_000.0);
    assert_eq!(cal.points().len(), 3);
    assert_eq!(cal.polarity(), MicPolarity::Response);
}

#[test]
fn both_polarities_flip_the_correction_sign() {
    let response = MicCalibration::parse_with_polarity(CAL, MicPolarity::Response).unwrap();
    let correction = MicCalibration::parse_with_polarity(CAL, MicPolarity::Correction).unwrap();
    assert_eq!(response.polarity(), MicPolarity::Response);
    assert_eq!(correction.polarity(), MicPolarity::Correction);
    // Reference at 1 kHz is 1 dB and the file reads 2 dB at 2 kHz.
    assert!((response.correction_db(2_000.0).unwrap() + 1.0).abs() < 1e-12);
    assert!((correction.correction_db(2_000.0).unwrap() - 1.0).abs() < 1e-12);
    assert!(response.correction_db(1_000.0).unwrap().abs() < 1e-12);
}

#[test]
fn interpolation_is_linear_in_log_frequency() {
    let cal = MicCalibration::parse(CAL).unwrap();
    // The geometric midpoint of 20 Hz and 1 kHz, sqrt(20 * 1000), is halfway
    // between 0 dB and 1 dB on a log axis.
    let midpoint = (20.0_f64 * 1_000.0).sqrt();
    assert!((cal.response_db(midpoint).unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(cal.response_db(1_000.0), Some(1.0));
}

#[test]
fn queries_outside_the_file_or_non_finite_return_none() {
    let cal = MicCalibration::parse(CAL).unwrap();
    for hz in [19.9, 2_000.1, f64::NAN, f64::INFINITY] {
        assert_eq!(cal.response_db(hz), None, "{hz} Hz");
        assert_eq!(cal.correction_db(hz), None, "{hz} Hz");
    }
    let curve = cal.correction_curve(&[100.0, 30_000.0]);
    assert_eq!(curve.len(), 2);
    assert!(curve[0].is_some() && curve[1].is_none());
}

#[test]
fn corrections_are_added_and_uncovered_frequencies_pass_through() {
    let cal = MicCalibration::parse(CAL).unwrap();
    let frequencies = [1_000.0, 30_000.0];
    let measured = [-10.0, -12.0];
    let corrected = cal.apply_correction(&frequencies, &measured).unwrap();
    assert!(
        (corrected[0] - (-10.0)).abs() < 1e-12,
        "reference is unchanged"
    );
    assert_eq!(corrected[1], -12.0, "no calibration point means no change");
}

#[test]
fn applying_a_correction_needs_matching_arrays() {
    let cal = MicCalibration::parse(CAL).unwrap();
    assert!(matches!(
        cal.apply_correction(&[1_000.0, 2_000.0], &[0.0]),
        Err(MicError::MismatchedLengths {
            frequencies: 2,
            values: 1
        })
    ));
}
