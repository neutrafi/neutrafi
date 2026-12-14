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
use crate::locate::{
    click, click_range_m, detect_arrival, solve_two_ranges, Click, ClickBand, DriftEstimator, Fix,
    PairGeometry, StillnessConfig, StillnessDetector, TrackState, Tracker, TrackerConfig,
};

/// Fraction of a period from a left click to the following right click.
pub const RIGHT_FRACTION: f64 = 0.4;
/// Farthest click the locator looks for, in metres.
pub const MAX_RANGE_M: f64 = 10.0;
/// Where a click's onset is timed: this fraction of its first envelope peak,
/// on the rise. Reflections pull the peak but arrive after the rise.
pub const ONSET_FRACTION: f64 = 0.3;
/// Weakest grille click kept, in dB over the median envelope of its stretch.
const MIN_GRILLE_SNR_DB: f64 = 20.0;
/// Weakest live click kept, in dB over the median envelope just before the
/// earliest arrival. In the simulated living room, noise alone peaks 4 to 9 dB
/// over that floor and clicks heard across the seat 18 to 35 dB.
const MIN_LIVE_SNR_DB: f64 = 12.0;
/// Click periods searched for the new phase after the clicks restart.
const ACQUIRE_PERIODS: usize = 4;
/// Largest change in range difference accepted across a pause, in metres.
const MAX_SHIFT_M: f64 = 1.0;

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

/// One click period of live locating.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveUpdate {
    /// Time of the period's left click on the playback clock, in seconds,
    /// counted from an arbitrary whole period.
    pub time_s: f64,
    /// Range to each speaker (0 left, 1 right) in metres, when its click was heard.
    pub ranges_m: [Option<f64>; 2],
    /// Position from this period's two ranges alone.
    pub fix: Option<Fix>,
    /// The smoothed live dot.
    pub track: Option<TrackState>,
    /// The mic has held still for the stillness window (timing only).
    pub still: bool,
}

/// Turns the capture stream after the grille step into live positions, one
/// per click period. Positions only guide the mic (positioning rule R1): nothing
/// here weights or selects captures.
#[derive(Clone, Debug)]
pub struct LiveLocator {
    click: Click,
    schedule: ClickSchedule,
    grille: GrilleResult,
    geometry: PairGeometry,
    sample_rate: u32,
    /// Capture index of `samples[0]`.
    first_sample: u64,
    samples: Vec<f64>,
    next_period: u64,
    last_time_s: Option<f64>,
    tracker: Tracker,
    stillness: StillnessDetector,
}

impl LiveLocator {
    /// Locate from capture sample `from_sample` on, in the same capture stream
    /// the grille step used.
    pub fn new(
        click: Click,
        schedule: ClickSchedule,
        grille: GrilleResult,
        geometry: PairGeometry,
        sample_rate: u32,
        from_sample: u64,
    ) -> Self {
        let mut locator = Self {
            click,
            schedule,
            grille,
            geometry,
            sample_rate,
            first_sample: from_sample,
            samples: Vec::new(),
            next_period: 0,
            last_time_s: None,
            tracker: Tracker::new(TrackerConfig::default()),
            stillness: StillnessDetector::new(StillnessConfig::default()),
        };
        locator.next_period = locator.first_period_from(from_sample);
        locator
    }

    /// Add capture samples that start at capture index `start`, and return an
    /// update for every period whose clicks are now complete. Samples already
    /// added are ignored. A gap drops the periods it touches and restarts the
    /// stillness window.
    pub fn push(&mut self, start: u64, chunk: &[f64]) -> Vec<LiveUpdate> {
        let end = self.first_sample + self.samples.len() as u64;
        if start + chunk.len() as u64 <= end {
            return Vec::new();
        }
        if start > end {
            self.samples.clear();
            self.first_sample = start;
            self.next_period = self.next_period.max(self.first_period_from(start));
            self.stillness.reset();
        }
        let end = self.first_sample + self.samples.len() as u64;
        let skip = end.saturating_sub(start) as usize;
        self.samples.extend_from_slice(&chunk[skip..]);
        let mut updates = Vec::new();
        while let Some(update) = self.next_update() {
            updates.push(update);
        }
        let keep_from = self
            .window(self.next_period, 0)
            .0
            .min(self.window(self.next_period, 1).0)
            .saturating_sub(2 * self.click.in_phase.len() as u64);
        if keep_from > self.first_sample {
            let drop = ((keep_from - self.first_sample) as usize).min(self.samples.len());
            self.samples.drain(..drop);
            self.first_sample += drop as u64;
        }
        updates
    }

    /// Capture range `[from, to)` of click starts for channel `channel` in
    /// period `k`, for any range up to [`MAX_RANGE_M`], plus one click length.
    fn window(&self, k: u64, channel: usize) -> (u64, u64) {
        let earliest = (self.schedule.scheduled(k, channel) + self.grille.latency_samples[channel])
            * self.grille.clock_ratio;
        let max_travel = MAX_RANGE_M / SPEED_OF_SOUND_M_S * f64::from(self.sample_rate);
        let from = earliest.floor().max(0.0) as u64;
        let to = (earliest + max_travel).ceil().max(0.0) as u64 + self.click.in_phase.len() as u64;
        (from, to)
    }

    /// First period whose click windows, lead-in included, both start at or
    /// after capture index `from`.
    fn first_period_from(&self, from: u64) -> u64 {
        let lead = 2 * self.click.in_phase.len() as u64;
        let latest = self.grille.latency_samples[0].max(self.grille.latency_samples[1]);
        let mut k = ((from as f64 / self.grille.clock_ratio - latest)
            / self.schedule.period_samples)
            .floor()
            .max(0.0) as u64;
        while self.window(k, 0).0 < from + lead || self.window(k, 1).0 < from + lead {
            k += 1;
        }
        k
    }

    /// Range to one speaker in period `k`, if its click is buffered and heard.
    fn range_m(&self, k: u64, channel: usize) -> Option<f64> {
        let (from, to) = self.window(k, channel);
        let len = self.click.in_phase.len();
        // Two click lengths before the earliest arrival: the first holds only
        // noise and room tail, for the floor; the second leaves the onset room
        // for its rise.
        let lead_from = from.checked_sub(2 * len as u64)?;
        if lead_from < self.first_sample {
            return None;
        }
        let lead = 2 * len;
        let start = (lead_from - self.first_sample) as usize;
        let stop = ((to - self.first_sample) as usize).min(self.samples.len());
        let recording = self.samples.get(start..stop)?;
        let last_start = recording.len().checked_sub(len)?;
        if last_start < lead + 3 {
            return None;
        }
        let (onset, _) = click_onset(recording, &self.click, lead..last_start)?;
        if live_snr_db(&envelope(recording, &self.click)?, lead - len, lead)? < MIN_LIVE_SNR_DB {
            return None;
        }
        let range = click_range_m(
            self.schedule.scheduled(k, channel),
            lead_from as f64 + onset,
            self.grille.clock_ratio,
            self.grille.latency_samples[channel],
            self.sample_rate,
        );
        (range.is_finite() && range > 0.0 && range <= MAX_RANGE_M).then_some(range)
    }

    /// The update for the next period, once both its windows are buffered.
    fn next_update(&mut self) -> Option<LiveUpdate> {
        let k = self.next_period;
        let end = self.first_sample + self.samples.len() as u64;
        if self.window(k, 0).1 > end || self.window(k, 1).1 > end {
            return None;
        }
        self.next_period += 1;
        let fs = f64::from(self.sample_rate);
        let ranges_m = [self.range_m(k, 0), self.range_m(k, 1)];
        for (channel, range) in ranges_m.iter().enumerate() {
            if let Some(range) = range {
                let time_s = self.schedule.scheduled(k, channel) / fs;
                self.stillness.add(time_s, channel, *range);
            }
        }
        let fix = match ranges_m {
            [Some(left), Some(right)] => solve_two_ranges(&self.geometry, left, right),
            _ => None,
        };
        let time_s = self.schedule.scheduled(k, 0) / fs;
        let dt_s = self.last_time_s.map_or(0.0, |last| time_s - last);
        self.last_time_s = Some(time_s);
        let track = self.tracker.update(dt_s, fix);
        Some(LiveUpdate {
            time_s,
            ranges_m,
            fix,
            track,
            // Stillness needs this period's clicks heard, not only earlier ones.
            still: ranges_m.iter().any(Option::is_some) && self.stillness.is_still(),
        })
    }

    /// Capture samples [`Self::reanchor`] needs.
    fn reanchor_len(&self) -> usize {
        let period = self.schedule.period_samples * self.grille.clock_ratio;
        let tolerance = MAX_SHIFT_M / SPEED_OF_SOUND_M_S * f64::from(self.sample_rate);
        ((ACQUIRE_PERIODS + 1) as f64 * period + 2.0 * tolerance).ceil() as usize
            + 3 * self.click.in_phase.len()
    }

    /// The grille result for clicks that restarted at an unknown phase, from
    /// `samples` starting at capture index `start`. Clock, wiring and spacing
    /// stay; both latencies move by one shift, set so the mic is heard at
    /// `ranges_m` (the last fix's ranges, or the listener-side midpoint
    /// without one). `None` until [`ACQUIRE_PERIODS`] click periods give at
    /// least three steady left/right pairs.
    fn reanchor(
        &self,
        samples: &[f64],
        start: u64,
        ranges_m: Option<[f64; 2]>,
    ) -> Option<GrilleResult> {
        let fs = f64::from(self.sample_rate);
        let ratio = self.grille.clock_ratio;
        let period = self.schedule.period_samples;
        let captured = period * ratio;
        let len = self.click.in_phase.len();
        let latency = self.grille.latency_samples;
        let ranges = ranges_m.unwrap_or_else(|| {
            let geometry = &self.geometry;
            let [x, y] = geometry.listener_side;
            let dz = geometry.speaker_height_m - geometry.ear_height_m;
            [geometry.left, geometry.right].map(|[sx, sy]| (x - sx).hypot(y - sy).hypot(dz))
        });
        let travel = ranges.map(|range| range / SPEED_OF_SOUND_M_S * fs);
        let right_offset = self.schedule.scheduled(0, 1);
        // Capture samples from a left click to the right click of its period.
        let gap = (right_offset + latency[1] + travel[1] - latency[0] - travel[0]) * ratio;
        let tolerance = MAX_SHIFT_M / SPEED_OF_SOUND_M_S * fs;
        let off_gap = |(left, right): &(f64, f64)| (right - left - gap).abs();
        let mut shifts = Vec::with_capacity(ACQUIRE_PERIODS);
        for j in 0..ACQUIRE_PERIODS {
            // The loudest click of each period-long stretch, with a click of lead-in.
            let from = (j as f64 * captured) as usize;
            let Some(recording) = samples.get(from..from + captured as usize + 2 * len) else {
                break;
            };
            let Some((onset, snr_db)) =
                click_onset(recording, &self.click, len..len + captured as usize)
            else {
                continue;
            };
            if snr_db < MIN_LIVE_SNR_DB {
                continue;
            }
            let heard = from as f64 + onset;
            // A left click has its right click `gap` later; a right click
            // has the next left click a period less `gap` later.
            let as_left = self
                .onset_near(samples, heard + gap, tolerance)
                .map(|right| (heard, right));
            let as_right = self
                .onset_near(samples, heard + captured - gap, tolerance)
                .map(|left| (left, heard + captured));
            let Some((left, right)) = [as_left, as_right]
                .into_iter()
                .flatten()
                .min_by(|a, b| off_gap(a).total_cmp(&off_gap(b)))
            else {
                continue;
            };
            // The mean of both channels' shifts. A move across the pause that
            // changes both ranges alike looks like the restart itself, so
            // only the change in range difference shows.
            let [left, right] = [left, right].map(|arrival| (start as f64 + arrival) / ratio);
            let shift =
                (left - latency[0] - travel[0] + right - right_offset - latency[1] - travel[1])
                    / 2.0;
            shifts.push(shift.rem_euclid(period));
        }
        let steady = steady_clicks(&shifts, period)?;
        let shift = circular_phase(steady.iter().map(|(_, shift)| *shift), period)?;
        Some(GrilleResult {
            latency_samples: latency.map(|latency| latency + shift),
            ..self.grille
        })
    }

    /// Onset of a click within `tolerance` samples of index `expected` in
    /// `samples`, if it passes the live SNR gate.
    fn onset_near(&self, samples: &[f64], expected: f64, tolerance: f64) -> Option<f64> {
        let len = self.click.in_phase.len();
        let lead = 2 * len;
        let first = (expected - tolerance).floor() - lead as f64;
        if first < 0.0 {
            return None;
        }
        let from = first as usize;
        let recording = samples.get(from..(expected + tolerance).ceil() as usize + len)?;
        let (onset, _) = click_onset(recording, &self.click, lead..recording.len() - len)?;
        (live_snr_db(&envelope(recording, &self.click)?, lead - len, lead)? >= MIN_LIVE_SNR_DB)
            .then_some(from as f64 + onset)
    }
}

/// Click periods each grille hold records.
pub const HOLD_PERIODS: u32 = 10;

/// What [`LiveTracking`] reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackingEvent {
    /// The hold at one speaker's grille (0 left, 1 right) has its clicks.
    Held {
        /// The speaker held at.
        speaker: usize,
    },
    /// Both holds fitted: live updates follow.
    Grille {
        /// Clock, latency and wiring from the holds.
        grille: GrilleResult,
        /// Speaker spacing in metres.
        spacing_m: f64,
    },
    /// The holds gave no steady clicks or no spacing; hold both grilles again.
    GrilleFailed,
    /// One click period of live locating.
    Update(LiveUpdate),
    /// The first fix after the clicks resumed. `moved_m` is how far it lies
    /// from the last fix before the pause, without a fix before it `None`.
    Resumed {
        /// Distance between the two fixes in metres.
        moved_m: Option<f64>,
    },
}

/// Capture samples of one grille hold.
#[derive(Clone, Debug)]
struct Hold {
    /// Capture index of `samples[0]`, set by the first chunk after the hold starts.
    start: Option<u64>,
    samples: Vec<f64>,
}

/// The whole locating session on one capture stream: a hold at each grille,
/// then live updates. Band B clicks on the [`ClickSchedule`] must be playing.
#[derive(Clone, Debug)]
pub struct LiveTracking {
    click: Click,
    schedule: ClickSchedule,
    sample_rate: u32,
    grille_m: f64,
    speaker_height_m: f64,
    ear_height_m: f64,
    holding: Option<(usize, Hold)>,
    holds: [Option<Hold>; 2],
    locator: Option<LiveLocator>,
    /// The clicks are stopped: chunks are dropped.
    paused: bool,
    /// Samples since the clicks resumed, until their new phase is found.
    reacquiring: Option<Hold>,
    /// The newest fix and its two ranges.
    last_fix: Option<(Fix, [f64; 2])>,
    /// Set by a resume until the first fix after it: the last fix before the pause.
    moved_from: Option<Option<Fix>>,
}

impl LiveTracking {
    /// A session with no holds yet. `grille_m` is how far in front of each
    /// grille the mic is held; the heights place the speakers and the ears.
    pub fn new(sample_rate: u32, grille_m: f64, speaker_height_m: f64, ear_height_m: f64) -> Self {
        Self {
            click: click(ClickBand::B, sample_rate),
            schedule: ClickSchedule::new(sample_rate),
            sample_rate,
            grille_m,
            speaker_height_m,
            ear_height_m,
            holding: None,
            holds: [None, None],
            locator: None,
            paused: false,
            reacquiring: None,
            last_fix: None,
            moved_from: None,
        }
    }

    /// Record a hold at `speaker`'s grille (0 left, 1 right) from the next
    /// chunk on. Live updates stop until both grilles are held again; holding
    /// the left grille also forgets an earlier right hold.
    pub fn start_hold(&mut self, speaker: usize) {
        let speaker = speaker.min(1);
        self.locator = None;
        self.reacquiring = None;
        self.last_fix = None;
        self.moved_from = None;
        if speaker == 0 {
            self.holds = [None, None];
        }
        self.holding = Some((
            speaker,
            Hold {
                start: None,
                samples: Vec::new(),
            },
        ));
    }

    /// Stop locating while the clicks are stopped, such as during a sweep:
    /// chunks are dropped until [`Self::resume`]. The grille result stays.
    pub fn pause(&mut self) {
        self.paused = true;
        self.reacquiring = None;
    }

    /// Whether both grille holds fitted, so live locating can run (also while
    /// it re-anchors after a pause).
    pub fn has_grille(&self) -> bool {
        self.locator.is_some()
    }

    /// The clicks restarted at an unknown phase; locate again from capture
    /// index `from_sample` on without new holds. Returns
    /// [`TrackingEvent::GrilleFailed`] when a grille hold was cut by the
    /// pause, as its clicks no longer line up with the next hold.
    pub fn resume(&mut self, from_sample: u64) -> Option<TrackingEvent> {
        if !std::mem::replace(&mut self.paused, false) {
            return None;
        }
        if self.locator.is_some() {
            self.reacquiring = Some(Hold {
                start: Some(from_sample),
                samples: Vec::new(),
            });
            self.moved_from = Some(self.last_fix.map(|(fix, _)| fix));
            return None;
        }
        if self.holding.is_some() || self.holds.iter().any(Option::is_some) {
            self.holding = None;
            self.holds = [None, None];
            return Some(TrackingEvent::GrilleFailed);
        }
        None
    }

    /// Add capture samples that start at capture index `start`. A gap inside
    /// a hold is filled with silence.
    pub fn push(&mut self, start: u64, chunk: &[f64]) -> Vec<TrackingEvent> {
        if self.paused {
            return Vec::new();
        }
        if self.reacquiring.is_some() {
            let updates = self.reacquire(start, chunk);
            return self.live_events(updates);
        }
        if let Some(locator) = &mut self.locator {
            let updates = locator.push(start, chunk);
            return self.live_events(updates);
        }
        let wanted = (f64::from(HOLD_PERIODS) * self.schedule.period_samples).ceil() as usize
            + self.click.in_phase.len();
        let Some((speaker, hold)) = &mut self.holding else {
            return Vec::new();
        };
        let hold_start = *hold.start.get_or_insert(start);
        let end = hold_start + hold.samples.len() as u64;
        if start + chunk.len() as u64 <= end {
            return Vec::new();
        }
        let gap = start.saturating_sub(end) as usize;
        hold.samples
            .resize((hold.samples.len() + gap).min(wanted), 0.0);
        let skip = end.saturating_sub(start) as usize;
        let take = (wanted - hold.samples.len()).min(chunk.len() - skip.min(chunk.len()));
        hold.samples.extend_from_slice(&chunk[skip..skip + take]);
        if hold.samples.len() < wanted {
            return Vec::new();
        }
        let speaker = *speaker;
        let hold_end = hold_start + wanted as u64;
        if let Some((_, hold)) = self.holding.take() {
            self.holds[speaker] = Some(hold);
        }
        let mut events = vec![TrackingEvent::Held { speaker }];
        if self.holds.iter().all(Option::is_some) {
            if let [Some(left), Some(right)] = std::mem::take(&mut self.holds) {
                events.push(self.grille(&left, &right, hold_end));
            }
            if let Some(locator) = &mut self.locator {
                let rest = hold_end.saturating_sub(start) as usize;
                if let Some(tail) = chunk.get(rest..) {
                    let updates = locator.push(start.max(hold_end), tail);
                    events.extend(self.live_events(updates));
                }
            }
        }
        events
    }

    /// Events for live updates, keeping the newest fix and reporting the
    /// first fix after a resume.
    fn live_events(&mut self, updates: Vec<LiveUpdate>) -> Vec<TrackingEvent> {
        let mut events = Vec::with_capacity(updates.len());
        for update in updates {
            events.push(TrackingEvent::Update(update));
            let (Some(fix), [Some(left), Some(right)]) = (update.fix, update.ranges_m) else {
                continue;
            };
            if let Some(before) = self.moved_from.take() {
                events.push(TrackingEvent::Resumed {
                    moved_m: before.map(|before| (fix.x - before.x).hypot(fix.y - before.y)),
                });
            }
            self.last_fix = Some((fix, [left, right]));
        }
        events
    }

    /// Buffer samples after a resume until the new click phase is found,
    /// then locate with it from the start of the buffer. Each failed search
    /// drops one period, so clicks that start late are still found.
    fn reacquire(&mut self, start: u64, chunk: &[f64]) -> Vec<LiveUpdate> {
        let (Some(mut buffer), Some(old)) = (self.reacquiring.take(), self.locator.as_ref()) else {
            return Vec::new();
        };
        let mut first = buffer.start.unwrap_or(start);
        if start > first + buffer.samples.len() as u64 {
            buffer.samples.clear();
            first = start;
        }
        let skip = (first + buffer.samples.len() as u64).saturating_sub(start) as usize;
        buffer
            .samples
            .extend_from_slice(chunk.get(skip..).unwrap_or_default());
        let period = (old.schedule.period_samples * old.grille.clock_ratio).floor() as usize;
        let ranges = self.last_fix.map(|(_, ranges)| ranges);
        while buffer.samples.len() >= old.reanchor_len() {
            if let Some(grille) = old.reanchor(&buffer.samples, first, ranges) {
                let mut locator = LiveLocator::new(
                    old.click.clone(),
                    old.schedule,
                    grille,
                    old.geometry,
                    old.sample_rate,
                    first,
                );
                let updates = locator.push(first, &buffer.samples);
                self.locator = Some(locator);
                return updates;
            }
            buffer.samples.drain(..period);
            first += period as u64;
        }
        buffer.start = Some(first);
        self.reacquiring = Some(buffer);
        Vec::new()
    }

    /// Fit the grille step and start the live locator at `from_sample`.
    fn grille(&mut self, left: &Hold, right: &Hold, from_sample: u64) -> TrackingEvent {
        let arrivals = |hold: &Hold| -> Vec<f64> {
            let start = hold.start.unwrap_or(0) as f64;
            loudest_arrivals(&hold.samples, &self.click, &self.schedule)
                .into_iter()
                .map(|arrival| arrival + start)
                .collect()
        };
        let fs = self.sample_rate;
        let Some(grille) = grille_result(
            &arrivals(left),
            &arrivals(right),
            &self.schedule,
            self.grille_m,
            fs,
        ) else {
            return TrackingEvent::GrilleFailed;
        };
        let Some(spacing_m) = grille_spacing_m(
            &right.samples,
            right.start.unwrap_or(0) as f64,
            &self.click,
            &self.schedule,
            &grille,
            self.grille_m,
            fs,
        ) else {
            return TrackingEvent::GrilleFailed;
        };
        let geometry = PairGeometry {
            left: [0.0, 0.0],
            right: [spacing_m, 0.0],
            speaker_height_m: self.speaker_height_m,
            ear_height_m: self.ear_height_m,
            listener_side: [spacing_m / 2.0, 1.0],
        };
        self.locator = Some(LiveLocator::new(
            self.click.clone(),
            self.schedule,
            grille,
            geometry,
            fs,
            from_sample,
        ));
        TrackingEvent::Grille { grille, spacing_m }
    }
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

/// Highest `envelope` value from index `search_from` on, in dB over the median
/// of `envelope[..floor_end]`. `None` without a floor.
fn live_snr_db(envelope: &[f64], floor_end: usize, search_from: usize) -> Option<f64> {
    let mut floor = envelope.get(..floor_end)?.to_vec();
    floor.sort_by(f64::total_cmp);
    let median = *floor.get(floor.len() / 2)?;
    let peak = envelope
        .get(search_from..)?
        .iter()
        .copied()
        .fold(0.0, f64::max);
    (median > 0.0).then(|| 20.0 * (peak / median).log10())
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
    use crate::scenario::{apply_clock_drift, Scenario, Speaker};

    const FS: u32 = 48_000;
    const GRILLE_M: f64 = 0.02;
    const DRIFT_PPM: f64 = 50.0;
    const LOST: usize = 7_777;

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

    /// Clicks heard along a path: the mic held at each spot for whole periods,
    /// with 50 ppm drift, 30 dB noise and the first `LOST` samples lost.
    fn stream_along(segments: &[(Vec3, u64)]) -> Vec<f64> {
        let schedule = ClickSchedule::new(FS);
        let periods: u64 = segments.iter().map(|(_, count)| count).sum();
        let channels = schedule.render(&click(ClickBand::B, FS), periods);
        let period = schedule.period_samples as usize;
        let spots: Vec<(Vec3, usize)> = segments
            .iter()
            .map(|(mic, count)| (*mic, *count as usize * period))
            .collect();
        record_along(&channels, &spots)
    }

    /// `channels` heard with the mic at each spot for its number of playback
    /// samples, the last spot to the end; then drift, noise and loss as in
    /// [`stream_along`].
    fn record_along(channels: &[Vec<f64>; 2], segments: &[(Vec3, usize)]) -> Vec<f64> {
        let scenario = Scenario::living_room();
        let mut mix = vec![0.0; channels[0].len() + FS as usize];
        let mut start = 0;
        for (index, (mic, count)) in segments.iter().enumerate() {
            let end = if index + 1 == segments.len() {
                channels[0].len()
            } else {
                start + count
            };
            for (speaker, channel) in [
                (Speaker::Left, &channels[0]),
                (Speaker::Right, &channels[1]),
            ] {
                let heard = scenario
                    .record(speaker, *mic, &channel[start..end], None, 0.0)
                    .expect("record");
                for (n, sample) in heard.iter().enumerate() {
                    if let Some(slot) = mix.get_mut(start + n) {
                        *slot += sample;
                    }
                }
            }
            start = end;
        }
        let drifted = apply_clock_drift(&mix, DRIFT_PPM);
        let noisy = add_white_noise(&drifted, 30.0, 23).expect("noise");
        noisy[LOST..].to_vec()
    }

    /// Fixes before a five-second pause in the clicks, fixes after it and the
    /// `Resumed` distance. The mic is at the seat until halfway through the
    /// pause, then at `after`; the clicks restart at another phase.
    fn across_a_pause(after: Vec3) -> (Vec<Fix>, Vec<Fix>, Option<f64>) {
        let scenario = Scenario::living_room();
        let schedule = ClickSchedule::new(FS);
        let period = schedule.period_samples as usize;
        let ratio = 1.0 + DRIFT_PPM * 1e-6;
        let capture = |playback: usize| (playback as f64 * ratio) as usize - LOST;
        let click = click(ClickBand::B, FS);
        let (before, gap) = (33, 5 * FS as usize + 3_137);
        let restart = before * period + gap;
        let first = schedule.render(&click, before as u64);
        let second = schedule.render(&click, 12);
        let channels = [0, 1].map(|channel| {
            let mut samples = first[channel][..before * period].to_vec();
            samples.resize(restart, 0.0);
            samples.extend_from_slice(&second[channel]);
            samples
        });
        let at_grille = |speaker: Speaker| {
            let source = scenario.speaker(speaker);
            Vec3::new(source.x, source.y + GRILLE_M, source.z)
        };
        let stream = record_along(
            &channels,
            &[
                (at_grille(Speaker::Left), 11 * period),
                (at_grille(Speaker::Right), 12 * period),
                (scenario.seat, 10 * period + gap / 2),
                (after, 0),
            ],
        );

        let left = scenario.speaker(Speaker::Left);
        let mut tracking = LiveTracking::new(FS, GRILLE_M, left.z, scenario.seat.z);
        let (pause_at, resume_at) = (
            capture(before * period + FS as usize / 10),
            capture(restart - FS as usize / 4),
        );
        let (mut held, mut paused, mut resumed) = (false, false, false);
        let (mut fixes_before, mut fixes_after, mut moved) = (Vec::new(), Vec::new(), None);
        let mut start = 0;
        while start < stream.len() {
            let end = (start + 960).min(stream.len());
            if start == 960 {
                tracking.start_hold(0);
            }
            if start >= capture(11 * period) && !held {
                tracking.start_hold(1);
                held = true;
            }
            if start >= pause_at && !paused {
                tracking.pause();
                paused = true;
            }
            let mut events = Vec::new();
            if start >= resume_at && !resumed {
                events.extend(tracking.resume(start as u64));
                resumed = true;
            }
            events.extend(tracking.push(start as u64, &stream[start..end]));
            for event in events {
                match event {
                    TrackingEvent::Update(LiveUpdate { fix: Some(fix), .. }) if paused => {
                        assert!(resumed, "no updates while paused");
                        fixes_after.push(fix);
                    }
                    TrackingEvent::Update(LiveUpdate { fix: Some(fix), .. }) => {
                        fixes_before.push(fix)
                    }
                    TrackingEvent::Resumed { moved_m } => {
                        assert!(moved.is_none(), "one resume");
                        assert_eq!(fixes_after.len(), 1, "after the first fix");
                        moved = Some(moved_m);
                    }
                    TrackingEvent::Update(_)
                    | TrackingEvent::Held { .. }
                    | TrackingEvent::Grille { .. } => {}
                    other => panic!("unexpected {other:?}"),
                }
            }
            start = end;
        }
        (fixes_before, fixes_after, moved.expect("resumed"))
    }

    #[test]
    fn the_live_locator_follows_the_mic_round_the_seat() {
        let scenario = Scenario::living_room();
        let at_grille = |speaker: Speaker| {
            let source = scenario.speaker(speaker);
            Vec3::new(source.x, source.y + GRILLE_M, source.z)
        };
        let spots = scenario.seat_cluster();
        let mut segments = vec![
            (at_grille(Speaker::Left), 10),
            (at_grille(Speaker::Right), 10),
        ];
        segments.extend(spots.iter().map(|spot| (*spot, 8)));
        let stream = stream_along(&segments);

        // Grille step on the first 20 periods.
        let schedule = ClickSchedule::new(FS);
        let click = click(ClickBand::B, FS);
        let ratio = 1.0 + DRIFT_PPM * 1e-6;
        let capture =
            |periods: u64| (periods as f64 * schedule.period_samples * ratio) as usize - LOST;
        let (split, grille_end) = (capture(10), capture(20));
        let first = loudest_arrivals(&stream[..split], &click, &schedule);
        let second: Vec<f64> = loudest_arrivals(&stream[split..grille_end], &click, &schedule)
            .into_iter()
            .map(|arrival| arrival + split as f64)
            .collect();
        let grille = grille_result(&first, &second, &schedule, GRILLE_M, FS).expect("grille");
        let spacing = grille_spacing_m(
            &stream[split..grille_end],
            split as f64,
            &click,
            &schedule,
            &grille,
            GRILLE_M,
            FS,
        )
        .expect("spacing");
        assert!((spacing - 2.0).abs() <= 0.02, "spacing {spacing}");

        // The floor plan from the grille alone: left speaker at the origin.
        let left = scenario.speaker(Speaker::Left);
        let geometry = PairGeometry {
            left: [0.0, 0.0],
            right: [spacing, 0.0],
            speaker_height_m: left.z,
            ear_height_m: scenario.seat.z,
            listener_side: [spacing / 2.0, 1.0],
        };
        let mut locator =
            LiveLocator::new(click, schedule, grille, geometry, FS, grille_end as u64);

        // 20 ms chunks; one chunk sent twice; half a second lost at the fourth spot.
        let gap_start = capture(20 + 3 * 8 + 3);
        let gap = gap_start..gap_start + FS as usize / 2;
        let mut updates = Vec::new();
        let mut start = grille_end;
        while start < stream.len() {
            let end = (start + 960).min(stream.len());
            if !gap.contains(&start) {
                updates.extend(locator.push(start as u64, &stream[start..end]));
                if start == grille_end + 9_600 {
                    assert!(locator.push(start as u64, &stream[start..end]).is_empty());
                }
            }
            start = end;
        }

        // Latency is known only modulo a period; this many whole periods separate
        // the locator's period count from the playback's.
        let period_s = schedule.period_samples / f64::from(FS);
        let shift = ((LOST as f64 / ratio + grille.latency_samples[0]) / schedule.period_samples)
            .round() as u64;
        let mut errors_m = Vec::new();
        let mut heard = 0;
        let mut last_period = 0;
        let mut last_heard = None;
        let mut still_spots = vec![false; spots.len()];
        for update in &updates {
            let period = (update.time_s / period_s).round() as u64 + shift;
            assert!(period >= 20, "period {period}");
            let spot = ((period - 20) / 8) as usize;
            if spot >= spots.len() {
                // The clicks have stopped: nothing heard, so no fix and never still.
                assert_eq!(update.ranges_m, [None, None], "period {period}");
                assert!(update.fix.is_none() && !update.still, "period {period}");
                continue;
            }
            last_period = period;
            last_heard = Some(update);
            // The stillness window spans most of a second: three periods.
            let offset = (period - 20) % 8;
            if update.still {
                assert!(offset >= 3, "still right after a move at period {period}");
                still_spots[spot] = true;
            }
            if offset == 0 {
                // The mic just moved: the fix may lag.
                continue;
            }
            heard += 1;
            if let Some(fix) = update.fix {
                let truth = spots[spot];
                errors_m.push((fix.x - (truth.x - left.x)).hypot(fix.y - (truth.y - left.y)));
            }
        }
        errors_m.sort_by(f64::total_cmp);
        let median = errors_m[errors_m.len() / 2];
        let p95 = errors_m[(errors_m.len() * 95).div_ceil(100) - 1];
        let last = last_heard.expect("updates");
        let last_spot = spots[spots.len() - 1];
        let track = last.track.expect("track");
        let track_error =
            (track.x_m - (last_spot.x - left.x)).hypot(track.y_m - (last_spot.y - left.y));
        println!(
            "live: spacing {spacing:.4} m, {} updates, {} fixes of {heard}, median {median:.4} m, p95 {p95:.4} m, final track error {track_error:.4} m, still at {still_spots:?}",
            updates.len(),
            errors_m.len(),
        );
        let heard_periods = updates
            .iter()
            .filter(|update| update.ranges_m.iter().any(Option::is_some))
            .count();
        assert!(heard_periods < 56, "the gap must drop periods");
        assert_eq!(last_period, 20 + 7 * 8 - 1);
        assert!(
            errors_m.len() * 10 >= heard * 9,
            "{} fixes of {heard}",
            errors_m.len()
        );
        assert!(median <= 0.05, "median {median}");
        assert!(p95 <= 0.10, "p95 {p95}");
        // The gap at the fourth spot restarts its window too late to finish.
        for (spot, still) in still_spots.iter().enumerate() {
            assert!(*still || spot == 3, "never still at spot {spot}");
        }
        assert!(track_error <= 0.10, "track error {track_error}");
    }

    #[test]
    fn a_tracking_session_holds_both_grilles_then_follows_the_mic() {
        let scenario = Scenario::living_room();
        let at_grille = |speaker: Speaker| {
            let source = scenario.speaker(speaker);
            Vec3::new(source.x, source.y + GRILLE_M, source.z)
        };
        let spots = scenario.seat_cluster();
        let mut segments = vec![
            (at_grille(Speaker::Left), 11),
            (at_grille(Speaker::Right), 12),
        ];
        segments.extend(spots.iter().map(|spot| (*spot, 8)));
        let stream = stream_along(&segments);
        let schedule = ClickSchedule::new(FS);
        let ratio = 1.0 + DRIFT_PPM * 1e-6;
        let capture =
            |periods: u64| (periods as f64 * schedule.period_samples * ratio) as usize - LOST;

        let left = scenario.speaker(Speaker::Left);
        let mut tracking = LiveTracking::new(FS, GRILLE_M, left.z, scenario.seat.z);
        let mut events = Vec::new();
        let mut start = 0;
        while start < stream.len() {
            let end = (start + 960).min(stream.len());
            if start == 960 {
                tracking.start_hold(0);
            }
            // The user moves to the right grille, then starts the second hold.
            if start >= capture(11) && events == [TrackingEvent::Held { speaker: 0 }] {
                tracking.start_hold(1);
                events.clear();
            }
            let new = tracking.push(start as u64, &stream[start..end]);
            if start == 0 {
                assert!(new.is_empty(), "nothing before a hold");
            }
            events.extend(new);
            start = end;
        }

        assert_eq!(events[0], TrackingEvent::Held { speaker: 1 });
        let TrackingEvent::Grille { grille, spacing_m } = events[1] else {
            panic!("no grille: {:?}", events[1]);
        };
        assert!((spacing_m - 2.0).abs() <= 0.02, "spacing {spacing_m}");
        assert!(!grille.swapped);

        let period_s = schedule.period_samples / f64::from(FS);
        let shift = ((LOST as f64 / ratio + grille.latency_samples[0]) / schedule.period_samples)
            .round() as u64;
        let (mut errors_m, mut heard) = (Vec::new(), 0);
        for event in &events[2..] {
            let TrackingEvent::Update(update) = event else {
                panic!("unexpected {event:?}");
            };
            let period = (update.time_s / period_s).round() as u64 + shift;
            // Updates start right after the hold, with the mic still at the grille.
            if period < 23 {
                assert!(period >= 21, "period {period}");
                continue;
            }
            let spot = ((period - 23) / 8) as usize;
            if spot >= spots.len() || (period - 23).is_multiple_of(8) {
                continue;
            }
            heard += 1;
            if let Some(fix) = update.fix {
                let truth = spots[spot];
                errors_m.push((fix.x - (truth.x - left.x)).hypot(fix.y - (truth.y - left.y)));
            }
        }
        errors_m.sort_by(f64::total_cmp);
        let median = errors_m[errors_m.len() / 2];
        println!(
            "tracking: spacing {spacing_m:.4} m, {} fixes of {heard}, median {median:.4} m",
            errors_m.len()
        );
        assert!(
            errors_m.len() * 10 >= heard * 9,
            "{} of {heard}",
            errors_m.len()
        );
        assert!(median <= 0.05, "median {median}");

        // Holding the left grille again stops the live updates.
        tracking.start_hold(0);
        let tail = capture(23 + 3 * 8);
        assert!(tracking
            .push(tail as u64, &stream[tail..tail + 960])
            .is_empty());
    }

    #[test]
    fn holds_without_clicks_fail_the_grille() {
        let silence = add_white_noise(&vec![0.0; 300_000], 30.0, 5).expect("noise");
        let mut tracking = LiveTracking::new(FS, GRILLE_M, 1.0, 1.1);
        let mut events = Vec::new();
        tracking.start_hold(0);
        // A one-second gap inside the first hold is filled with silence.
        events.extend(tracking.push(0, &silence[..48_000]));
        events.extend(tracking.push(96_000, &silence[96_000..150_000]));
        tracking.start_hold(1);
        events.extend(tracking.push(150_000, &silence[150_000..]));
        assert_eq!(
            events,
            [
                TrackingEvent::Held { speaker: 0 },
                TrackingEvent::Held { speaker: 1 },
                TrackingEvent::GrilleFailed
            ]
        );
        assert!(tracking.push(300_000, &silence[..960]).is_empty());
    }

    /// Median floor-plan position of `fixes`.
    fn median_fix(fixes: &[Fix]) -> (f64, f64) {
        let median = |mut values: Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values[values.len() / 2]
        };
        (
            median(fixes.iter().map(|fix| fix.x).collect()),
            median(fixes.iter().map(|fix| fix.y).collect()),
        )
    }

    #[test]
    fn a_still_mic_stays_put_across_a_pause() {
        let scenario = Scenario::living_room();
        let (before, after, moved) = across_a_pause(scenario.seat);
        // The fixes at the seat: the mic left the grille ten periods before the pause.
        let before = &before[before.len() - 8..];
        let (bx, by) = median_fix(before);
        let (ax, ay) = median_fix(&after);
        let shift = (ax - bx).hypot(ay - by);
        let spread = |fixes: &[Fix]| {
            fixes
                .iter()
                .map(|fix| (fix.x - bx).hypot(fix.y - by))
                .fold(0.0, f64::max)
        };
        let moved = moved.expect("moved");
        println!(
            "still across a pause: moved {moved:.4} m, median shift {shift:.4} m, {} fixes after, spread {:.4} m before, {:.4} m after",
            after.len(),
            spread(before),
            spread(&after)
        );
        assert!(after.len() >= 9, "{} fixes after", after.len());
        assert!(moved < 0.02, "moved {moved}");
        assert!(shift <= 0.02, "shift {shift}");
    }

    #[test]
    fn a_move_during_the_pause_is_measured() {
        let scenario = Scenario::living_room();
        let seat = scenario.seat;
        let (_, after, moved) = across_a_pause(Vec3::new(seat.x + 0.1, seat.y, seat.z));
        let moved = moved.expect("moved");
        println!(
            "10 cm across a pause: moved {moved:.4} m, {} fixes after",
            after.len()
        );
        assert!((moved - 0.10).abs() <= 0.02, "moved {moved}");
    }

    #[test]
    fn a_pause_cuts_a_hold() {
        let silence = add_white_noise(&vec![0.0; 48_000], 30.0, 5).expect("noise");
        let mut tracking = LiveTracking::new(FS, GRILLE_M, 1.0, 1.1);
        assert_eq!(tracking.resume(0), None, "not paused");
        tracking.start_hold(0);
        tracking.push(0, &silence[..9_600]);
        tracking.pause();
        assert!(tracking.push(9_600, &silence[9_600..]).is_empty());
        assert_eq!(tracking.resume(48_000), Some(TrackingEvent::GrilleFailed));
    }
}
