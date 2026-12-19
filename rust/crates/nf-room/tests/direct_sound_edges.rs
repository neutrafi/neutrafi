//! Direct-sound detection, windowing and band-limited windows through the
//! public API: silent and non-finite input, edge peaks, and exact window gains.

use nf_room::analysis::{
    detect_direct, frequency_dependent_window, window_direct_sound, AnalysisError,
};

#[test]
fn detection_gives_nothing_for_empty_silent_or_non_finite_input() {
    assert_eq!(detect_direct(&[]), None);
    assert_eq!(detect_direct(&[0.0; 16]), None);
    assert_eq!(detect_direct(&[f64::NAN, f64::NAN]), None);
    assert_eq!(detect_direct(&[0.5, f64::INFINITY, 0.1]), None);
}

#[test]
fn detection_refines_the_peak_and_finds_the_onset_above_ten_percent() {
    let ir = [0.0, 0.2, 1.0, 0.5, 0.0];
    let direct = detect_direct(&ir).expect("direct sound");
    assert_eq!(direct.peak_index, 2);
    assert_eq!(
        direct.onset_index, 1,
        "first sample at or above 0.1 of the peak"
    );
    assert_eq!(direct.peak_amplitude, 1.0);
    assert!(direct.peak_db.abs() < 1e-12);
    // Parabolic fit through 0.2, 1.0, 0.5: offset = 0.5*(0.2-0.5)/(-1.3).
    let expected = 2.0 + 0.5 * (0.2 - 0.5) / (0.2 - 2.0 + 0.5);
    assert!(
        (direct.delay_samples - expected).abs() < 1e-12,
        "{direct:?}"
    );
}

#[test]
fn an_edge_peak_is_not_interpolated_and_negative_peaks_count() {
    let first = detect_direct(&[-1.0, 0.25, 0.0]).expect("first sample peak");
    assert_eq!(first.peak_index, 0);
    assert_eq!(first.delay_samples, 0.0);
    assert_eq!(first.onset_index, 0);
    assert!((first.peak_db - 0.0).abs() < 1e-12);

    let last = detect_direct(&[0.0, 0.1, 0.5]).expect("last sample peak");
    assert_eq!(last.peak_index, 2);
    assert_eq!(last.delay_samples, 2.0);
    assert_eq!(last.onset_index, 1);
    assert!((last.peak_db - 20.0 * 0.5_f64.log10()).abs() < 1e-12);
}

#[test]
fn a_window_past_the_end_of_the_response_is_silent() {
    let ir = [1.0, 2.0, 3.0];
    assert_eq!(window_direct_sound(&ir, 3, 10), Ok(vec![0.0; 3]));
    assert_eq!(window_direct_sound(&ir, 99, 10), Ok(vec![0.0; 3]));
}

#[test]
fn window_argument_errors_are_reported() {
    assert!(matches!(
        window_direct_sound(&[], 0, 10),
        Err(AnalysisError::EmptyImpulseResponse)
    ));
    assert!(matches!(
        window_direct_sound(&[1.0], 0, 0),
        Err(AnalysisError::EmptyWindow)
    ));
}

#[test]
fn window_keeps_the_arrival_and_tapers_only_the_tail() {
    let ir = vec![1.0; 10];
    let windowed = window_direct_sound(&ir, 0, 10).expect("window");
    // Taper length is 20 % of 10 samples: the last two are a raised cosine.
    let expected = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.0];
    for (got, want) in windowed.iter().zip(expected) {
        assert!((got - want).abs() < 1e-12, "{windowed:?}");
    }
}

#[test]
fn window_starting_mid_response_zeroes_everything_before_the_onset() {
    let ir = vec![1.0; 10];
    let windowed = window_direct_sound(&ir, 4, 3).expect("window");
    assert_eq!(
        windowed,
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]
    );
}

#[test]
fn frequency_window_validates_rate_cycles_and_onset() {
    let ir = vec![0.0; 4096];
    assert!(matches!(
        frequency_dependent_window(&[], 48_000, 0, 5.0),
        Err(AnalysisError::EmptyImpulseResponse)
    ));
    assert!(matches!(
        frequency_dependent_window(&ir, 7_999, 0, 5.0),
        Err(AnalysisError::InvalidSampleRate(7_999))
    ));
    for cycles in [0.5, 51.0, f64::NAN] {
        assert!(
            matches!(
                frequency_dependent_window(&ir, 48_000, 0, cycles),
                Err(AnalysisError::InvalidCycles(_))
            ),
            "cycles {cycles}"
        );
    }
    assert!(matches!(
        frequency_dependent_window(&ir, 48_000, 4096, 5.0),
        Err(AnalysisError::InvalidOnset(4096))
    ));
}

#[test]
fn frequency_window_keeps_length_and_passes_the_direct_arrival() {
    let mut ir = vec![0.0; 4096];
    ir[100] = 1.0;
    let windowed = frequency_dependent_window(&ir, 48_000, 100, 5.0).expect("window");
    assert_eq!(windowed.len(), 4096);
    let energy: f64 = windowed.iter().map(|sample| sample * sample).sum();
    assert!(energy > 0.0, "the arrival must survive the band split");
    assert!(windowed[..100].iter().all(|sample| sample.abs() < 1e-9));
}
