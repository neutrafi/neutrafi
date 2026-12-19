//! Public FFT helper: linear convolution edges and known products.

use nf_room::fft::{convolve, FftError};

fn assert_close(got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{got:?} vs {want:?}");
    for (a, b) in got.iter().zip(want) {
        assert!((a - b).abs() < 1e-9, "{got:?} vs {want:?}");
    }
}

#[test]
fn an_empty_operand_gives_an_empty_result() {
    assert_eq!(convolve(&[], &[1.0, 2.0]), Ok(Vec::new()));
    assert_eq!(convolve(&[1.0], &[]), Ok(Vec::new()));
    assert_eq!(convolve(&[], &[]), Ok(Vec::new()));
}

#[test]
fn single_samples_scale_the_other_operand() {
    assert_close(
        &convolve(&[2.0], &[1.0, -1.0, 0.5]).unwrap(),
        &[2.0, -2.0, 1.0],
    );
}

#[test]
fn known_products_match_the_direct_sum() {
    assert_close(
        &convolve(&[1.0, 2.0, 3.0], &[1.0, 1.0]).unwrap(),
        &[1.0, 3.0, 5.0, 3.0],
    );
    assert_close(
        &convolve(&[1.0, 0.0, -1.0], &[1.0, 2.0, 3.0, 4.0]).unwrap(),
        &[1.0, 2.0, 2.0, 2.0, -3.0, -4.0],
    );
}

#[test]
fn convolution_is_commutative() {
    let a = [0.3, -0.7, 0.1, 0.9];
    let b = [1.5, 0.25, -2.0];
    assert_close(&convolve(&a, &b).unwrap(), &convolve(&b, &a).unwrap());
}

#[test]
fn errors_are_displayed_with_the_length_they_refer_to() {
    assert_eq!(
        FftError::OddLength(7).to_string(),
        "FFT length must be even (got 7)"
    );
    assert_eq!(
        FftError::TooShort(1).to_string(),
        "FFT length must be at least 2 (got 1)"
    );
}
