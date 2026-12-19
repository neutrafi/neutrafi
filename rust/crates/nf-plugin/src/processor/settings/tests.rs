//! Biquad state and the output meter: non-finite and subnormal values are
//! contained, and the clip latch follows the peaks.

use super::*;

fn identity() -> BiquadCoeffs {
    BiquadCoeffs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    }
}

#[test]
fn identity_biquad_passes_samples_through_and_keeps_its_state_at_rest() {
    let mut state = BiquadState { z1: 0.0, z2: 0.0 };
    for input in [0.0, 0.5, -0.25, 1.0] {
        assert_eq!(state.process(input, &identity()), input);
    }
    assert_eq!((state.z1, state.z2), (0.0, 0.0));
}

#[test]
fn overflowing_biquad_output_is_silenced_and_clears_its_state() {
    let mut state = BiquadState { z1: 0.5, z2: 0.25 };
    let overflow = BiquadCoeffs {
        b0: f64::INFINITY,
        ..identity()
    };
    assert_eq!(state.process(1.0, &overflow), 0.0);
    assert_eq!((state.z1, state.z2), (0.0, 0.0));
}

#[test]
fn subnormal_biquad_state_is_flushed_to_zero() {
    let mut state = BiquadState { z1: 0.0, z2: 0.0 };
    // 1e-10 * 1e-300 is a subnormal product; the state must not keep it.
    let coeffs = BiquadCoeffs {
        b1: 1.0e-10,
        ..identity()
    };
    state.process(1.0e-300, &coeffs);
    assert_eq!(state.z1, 0.0);
    assert_eq!(state.z2, 0.0);
}

#[test]
fn meter_reports_finite_peaks_and_treats_the_rest_as_silence() {
    let cases = [
        ((0.5, 0.25), (0.5, 0.25)),
        ((f32::NAN, 0.3), (0.0, 0.3)),
        ((0.2, f32::INFINITY), (0.2, 0.0)),
        ((f32::NEG_INFINITY, f32::NAN), (0.0, 0.0)),
    ];
    for (input, expected) in cases {
        let meter = MeterState::new();
        meter.record(input.0, input.1);
        assert_eq!(meter.peaks(), expected, "{input:?}");
    }
}

#[test]
fn clip_latches_above_full_scale_until_cleared() {
    let meter = MeterState::new();
    assert!(!meter.is_clipped());

    meter.record(1.0, 1.0);
    assert!(!meter.is_clipped(), "exactly 0 dBFS is not a clip");

    meter.record(0.1, 1.5);
    assert!(meter.is_clipped());

    // Silence drops the peaks but keeps the latch for the editor to show.
    meter.record_silence();
    assert_eq!(meter.peaks(), (0.0, 0.0));
    assert!(meter.is_clipped());

    meter.clear_clip();
    assert!(!meter.is_clipped());
}

#[test]
fn a_default_meter_starts_silent_and_unclipped_and_records_peaks() {
    let meter = MeterState::default();
    assert_eq!(meter.peaks(), (0.0, 0.0));
    assert!(!meter.is_clipped());

    meter.record(0.5, 0.25);

    assert_eq!(meter.peaks(), (0.5, 0.25));
}
