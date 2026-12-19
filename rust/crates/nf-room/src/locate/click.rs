use crate::fft;
use crate::image_source::SPEED_OF_SOUND_M_S;
use std::ops::Range;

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

/// Distance in metres from a speaker to the mic for one click, undoing the
/// clock ratio and that speaker's loop latency (playback samples).
pub fn click_range_m(
    scheduled_sample: f64,
    arrival_sample: f64,
    clock_ratio: f64,
    latency_samples: f64,
    sample_rate: u32,
) -> f64 {
    samples_to_metres(
        arrival_sample / clock_ratio - scheduled_sample - latency_samples,
        sample_rate,
    )
}

/// Loop latency in playback samples from grille clicks `(scheduled, arrival)`,
/// with the mic `grille_distance_m` in front of the speaker. Uses the median.
pub fn grille_latency_samples(
    clicks: &[(f64, f64)],
    clock_ratio: f64,
    grille_distance_m: f64,
    sample_rate: u32,
) -> Option<f64> {
    if !clock_ratio.is_finite() || clock_ratio <= 0.0 {
        return None;
    }
    let mut lags: Vec<f64> = clicks
        .iter()
        .map(|(scheduled, arrival)| arrival / clock_ratio - scheduled)
        .filter(|lag| lag.is_finite())
        .collect();
    if lags.is_empty() {
        return None;
    }
    lags.sort_by(f64::total_cmp);
    let travel = grille_distance_m / SPEED_OF_SOUND_M_S * f64::from(sample_rate);
    Some(lags[lags.len() / 2] - travel)
}
