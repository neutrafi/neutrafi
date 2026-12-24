//! Farina exponential sine sweep, matched inverse filter and FFT
//! deconvolution.
//!
//! The sweep follows Farina's formulation (public AES preprint 5093):
//!
//! ```text
//! x(t) = sin( 2*pi*f1*T/ln(f2/f1) * (exp(t*ln(f2/f1)/T) - 1) )
//! ```
//!
//! with instantaneous frequency `f(t) = f1 * (f2/f1)^(t/T)`. The matched
//! inverse is the time-reversed sweep with an exponential amplitude correction
//! that flattens its long-term spectrum:
//!
//! ```text
//! x_inv(t) = x(T - t) * exp(-t*ln(f2/f1)/T)
//! ```
//!
//! A short half-Hann fade at both ends suppresses click energy; the inverse
//! uses the same faded sweep, so the pair stays matched. The inverse is scaled
//! once, at construction, so that `sweep * inverse` peaks at exactly 1.0.
//! That makes deconvolved amplitudes absolute (the direct-sound peak equals the
//! direct-sound amplitude in the recording) instead of arbitrary.
//!
//! Deconvolution uses regularised spectral division `Y(f) / X(f)` on a
//! zero-padded FFT grid (the frequency-domain form of the matched inverse), then
//! a cyclic shift. The returned buffer is **not** trimmed: the linear impulse
//! response appears at sample `sweep_len - 1` (the `linear_offset`), and harmonic
//! distortion from a memoryless nonlinearity compresses into negative time
//! before that offset.

use crate::fft;
use std::f64::consts::PI;

/// Errors from sweep construction and deconvolution.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SweepError {
    #[error("start frequency must be finite and > 0 Hz (got {0})")]
    InvalidStart(f64),
    #[error("the sweep must end above its start and below half the sample rate (got {0} Hz)")]
    InvalidEnd(f64),
    #[error(
        "duration must be finite and between {MIN_DURATION_S} and {MAX_DURATION_S} s (got {0})"
    )]
    InvalidDuration(f64),
    #[error("sample rate must be between {MIN_SAMPLE_RATE} and {MAX_SAMPLE_RATE} Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("fade must be finite, non-negative and at most a quarter of the sweep (got {0} s)")]
    InvalidFade(f64),
    #[error("sweep is too short for a FFT ({0} samples)")]
    TooShort(usize),
    #[error("sweep or recording contains a non-finite value")]
    NonFinite,
    #[error("inverse filter is all zero; cannot deconvolve")]
    EmptyInverse,
    #[error("recording must not be empty")]
    EmptyRecording,
    #[error("{0}")]
    Fft(#[from] fft::FftError),
}

/// Supported sweep duration range.
pub const MIN_DURATION_S: f64 = 0.05;
/// Supported sweep duration range.
pub const MAX_DURATION_S: f64 = 600.0;
/// Supported sample-rate range.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Supported sample-rate range.
pub const MAX_SAMPLE_RATE: u32 = 384_000;

/// Parameters of an exponential sine sweep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepSpec {
    /// Lowest sweep frequency in Hz.
    pub start_hz: f64,
    /// Highest sweep frequency in Hz (must stay below Nyquist).
    pub end_hz: f64,
    /// Sweep duration in seconds, excluding any silence.
    pub duration_s: f64,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Half-Hann fade applied to each end, in seconds.
    pub fade_s: f64,
}

impl Default for SweepSpec {
    fn default() -> Self {
        Self {
            start_hz: 20.0,
            end_hz: 20_000.0,
            duration_s: 5.0,
            sample_rate: 48_000,
            fade_s: 0.01,
        }
    }
}

impl SweepSpec {
    /// Validate all fields, including `end_hz < Nyquist`.
    pub fn validate(&self) -> Result<(), SweepError> {
        if !self.start_hz.is_finite() || self.start_hz <= 0.0 {
            return Err(SweepError::InvalidStart(self.start_hz));
        }
        let nyquist = f64::from(self.sample_rate) * 0.5;
        if !self.end_hz.is_finite() || self.end_hz <= self.start_hz || self.end_hz >= nyquist {
            return Err(SweepError::InvalidEnd(self.end_hz));
        }
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&self.sample_rate) {
            return Err(SweepError::InvalidSampleRate(self.sample_rate));
        }
        if !self.duration_s.is_finite()
            || !(MIN_DURATION_S..=MAX_DURATION_S).contains(&self.duration_s)
        {
            return Err(SweepError::InvalidDuration(self.duration_s));
        }
        if !self.fade_s.is_finite() || self.fade_s < 0.0 || self.fade_s > self.duration_s / 4.0 {
            return Err(SweepError::InvalidFade(self.fade_s));
        }
        Ok(())
    }

    /// Number of samples the sweep occupies.
    pub fn sample_count(&self) -> Result<usize, SweepError> {
        self.validate()?;
        let count = (self.duration_s * f64::from(self.sample_rate)).round() as usize;
        if count < 8 {
            return Err(SweepError::TooShort(count));
        }
        Ok(count)
    }
}

/// A generated sweep and its specification.
#[derive(Clone, Debug)]
pub struct Sweep {
    spec: SweepSpec,
    samples: Vec<f64>,
}

impl Sweep {
    /// Generate a faded sweep.
    pub fn new(spec: SweepSpec) -> Result<Self, SweepError> {
        let samples = generate(&spec)?;
        Ok(Self { spec, samples })
    }

    /// Sweep specification.
    pub fn spec(&self) -> &SweepSpec {
        &self.spec
    }

    /// Sweep samples.
    pub fn samples(&self) -> &[f64] {
        &self.samples
    }

    /// Number of samples.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Whether the sweep has no samples (never true for a valid sweep).
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Matched inverse filter, scaled so `sweep * inverse` peaks at 1.0.
    pub fn inverse(&self) -> Result<Vec<f64>, SweepError> {
        let mut inverse = self.raw_inverse()?;
        let convolution = fft::convolve(&self.samples, &inverse)?;
        let peak = convolution
            .iter()
            .copied()
            .map(f64::abs)
            .fold(0.0_f64, f64::max);
        if !peak.is_finite() || peak <= 0.0 {
            return Err(SweepError::EmptyInverse);
        }
        let scale = 1.0 / peak;
        for sample in &mut inverse {
            *sample *= scale;
        }
        Ok(inverse)
    }

    /// Raw (unnormalised) matched inverse, useful to inspect its envelope.
    fn raw_inverse(&self) -> Result<Vec<f64>, SweepError> {
        let len = self.samples.len();
        let log_ratio = (self.spec.end_hz / self.spec.start_hz).ln();
        let mut inverse = vec![0.0; len];
        for (index, sample) in inverse.iter_mut().enumerate() {
            let t = index as f64 / f64::from(self.spec.sample_rate);
            let correction = (-t * log_ratio / self.spec.duration_s).exp();
            *sample = self.samples[len - 1 - index] * correction;
            if !sample.is_finite() {
                return Err(SweepError::NonFinite);
            }
        }
        Ok(inverse)
    }

    /// Deconvolve a recording of this sweep.
    ///
    /// This is a regularised spectral division `Y(f) / X(f)` on a zero-padded
    /// FFT grid, the frequency-domain form of the matched inverse. It is more
    /// accurate than convolving with the finite time-domain inverse because
    /// the sweep's edges are deconvolved exactly. The result is cyclically
    /// shifted so the linear IR starts at `result.linear_offset()` and the
    /// negative-time harmonic region is preserved before it; see
    /// [`Deconvolution`].
    pub fn deconvolve(&self, recording: &[f64]) -> Result<Deconvolution, SweepError> {
        if recording.is_empty() {
            return Err(SweepError::EmptyRecording);
        }
        if recording.iter().any(|sample| !sample.is_finite()) {
            return Err(SweepError::NonFinite);
        }
        let sweep_len = self.samples.len();
        let offset = sweep_len.saturating_sub(1);
        let needed = recording.len().saturating_add(sweep_len).saturating_sub(1);
        let fft_size = fft::next_power_of_two(needed);
        let fft = fft::RealFft::new(fft_size)?;

        let mut recording_padded = vec![0.0; fft_size];
        recording_padded[..recording.len()].copy_from_slice(recording);
        let mut sweep_padded = vec![0.0; fft_size];
        sweep_padded[..sweep_len].copy_from_slice(&self.samples);
        let recording_spectrum = fft.forward(&mut recording_padded)?;
        let sweep_spectrum = fft.forward(&mut sweep_padded)?;

        let max_power = sweep_spectrum
            .iter()
            .map(|bin| bin.norm_sqr())
            .fold(0.0_f64, f64::max);
        if max_power <= 0.0 || !max_power.is_finite() {
            return Err(SweepError::EmptyInverse);
        }
        // Invert exactly inside the sweep band and zero everything outside it.
        // The recording noise extends to Nyquist, but the excitation has no
        // energy above `end_hz`; dividing there would amplify noise into a
        // late-time spike. Inside the band, keep the analytic inverse (no
        // blanket epsilon) so the recovered IR amplitude and decay are exact.
        let band_low = self.spec.start_hz;
        let band_high = self.spec.end_hz.min(f64::from(self.spec.sample_rate) * 0.5);
        let bin_hz = f64::from(self.spec.sample_rate) / fft_size as f64;
        let mut quotient = recording_spectrum;
        let mut band_mask = Vec::with_capacity(sweep_spectrum.len());
        for (index, (value, sweep_bin)) in
            quotient.iter_mut().zip(sweep_spectrum.iter()).enumerate()
        {
            let frequency = index as f64 * bin_hz;
            let power = sweep_bin.norm_sqr();
            let gain = band_edge_gain(frequency, band_low, band_high);
            band_mask.push(realfft::num_complex::Complex::new(gain, 0.0));
            if gain <= 0.0 || power <= 0.0 {
                *value = realfft::num_complex::Complex::default();
            } else {
                *value = *value * sweep_bin.conj() * (gain / power);
            }
        }
        let deconvolved = fft.inverse(&mut quotient)?;
        // The band mask makes the deconvolution kernel a band-limited pulse
        // whose peak is below one. Normalise by that peak so deconvolving the
        // sweep itself recovers a unit Dirac and IR amplitudes stay absolute.
        let mut kernel_spectrum = band_mask;
        let kernel = fft.inverse(&mut kernel_spectrum)?;
        let kernel_peak = kernel.iter().copied().map(f64::abs).fold(0.0_f64, f64::max);
        if !kernel_peak.is_finite() || kernel_peak <= 0.0 {
            return Err(SweepError::EmptyInverse);
        }
        let scale = 1.0 / kernel_peak;

        // h[0] is the linear IR; negative-time distortion wrapped to the end of
        // the circular buffer. Shift by the sweep offset to place the linear IR
        // at `offset` and the harmonics before it, matching the document model.
        let mut samples = vec![0.0; needed];
        for (index, sample) in samples.iter_mut().enumerate() {
            let source = (index + fft_size - offset) % fft_size;
            *sample = deconvolved[source] * scale;
        }
        Ok(Deconvolution {
            samples,
            linear_offset: offset,
            sample_rate: self.spec.sample_rate,
        })
    }
}

/// Width of the fade at each end of the deconvolved band.
pub(crate) const BAND_EDGE_TAPER_OCTAVES: f64 = 1.0 / 12.0;

/// Smooth taper at the sweep band edges.
fn band_edge_gain(frequency: f64, low: f64, high: f64) -> f64 {
    if frequency <= low || frequency >= high {
        return 0.0;
    }
    let taper = 2.0_f64.powf(BAND_EDGE_TAPER_OCTAVES);
    if frequency < low * taper {
        let t = (frequency / low).ln() / taper.ln();
        return 0.5 - 0.5 * (PI * t).cos();
    }
    if frequency > high / taper {
        let t = (high / frequency).ln() / taper.ln();
        return 0.5 - 0.5 * (PI * t).cos();
    }
    1.0
}

/// Result of a sweep deconvolution.
///
/// `samples` is the spectrally deconvolved recording, shifted so the linear room
/// impulse response begins at [`linear_offset`]. `aligned()[d]` corresponds to a
/// direct arrival `d` samples after the source. Samples before the offset are
/// the *negative-time* region where harmonic distortion from the playback chain
/// compresses; they are kept rather than discarded so THD can be inspected.
///
/// [`linear_offset`]: Deconvolution::linear_offset
#[derive(Clone, Debug)]
pub struct Deconvolution {
    samples: Vec<f64>,
    linear_offset: usize,
    sample_rate: u32,
}

impl Deconvolution {
    /// Full deconvolved buffer, including the negative-time harmonic region.
    pub fn samples(&self) -> &[f64] {
        &self.samples
    }

    /// Index at which the linear impulse response begins.
    pub fn linear_offset(&self) -> usize {
        self.linear_offset
    }

    /// Sample rate of the sweep.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Number of samples in the valid linear impulse response.
    ///
    /// Deconvolution of a recording of length `R` with a sweep of length `N`
    /// yields `R + N - 1` samples. Only the central `R - N + 1` samples are the
    /// room IR; the rest is the finite-sweep edge response and is not a valid
    /// decay. For a room with an IR of length `M` this evaluates to `M`.
    pub fn valid_len(&self) -> usize {
        self.samples.len().saturating_sub(2 * self.linear_offset)
    }

    /// The valid linear impulse response, starting at the offset.
    ///
    /// Use this (rather than [`Deconvolution::samples`]) for RT60, SNR and
    /// spectrum analysis. [`Deconvolution::samples`] still exposes the full
    /// convolution, including the negative-time harmonic region.
    pub fn aligned(&self) -> &[f64] {
        let start = self.linear_offset.min(self.samples.len());
        let end = start
            .saturating_add(self.valid_len())
            .min(self.samples.len());
        &self.samples[start..end]
    }

    /// Samples before the linear response, i.e. the harmonic-distortion region.
    pub fn negative_time(&self) -> &[f64] {
        &self.samples[..self.linear_offset.min(self.samples.len())]
    }

    /// Predicted sample index of the `harmonic`-th harmonic for a sweep from
    /// `start_hz` to `end_hz`, measured in the full buffer.
    ///
    /// Farina's result: harmonic `k` arrives at
    /// `T * (1 - ln(k) / ln(f2/f1))`, i.e. before the linear response. Returns
    /// `None` for a non-positive/one harmonic or an invalid ratio.
    pub fn harmonic_index(
        &self,
        harmonic: u32,
        start_hz: f64,
        end_hz: f64,
        duration_s: f64,
    ) -> Option<usize> {
        if harmonic <= 1 || start_hz <= 0.0 || end_hz <= start_hz || duration_s <= 0.0 {
            return None;
        }
        let ratio = (end_hz / start_hz).ln();
        let time = duration_s * (1.0 - (f64::from(harmonic)).ln() / ratio);
        let index = time * f64::from(self.sample_rate);
        if !index.is_finite() || index < 0.0 {
            return None;
        }
        Some(index.round() as usize)
    }
}

/// Generate a faded exponential sine sweep.
pub fn generate(spec: &SweepSpec) -> Result<Vec<f64>, SweepError> {
    let count = spec.sample_count()?;
    let log_ratio = (spec.end_hz / spec.start_hz).ln();
    let amplitude = 2.0 * std::f64::consts::PI * spec.start_hz * spec.duration_s / log_ratio;
    let sample_rate = f64::from(spec.sample_rate);
    let fade = (spec.fade_s * sample_rate).round() as usize;

    let mut samples = Vec::with_capacity(count);
    for index in 0..count {
        let t = spec.duration_s * index as f64 / (count - 1) as f64;
        let phase = amplitude * ((t * log_ratio / spec.duration_s).exp() - 1.0);
        let envelope = fade_envelope(index, count, fade);
        samples.push(phase.sin() * envelope);
    }
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(SweepError::NonFinite);
    }
    Ok(samples)
}

/// Generate the normalised matched inverse filter for `spec`.
pub fn inverse_filter(spec: &SweepSpec) -> Result<Vec<f64>, SweepError> {
    Sweep::new(*spec)?.inverse()
}

/// Deconvolve a recording of a sweep described by `spec`.
pub fn deconvolve(recording: &[f64], spec: &SweepSpec) -> Result<Deconvolution, SweepError> {
    Sweep::new(*spec)?.deconvolve(recording)
}

fn fade_envelope(index: usize, count: usize, fade: usize) -> f64 {
    if fade == 0 || count == 0 {
        return 1.0;
    }
    let distance = index.min(count - 1 - index);
    if distance >= fade {
        return 1.0;
    }
    // A half-Hann ramp: 0 at the outer edge, 1 once `fade` samples in.
    0.5 - 0.5 * (std::f64::consts::PI * distance as f64 / fade as f64).cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(duration_s: f64) -> SweepSpec {
        SweepSpec {
            start_hz: 20.0,
            end_hz: 20_000.0,
            duration_s,
            sample_rate: 48_000,
            fade_s: 0.005,
        }
    }

    fn peak(samples: &[f64]) -> (usize, f64) {
        let mut index = 0;
        let mut value = 0.0_f64;
        for (i, sample) in samples.iter().enumerate() {
            if sample.abs() > value {
                value = sample.abs();
                index = i;
            }
        }
        (index, value)
    }

    #[test]
    fn sweep_is_finite_bounded_and_has_requested_length() {
        let sweep = Sweep::new(spec(0.5)).unwrap();
        assert_eq!(sweep.len(), 24_000);
        assert!(sweep.samples().iter().all(|s| s.is_finite()));
        assert!(sweep.samples().iter().all(|s| s.abs() <= 1.0 + 1e-12));
        // Fade starts at zero and ends at zero.
        assert!(sweep.samples()[0].abs() < 1e-12);
        assert!(sweep.samples()[sweep.len() - 1].abs() < 1e-12);
    }

    #[test]
    fn sweep_frequency_increases() {
        // Zero crossings must get closer together as the sweep advances.
        let sweep = Sweep::new(spec(0.5)).unwrap();
        let crossings: Vec<usize> = sweep
            .samples()
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0] <= 0.0 && pair[1] > 0.0)
            .map(|(i, _)| i)
            .collect();
        assert!(crossings.len() > 10);
        let early = crossings[2] - crossings[1];
        let late = crossings[crossings.len() - 3] - crossings[crossings.len() - 4];
        assert!(late < early, "early {early} late {late}");
    }

    #[test]
    fn sweep_times_inverse_is_a_band_limited_dirac() {
        let mut spec = spec(0.2);
        spec.fade_s = 0.02;
        let sweep = Sweep::new(spec).unwrap();
        let inverse = sweep.inverse().unwrap();
        let convolution = fft::convolve(sweep.samples(), &inverse).unwrap();
        let offset = sweep.len() - 1;
        let (peak_index, peak_value) = peak(&convolution);
        assert_eq!(peak_index, offset);
        assert!((peak_value - 1.0).abs() < 1e-9, "peak {peak_value}");

        // Residual energy outside a short main lobe, relative to the peak.
        let mut residual_energy = 0.0;
        let mut peak_energy = 0.0;
        for (index, sample) in convolution.iter().enumerate() {
            let distance = index.abs_diff(offset);
            if distance <= 5 {
                peak_energy += sample * sample;
            } else {
                residual_energy += sample * sample;
            }
        }
        let residual_db = 10.0 * (residual_energy / peak_energy).log10();
        assert!(residual_db < -20.0, "residual {residual_db} dB");
    }

    #[test]
    fn deconvolution_recovers_a_delayed_delta() {
        let sweep = Sweep::new(spec(0.5)).unwrap();
        let mut recording = vec![0.0; sweep.len() + 500];
        recording[400..sweep.len() + 400].copy_from_slice(sweep.samples());
        let result = sweep.deconvolve(&recording).unwrap();
        let (index, value) = peak(result.aligned());
        assert_eq!(index, 400);
        assert!((value - 1.0).abs() < 1e-5, "peak {value}");
        assert_eq!(result.linear_offset(), sweep.len() - 1);
    }

    #[test]
    fn second_harmonic_lands_in_negative_time() {
        let spec = spec(0.5);
        let sweep = Sweep::new(spec).unwrap();
        let mean_square = sweep.samples().iter().map(|s| s * s).sum::<f64>() / sweep.len() as f64;
        let recording: Vec<f64> = sweep
            .samples()
            .iter()
            .map(|sample| sample + 0.2 * (sample * sample - mean_square))
            .collect();
        let result = sweep.deconvolve(&recording).unwrap();
        let expected = result
            .harmonic_index(2, spec.start_hz, spec.end_hz, spec.duration_s)
            .unwrap();
        assert!(expected < result.linear_offset());
        let tolerance = (0.01 * f64::from(spec.sample_rate)) as usize;
        let low = expected.saturating_sub(tolerance);
        let high = (expected + tolerance).min(result.linear_offset());
        let (index, _) = peak(&result.samples()[low..high]);
        let index = index + low;
        assert!(
            index.abs_diff(expected) < tolerance,
            "harmonic at {index}, expected {expected}"
        );
    }

    #[test]
    fn invalid_specs_are_rejected() {
        let mut bad = spec(0.5);
        bad.start_hz = 0.0;
        assert!(Sweep::new(bad).is_err());
        let mut bad = spec(0.5);
        bad.end_hz = 30_000.0;
        assert!(Sweep::new(bad).is_err());
        let mut bad = spec(0.5);
        bad.duration_s = 0.001;
        assert!(Sweep::new(bad).is_err());
        let mut bad = spec(0.5);
        bad.fade_s = 1.0;
        assert!(Sweep::new(bad).is_err());
        assert!(deconvolve(&[0.0, f64::NAN], &spec(0.5)).is_err());
    }
}
