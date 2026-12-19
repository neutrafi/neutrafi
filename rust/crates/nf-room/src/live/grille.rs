use super::{
    circular_phase, click_onset, steady_clicks, MAX_RANGE_M, MIN_GRILLE_SNR_DB, RIGHT_FRACTION,
};
use crate::image_source::SPEED_OF_SOUND_M_S;
use crate::locate::{click_range_m, Click, DriftEstimator};

/// When clicks play, on the playback clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClickSchedule {
    /// Samples from one left click to the next.
    pub period_samples: f64,
}

impl ClickSchedule {
    /// A 0.3 s period: about 6.7 clicks per second in all.
    pub fn new(sample_rate: u32) -> Self {
        Self {
            period_samples: (0.3 * f64::from(sample_rate)).round(),
        }
    }

    /// Playback sample where click `k` of `channel` (0 left, 1 right) starts.
    pub fn scheduled(&self, k: u64, channel: usize) -> f64 {
        let offset = if channel == 0 {
            0.0
        } else {
            (RIGHT_FRACTION * self.period_samples).round()
        };
        k as f64 * self.period_samples + offset
    }

    /// Playback for `periods` periods: `[left, right]` channel samples.
    pub fn render(&self, click: &Click, periods: u64) -> [Vec<f64>; 2] {
        let len = click.in_phase.len();
        let total = (periods as f64 * self.period_samples).ceil() as usize + len;
        let mut channels = [vec![0.0; total], vec![0.0; total]];
        for k in 0..periods {
            for (channel, samples) in channels.iter_mut().enumerate() {
                let start = self.scheduled(k, channel) as usize;
                samples[start..start + len].copy_from_slice(&click.in_phase);
            }
        }
        channels
    }
}

/// The loudest click onset in each period-long stretch of `recording`, as
/// fractional sample indices into `recording`. Clicks less than
/// 20 dB over their stretch are dropped.
pub fn loudest_arrivals(recording: &[f64], click: &Click, schedule: &ClickSchedule) -> Vec<f64> {
    let period = schedule.period_samples as usize;
    let len = click.in_phase.len();
    let mut arrivals = Vec::new();
    let mut start = 0;
    while period > 0 && start + len <= recording.len() {
        let end = (start + period + len).min(recording.len());
        // A click length of lead-in, so a click right at the stretch start still has its rise.
        let from = start.saturating_sub(len);
        let lead = start - from;
        if let Some((onset, snr_db)) =
            click_onset(&recording[from..end], click, lead..lead + period)
        {
            if snr_db >= MIN_GRILLE_SNR_DB {
                arrivals.push(from as f64 + onset);
            }
        }
        start += period;
    }
    arrivals
}

/// What the grille step found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrilleResult {
    /// Capture samples per playback sample.
    pub clock_ratio: f64,
    /// Loop latency of each channel (0 left, 1 right) in playback samples.
    /// Both include the capture's unknown start, so they are only meaningful
    /// together and only for this capture stream.
    pub latency_samples: [f64; 2],
    /// The first hold (at the left speaker) heard the right channel loudest:
    /// the cables are swapped.
    pub swapped: bool,
}

/// Grille result from the loud arrivals while the mic was held at the left
/// speaker (`first_hold`) and then at the right speaker (`second_hold`), in
/// capture samples. `grille_m` is how far in front of the grille the mic was.
/// Returns `None` with fewer than three steady clicks per hold, a clock ratio
/// that cannot be fitted, or holds whose timing fits neither wiring.
pub fn grille_result(
    first_hold: &[f64],
    second_hold: &[f64],
    schedule: &ClickSchedule,
    grille_m: f64,
    sample_rate: u32,
) -> Option<GrilleResult> {
    let period = schedule.period_samples;
    if !grille_m.is_finite() || grille_m < 0.0 || period <= 0.0 || sample_rate == 0 {
        return None;
    }
    let holds = [
        steady_clicks(first_hold, period)?,
        steady_clicks(second_hold, period)?,
    ];
    let mut drift = DriftEstimator::new();
    for (group, clicks) in holds.iter().enumerate() {
        for &(index, arrival) in clicks {
            drift.add(group as u32, index * period, arrival);
        }
    }
    let ratio = drift.clock_ratio()?;
    let phase = |clicks: &[(f64, f64)]| {
        circular_phase(clicks.iter().map(|(_, arrival)| arrival / ratio), period)
    };
    let (first, second) = (phase(&holds[0])?, phase(&holds[1])?);
    let right_offset = schedule.scheduled(0, 1);
    let gap = (second - first).rem_euclid(period);
    let normal = (gap - right_offset).abs();
    let reversed = (gap - (period - right_offset)).abs();
    if normal.min(reversed) > 0.05 * period {
        return None;
    }
    let swapped = reversed < normal;
    let travel = grille_m / SPEED_OF_SOUND_M_S * f64::from(sample_rate);
    // The channel each hold heard loudest.
    let (left_phase, right_phase) = if swapped {
        (second, first)
    } else {
        (first, second)
    };
    let left = (left_phase - travel).rem_euclid(period);
    let right_raw = (right_phase - right_offset - travel).rem_euclid(period);
    let right = right_raw + period * ((left - right_raw) / period).round();
    Some(GrilleResult {
        clock_ratio: ratio,
        latency_samples: [left, right],
        swapped,
    })
}

/// Speaker spacing in metres from the other speaker's quiet clicks while the
/// mic was at the second grille. `recording` holds that hold and starts at
/// capture sample `start_sample`. Uses the median of at least three clicks.
pub fn grille_spacing_m(
    recording: &[f64],
    start_sample: f64,
    click: &Click,
    schedule: &ClickSchedule,
    grille: &GrilleResult,
    grille_m: f64,
    sample_rate: u32,
) -> Option<f64> {
    // The second hold is at the right speaker; the far one, the left speaker,
    // plays the right channel when the cables are swapped.
    let far = if grille.swapped { 1 } else { 0 };
    let len = click.in_phase.len();
    let max_travel = MAX_RANGE_M / SPEED_OF_SOUND_M_S * f64::from(sample_rate);
    let end_sample = start_sample + recording.len() as f64;
    let latency = grille.latency_samples[far];
    let ratio = grille.clock_ratio;
    let mut k = ((start_sample / ratio - latency) / schedule.period_samples)
        .floor()
        .max(0.0) as u64;
    let mut ranges = Vec::new();
    loop {
        let scheduled = schedule.scheduled(k, far);
        let earliest = (scheduled + latency) * ratio;
        if earliest + max_travel + len as f64 > end_sample {
            break;
        }
        k += 1;
        if earliest < start_sample {
            continue;
        }
        let from = (earliest - start_sample).floor() as usize;
        let to =
            ((earliest + max_travel - start_sample).ceil() as usize + len).min(recording.len());
        if to < from + len + 3 {
            continue;
        }
        if let Some((onset, _)) = click_onset(&recording[from..to], click, 0..to - from - len) {
            let arrival = start_sample + from as f64 + onset;
            let range = click_range_m(scheduled, arrival, ratio, latency, sample_rate);
            if range.is_finite() && range > grille_m {
                ranges.push((range * range - grille_m * grille_m).sqrt());
            }
        }
    }
    if ranges.len() < 3 {
        return None;
    }
    ranges.sort_by(f64::total_cmp);
    Some(ranges[ranges.len() / 2])
}
