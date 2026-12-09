//! Impulse-response analysis: direct-arrival detection, magnitude response,
//! fractional-octave smoothing, frequency-dependent windowing (FDW), Schroeder
//! RT60 and an SNR estimate.
//!
//! All routines are deterministic and operate on `f64` samples. They are
//! analysis-only: nothing here allocates in an audio callback or touches a
//! device.

use crate::fft::{self, RealFft};
use std::f64::consts::PI;

/// Result of direct-sound detection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectSound {
    /// Absolute-peak sample index.
    pub peak_index: usize,
    /// Sub-sample delay estimated by parabolic interpolation of the peak.
    pub delay_samples: f64,
    /// First sample within 20 dB of the peak (a conservative onset marker).
    pub onset_index: usize,
    /// Peak amplitude (`|h|max`).
    pub peak_amplitude: f64,
    /// Peak amplitude in dBFS-style dB (`20 log10(peak)`).
    pub peak_db: f64,
}

/// One-third-octave (or other fractional-octave) magnitude spectrum.
#[derive(Clone, Debug)]
pub struct MagnitudeSpectrum {
    sample_rate: u32,
    fft_size: usize,
    bins_db: Vec<f64>,
}

impl MagnitudeSpectrum {
    /// Sample rate used for the transform.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// FFT size (number of time samples).
    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    /// Number of one-sided bins.
    pub fn len(&self) -> usize {
        self.bins_db.len()
    }

    /// Whether the spectrum has no bins.
    pub fn is_empty(&self) -> bool {
        self.bins_db.is_empty()
    }

    /// Frequency of one-sided bin `index`.
    pub fn bin_frequency(&self, index: usize) -> Option<f64> {
        if index >= self.bins_db.len() {
            return None;
        }
        Some(index as f64 * f64::from(self.sample_rate) / self.fft_size as f64)
    }

    /// Magnitude in dB at one-sided bin `index`.
    pub fn bin_db(&self, index: usize) -> Option<f64> {
        self.bins_db.get(index).copied()
    }

    /// Magnitude in dB at an arbitrary frequency, linearly interpolated between
    /// bins. Returns `None` outside `[0, Nyquist]`.
    pub fn at(&self, frequency_hz: f64) -> Option<f64> {
        if !frequency_hz.is_finite() || frequency_hz < 0.0 {
            return None;
        }
        let nyquist = f64::from(self.sample_rate) * 0.5;
        if frequency_hz > nyquist || self.bins_db.len() < 2 {
            return None;
        }
        let position = frequency_hz / f64::from(self.sample_rate) * self.fft_size as f64;
        let lower = position.floor() as usize;
        if lower + 1 >= self.bins_db.len() {
            return self.bins_db.last().copied();
        }
        let fraction = position - lower as f64;
        let a = self.bins_db[lower];
        let b = self.bins_db[lower + 1];
        Some(a + (b - a) * fraction)
    }

    /// Magnitude curve on a logarithmic frequency grid, clipped to `[min, max]`
    /// and the Nyquist limit. Returns `(frequency_hz, db)` pairs.
    pub fn log_curve(&self, min_hz: f64, max_hz: f64, points: usize) -> Vec<(f64, f64)> {
        if points < 2 || !min_hz.is_finite() || !max_hz.is_finite() || min_hz <= 0.0 {
            return Vec::new();
        }
        let nyquist = f64::from(self.sample_rate) * 0.5;
        let high = max_hz.min(nyquist * 0.999);
        if high <= min_hz {
            return Vec::new();
        }
        let log_low = min_hz.ln();
        let log_high = high.ln();
        (0..points)
            .filter_map(|index| {
                let t = index as f64 / (points - 1) as f64;
                let hz = (log_low + (log_high - log_low) * t).exp();
                self.at(hz).map(|db| (hz, db))
            })
            .collect()
    }

    /// Curve normalised to 0 dB at `reference_hz`, or `None` if the reference
    /// is outside the spectrum or the curve is empty.
    pub fn normalized_log_curve(
        &self,
        min_hz: f64,
        max_hz: f64,
        points: usize,
        reference_hz: f64,
    ) -> Option<Vec<(f64, f64)>> {
        let reference = self.at(reference_hz)?;
        let curve = self.log_curve(min_hz, max_hz, points);
        if curve.is_empty() {
            return None;
        }
        Some(
            curve
                .into_iter()
                .map(|(hz, db)| (hz, db - reference))
                .collect(),
        )
    }

    /// Find the strongest local peak within `tolerance_hz` of `center_hz` and
    /// refine it by parabolic interpolation. Returns the refined frequency.
    pub fn peak_near(&self, center_hz: f64, tolerance_hz: f64) -> Option<f64> {
        if !center_hz.is_finite() || !tolerance_hz.is_finite() || tolerance_hz <= 0.0 {
            return None;
        }
        let low = (center_hz - tolerance_hz).max(0.0);
        let high = center_hz + tolerance_hz;
        let mut best_index = None;
        let mut best_db = f64::NEG_INFINITY;
        for (index, db) in self.bins_db.iter().enumerate() {
            let Some(frequency) = self.bin_frequency(index) else {
                continue;
            };
            if frequency < low || frequency > high {
                continue;
            }
            if *db > best_db {
                best_db = *db;
                best_index = Some(index);
            }
        }
        let index = best_index?;
        if index == 0 || index + 1 >= self.bins_db.len() {
            return self.bin_frequency(index);
        }
        let left = self.bins_db[index - 1];
        let center = self.bins_db[index];
        let right = self.bins_db[index + 1];
        let denominator = left - 2.0 * center + right;
        let offset = if denominator.abs() > 1e-12 {
            (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let spacing = f64::from(self.sample_rate) / self.fft_size as f64;
        Some((index as f64 + offset) * spacing)
    }
}

/// Compute a magnitude spectrum from an impulse response.
///
/// The IR is zero-padded to the next power of two (at least 2048). No window is
/// applied, so axial modes are not broadened; use
/// [`frequency_dependent_window`] or [`window_direct_sound`] first when
/// reflection-free analysis is wanted.
pub fn magnitude_spectrum(
    ir: &[f64],
    sample_rate: u32,
) -> Result<MagnitudeSpectrum, AnalysisError> {
    if ir.is_empty() {
        return Err(AnalysisError::EmptyImpulseResponse);
    }
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(AnalysisError::InvalidSampleRate(sample_rate));
    }
    let fft_size = fft::next_power_of_two(ir.len().max(2048));
    let mut spectrum = fft::spectrum(ir, fft_size)?;
    // The DC bin carries no useful room information and can dominate a
    // non-zero-mean IR; remove it before reporting.
    if let Some(dc) = spectrum.first_mut() {
        dc.re = 0.0;
        dc.im = 0.0;
    }
    let bins_db = spectrum
        .into_iter()
        .map(|bin| {
            let magnitude = bin.norm();
            if magnitude > 0.0 && magnitude.is_finite() {
                20.0 * magnitude.log10()
            } else {
                -200.0
            }
        })
        .collect();
    Ok(MagnitudeSpectrum {
        sample_rate,
        fft_size,
        bins_db,
    })
}

/// Detect the direct sound as the largest absolute peak, with a sub-sample
/// estimate and a conservative onset marker.
///
/// The peak is the right choice for a synthetic or windowed room IR; for a
/// heavily reverberant recording the direct path is normally still the largest
/// arrival. Returns `None` for an empty, silent or non-finite IR.
pub fn detect_direct(ir: &[f64]) -> Option<DirectSound> {
    let mut peak_index = 0_usize;
    let mut peak_amplitude = 0.0_f64;
    for (index, sample) in ir.iter().enumerate() {
        let magnitude = sample.abs();
        if magnitude > peak_amplitude {
            peak_amplitude = magnitude;
            peak_index = index;
        }
    }
    if !peak_amplitude.is_finite() || peak_amplitude <= 0.0 {
        return None;
    }
    let delay_samples = refine_peak(ir, peak_index, peak_amplitude);
    let threshold = peak_amplitude * 0.1;
    let mut onset_index = peak_index;
    for (index, sample) in ir.iter().enumerate().take(peak_index) {
        if sample.abs() >= threshold {
            onset_index = index;
            break;
        }
    }
    Some(DirectSound {
        peak_index,
        delay_samples,
        onset_index,
        peak_amplitude,
        peak_db: 20.0 * peak_amplitude.log10(),
    })
}

fn refine_peak(ir: &[f64], index: usize, peak: f64) -> f64 {
    if index == 0 || index + 1 >= ir.len() {
        return index as f64;
    }
    let left = ir[index - 1].abs();
    let right = ir[index + 1].abs();
    if left > peak || right > peak {
        return index as f64;
    }
    let denominator = left - 2.0 * peak + right;
    let offset = if denominator.abs() > 1e-15 {
        (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    index as f64 + offset
}

/// Apply a Tukey (tapered rectangular) window from `onset_index` for
/// `length_samples`, zeroing everything outside.
///
/// This is the direct-sound window: it keeps the first arrival and rejects the
/// later reverberant tail. A 20 % cosine taper is used at each end.
pub fn window_direct_sound(
    ir: &[f64],
    onset_index: usize,
    length_samples: usize,
) -> Result<Vec<f64>, AnalysisError> {
    if ir.is_empty() {
        return Err(AnalysisError::EmptyImpulseResponse);
    }
    if length_samples == 0 {
        return Err(AnalysisError::EmptyWindow);
    }
    let start = onset_index.min(ir.len());
    let end = start.saturating_add(length_samples).min(ir.len());
    let mut windowed = vec![0.0; ir.len()];
    if end <= start {
        return Ok(windowed);
    }
    let len = end - start;
    let taper = ((len as f64 * 0.2).round() as usize).clamp(1, len);
    for index in start..end {
        let position = index - start;
        // The IR is zero before the onset, so the window can start at unity;
        // taper only the far end to reject reflections without attenuating the
        // direct arrival.
        let gain = if position + taper >= len {
            0.5 - 0.5 * (PI * (len - 1 - position) as f64 / taper as f64).cos()
        } else {
            1.0
        };
        windowed[index] = ir[index] * gain;
    }
    Ok(windowed)
}

/// Apply a frequency-dependent window (FDW).
///
/// The IR is split into one-third-octave bands in the frequency domain, each
/// band is windowed in time with a length of `cycles / centre_frequency`
/// seconds, and the bands are summed. Low frequencies therefore keep a long
/// window (modal decay) while high frequencies are truncated early (reflection
/// rejection). A Tukey-like taper turns the window down over its final 20 %.
///
/// Frequencies outside 20 Hz … min(20 kHz, Nyquist) are discarded, so the result
/// is band-limited by construction.
pub fn frequency_dependent_window(
    ir: &[f64],
    sample_rate: u32,
    onset_index: usize,
    cycles: f64,
) -> Result<Vec<f64>, AnalysisError> {
    if ir.is_empty() {
        return Err(AnalysisError::EmptyImpulseResponse);
    }
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(AnalysisError::InvalidSampleRate(sample_rate));
    }
    if !cycles.is_finite() || !(1.0..=50.0).contains(&cycles) {
        return Err(AnalysisError::InvalidCycles(cycles));
    }
    if onset_index >= ir.len() {
        return Err(AnalysisError::InvalidOnset(onset_index));
    }
    let fft_size = fft::next_power_of_two(ir.len().max(2048));
    let fft = RealFft::new(fft_size)?;
    let mut input = vec![0.0; fft_size];
    input[..ir.len()].copy_from_slice(ir);
    let spectrum = fft.forward(&mut input)?;

    let nyquist = f64::from(sample_rate) * 0.5;
    let f_min = 20.0_f64;
    let f_max = 20_000.0_f64.min(nyquist * 0.999);
    if f_max <= f_min {
        return Err(AnalysisError::InvalidSampleRate(sample_rate));
    }
    let ratio = 2.0_f64.powf(1.0 / 3.0);
    let bin_count = spectrum.len();
    let mut output = vec![0.0; fft_size];
    let mut low = f_min;
    while low < f_max {
        let high = (low * ratio).min(f_max);
        let center = (low * high).sqrt();
        let mut band = spectrum.clone();
        for (index, bin) in band.iter_mut().enumerate() {
            let frequency = index as f64 * f64::from(sample_rate) / fft_size as f64;
            if frequency < low || frequency >= high || index >= bin_count {
                *bin = realfft::num_complex::Complex::default();
            }
        }
        let band_samples = fft.inverse(&mut band)?;
        let window_len = ((cycles * f64::from(sample_rate) / center).round() as usize)
            .max(8)
            .min(fft_size - onset_index);
        let taper_start = (window_len as f64 * 0.8) as usize;
        for (offset, sample) in band_samples[onset_index..]
            .iter()
            .take(window_len)
            .enumerate()
        {
            let gain = if offset < taper_start {
                1.0
            } else {
                let span = (window_len - taper_start).max(1) as f64;
                0.5 + 0.5 * (PI * (offset - taper_start) as f64 / span).cos()
            };
            output[onset_index + offset] += sample * gain;
        }
        low = high;
    }
    output.truncate(ir.len());
    Ok(output)
}

/// Fractional-octave smoothing of a magnitude response.
///
/// Averaging is done in the power domain over a rectangular window in
/// log-frequency, which avoids the bias of averaging dB values. `fraction` is
/// the denominator: 3 is one-third octave, 6 is one-sixth, 48 is 1/48.
pub fn fractional_octave_smoothing(
    frequencies_hz: &[f64],
    db: &[f64],
    fraction: f64,
) -> Result<Vec<f64>, AnalysisError> {
    if frequencies_hz.len() != db.len() {
        return Err(AnalysisError::MismatchedLengths {
            frequencies: frequencies_hz.len(),
            values: db.len(),
        });
    }
    if frequencies_hz.is_empty() {
        return Ok(Vec::new());
    }
    if !fraction.is_finite() || !(1.0..=48.0).contains(&fraction) {
        return Err(AnalysisError::InvalidFraction(fraction));
    }
    if frequencies_hz.windows(2).any(|pair| {
        !pair[0].is_finite() || !pair[1].is_finite() || pair[0] <= 0.0 || pair[1] <= pair[0]
    }) {
        return Err(AnalysisError::NonIncreasingFrequencies);
    }
    if db.iter().any(|value| !value.is_finite()) {
        return Err(AnalysisError::NonFiniteValue);
    }

    let log_frequencies: Vec<f64> = frequencies_hz.iter().map(|hz| hz.ln()).collect();
    let half_width = (2.0_f64).ln() / (2.0 * fraction);
    let mut smoothed = Vec::with_capacity(db.len());
    for (index, center) in log_frequencies.iter().enumerate() {
        let low = center - half_width;
        let high = center + half_width;
        let mut weighted_power = 0.0;
        let mut weight_sum = 0.0;
        for other in 0..log_frequencies.len() {
            let point = log_frequencies[other];
            let lower_edge = if other == 0 {
                point - (log_frequencies[1] - point) / 2.0
            } else {
                (log_frequencies[other - 1] + point) / 2.0
            };
            let upper_edge = if other + 1 == log_frequencies.len() {
                point + (point - log_frequencies[other - 1]) / 2.0
            } else {
                (point + log_frequencies[other + 1]) / 2.0
            };
            let overlap = upper_edge.min(high) - lower_edge.max(low);
            if overlap <= 0.0 {
                continue;
            }
            weighted_power += overlap * 10.0_f64.powf(db[other] / 10.0);
            weight_sum += overlap;
        }
        smoothed.push(if weight_sum > 0.0 {
            10.0 * (weighted_power / weight_sum).log10()
        } else {
            db[index]
        });
    }
    Ok(smoothed)
}

/// Generate `points` logarithmically spaced frequencies.
pub fn log_frequencies(min_hz: f64, max_hz: f64, points: usize) -> Vec<f64> {
    if points < 2 || !min_hz.is_finite() || !max_hz.is_finite() || min_hz <= 0.0 || max_hz <= min_hz
    {
        return Vec::new();
    }
    let low = min_hz.ln();
    let high = max_hz.ln();
    (0..points)
        .map(|index| {
            let t = index as f64 / (points - 1) as f64;
            (low + (high - low) * t).exp()
        })
        .collect()
}

/// Schroeder backward-integrated energy decay curve in dB, normalised to 0 dB
/// at the first sample.
///
/// Returns an empty vector for an empty IR and a curve clamped to −200 dB for a
/// silent IR.
pub fn schroeder_edc_db(ir: &[f64]) -> Vec<f64> {
    if ir.is_empty() {
        return Vec::new();
    }
    let mut total = 0.0;
    let mut reverse = vec![0.0; ir.len()];
    for (index, sample) in ir.iter().enumerate().rev() {
        total += sample * sample;
        reverse[index] = total;
    }
    let initial = reverse[0];
    if initial <= 0.0 || !initial.is_finite() {
        return vec![-200.0; ir.len()];
    }
    reverse
        .into_iter()
        .map(|energy| {
            if energy > 0.0 {
                (10.0 * (energy / initial).log10()).max(-200.0)
            } else {
                -200.0
            }
        })
        .collect()
}

/// RT60 result from a Schroeder decay curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rt60Result {
    /// T20 from the −5 dB to −25 dB slope, extrapolated to 60 dB.
    pub t20_s: Option<f64>,
    /// T30 from the −5 dB to −35 dB slope, extrapolated to 60 dB.
    pub t30_s: Option<f64>,
    /// T30 when available, otherwise T20.
    pub rt60_s: Option<f64>,
}

/// Estimate T20/T30 by Schroeder backward integration.
///
/// The direct sound is included, as in a normal room measurement. A truncated
/// or noisy decay returns `None` for the slopes whose endpoints are not
/// reached. No Lundeby/noise-floor correction is applied in R0, so a decay that
/// runs into the noise floor can bias the result; the synthetic tests are
/// noiseless, and the bench reports the measurement-chain value with noise.
pub fn rt60_from_ir(ir: &[f64], sample_rate: u32) -> Option<Rt60Result> {
    if ir.is_empty() || !(8_000..=384_000).contains(&sample_rate) {
        return None;
    }
    let edc = schroeder_edc_db(ir);
    let t5 = crossing_time(&edc, -5.0, sample_rate)?;
    let t25 = crossing_time(&edc, -25.0, sample_rate);
    let t35 = crossing_time(&edc, -35.0, sample_rate);
    let t20_s = t25.map(|t25| 3.0 * (t25 - t5));
    let t30_s = t35.map(|t35| 2.0 * (t35 - t5));
    let rt60_s = t30_s.or(t20_s);
    Some(Rt60Result {
        t20_s,
        t30_s,
        rt60_s,
    })
}

fn crossing_time(edc_db: &[f64], level_db: f64, sample_rate: u32) -> Option<f64> {
    if edc_db.len() < 2 {
        return None;
    }
    for index in 1..edc_db.len() {
        let previous = edc_db[index - 1];
        let current = edc_db[index];
        if previous >= level_db && current <= level_db {
            let span = previous - current;
            let fraction = if span.abs() > 1e-12 {
                (previous - level_db) / span
            } else {
                0.0
            };
            let sample = (index - 1) as f64 + fraction;
            return Some(sample / f64::from(sample_rate));
        }
    }
    None
}

/// RT60 for a set of band centres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rt60Band {
    /// Band centre in Hz.
    pub center_hz: f64,
    /// T20 for this band.
    pub t20_s: Option<f64>,
    /// T30 for this band.
    pub t30_s: Option<f64>,
    /// T30 when available, otherwise T20.
    pub rt60_s: Option<f64>,
}

/// Estimate RT60 in octave bands by brick-wall band filtering and Schroeder
/// integration.
///
/// Brick-wall filtering is intentionally simple; it adds ringing at the band
/// edges, so treat very short bands as indicative rather than metrology.
pub fn rt60_bands(
    ir: &[f64],
    sample_rate: u32,
    centers_hz: &[f64],
) -> Result<Vec<Rt60Band>, AnalysisError> {
    if ir.is_empty() {
        return Err(AnalysisError::EmptyImpulseResponse);
    }
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(AnalysisError::InvalidSampleRate(sample_rate));
    }
    let fft_size = fft::next_power_of_two(ir.len().max(2048));
    let nyquist = f64::from(sample_rate) * 0.5;
    let mut result = Vec::with_capacity(centers_hz.len());
    for center in centers_hz {
        if !center.is_finite() || *center <= 0.0 || *center >= nyquist {
            return Err(AnalysisError::InvalidFrequency(*center));
        }
        let low = center / std::f64::consts::SQRT_2;
        let high = center * std::f64::consts::SQRT_2;
        let mask: Vec<f64> = (0..=fft_size / 2)
            .map(|index| {
                let frequency = index as f64 * f64::from(sample_rate) / fft_size as f64;
                if frequency >= low && frequency <= high {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        let mut filtered = fft::apply_spectrum_mask(ir, fft_size, &mask)?;
        filtered.truncate(ir.len());
        let rt60 = rt60_from_ir(&filtered, sample_rate);
        result.push(Rt60Band {
            center_hz: *center,
            t20_s: rt60.and_then(|value| value.t20_s),
            t30_s: rt60.and_then(|value| value.t30_s),
            rt60_s: rt60.and_then(|value| value.rt60_s),
        });
    }
    Ok(result)
}

/// Estimate the SNR of a deconvolved IR from the quiet region before the direct
/// sound.
///
/// `direct_index` should be the direct peak. The estimate compares the energy in
/// a short window around the peak with the median pre-arrival power in an
/// equally long window. Returns `None` when there is not enough pre-arrival
/// data or the IR is silent.
pub fn estimate_snr_db(ir: &[f64], sample_rate: u32, direct_index: usize) -> Option<f64> {
    if ir.is_empty() || !(8_000..=384_000).contains(&sample_rate) {
        return None;
    }
    let half_window = ((0.002 * f64::from(sample_rate)).round() as usize).max(1);
    let start = direct_index.saturating_sub(half_window);
    let end = (direct_index + half_window + 1).min(ir.len());
    let peak_power = ir[start..end]
        .iter()
        .map(|sample| sample * sample)
        .fold(0.0_f64, f64::max);
    if peak_power <= 0.0 {
        return None;
    }
    if start < 4 {
        return None;
    }
    let pre = &ir[..start];
    let mut powers: Vec<f64> = pre.iter().map(|sample| sample * sample).collect();
    if powers.len() < 4 {
        return None;
    }
    powers.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = powers[powers.len() / 2];
    if median <= 0.0 {
        return None;
    }
    // Peak-to-noise-floor SNR in the deconvolved IR. The direct arrival of a
    // band-limited measurement is a short pulse, so comparing its peak power
    // with the per-sample noise floor is the meaningful quantity; integrating
    // both over a 2 ms window would just trade signal support for noise.
    Some(10.0 * (peak_power / median).log10())
}

/// Signal-to-noise ratio of an impulse response in the three capture-check bands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandSnr {
    /// 30–300 Hz, in dB.
    pub low_db: f64,
    /// 300 Hz–4 kHz, in dB.
    pub mid_db: f64,
    /// 4–16 kHz, or up to 0.45 × the sample rate when that is lower, in dB.
    pub high_db: f64,
}

/// Minimum band SNR of a usable capture: low, mid and high band, in dB.
pub const BAND_SNR_MIN_DB: [f64; 3] = [20.0, 15.0, 10.0];

impl BandSnr {
    /// Every band meets [`BAND_SNR_MIN_DB`].
    pub fn passes(&self) -> bool {
        self.low_db >= BAND_SNR_MIN_DB[0]
            && self.mid_db >= BAND_SNR_MIN_DB[1]
            && self.high_db >= BAND_SNR_MIN_DB[2]
    }

    /// The bass band falls short, so a longer or extra sweep would help.
    pub fn bass_fails(&self) -> bool {
        self.low_db < BAND_SNR_MIN_DB[0]
    }
}

/// Band SNR of an impulse response: the band energy of its first half second
/// against the same length at its end, where only noise remains.
///
/// Windows are 0.5 s, shortened to a quarter of the IR for short IRs. Returns
/// `None` for a non-finite IR, a window under 1024 samples, a sample rate too
/// low for the high band, or a silent start. Values are capped at 120 dB.
pub fn band_snr(ir: &[f64], sample_rate: u32) -> Option<BandSnr> {
    if !(8_000..=384_000).contains(&sample_rate) || ir.iter().any(|sample| !sample.is_finite()) {
        return None;
    }
    let window = ((0.5 * f64::from(sample_rate)) as usize).min(ir.len() / 4);
    if window < 1_024 {
        return None;
    }
    let fft_size = fft::next_power_of_two(window);
    let signal = fft::spectrum(&ir[..window], fft_size).ok()?;
    let noise = fft::spectrum(&ir[ir.len() - window..], fft_size).ok()?;
    let bin_hz = f64::from(sample_rate) / fft_size as f64;
    let band = |low_hz: f64, high_hz: f64| -> Option<f64> {
        let first = (low_hz / bin_hz).ceil() as usize;
        let last = ((high_hz / bin_hz).floor() as usize).min(signal.len() - 1);
        if last < first {
            return None;
        }
        let signal_energy: f64 = signal[first..=last].iter().map(|bin| bin.norm_sqr()).sum();
        let noise_energy: f64 = noise[first..=last].iter().map(|bin| bin.norm_sqr()).sum();
        if signal_energy <= 0.0 {
            return None;
        }
        Some(if noise_energy <= 0.0 {
            120.0
        } else {
            (10.0 * (signal_energy / noise_energy).log10()).min(120.0)
        })
    };
    let high_top = 16_000.0_f64.min(0.45 * f64::from(sample_rate));
    Some(BandSnr {
        low_db: band(30.0, 300.0)?,
        mid_db: band(300.0, 4_000.0)?,
        high_db: band(4_000.0, high_top)?,
    })
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_at(len: usize, index: usize, amplitude: f64) -> Vec<f64> {
        let mut ir = vec![0.0; len];
        ir[index] = amplitude;
        ir
    }

    #[test]
    fn direct_detection_finds_peak_and_onset() {
        let mut ir = impulse_at(1_000, 120, 0.5);
        ir[300] = 0.05;
        let direct = detect_direct(&ir).unwrap();
        assert_eq!(direct.peak_index, 120);
        assert_eq!(direct.onset_index, 120);
        assert!((direct.peak_db - 20.0 * 0.5_f64.log10()).abs() < 1e-12);
    }

    #[test]
    fn direct_detection_handles_fractional_peak() {
        let ir = [0.0, 0.2, 0.8, 0.4, 0.0];
        let direct = detect_direct(&ir).unwrap();
        assert_eq!(direct.peak_index, 2);
        // The interpolated peak is slightly to the left of sample 2.
        assert!(direct.delay_samples > 2.0 && direct.delay_samples < 2.2);
    }

    #[test]
    fn silent_ir_has_no_direct_sound() {
        assert!(detect_direct(&[0.0; 32]).is_none());
        assert!(detect_direct(&[]).is_none());
    }

    #[test]
    fn fractional_octave_smoothing_rejects_bad_input_and_is_finite() {
        let freqs = log_frequencies(20.0, 20_000.0, 100);
        let db: Vec<f64> = freqs.iter().map(|hz| (hz / 100.0).sin()).collect();
        for fraction in [3.0, 6.0, 48.0] {
            let smooth = fractional_octave_smoothing(&freqs, &db, fraction).unwrap();
            assert_eq!(smooth.len(), freqs.len());
            assert!(smooth.iter().all(|value| value.is_finite()));
        }
        assert!(fractional_octave_smoothing(&freqs, &db[..10], 3.0).is_err());
        assert!(fractional_octave_smoothing(&[100.0, 50.0], &[0.0, 0.0], 3.0).is_err());
        assert!(fractional_octave_smoothing(&[100.0, 200.0], &[0.0, f64::NAN], 3.0).is_err());
    }

    #[test]
    fn smoothing_reduces_a_narrow_spike() {
        let freqs = log_frequencies(20.0, 20_000.0, 480);
        let mut db = vec![0.0; freqs.len()];
        let spike = freqs
            .iter()
            .enumerate()
            .min_by(|a, b| {
                (*a.1 - 1_000.0)
                    .abs()
                    .partial_cmp(&(*b.1 - 1_000.0).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(index, _)| index)
            .unwrap();
        db[spike] = 20.0;
        let smooth = fractional_octave_smoothing(&freqs, &db, 3.0).unwrap();
        let peak = smooth.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(peak < 10.0, "one-third-octave peak {peak}");
    }

    #[test]
    fn rt60_of_a_synthetic_exponential_decay() {
        let fs = 48_000_u32;
        let rt60 = 0.4_f64;
        let len = (0.6 * f64::from(fs)) as usize;
        let decay = (-6.907755 / (rt60 * f64::from(fs)) * 1.0).exp();
        let mut ir = vec![0.0; len];
        let mut amplitude = 1.0;
        for (index, sample) in ir.iter_mut().enumerate() {
            *sample = amplitude * rand_pm_one(index);
            amplitude *= decay;
        }
        let result = rt60_from_ir(&ir, fs).unwrap();
        let measured = result.rt60_s.unwrap();
        assert!((measured - rt60).abs() / rt60 < 0.10, "measured {measured}");
    }

    // A deterministic pseudo-random sign avoids pulling in rand.
    fn rand_pm_one(seed: usize) -> f64 {
        let mut value = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        value ^= value >> 33;
        if value & 1 == 0 {
            1.0
        } else {
            -1.0
        }
    }

    #[test]
    fn windowing_keeps_the_direct_sound_and_rejects_the_tail() {
        let mut ir = impulse_at(2_000, 100, 0.5);
        ir[900] = 0.4;
        let windowed = window_direct_sound(&ir, 100, 200).unwrap();
        assert!((windowed[100] - 0.5).abs() < 0.3);
        assert_eq!(windowed[900], 0.0);
        assert_eq!(windowed[99], 0.0);
    }

    #[test]
    fn fdw_rejects_late_high_frequency_energy() {
        let fs = 48_000_u32;
        let mut ir = vec![0.0; 4_800];
        // A broadband direct impulse and a late 8 kHz burst.
        ir[100] = 0.5;
        for offset in 0..24 {
            let t = offset as f64 / f64::from(fs);
            ir[2_000 + offset] = 0.2 * (2.0 * PI * 8_000.0 * t).sin();
        }
        let windowed = frequency_dependent_window(&ir, fs, 100, 4.0).unwrap();
        let direct_energy: f64 = windowed[100..150].iter().map(|s| s * s).sum();
        let late_energy: f64 = windowed[1_950..2_050].iter().map(|s| s * s).sum();
        assert!(
            late_energy < direct_energy * 1e-3,
            "late {late_energy} direct {direct_energy}"
        );
    }

    #[test]
    fn magnitude_spectrum_has_expected_peak() {
        let fs = 48_000_u32;
        let len = 48_000;
        let ir: Vec<f64> = (0..len)
            .map(|n| (2.0 * PI * 1_000.0 * n as f64 / f64::from(fs)).sin())
            .collect();
        let spectrum = magnitude_spectrum(&ir, fs).unwrap();
        let peak = spectrum.peak_near(1_000.0, 10.0).unwrap();
        assert!((peak - 1_000.0).abs() < 1.0, "peak {peak}");
        assert!(spectrum.at(1_000.0).unwrap() > spectrum.at(500.0).unwrap());
    }

    #[test]
    fn bad_analysis_inputs_return_errors() {
        assert!(magnitude_spectrum(&[], 48_000).is_err());
        assert!(magnitude_spectrum(&[0.1], 0).is_err());
        assert!(window_direct_sound(&[], 0, 10).is_err());
        assert!(window_direct_sound(&[0.0; 10], 0, 0).is_err());
        assert!(frequency_dependent_window(&[0.0; 10], 48_000, 0, 0.0).is_err());
        assert!(frequency_dependent_window(&[0.0; 10], 48_000, 20, 4.0).is_err());
        assert!(rt60_bands(&[0.0; 10], 48_000, &[1_000.0]).is_ok());
        assert!(rt60_bands(&[], 48_000, &[1_000.0]).is_err());
        assert!(fractional_octave_smoothing(&[], &[], 3.0)
            .unwrap()
            .is_empty());
    }

    fn delta_ir() -> Vec<f64> {
        let mut ir = vec![0.0; 96_000];
        ir[480] = 1.0;
        ir
    }

    #[test]
    fn band_snr_is_capped_for_a_clean_ir() {
        let snr = band_snr(&delta_ir(), 48_000).expect("snr");
        assert_eq!((snr.low_db, snr.mid_db, snr.high_db), (120.0, 120.0, 120.0));
        assert!(snr.passes());
    }

    #[test]
    fn band_snr_follows_white_noise() {
        // Noise 10.9 dB below the IR's RMS puts about 17 dB in every band.
        let ir = crate::image_source::add_white_noise(&delta_ir(), 10.9, 7).expect("noise");
        let snr = band_snr(&ir, 48_000).expect("snr");
        assert!(snr.low_db > 15.0 && snr.low_db < 19.5, "low {}", snr.low_db);
        assert!((snr.mid_db - 17.0).abs() < 1.0, "mid {}", snr.mid_db);
        assert!((snr.high_db - 17.0).abs() < 1.0, "high {}", snr.high_db);
        assert!(snr.bass_fails());
        assert!(!snr.passes());
    }

    #[test]
    fn mains_hum_fails_only_the_bass() {
        let mut ir = delta_ir();
        for (n, sample) in ir.iter_mut().enumerate() {
            *sample += 0.01 * (2.0 * std::f64::consts::PI * 50.0 * n as f64 / 48_000.0).sin();
        }
        let snr = band_snr(&ir, 48_000).expect("snr");
        assert!(snr.low_db < 3.0, "low {}", snr.low_db);
        assert!(snr.mid_db >= 15.0, "mid {}", snr.mid_db);
        assert!(snr.high_db >= 10.0, "high {}", snr.high_db);
        assert!(snr.bass_fails());
    }

    #[test]
    fn band_snr_rejects_short_or_broken_irs() {
        assert!(band_snr(&vec![1.0; 2_000], 48_000).is_none());
        let mut ir = delta_ir();
        ir[10] = f64::NAN;
        assert!(band_snr(&ir, 48_000).is_none());
        assert!(band_snr(&delta_ir(), 1_000).is_none());
    }
}
