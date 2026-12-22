use super::{
    circular_phase, click_onset, envelope, steady_clicks, HOLD_PERIODS, MAX_RANGE_M,
    MIN_GRILLE_LEAD_DB, MIN_GRILLE_SNR_DB, RIGHT_FRACTION, STILL,
};
use crate::image_source::SPEED_OF_SOUND_M_S;
use crate::locate::{samples_to_metres, Click, DriftEstimator};

/// Largest difference between the two channels' latencies, in seconds. A
/// speaker delay for time alignment is a few milliseconds.
const MAX_DELAY_S: f64 = 0.005;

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

/// One hold at a grille: capture samples from capture index `first` on, and
/// where the near speaker's clicks start in them, as capture indices.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hold {
    pub first: u64,
    pub samples: Vec<f64>,
    pub clicks: Vec<f64>,
    /// Whole periods of `samples` searched for clicks.
    pub periods: usize,
}

impl Hold {
    /// Search the next whole period for the near speaker's click. False when
    /// it is not complete yet.
    pub fn next_period(&mut self, click: &Click, schedule: &ClickSchedule) -> bool {
        let period = schedule.period_samples as usize;
        let len = click.in_phase.len();
        let start = self.periods * period;
        // A click length of lead-in, so a click right at the start still has its rise.
        let from = start.saturating_sub(len);
        let Some(stretch) = self.samples.get(from..start + period + len) else {
            return false;
        };
        if let Some(at) = near_click(stretch, start - from, click, period) {
            self.clicks.push((self.first + from as u64) as f64 + at);
        }
        self.periods += 1;
        true
    }

    /// Forget the oldest period.
    pub fn drop_period(&mut self, schedule: &ClickSchedule) {
        let period = (schedule.period_samples as usize).min(self.samples.len());
        self.samples.drain(..period);
        self.first += period as u64;
        self.periods = self.periods.saturating_sub(1);
        let first = self.first as f64;
        self.clicks.retain(|at| *at >= first);
    }

    /// The near clicks when the mic stood still at one grille for the whole
    /// hold, each with its period index: all but two of [`HOLD_PERIODS`] from
    /// one distance.
    pub fn still_clicks(&self, schedule: &ClickSchedule) -> Option<Vec<(f64, f64)>> {
        steady_clicks(&self.clicks, schedule.period_samples, STILL)
            .filter(|kept| kept.len() + 2 >= HOLD_PERIODS as usize)
    }
}

/// Start of the loudest click in the `period` samples of `stretch` after
/// `lead`. `None` when it is less than 20 dB over the stretch, or when the
/// other speaker's click, 0.4 or 0.6 of a period away, is less than 15 dB
/// quieter: the mic is not close to one speaker then.
fn near_click(stretch: &[f64], lead: usize, click: &Click, period: usize) -> Option<f64> {
    let (onset, snr_db) = click_onset(stretch, click, lead..lead + period)?;
    if snr_db < MIN_GRILLE_SNR_DB {
        return None;
    }
    let envelope = envelope(stretch, click)?;
    let top = |from: f64, to: f64| {
        let to = (to.max(0.0) as usize).min(envelope.len());
        let from = (from.max(0.0) as usize).min(to);
        envelope[from..to].iter().copied().fold(0.0, f64::max)
    };
    let (len, period) = (click.in_phase.len() as f64, period as f64);
    let near = top(onset - len, onset + len);
    let other = top(onset + 0.3 * period, onset + 0.7 * period)
        .max(top(onset - 0.7 * period, onset - 0.3 * period));
    (near >= other * 10.0_f64.powf(MIN_GRILLE_LEAD_DB / 20.0)).then_some(onset)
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

/// Grille result and speaker spacing in metres from the hold at the left
/// speaker and then the one at the right speaker. `grille_m` is how far in
/// front of the grille the mic was. `None` when the mic did not stand still in
/// a hold, the timing fits neither wiring (such as a mic still at the first
/// speaker), or the far speaker's clicks are not heard.
///
/// Each hold hears the near click and, a moment later, the far one across the
/// room. The two delays give the spacing and the difference in latency without
/// the clock, so the time spent walking between the speakers does not matter,
/// and that time then gives a precise clock ratio.
pub(crate) fn fit_grille(
    [first, second]: [&Hold; 2],
    click: &Click,
    schedule: &ClickSchedule,
    grille_m: f64,
    sample_rate: u32,
) -> Option<(GrilleResult, f64)> {
    let period = schedule.period_samples;
    if !grille_m.is_finite() || grille_m < 0.0 || sample_rate == 0 {
        return None;
    }
    let (near, next) = (
        first.still_clicks(schedule)?,
        second.still_clicks(schedule)?,
    );
    let right_offset = schedule.scheduled(0, 1);
    let gap = (next[0].1 - near[near.len() - 1].1).rem_euclid(period);
    let normal = (gap - right_offset).abs();
    let reversed = (gap - (period - right_offset)).abs();
    if normal.min(reversed) > 0.05 * period {
        return None;
    }
    let swapped = reversed < normal;
    // From a near click to the far one after it, as scheduled, in each hold.
    let after = if swapped {
        [period - right_offset, right_offset]
    } else {
        [right_offset, period - right_offset]
    };
    let late = [
        far_delay(first, &near, after[0], click, period, sample_rate)?,
        far_delay(second, &next, after[1], click, period, sample_rate)?,
    ];
    let far_m = grille_m + samples_to_metres((late[0] + late[1]) / 2.0, sample_rate);
    if far_m <= grille_m {
        return None;
    }
    let spacing_m = (far_m * far_m - grille_m * grille_m).sqrt();
    // Latency of the second hold's channel over the first hold's.
    let more = (late[0] - late[1]) / 2.0;

    let (start, jump) = (near[0].1, after[0] + more);
    let between = ((next[0].1 - start - jump) / period).round() * period + jump;
    let mut drift = DriftEstimator::new();
    for (index, at) in &near {
        drift.add(0, index * period, *at);
    }
    for (index, at) in &next {
        drift.add(0, between + index * period, *at);
    }
    let clock_ratio = drift.clock_ratio()?;

    let travel = grille_m / SPEED_OF_SOUND_M_S * f64::from(sample_rate);
    let phase = circular_phase(next.iter().map(|(_, at)| at / clock_ratio), period)?;
    let channel = usize::from(!swapped);
    let latency = phase - schedule.scheduled(0, channel) - travel;
    let mut latency_samples = [latency - more; 2];
    latency_samples[channel] = latency;
    let [left, right] = latency_samples;
    let whole = left - left.rem_euclid(period);
    Some((
        GrilleResult {
            clock_ratio,
            latency_samples: [left - whole, right - whole],
            swapped,
        },
        spacing_m,
    ))
}

/// How much later than scheduled the far speaker's clicks follow the `near`
/// ones of one hold, in capture samples: the median, when most agree on it.
/// `after` is the scheduled time from a near click to the far one.
fn far_delay(
    hold: &Hold,
    near: &[(f64, f64)],
    after: f64,
    click: &Click,
    period: f64,
    sample_rate: u32,
) -> Option<f64> {
    let fs = f64::from(sample_rate);
    let len = click.in_phase.len();
    let early = MAX_DELAY_S * fs;
    let span = (early + MAX_RANGE_M / SPEED_OF_SOUND_M_S * fs).ceil() as usize;
    let mut delays: Vec<f64> = near
        .iter()
        .filter_map(|(_, at)| {
            let due = at - hold.first as f64 + after;
            let from = (due - early).max(0.0) as usize;
            let recording = hold.samples.get(from..from + span + len)?;
            let (onset, _) = click_onset(recording, click, 0..span)?;
            Some(from as f64 + onset - due)
        })
        .collect();
    delays.sort_by(f64::total_cmp);
    let median = *delays.get(delays.len() / 2)?;
    // Noise alone gives a new place every time; a click keeps its place.
    let agrees = |delay: &&f64| (**delay - median).abs() <= STILL * period;
    let agree = delays.iter().filter(agrees).count();
    (agree >= 3 && 2 * agree >= delays.len()).then_some(median)
}
