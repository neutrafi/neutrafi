//! Impulse-response analysis: direct-arrival detection, magnitude response,
//! fractional-octave smoothing, frequency-dependent windowing (FDW), Schroeder
//! RT60 and an SNR estimate.
//!
//! All routines are deterministic and operate on `f64` samples. They are
//! analysis-only: nothing here allocates in an audio callback or touches a
//! device.
use crate::fft::{self};

mod decay;
mod direct;
mod snr;
mod spectrum;
#[cfg(test)]
mod tests;

pub use decay::{rt60_bands, rt60_from_ir, schroeder_edc_db, Rt60Band, Rt60Result};
pub use direct::{detect_direct, frequency_dependent_window, window_direct_sound, DirectSound};
pub use snr::{band_snr, estimate_snr_db, BandSnr, BAND_SNR_MIN_DB};
pub use spectrum::{
    fractional_octave_smoothing, log_frequencies, magnitude_spectrum, reference_level_db,
    smoothed_file_curve, MagnitudeSpectrum,
};

/// Combined analysis for the bench and UI preview.
#[derive(Clone, Debug)]
pub struct IrAnalysis {
    /// Direct-sound estimate.
    pub direct: DirectSound,
    /// Broadband RT60.
    pub rt60: Option<Rt60Result>,
    /// Pre-arrival SNR estimate.
    pub snr_db: Option<f64>,
    /// Unwindowed magnitude spectrum.
    pub magnitude: MagnitudeSpectrum,
}

/// Run direct detection, magnitude spectrum, RT60 and SNR in one call.
pub fn analyze(ir: &[f64], sample_rate: u32) -> Result<IrAnalysis, AnalysisError> {
    let direct = detect_direct(ir).ok_or(AnalysisError::EmptyImpulseResponse)?;
    let magnitude = magnitude_spectrum(ir, sample_rate)?;
    let rt60 = rt60_from_ir(ir, sample_rate);
    let snr_db = estimate_snr_db(ir, sample_rate, direct.peak_index);
    Ok(IrAnalysis {
        direct,
        rt60,
        snr_db,
        magnitude,
    })
}

/// Errors from impulse-response analysis.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum AnalysisError {
    #[error("impulse response must not be empty")]
    EmptyImpulseResponse,
    #[error("sample rate must be between 8000 and 384000 Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("window length must be at least one sample")]
    EmptyWindow,
    #[error("onset index {0} is outside the impulse response")]
    InvalidOnset(usize),
    #[error("cycles must be finite and between 1 and 50 (got {0})")]
    InvalidCycles(f64),
    #[error("frequency must be finite, positive and below Nyquist (got {0} Hz)")]
    InvalidFrequency(f64),
    #[error("fractional-octave denominator must be between 1 and 48 (got {0})")]
    InvalidFraction(f64),
    #[error("expected {frequencies} frequencies and {values} values")]
    MismatchedLengths { frequencies: usize, values: usize },
    #[error("frequencies must be strictly increasing and positive")]
    NonIncreasingFrequencies,
    #[error("response contains a non-finite value")]
    NonFiniteValue,
    #[error("{0}")]
    Fft(#[from] fft::FftError),
}
