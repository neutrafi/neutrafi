//! Exponential sweep generation, inverse filter and deconvolution through the
//! public API: spec validation, the peak-normalised inverse, self-deconvolution
//! recovering a unit impulse, harmonic timing, and degenerate band edges.

use nf_room::fft;
use nf_room::sweep::{
    deconvolve, generate, inverse_filter, Sweep, SweepError, SweepSpec, MAX_DURATION_S,
    MAX_SAMPLE_RATE, MIN_DURATION_S,
};

fn spec() -> SweepSpec {
    SweepSpec {
        start_hz: 20.0,
        end_hz: 20_000.0,
        duration_s: 2.0,
        sample_rate: 48_000,
        fade_s: 0.01,
    }
}

#[test]
fn every_spec_field_is_checked_against_its_range() {
    let base = spec();
    let table: Vec<(&str, SweepSpec)> = vec![
        (
            "zero start",
            SweepSpec {
                start_hz: 0.0,
                ..base
            },
        ),
        (
            "NaN start",
            SweepSpec {
                start_hz: f64::NAN,
                ..base
            },
        ),
        (
            "end below start",
            SweepSpec {
                end_hz: 10.0,
                ..base
            },
        ),
        (
            "end at Nyquist",
            SweepSpec {
                end_hz: 24_000.0,
                ..base
            },
        ),
        (
            "rate below 8 kHz",
            SweepSpec {
                sample_rate: 7_999,
                end_hz: 1_000.0,
                ..base
            },
        ),
        (
            "rate above 384 kHz",
            SweepSpec {
                sample_rate: MAX_SAMPLE_RATE + 1,
                ..base
            },
        ),
        (
            "too short",
            SweepSpec {
                duration_s: MIN_DURATION_S / 2.0,
                ..base
            },
        ),
        (
            "too long",
            SweepSpec {
                duration_s: MAX_DURATION_S + 1.0,
                ..base
            },
        ),
        (
            "negative fade",
            SweepSpec {
                fade_s: -0.1,
                ..base
            },
        ),
        (
            "fade over a quarter",
            SweepSpec {
                fade_s: 0.6,
                ..base
            },
        ),
    ];
    for (name, bad) in table {
        assert!(bad.validate().is_err(), "{name} should be refused");
        assert!(Sweep::new(bad).is_err(), "{name} should not build a sweep");
        assert!(generate(&bad).is_err(), "{name} should not generate");
    }
    assert!(base.validate().is_ok());
    assert!(
        SweepSpec {
            fade_s: 0.5,
            ..base
        }
        .validate()
        .is_ok(),
        "a quarter is allowed"
    );
}

#[test]
fn a_generated_sweep_has_the_spec_length_and_bounded_samples() {
    let sweep = Sweep::new(spec()).expect("valid spec");
    assert_eq!(sweep.len(), 96_000);
    assert!(!sweep.is_empty());
    assert_eq!(sweep.spec().end_hz, 20_000.0);
    assert_eq!(sweep.samples().len(), sweep.len());
    assert!(sweep
        .samples()
        .iter()
        .all(|sample| sample.abs() <= 1.0 + 1e-12));
    assert!(sweep.samples()[0].abs() < 1e-12, "fade-in starts silent");
    assert!(
        sweep.samples().last().unwrap().abs() < 1e-3,
        "fade-out ends near silent"
    );
}

#[test]
fn the_inverse_filter_is_peak_normalised_against_the_sweep() {
    let spec = SweepSpec {
        duration_s: 0.25,
        sample_rate: 16_000,
        end_hz: 4_000.0,
        ..spec()
    };
    let sweep = Sweep::new(spec).unwrap();
    let inverse = inverse_filter(&spec).expect("inverse");
    assert_eq!(inverse.len(), sweep.len());
    let convolution = fft::convolve(sweep.samples(), &inverse).expect("convolve");
    let peak = convolution
        .iter()
        .map(|value| value.abs())
        .fold(0.0, f64::max);
    assert!((peak - 1.0).abs() < 1e-9, "peak {peak}");
    let direct = Sweep::new(spec).unwrap().inverse().unwrap();
    assert_eq!(direct, inverse);
}

#[test]
fn deconvolving_the_sweep_itself_recovers_a_unit_impulse() {
    let spec = SweepSpec {
        duration_s: 0.25,
        sample_rate: 16_000,
        end_hz: 4_000.0,
        ..spec()
    };
    let sweep = Sweep::new(spec).unwrap();
    let ir = deconvolve(sweep.samples(), &spec).expect("deconvolve");
    let offset = ir.linear_offset();
    assert_eq!(offset, sweep.len() - 1);
    let (peak_index, peak) = ir
        .samples()
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(index, value)| (index, *value))
        .unwrap();
    assert_eq!(peak_index, offset, "the linear IR sits at the sweep offset");
    assert!((peak - 1.0).abs() < 0.05, "peak {peak}");
    assert_eq!(ir.sample_rate(), 16_000);
    assert_eq!(ir.negative_time().len(), offset);
    assert_eq!(ir.aligned().len(), ir.valid_len());
    assert_eq!(
        ir.valid_len(),
        1,
        "a recording as long as the sweep leaves one valid tap"
    );
}

#[test]
fn a_room_response_of_known_length_comes_back_as_that_many_valid_taps() {
    // Recording = sweep convolved with a 4-tap impulse response, so the valid
    // part of the deconvolution is that response: the direct tap at 0 dominates.
    let spec = SweepSpec {
        duration_s: 0.25,
        sample_rate: 16_000,
        end_hz: 4_000.0,
        ..spec()
    };
    let sweep = Sweep::new(spec).unwrap();
    let room = [1.0, 0.0, 0.0, 0.5];
    let recording = fft::convolve(sweep.samples(), &room).expect("convolve");
    let ir = deconvolve(&recording, &spec).expect("deconvolve");
    assert_eq!(ir.valid_len(), room.len());
    let aligned = ir.aligned();
    assert_eq!(aligned.len(), room.len());
    let (peak_index, peak) = aligned
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(index, value)| (index, *value))
        .unwrap();
    assert_eq!(peak_index, 0, "direct sound is the first valid tap");
    // The 20 Hz to 4 kHz band limit spreads the tap, so the peak sits a little under 1.
    assert!(peak > 0.8 && peak < 1.05, "direct tap {peak}");
    assert_eq!(ir.negative_time().len(), sweep.len() - 1);
}

#[test]
fn an_all_zero_recording_deconvolves_to_silence_and_bad_input_is_refused() {
    let spec = SweepSpec {
        duration_s: 0.25,
        sample_rate: 16_000,
        end_hz: 4_000.0,
        ..spec()
    };
    let silent = deconvolve(&vec![0.0; 1_000], &spec).expect("silent recording");
    assert!(silent.samples().iter().all(|value| value.abs() < 1e-12));
    assert!(matches!(
        deconvolve(&[], &spec),
        Err(SweepError::EmptyRecording)
    ));
    assert!(matches!(
        deconvolve(&[0.0, f64::NAN], &spec),
        Err(SweepError::NonFinite)
    ));
}

#[test]
fn a_band_with_no_fft_bin_inside_it_has_no_inverse() {
    // 8 kHz, 50 ms sweep, 1000 to 1005 Hz: the 512-point grid (15.6 Hz bins)
    // has no bin strictly inside the band, so the kernel is all zero.
    let spec = SweepSpec {
        start_hz: 1_000.0,
        end_hz: 1_005.0,
        duration_s: 0.05,
        sample_rate: 8_000,
        fade_s: 0.0,
    };
    let recording = vec![0.1; 8];
    assert!(matches!(
        deconvolve(&recording, &spec),
        Err(SweepError::EmptyInverse)
    ));
}

#[test]
fn harmonic_timing_is_none_for_meaningless_inputs_and_exact_otherwise() {
    let ir = deconvolve(&[0.5; 16], &spec()).expect("deconvolve");
    assert_eq!(ir.harmonic_index(1, 20.0, 20_000.0, 2.0), None);
    assert_eq!(ir.harmonic_index(2, 0.0, 20_000.0, 2.0), None);
    assert_eq!(ir.harmonic_index(2, 20_000.0, 20.0, 2.0), None);
    assert_eq!(ir.harmonic_index(2, 20.0, 20_000.0, 0.0), None);

    let expected = (2.0 * (1.0 - 2.0_f64.ln() / 1_000.0_f64.ln()) * 48_000.0).round() as usize;
    assert_eq!(ir.harmonic_index(2, 20.0, 20_000.0, 2.0), Some(expected));
}

#[test]
fn generator_rejects_non_finite_output_only_through_its_own_checks() {
    // A valid spec always produces finite samples; the error arm is a guard.
    assert!(generate(&spec()).is_ok());
    assert!(generate(&SweepSpec {
        duration_s: 0.01,
        ..spec()
    })
    .is_err());
    let inverse = inverse_filter(&spec()).expect("inverse");
    assert!(inverse.iter().all(|value| value.is_finite()));
}
