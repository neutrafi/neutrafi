use super::{
    circular_phase, click_onset, envelope, live_snr_db, steady_clicks, ClickSchedule, GrilleResult,
    ACQUIRE_PERIODS, MAX_RANGE_M, MAX_SHIFT_M, MIN_LIVE_SNR_DB, STEADY,
};
use crate::image_source::SPEED_OF_SOUND_M_S;
use crate::locate::{
    click_range_m, solve_two_ranges, Click, Fix, PairGeometry, StillnessConfig, StillnessDetector,
    TrackState, Tracker, TrackerConfig,
};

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
/// per click period. Positions only guide the mic: nothing
/// here weights or selects captures.
#[derive(Clone, Debug)]
pub struct LiveLocator {
    pub(crate) click: Click,
    pub(crate) schedule: ClickSchedule,
    pub(crate) grille: GrilleResult,
    pub(crate) geometry: PairGeometry,
    pub(crate) sample_rate: u32,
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
    pub(crate) fn reanchor_len(&self) -> usize {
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
    pub(crate) fn reanchor(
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
        let steady = steady_clicks(&shifts, period, STEADY)?;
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
