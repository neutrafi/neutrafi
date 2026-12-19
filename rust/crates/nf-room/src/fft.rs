//! Small real-FFT helpers shared by the measurement, simulation and analysis
//! modules.
//!
//! The crate deliberately keeps the FFT boundary private: callers deal in
//! `f64` sample vectors, never in complex spectra. `realfft` (MIT) and
//! `rustfft` (MIT/Apache-2.0) do the transform work.

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// Error returned when a transform cannot be planned or allocated.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FftError {
    #[error("FFT length must be at least 2 (got {0})")]
    TooShort(usize),
    #[error("FFT length must be even (got {0})")]
    OddLength(usize),
    #[error("real FFT failed: {0}")]
    Transform(String),
}

pub(crate) struct RealFft {
    forward: Arc<dyn RealToComplex<f64>>,
    inverse: Arc<dyn ComplexToReal<f64>>,
    len: usize,
}

impl RealFft {
    pub(crate) fn new(len: usize) -> Result<Self, FftError> {
        if len < 2 {
            return Err(FftError::TooShort(len));
        }
        if !len.is_multiple_of(2) {
            return Err(FftError::OddLength(len));
        }
        let mut planner = RealFftPlanner::<f64>::new();
        let forward = planner.plan_fft_forward(len);
        let inverse = planner.plan_fft_inverse(len);
        Ok(Self {
            forward,
            inverse,
            len,
        })
    }

    /// Forward transform of a real signal that is exactly `len` samples long.
    pub(crate) fn forward(
        &self,
        input: &mut [f64],
    ) -> Result<Vec<realfft::num_complex::Complex<f64>>, FftError> {
        if input.len() != self.len {
            return Err(FftError::Transform(format!(
                "forward input length {} does not match FFT length {}",
                input.len(),
                self.len
            )));
        }
        let mut spectrum = self.forward.make_output_vec();
        self.forward
            .process(input, &mut spectrum)
            .map_err(|error| FftError::Transform(error.to_string()))?;
        Ok(spectrum)
    }

    /// Inverse transform, normalised by `1 / len` so a forward/inverse round
    /// trip is the identity.
    pub(crate) fn inverse(
        &self,
        spectrum: &mut [realfft::num_complex::Complex<f64>],
    ) -> Result<Vec<f64>, FftError> {
        if spectrum.len() != self.len / 2 + 1 {
            return Err(FftError::Transform(format!(
                "inverse spectrum length {} does not match FFT length {}",
                spectrum.len(),
                self.len
            )));
        }
        let mut output = self.inverse.make_output_vec();
        self.inverse
            .process(spectrum, &mut output)
            .map_err(|error| FftError::Transform(error.to_string()))?;
        let scale = 1.0 / self.len as f64;
        for sample in &mut output {
            *sample *= scale;
        }
        Ok(output)
    }
}

/// Smallest power of two that is at least `n`.
pub(crate) fn next_power_of_two(n: usize) -> usize {
    let mut size = 1_usize;
    while size < n {
        size = size.saturating_mul(2);
    }
    size
}

/// Linear convolution of two real signals using a zero-padded FFT.
pub fn convolve(a: &[f64], b: &[f64]) -> Result<Vec<f64>, FftError> {
    if a.is_empty() || b.is_empty() {
        return Ok(Vec::new());
    }
    let needed = a.len().saturating_add(b.len()).saturating_sub(1);
    let len = next_power_of_two(needed).max(2);
    let fft = RealFft::new(len)?;

    let mut left = vec![0.0; len];
    left[..a.len()].copy_from_slice(a);
    let mut right = vec![0.0; len];
    right[..b.len()].copy_from_slice(b);

    let mut left_spectrum = fft.forward(&mut left)?;
    let mut right_spectrum = fft.forward(&mut right)?;
    for (l, r) in left_spectrum.iter_mut().zip(right_spectrum.iter_mut()) {
        *l *= *r;
    }
    let mut result = fft.inverse(&mut left_spectrum)?;
    result.truncate(needed);
    Ok(result)
}

/// Complex frequency response of a real signal on a zero-padded FFT grid.
///
/// Returns the one-sided spectrum (bins `0..=len/2`). `len` must be even; if
/// `len` is smaller than the signal the signal is truncated.
pub(crate) fn spectrum(
    samples: &[f64],
    len: usize,
) -> Result<Vec<realfft::num_complex::Complex<f64>>, FftError> {
    let fft = RealFft::new(len)?;
    let mut input = vec![0.0; len];
    let copied = samples.len().min(len);
    input[..copied].copy_from_slice(&samples[..copied]);
    fft.forward(&mut input)
}

/// Apply a real frequency-domain mask (one-sided bins) and return the real
/// time-domain signal, scaled so the transform pair is unitary for a full-band
/// mask.
pub(crate) fn apply_spectrum_mask(
    samples: &[f64],
    len: usize,
    mask: &[f64],
) -> Result<Vec<f64>, FftError> {
    let fft = RealFft::new(len)?;
    let mut spectrum = spectrum(samples, len)?;
    if mask.len() != spectrum.len() {
        return Err(FftError::Transform(format!(
            "mask length {} does not match spectrum length {}",
            mask.len(),
            spectrum.len()
        )));
    }
    for (bin, gain) in spectrum.iter_mut().zip(mask.iter()) {
        *bin *= *gain;
    }
    fft.inverse(&mut spectrum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convolution_matches_direct_sum() {
        let a = [1.0, 2.0, -1.0, 0.5];
        let b = [0.25, -2.0, 3.0];
        let expected = [0.25, -1.5, -1.25, 8.125, -4.0, 1.5];
        let actual = convolve(&a, &b).unwrap();
        assert_eq!(actual.len(), expected.len());
        for (got, want) in actual.iter().zip(expected.iter()) {
            assert!((got - want).abs() < 1e-12, "got {got} want {want}");
        }
    }

    #[test]
    fn round_trip_is_identity() {
        let mut samples: Vec<f64> = (0..64)
            .map(|i| (i as f64 * 0.1).sin() + (i as f64 * 0.03).cos())
            .collect();
        let original = samples.clone();
        let fft = RealFft::new(samples.len()).unwrap();
        let mut spectrum = fft.forward(&mut samples).unwrap();
        let round_trip = fft.inverse(&mut spectrum).unwrap();
        for (got, want) in round_trip.iter().zip(original.iter()) {
            assert!((got - want).abs() < 1e-12);
        }
    }

    #[test]
    fn next_power_of_two_handles_edge_cases() {
        assert_eq!(next_power_of_two(0), 1);
        assert_eq!(next_power_of_two(1), 1);
        assert_eq!(next_power_of_two(2), 2);
        assert_eq!(next_power_of_two(3), 4);
        assert_eq!(next_power_of_two(1025), 2048);
    }
}

#[cfg(test)]
#[path = "fft/tests/checks.rs"]
mod checks;
