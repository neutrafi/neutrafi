//! Locating the measurement mic by sound.
//!
//! The desktop plays short band-limited clicks from each speaker; the arrival
//! time of each click gives the distance to that speaker. Positions found here
//! only guide the user. They never weight or select measurements (claim
//! positioning rules R1–R4 in `the positioning rules`).

use std::ops::Range;

use crate::fft;
use crate::image_source::SPEED_OF_SOUND_M_S;

/// Frequency band of a locating click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickBand {
    /// Around 1 kHz: the default band.
    A,
    /// 2–4 kHz: sharper timing, less robust behind obstacles.
    B,
    /// 300–700 Hz: fallback when the others are masked.
    C,
}

impl ClickBand {
    /// Start frequency in Hz, end frequency in Hz and length in seconds.
    pub fn params(self) -> (f64, f64, f64) {
        match self {
            Self::A => (600.0, 1_800.0, 0.030),
            Self::B => (2_000.0, 4_000.0, 0.020),
            Self::C => (300.0, 700.0, 0.040),
        }
    }
}

/// A click and its quadrature copy (same envelope, phase shifted by 90°).
#[derive(Clone, Debug, PartialEq)]
pub struct Click {
    /// The signal to play.
    pub in_phase: Vec<f64>,
    /// Quadrature reference used only for detection.
    pub quadrature: Vec<f64>,
}

/// A Hann-windowed linear chirp across the band, peak amplitude 0.5.
pub fn click(band: ClickBand, sample_rate: u32) -> Click {
    let (start_hz, end_hz, seconds) = band.params();
    let fs = f64::from(sample_rate);
    let len = (seconds * fs).round().max(4.0) as usize;
    let mut in_phase = Vec::with_capacity(len);
    let mut quadrature = Vec::with_capacity(len);
    for n in 0..len {
        let t = n as f64 / fs;
        let phase = 2.0
            * std::f64::consts::PI
            * (start_hz * t + (end_hz - start_hz) * t * t / (2.0 * seconds));
        let window = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / (len - 1) as f64).cos();
        in_phase.push(0.5 * window * phase.sin());
        quadrature.push(0.5 * window * phase.cos());
    }
    Click {
        in_phase,
        quadrature,
    }
}

/// Where a click arrives in a recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    /// Fractional sample index in the recording where the click starts.
    pub sample: f64,
    /// Envelope value at the peak.
    pub peak: f64,
    /// Peak over the median envelope in the search window, in dB (≤ 120).
    pub snr_db: f64,
}

/// Find the direct-sound arrival of `click` in `recording`, looking for click
/// starts inside `search`. Returns `None` for silence or a window too short.
pub fn detect_arrival(recording: &[f64], click: &Click, search: Range<usize>) -> Option<Arrival> {
    let len = click.in_phase.len();
    if len < 4 || recording.len() < len || click.quadrature.len() != len {
        return None;
    }
    let reversed_in: Vec<f64> = click.in_phase.iter().rev().copied().collect();
    let reversed_quad: Vec<f64> = click.quadrature.iter().rev().copied().collect();
    let corr_in = fft::convolve(recording, &reversed_in).ok()?;
    let corr_quad = fft::convolve(recording, &reversed_quad).ok()?;
    // A click starting at recording[k] peaks at index k + len - 1.
    let last_start = recording.len() - len;
    let start = search.start.min(last_start);
    let end = search.end.min(last_start + 1);
    if end < start + 3 {
        return None;
    }
    let envelope: Vec<f64> = (start..end)
        .map(|k| {
            let i = corr_in[k + len - 1];
            let q = corr_quad[k + len - 1];
            (i * i + q * q).sqrt()
        })
        .collect();
    let max = envelope.iter().copied().fold(0.0_f64, f64::max);
    if !max.is_finite() || max <= 0.0 {
        return None;
    }
    let threshold = 0.5 * max;
    let index = (1..envelope.len() - 1).find(|&n| {
        envelope[n] >= threshold && envelope[n] >= envelope[n - 1] && envelope[n] >= envelope[n + 1]
    })?;
    let (a, b, c) = (envelope[index - 1], envelope[index], envelope[index + 1]);
    let denominator = a - 2.0 * b + c;
    let delta = if denominator.abs() > 1e-12 {
        (0.5 * (a - c) / denominator).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let mut sorted = envelope.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    let snr_db = if median > 0.0 {
        (20.0 * (b / median).log10()).min(120.0)
    } else {
        120.0
    };
    Some(Arrival {
        sample: (start + index) as f64 + delta,
        peak: b,
        snr_db,
    })
}

/// Convert a sample count to metres of sound travel.
pub fn samples_to_metres(samples: f64, sample_rate: u32) -> f64 {
    samples / f64::from(sample_rate) * SPEED_OF_SOUND_M_S
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_source::NoiseSpec;
    use crate::scenario::{Scenario, Speaker};

    #[test]
    fn clicks_have_the_planned_length_and_level() {
        let a = click(ClickBand::A, 48_000);
        assert_eq!(a.in_phase.len(), 1_440);
        assert_eq!(click(ClickBand::B, 48_000).in_phase.len(), 960);
        assert_eq!(click(ClickBand::C, 48_000).in_phase.len(), 1_920);
        assert!(a.in_phase.iter().all(|x| x.abs() <= 0.5));
        assert!(a.in_phase[0].abs() < 1e-9);
        assert!(a.in_phase[a.in_phase.len() - 1].abs() < 1e-9);
    }

    #[test]
    fn finds_a_clean_click_at_its_sample() {
        let click = click(ClickBand::A, 48_000);
        let mut recording = vec![0.0; 10_000];
        for (n, x) in click.in_phase.iter().enumerate() {
            recording[3_000 + n] += *x;
        }
        let arrival = detect_arrival(&recording, &click, 0..10_000).expect("arrival");
        assert!(
            (arrival.sample - 3_000.0).abs() < 0.05,
            "{}",
            arrival.sample
        );
    }

    #[test]
    fn the_search_window_selects_the_click() {
        let click = click(ClickBand::B, 48_000);
        let mut recording = vec![0.0; 12_000];
        for start in [2_000, 8_000] {
            for (n, x) in click.in_phase.iter().enumerate() {
                recording[start + n] += *x;
            }
        }
        let arrival = detect_arrival(&recording, &click, 5_000..12_000).expect("arrival");
        assert!(
            (arrival.sample - 8_000.0).abs() < 0.05,
            "{}",
            arrival.sample
        );
    }

    #[test]
    fn silence_has_no_arrival() {
        let click = click(ClickBand::A, 48_000);
        assert!(detect_arrival(&vec![0.0; 6_000], &click, 0..6_000).is_none());
        assert!(detect_arrival(&[0.0; 100], &click, 0..100).is_none());
    }

    #[test]
    fn room_arrivals_are_within_five_centimetres() {
        let scenario = Scenario::living_room();
        let fs = scenario.sample_rate;
        let offset = 4_800usize;
        let mut errors_m = Vec::new();
        for band in [ClickBand::A, ClickBand::B] {
            let click = click(band, fs);
            let mut excitation = vec![0.0; offset];
            excitation.extend_from_slice(&click.in_phase);
            excitation.extend(vec![0.0; 4_800]);
            for (index, mic) in scenario.seat_cluster().into_iter().enumerate() {
                for speaker in [Speaker::Left, Speaker::Right] {
                    let noise = NoiseSpec::new(30.0, 11 + index as u64).expect("noise");
                    let recording = scenario
                        .record(speaker, mic, &excitation, Some(noise), 0.0)
                        .expect("record");
                    let source = scenario.speaker(speaker);
                    let distance = ((source.x - mic.x).powi(2)
                        + (source.y - mic.y).powi(2)
                        + (source.z - mic.z).powi(2))
                    .sqrt();
                    let truth = offset as f64 + distance / SPEED_OF_SOUND_M_S * f64::from(fs);
                    let arrival = detect_arrival(&recording, &click, offset..offset + 2_400)
                        .expect("arrival");
                    errors_m.push(samples_to_metres((arrival.sample - truth).abs(), fs));
                }
            }
        }
        errors_m.sort_by(f64::total_cmp);
        let median = errors_m[errors_m.len() / 2];
        let worst = errors_m[errors_m.len() - 1];
        println!("arrival error median {median:.4} m, worst {worst:.4} m");
        assert!(median <= 0.02, "median {median}");
        assert!(worst <= 0.05, "worst {worst}");
    }
}
