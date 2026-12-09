//! Live locating from a click stream: the grille step.
//!
//! Clicks follow a fixed schedule on the playback clock: a left click every
//! period and a right click [`RIGHT_FRACTION`] of a period after it. The
//! uneven spacing tells the two channels apart in a capture that started at an
//! unknown time. While the mic is held at each speaker's grille, the loud
//! clicks give the clock ratio, each channel's loop latency and whether the
//! cables are swapped; the other speaker's quiet clicks give the spacing.
//! Grille latency is used only inside the locator (positioning rule R3).
//!
//! Use [`crate::locate::ClickBand::B`] clicks and [`click_onset`] timing. In
//! the synthetic living room, the wider envelope of band A lets the reflection
//! off the wall behind a speaker pull the peak by up to 11 samples (8 cm);
//! band B's onset stays within half a sample.

use std::f64::consts::TAU;
use std::ops::Range;

use crate::fft;
use crate::image_source::SPEED_OF_SOUND_M_S;
use crate::locate::{click_range_m, detect_arrival, Click, DriftEstimator};

/// Fraction of a period from a left click to the following right click.
pub const RIGHT_FRACTION: f64 = 0.4;
/// Farthest click the locator looks for, in metres.
pub const MAX_RANGE_M: f64 = 10.0;
/// Where a click's onset is timed: this fraction of its first envelope peak,
/// on the rise. Reflections pull the peak but arrive after the rise.
pub const ONSET_FRACTION: f64 = 0.3;
/// Weakest grille click kept, in dB over the median envelope of its stretch.
const MIN_GRILLE_SNR_DB: f64 = 20.0;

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
#[allow(clippy::too_many_arguments)]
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

/// Start of the direct sound of `click` in `recording`, for click starts in
/// `search`, and its SNR in dB. [`detect_arrival`] finds the first peak; the
/// envelope's rise through [`ONSET_FRACTION`] of that peak is then moved by the
/// same rise on a clean click. `None` when the rise is not clear, such as when
/// the recording starts inside it or the envelope before it stays high.
pub fn click_onset(recording: &[f64], click: &Click, search: Range<usize>) -> Option<(f64, f64)> {
    let found = detect_arrival(recording, click, search)?;
    let len = click.in_phase.len();
    let mut clean = vec![0.0; 3 * len];
    clean[len..2 * len].copy_from_slice(&click.in_phase);
    let clean_rise = len as f64 - rise_crossing(&envelope(&clean, click)?, len, usize::MAX)?;
    let max_rise = (2.0 * clean_rise).ceil() as usize;
    let peak = found.sample.round() as usize;
    let crossing = rise_crossing(&envelope(recording, click)?, peak, max_rise)?;
    Some((crossing + clean_rise, found.snr_db))
}

/// Matched-filter envelope: index `k` is a click starting at `recording[k]`.
fn envelope(recording: &[f64], click: &Click) -> Option<Vec<f64>> {
    let len = click.in_phase.len();
    if len == 0 || recording.len() < len {
        return None;
    }
    let reversed = |signal: &[f64]| signal.iter().rev().copied().collect::<Vec<f64>>();
    let in_phase = fft::convolve(recording, &reversed(&click.in_phase)).ok()?;
    let quadrature = fft::convolve(recording, &reversed(&click.quadrature)).ok()?;
    Some(
        (len - 1..recording.len())
            .map(|n| in_phase[n].hypot(quadrature[n]))
            .collect(),
    )
}

/// Fractional index where `envelope` rises through [`ONSET_FRACTION`] of the
/// local peak at or next to `peak`, at most `max_rise` samples before it.
fn rise_crossing(envelope: &[f64], peak: usize, max_rise: usize) -> Option<f64> {
    let mut top = peak.min(envelope.len().checked_sub(1)?);
    while top + 1 < envelope.len() && envelope[top + 1] > envelope[top] {
        top += 1;
    }
    while top > 0 && envelope[top - 1] > envelope[top] {
        top -= 1;
    }
    let level = ONSET_FRACTION * envelope[top];
    let mut index = top;
    while index > 0 && envelope[index - 1] >= level {
        index -= 1;
        if top - index > max_rise {
            return None;
        }
    }
    if index == 0 || !level.is_finite() || level <= 0.0 {
        return None;
    }
    let (below, above) = (envelope[index - 1], envelope[index]);
    Some(index as f64 - 1.0 + (level - below) / (above - below))
}

/// Arrivals that keep one steady phase: the largest group within 2 % of a
/// period of each other, each indexed by whole periods from the first kept
/// one. `None` with fewer than three.
fn steady_clicks(arrivals: &[f64], period: f64) -> Option<Vec<(f64, f64)>> {
    let close = |a: f64, b: f64| {
        let distance = (a - b).rem_euclid(period);
        distance.min(period - distance) <= 0.02 * period
    };
    let anchor = arrivals
        .iter()
        .copied()
        .max_by_key(|a| arrivals.iter().filter(|b| close(*a, **b)).count())?;
    let kept: Vec<f64> = arrivals
        .iter()
        .copied()
        .filter(|arrival| arrival.is_finite() && close(*arrival, anchor))
        .collect();
    let first = *kept.first()?;
    (kept.len() >= 3).then(|| {
        kept.iter()
            .map(|arrival| (((arrival - first) / period).round(), *arrival))
            .collect()
    })
}

/// Mean position of `values` on a circle of circumference `period`, in
/// `[0, period)`. `None` when empty or when the values spread too widely.
fn circular_phase(values: impl Iterator<Item = f64>, period: f64) -> Option<f64> {
    let (mut x, mut y, mut n) = (0.0_f64, 0.0_f64, 0.0_f64);
    for value in values {
        let angle = TAU * value / period;
        x += angle.cos();
        y += angle.sin();
        n += 1.0;
    }
    if n == 0.0 || x.hypot(y) / n < 0.99 {
        return None;
    }
    Some((y.atan2(x) / TAU * period).rem_euclid(period))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_source::{add_white_noise, Vec3};
    use crate::locate::{click, ClickBand};
    use crate::scenario::{apply_clock_drift, Scenario, Speaker};

    const FS: u32 = 48_000;
    const GRILLE_M: f64 = 0.02;
    const DRIFT_PPM: f64 = 50.0;

    /// Six seconds of clicks: the mic at the left grille for ten periods, then
    /// at the right grille. 50 ppm drift, 30 dB noise, and the first 7 777
    /// samples lost so the stream starts at an unknown time. Returns the
    /// stream and the capture index where the second hold starts.
    fn grille_stream(swap: bool) -> (Vec<f64>, usize) {
        let scenario = Scenario::living_room();
        let schedule = ClickSchedule::new(FS);
        let [left, right] = schedule.render(&click(ClickBand::B, FS), 20);
        let (to_left, to_right) = if swap {
            (&right, &left)
        } else {
            (&left, &right)
        };
        let at_grille = |speaker: Speaker| {
            let source = scenario.speaker(speaker);
            Vec3::new(source.x, source.y + GRILLE_M, source.z)
        };
        let heard_at = |mic: Vec3| -> Vec<f64> {
            let a = scenario
                .record(Speaker::Left, mic, to_left, None, 0.0)
                .expect("left");
            let b = scenario
                .record(Speaker::Right, mic, to_right, None, 0.0)
                .expect("right");
            a.iter().zip(&b).map(|(x, y)| x + y).collect()
        };
        let near_left = heard_at(at_grille(Speaker::Left));
        let near_right = heard_at(at_grille(Speaker::Right));
        let split = 10 * schedule.period_samples as usize;
        let mut mix = near_left[..split].to_vec();
        mix.extend_from_slice(&near_right[split..]);
        let drifted = apply_clock_drift(&mix, DRIFT_PPM);
        let noisy = add_white_noise(&drifted, 30.0, 11).expect("noise");
        let lost = 7_777;
        let second_hold = (split as f64 * (1.0 + DRIFT_PPM * 1e-6)) as usize - lost;
        (noisy[lost..].to_vec(), second_hold)
    }

    fn grille_from(stream: &[f64], split: usize) -> (Option<GrilleResult>, Option<f64>) {
        let click = click(ClickBand::B, FS);
        let schedule = ClickSchedule::new(FS);
        let first = loudest_arrivals(&stream[..split], &click, &schedule);
        let second: Vec<f64> = loudest_arrivals(&stream[split..], &click, &schedule)
            .into_iter()
            .map(|arrival| arrival + split as f64)
            .collect();
        let grille = grille_result(&first, &second, &schedule, GRILLE_M, FS);
        let spacing = grille.and_then(|grille| {
            grille_spacing_m(
                &stream[split..],
                split as f64,
                &click,
                &schedule,
                &grille,
                GRILLE_M,
                FS,
            )
        });
        (grille, spacing)
    }

    #[test]
    fn the_schedule_spaces_right_clicks_unevenly() {
        let schedule = ClickSchedule::new(FS);
        assert_eq!(schedule.period_samples, 14_400.0);
        assert_eq!(schedule.scheduled(0, 1), 5_760.0);
        assert_eq!(schedule.scheduled(2, 0), 28_800.0);
        let click = click(ClickBand::A, FS);
        let [left, right] = schedule.render(&click, 3);
        let len = click.in_phase.len();
        assert_eq!(left.len(), 3 * 14_400 + len);
        assert_eq!(&left[14_400..14_400 + len], click.in_phase.as_slice());
        assert_eq!(&right[5_760..5_760 + len], click.in_phase.as_slice());
        assert!(left[5_760..5_760 + len].iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn the_grille_finds_drift_wiring_and_spacing() {
        let (stream, split) = grille_stream(false);
        let (grille, spacing) = grille_from(&stream, split);
        let grille = grille.expect("grille");
        let spacing = spacing.expect("spacing");
        let ppm = (grille.clock_ratio - 1.0) * 1e6;
        println!(
            "normal wiring: {ppm:.2} ppm, latency {:?}, spacing {spacing:.4} m",
            grille.latency_samples
        );
        assert!(!grille.swapped);
        assert!((ppm - DRIFT_PPM).abs() < 3.0, "drift {ppm}");
        assert!((spacing - 2.0).abs() <= 0.02, "spacing {spacing}");
    }

    #[test]
    fn swapped_cables_are_found() {
        let (stream, split) = grille_stream(true);
        let (grille, spacing) = grille_from(&stream, split);
        let grille = grille.expect("grille");
        let spacing = spacing.expect("spacing");
        println!(
            "swapped wiring: latency {:?}, spacing {spacing:.4} m",
            grille.latency_samples
        );
        assert!(grille.swapped);
        assert!((spacing - 2.0).abs() <= 0.02, "spacing {spacing}");
    }

    #[test]
    fn onset_ignores_a_close_reflection() {
        let click = click(ClickBand::B, FS);
        let len = click.in_phase.len();
        let mut recording = vec![0.0; 4 * len];
        for (n, sample) in click.in_phase.iter().enumerate() {
            recording[1_000 + n] += sample;
            recording[1_063 + n] += 0.7 * sample;
        }
        let (onset, _) = click_onset(&recording, &click, 0..2 * len).expect("onset");
        let peak = detect_arrival(&recording, &click, 0..2 * len).expect("peak");
        println!("onset {onset:.3}, peak {:.3}", peak.sample);
        assert!((onset - 1_000.0).abs() < 0.5, "onset {onset}");
        assert!(click_onset(&recording[1_010..], &click, 0..len).is_none());
    }

    #[test]
    fn unsteady_or_short_holds_give_nothing() {
        let schedule = ClickSchedule::new(FS);
        let steady: Vec<f64> = (0..6).map(|k| 1_000.0 + f64::from(k) * 14_400.0).collect();
        let right: Vec<f64> = steady.iter().map(|a| a + 5_760.0).collect();
        assert!(grille_result(&steady, &right, &schedule, GRILLE_M, FS).is_some());
        assert!(grille_result(&steady[..2], &right, &schedule, GRILLE_M, FS).is_none());
        // Half a period apart fits neither wiring.
        let halfway: Vec<f64> = steady.iter().map(|a| a + 7_200.0).collect();
        assert!(grille_result(&steady, &halfway, &schedule, GRILLE_M, FS).is_none());
        assert!(grille_result(&steady, &right, &schedule, f64::NAN, FS).is_none());
    }
}
