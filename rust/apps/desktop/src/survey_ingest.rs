//! Robust ingest of a phone-recorded survey sweep.
//!
//! The phone starts recording before the desktop plays, so the deconvolved
//! recording contains an unknown leading delay (network + scheduling latency)
//! and possibly a small clock-rate difference between the two devices. Nothing
//! in the protocol can turn those into a trustworthy timestamp, so this module
//! works from the signal:
//!
//! * the deconvolved IR's main peak is the sweep onset, found by absolute peak
//!   picking (plus parabolic sub-sample refinement) rather than by a clock;
//! * the IR handed to analysis starts a short pre-roll before that peak, so the
//!   leading silence never dominates the response;
//! * drift is estimated by correlating the beginning and the end of the known
//!   sweep against the phone recording. The constant latency cancels, leaving
//!   the duration change (parts per million).
//!
//! Everything here is deterministic, allocation-light and hardware-free so the
//! ingest regression test can inject arbitrary latency, drift and noise.

use nf_room::sweep::Sweep;

/// Samples of pre-arrival data kept before the detected direct sound.
pub const IR_PRE_ROLL_S: f64 = 0.01;
/// Length of the IR window handed to `nf-room` analysis.
pub const IR_WINDOW_S: f64 = 2.0;
/// Drift magnitude above which the capture result carries a warning.
pub const DRIFT_WARN_PPM: f64 = 100.0;
/// Correlation template length used for the sweep start/end anchors.
const DRIFT_TEMPLATE_SAMPLES: usize = 2_048;
/// Search radius around the expected sweep start, in seconds.
const START_SEARCH_S: f64 = 0.05;
/// Search radius around the expected sweep end, in seconds.
const END_SEARCH_S: f64 = 0.10;

/// A deconvolved phone recording located in time.
#[derive(Clone, Debug, PartialEq)]
pub struct LocatedResponse {
    /// IR window handed to analysis: pre-roll + direct sound + decay.
    pub ir: Vec<f64>,
    /// Absolute peak index in the full deconvolved recording.
    pub peak_index: usize,
    /// Sub-sample peak position in the full deconvolved recording.
    pub peak_delay_samples: f64,
    /// First sample of `ir` in the full deconvolved recording.
    pub ir_start: usize,
    /// Peak index inside `ir` (normally the pre-roll length).
    pub ir_peak_index: usize,
}

impl LocatedResponse {
    /// Direct-arrival delay relative to the start of `ir`.
    pub fn ir_delay_samples(&self) -> f64 {
        self.peak_delay_samples - self.ir_start as f64
    }
}

/// Peak-pick the deconvolved recording and window the IR around the peak.
///
/// Returns an error when the recording has no usable impulse energy or the
/// available decay is too short to analyse.
pub fn locate_response(aligned: &[f64], sample_rate: u32) -> Result<LocatedResponse, String> {
    if aligned.is_empty() {
        return Err("the deconvolved capture is empty".to_string());
    }
    if sample_rate == 0 {
        return Err("sample rate must be non-zero".to_string());
    }
    let mut peak_index = 0_usize;
    let mut peak_amplitude = 0.0_f64;
    for (index, sample) in aligned.iter().enumerate() {
        let magnitude = sample.abs();
        if magnitude > peak_amplitude {
            peak_amplitude = magnitude;
            peak_index = index;
        }
    }
    if !peak_amplitude.is_finite() || peak_amplitude <= 1.0e-9 {
        return Err("the capture did not contain a recognisable sweep".to_string());
    }
    let peak_delay_samples = refine_peak(aligned, peak_index, peak_amplitude);
    let pre_roll = seconds_to_samples(IR_PRE_ROLL_S, sample_rate);
    let ir_start = peak_index.saturating_sub(pre_roll);
    let available = aligned.len() - ir_start;
    let desired = seconds_to_samples(IR_WINDOW_S, sample_rate);
    let ir_len = available.min(desired);
    if ir_len < 64 {
        return Err("the capture ended before the sweep could be analysed".to_string());
    }
    let ir = aligned[ir_start..ir_start + ir_len].to_vec();
    let ir_peak_index = peak_index - ir_start;
    Ok(LocatedResponse {
        ir,
        peak_index,
        peak_delay_samples,
        ir_start,
        ir_peak_index,
    })
}

/// Clock-rate difference estimated from the recorded sweep duration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureDrift {
    /// Signed drift in parts per million. Positive means the phone's clock ran
    /// slow, so the sweep occupied more phone samples than the desktop played.
    pub ppm: f64,
    /// Measured distance between the start and end anchors, in samples.
    pub measured_span_samples: f64,
    /// Nominal distance between the same anchors, in samples.
    pub nominal_span_samples: f64,
}

impl CaptureDrift {
    /// Accumulated timing error over the capture, in milliseconds.
    pub fn drift_ms(&self, duration_s: f64) -> f64 {
        self.ppm * duration_s / 1_000.0
    }

    /// Whether the drift crosses the product warning threshold.
    pub fn is_high(&self) -> bool {
        self.ppm.abs() > DRIFT_WARN_PPM
    }
}

/// Estimate phone/desktop clock drift from the known sweep waveform.
///
/// `onset` is the deconvolved peak position, used only to centre the search
/// windows. The absolute delay cancels because both anchors move with it.
pub fn estimate_capture_drift(
    recording: &[f64],
    sweep: &Sweep,
    onset: f64,
    sample_rate: u32,
) -> Option<CaptureDrift> {
    if sample_rate == 0 || recording.is_empty() || sweep.is_empty() {
        return None;
    }
    let template_len = DRIFT_TEMPLATE_SAMPLES
        .min(sweep.len() / 4)
        .min(recording.len() / 4);
    if template_len < 256 {
        return None;
    }
    // Anchor the end at 75 % of the sweep, not at the last sample. The final
    // 5 % of a Farina sweep is 15-20 kHz; a tiny timing error there is many
    // cycles, which makes the correlation peak noisy. At 3-4 kHz the template
    // is still sharp while drift has accumulated most of its span.
    let end_anchor = (sweep.len() * 3 / 4).saturating_sub(template_len);
    if end_anchor <= template_len {
        return None;
    }
    let start_template = &sweep.samples()[..template_len];
    let end_template = &sweep.samples()[end_anchor..end_anchor + template_len];
    let start_radius = seconds_to_samples(START_SEARCH_S, sample_rate) as f64;
    let end_radius = seconds_to_samples(END_SEARCH_S, sample_rate) as f64;
    let start_center = onset.round();
    let nominal_span = end_anchor as f64;
    let (start, start_score) = correlation_peak(
        recording,
        start_template,
        (start_center - start_radius).round() as isize,
        (start_center + start_radius).round() as isize,
    )?;
    let end_center = onset + nominal_span;
    let (end, end_score) = correlation_peak(
        recording,
        end_template,
        (end_center - end_radius).round() as isize,
        (end_center + end_radius).round() as isize,
    )?;
    if start_score < 0.05 || end_score < 0.05 {
        return None;
    }
    let measured_span = (end - start) as f64;
    if measured_span <= 0.0 || nominal_span <= 0.0 {
        return None;
    }
    let ratio = measured_span / nominal_span;
    if !ratio.is_finite() || !(0.95..=1.05).contains(&ratio) {
        return None;
    }
    Some(CaptureDrift {
        ppm: (ratio - 1.0) * 1_000_000.0,
        measured_span_samples: measured_span,
        nominal_span_samples: nominal_span,
    })
}

/// Normalised cross-correlation peak of `template` in `recording`.
fn correlation_peak(
    recording: &[f64],
    template: &[f64],
    low: isize,
    high: isize,
) -> Option<(isize, f64)> {
    let len = template.len();
    if len == 0 || recording.len() < len {
        return None;
    }
    let last = (recording.len() - len) as isize;
    let low = low.max(0).min(last);
    let high = high.max(low).min(last);
    let template_energy: f64 = template.iter().map(|sample| sample * sample).sum();
    if template_energy <= 1.0e-20 {
        return None;
    }
    let mut best_index = low;
    let mut best_score = f64::NEG_INFINITY;
    for start in low..=high {
        let offset = start as usize;
        let mut dot = 0.0_f64;
        let mut energy = 0.0_f64;
        for (index, expected) in template.iter().enumerate() {
            let sample = recording[offset + index];
            dot += sample * expected;
            energy += sample * sample;
        }
        let denominator = (template_energy * energy).sqrt();
        let score = if denominator > 1.0e-20 {
            dot / denominator
        } else {
            f64::NEG_INFINITY
        };
        if score > best_score {
            best_score = score;
            best_index = start;
        }
    }
    best_score.is_finite().then_some((best_index, best_score))
}

fn seconds_to_samples(seconds: f64, sample_rate: u32) -> usize {
    (seconds * f64::from(sample_rate)).round().max(0.0) as usize
}

/// Sub-sample peak position by parabolic interpolation of the magnitude.
fn refine_peak(samples: &[f64], index: usize, peak: f64) -> f64 {
    if index == 0 || index + 1 >= samples.len() {
        return index as f64;
    }
    let left = samples[index - 1].abs();
    let right = samples[index + 1].abs();
    if left > peak || right > peak {
        return index as f64;
    }
    let denominator = left - 2.0 * peak + right;
    let offset = if denominator.abs() > 1.0e-15 {
        (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    index as f64 + offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_room::sweep::SweepSpec;

    fn spec() -> SweepSpec {
        SweepSpec {
            duration_s: 0.4,
            fade_s: 0.005,
            ..SweepSpec::default()
        }
    }

    /// Deterministic white noise in `[-amplitude, amplitude]`.
    fn noise(seed: u64, amplitude: f64) -> impl FnMut() -> f64 {
        let mut state = seed.max(1);
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state as f64 / u64::MAX as f64) * 2.0 - 1.0
        };
        let amp = amplitude;
        move || next() * amp
    }

    #[test]
    fn onset_is_located_by_peak_not_by_a_timestamp() {
        let sweep = Sweep::new(spec()).unwrap();
        let latency = 9_137_usize;
        let mut recording = vec![0.0; sweep.len() + latency + 4_800];
        recording[latency..latency + sweep.len()].copy_from_slice(sweep.samples());
        let deconvolved = sweep.deconvolve(&recording).unwrap();
        let located = locate_response(deconvolved.aligned(), 48_000).unwrap();
        assert!(
            located.peak_index.abs_diff(latency) <= 2,
            "{}",
            located.peak_index
        );
        assert!((located.peak_delay_samples - latency as f64).abs() < 1.0);
        assert_eq!(located.ir_start, latency - 480);
        assert_eq!(located.ir_peak_index, 480);
        assert!(!located.ir.is_empty());
    }

    #[test]
    fn silent_capture_is_rejected() {
        assert!(locate_response(&[0.0; 1_000], 48_000).is_err());
        assert!(locate_response(&[], 48_000).is_err());
    }

    #[test]
    fn drift_estimate_recovers_injected_stretch() {
        let sweep = Sweep::new(spec()).unwrap();
        let ppm = 120.0;
        let scale = 1.0 + ppm / 1_000_000.0;
        let latency = 4_800.0_f64;
        let mut noise = noise(7, 0.001);
        let count = ((sweep.len() as f64 * scale) + latency + 2_000.0) as usize;
        let mut recording = Vec::with_capacity(count);
        for index in 0..count {
            let position = (index as f64 - latency) / scale;
            let value = if position >= 0.0 && position < (sweep.len() - 1) as f64 {
                let left = position.floor() as usize;
                let fraction = position - left as f64;
                let value =
                    sweep.samples()[left] * (1.0 - fraction) + sweep.samples()[left + 1] * fraction;
                value * 0.25
            } else {
                0.0
            };
            recording.push(value + noise());
        }
        let drift = estimate_capture_drift(&recording, &sweep, latency, 48_000).unwrap();
        // A 0.4 s sweep gives a short anchor span, so allow 50 ppm here; the
        // production 4 s survey has ~10x the span and correspondingly less
        // quantisation error.
        assert!(
            (drift.ppm - ppm).abs() < 50.0,
            "estimated {} ppm",
            drift.ppm
        );
        assert!(drift.is_high());
        assert!((drift.drift_ms(0.4) - drift.ppm * 0.4 / 1_000.0).abs() < 1e-9);
    }
}
