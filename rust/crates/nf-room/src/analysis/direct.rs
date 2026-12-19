use super::AnalysisError;
use crate::fft;
use crate::fft::RealFft;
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
