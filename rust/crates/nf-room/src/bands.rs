//! Raw meter levels from a level-check recording.
//!
//! Split the recorded burst and pre-roll silence into the bands the raw meter
//! shows and report RMS, peak and noise floor for each. Runs on the analysis
//! thread after capture, never in an audio callback.

use serde::{Deserialize, Serialize};

/// RMS, peak and noise floor for one frequency band.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BandLevel {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub noise_floor_dbfs: Option<f32>,
}

/// Raw meter rows: full band and the three design bands.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BandLevels {
    pub full: BandLevel,
    pub low: BandLevel,
    pub mid: BandLevel,
    pub high: BandLevel,
}

/// Measure the burst and noise floor in the full band and the low, mid and
/// high bands.
pub fn band_levels(noise: &[f32], burst: &[f32], sample_rate: u32) -> BandLevels {
    BandLevels {
        full: measure(noise, burst),
        low: measure_filtered(noise, burst, sample_rate, Some(20.0), Some(200.0)),
        mid: measure_filtered(noise, burst, sample_rate, Some(200.0), Some(2_000.0)),
        high: measure_filtered(noise, burst, sample_rate, Some(2_000.0), Some(20_000.0)),
    }
}

fn measure(noise: &[f32], burst: &[f32]) -> BandLevel {
    BandLevel {
        rms_dbfs: rms_dbfs(burst).unwrap_or(-120.0),
        peak_dbfs: amplitude_dbfs(
            burst
                .iter()
                .fold(0.0_f32, |max, sample| max.max(sample.abs())),
        ),
        noise_floor_dbfs: rms_dbfs(noise),
    }
}

fn measure_filtered(
    noise: &[f32],
    burst: &[f32],
    sample_rate: u32,
    highpass_hz: Option<f64>,
    lowpass_hz: Option<f64>,
) -> BandLevel {
    let mut noise_filtered = Vec::with_capacity(noise.len());
    let mut burst_filtered = Vec::with_capacity(burst.len());
    let (mut low, mut high) = band_filters(sample_rate, highpass_hz, lowpass_hz);
    for sample in noise {
        noise_filtered.push(apply_band(&mut low, &mut high, f64::from(*sample)) as f32);
    }
    // Start the burst filters fresh so the noise and burst do not share state.
    let (mut low, mut high) = band_filters(sample_rate, highpass_hz, lowpass_hz);
    for sample in burst {
        burst_filtered.push(apply_band(&mut low, &mut high, f64::from(*sample)) as f32);
    }
    measure(&noise_filtered, &burst_filtered)
}

fn apply_band(low: &mut Option<Biquad>, high: &mut Option<Biquad>, sample: f64) -> f64 {
    let mut value = sample;
    if let Some(filter) = high.as_mut() {
        value = filter.process(value);
    }
    if let Some(filter) = low.as_mut() {
        value = filter.process(value);
    }
    value
}

/// A high-pass and a low-pass Butterworth section; `low` is the low-pass.
fn band_filters(
    sample_rate: u32,
    highpass_hz: Option<f64>,
    lowpass_hz: Option<f64>,
) -> (Option<Biquad>, Option<Biquad>) {
    let fs = f64::from(sample_rate);
    let nyquist_limit = 0.45 * fs;
    let high = highpass_hz
        .map(|hz| hz.min(nyquist_limit))
        .map(|hz| Biquad::highpass(hz, fs));
    let low = lowpass_hz
        .map(|hz| hz.min(nyquist_limit))
        .map(|hz| Biquad::lowpass(hz, fs));
    (low, high)
}

struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn lowpass(frequency_hz: f64, sample_rate: f64) -> Self {
        let (cos, alpha) = rbq(frequency_hz, sample_rate);
        Self::new(
            (1.0 - cos) / 2.0,
            1.0 - cos,
            (1.0 - cos) / 2.0,
            1.0 + alpha,
            -2.0 * cos,
            1.0 - alpha,
        )
    }

    fn highpass(frequency_hz: f64, sample_rate: f64) -> Self {
        let (cos, alpha) = rbq(frequency_hz, sample_rate);
        Self::new(
            (1.0 + cos) / 2.0,
            -(1.0 + cos),
            (1.0 + cos) / 2.0,
            1.0 + alpha,
            -2.0 * cos,
            1.0 - alpha,
        )
    }

    fn process(&mut self, input: f64) -> f64 {
        let output = self.b0 * input + self.z1;
        self.z1 = self.b1 * input - self.a1 * output + self.z2;
        self.z2 = self.b2 * input - self.a2 * output;
        output
    }
}

fn rbq(frequency_hz: f64, sample_rate: f64) -> (f64, f64) {
    let w0 = 2.0 * std::f64::consts::PI * frequency_hz / sample_rate;
    let cos = w0.cos();
    let alpha = w0.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
    (cos, alpha)
}

fn amplitude_dbfs(amplitude: f32) -> f32 {
    if amplitude <= 1.0e-6 {
        -120.0
    } else {
        (20.0 * amplitude.log10()).max(-120.0)
    }
}

fn rms_dbfs(samples: &[f32]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    let mean_square = samples
        .iter()
        .map(|sample| f64::from(*sample) * f64::from(*sample))
        .sum::<f64>()
        / samples.len() as f64;
    Some(amplitude_dbfs(mean_square.sqrt() as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, amplitude: f32, frames: usize, sample_rate: u32) -> Vec<f32> {
        (0..frames)
            .map(|index| {
                let phase = 2.0 * std::f64::consts::PI * hz * index as f64 / f64::from(sample_rate);
                (amplitude as f64 * phase.sin()) as f32
            })
            .collect()
    }

    #[test]
    fn each_band_finds_its_own_tone() {
        let rate = 48_000;
        let frames = 24_000;
        let low = band_levels(&[], &tone(60.0, 0.5, frames, rate), rate);
        assert!(low.low.rms_dbfs > low.mid.rms_dbfs + 15.0, "{low:?}");
        assert!(low.low.rms_dbfs > low.high.rms_dbfs + 30.0, "{low:?}");
        assert!((low.full.rms_dbfs - (-9.03)).abs() < 0.1, "{low:?}");
        assert!((low.full.peak_dbfs - (-6.02)).abs() < 0.1, "{low:?}");

        let mid = band_levels(&[], &tone(500.0, 0.5, frames, rate), rate);
        assert!(mid.mid.rms_dbfs > mid.low.rms_dbfs + 12.0, "{mid:?}");
        assert!(mid.mid.rms_dbfs > mid.high.rms_dbfs + 18.0, "{mid:?}");

        let high = band_levels(&[], &tone(10_000.0, 0.5, frames, rate), rate);
        assert!(high.high.rms_dbfs > high.low.rms_dbfs + 30.0, "{high:?}");
        assert!(high.high.rms_dbfs > high.mid.rms_dbfs + 15.0, "{high:?}");
    }

    #[test]
    fn noise_floor_is_measured_per_band_and_empty_noise_is_none() {
        let rate = 48_000;
        let frames = 4_800;
        let noise = tone(1_000.0, 0.001, frames, rate);
        let burst = tone(1_000.0, 0.5, frames, rate);
        let levels = band_levels(&noise, &burst, rate);
        assert!(levels.mid.noise_floor_dbfs.unwrap() < levels.mid.rms_dbfs - 40.0);
        assert!(levels.low.noise_floor_dbfs.unwrap() < levels.low.rms_dbfs);
        let empty = band_levels(&[], &burst, rate);
        assert_eq!(empty.full.noise_floor_dbfs, None);
        assert_eq!(empty.mid.noise_floor_dbfs, None);
    }
}
