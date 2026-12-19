//! Transform guards: lengths the planner refuses and buffers that do not
//! match the plan, plus the spectrum mask length check.

use super::*;

#[test]
fn plans_refuse_lengths_that_cannot_hold_a_real_transform() {
    let table = [
        (0, FftError::TooShort(0)),
        (1, FftError::TooShort(1)),
        (7, FftError::OddLength(7)),
        (9, FftError::OddLength(9)),
    ];
    for (len, expected) in table {
        let error = RealFft::new(len).err().expect("plan must fail");
        assert_eq!(error, expected, "len {len}");
    }
    assert!(RealFft::new(2).is_ok());
}

#[test]
fn forward_and_inverse_check_their_buffer_lengths() {
    let fft = RealFft::new(4).unwrap();
    let mut short = vec![0.0; 3];
    assert_eq!(
        fft.forward(&mut short).unwrap_err().to_string(),
        "real FFT failed: forward input length 3 does not match FFT length 4"
    );
    let mut bins = vec![realfft::num_complex::Complex::new(0.0, 0.0); 2];
    assert_eq!(
        fft.inverse(&mut bins).unwrap_err().to_string(),
        "real FFT failed: inverse spectrum length 2 does not match FFT length 4"
    );
}

#[test]
fn inverse_undoes_forward_for_a_real_signal() {
    let fft = RealFft::new(8).unwrap();
    let signal = [0.5, -1.0, 2.0, 0.0, 3.5, -0.25, 1.0, 0.75];
    let mut input = signal;
    let mut spectrum = fft.forward(&mut input).unwrap();
    let back = fft.inverse(&mut spectrum).unwrap();
    for (got, want) in back.iter().zip(signal) {
        assert!((got - want).abs() < 1e-12, "{got} vs {want}");
    }
}

#[test]
fn next_power_of_two_rounds_up_and_treats_zero_as_one() {
    let table = [(0, 1), (1, 1), (2, 2), (3, 4), (1024, 1024), (1025, 2048)];
    for (n, expected) in table {
        assert_eq!(next_power_of_two(n), expected, "n {n}");
    }
}

#[test]
fn spectrum_truncates_a_signal_longer_than_the_grid() {
    let long = spectrum(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 4).unwrap();
    let exact = spectrum(&[1.0, 2.0, 3.0, 4.0], 4).unwrap();
    assert_eq!(long.len(), 3);
    for (a, b) in long.iter().zip(&exact) {
        assert!((a - b).norm() < 1e-12);
    }
}

#[test]
fn mask_must_cover_exactly_the_one_sided_bins() {
    let error = apply_spectrum_mask(&[1.0, 0.0, 0.0, 0.0], 4, &[1.0, 1.0]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "real FFT failed: mask length 2 does not match spectrum length 3"
    );
    let open = apply_spectrum_mask(&[1.0, 2.0, 3.0, 4.0], 4, &[1.0, 1.0, 1.0]).unwrap();
    for (got, want) in open.iter().zip([1.0, 2.0, 3.0, 4.0]) {
        assert!((got - want).abs() < 1e-12);
    }
}

#[test]
fn a_zero_mask_silences_the_signal() {
    let silent = apply_spectrum_mask(&[1.0, -2.0, 0.5, 3.0], 4, &[0.0, 0.0, 0.0]).unwrap();
    assert!(silent.iter().all(|sample| sample.abs() < 1e-12));
}
