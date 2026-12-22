use super::{fit_grille, ClickSchedule, GrilleResult, Hold, LiveLocator, LiveUpdate};
use crate::locate::{click, Click, ClickBand, Fix, PairGeometry};

/// Click periods each grille hold records.
pub const HOLD_PERIODS: u32 = 10;
/// Click periods a hold waits for the mic to reach its speaker: one minute,
/// time to read the step and walk there.
const WAIT_PERIODS: u32 = 200;

/// What [`LiveTracking`] reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackingEvent {
    /// The mic stood at one speaker's grille (0 left, 1 right) for a hold.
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
    /// The mic was not heard at the grille in time, or a pause cut the holds;
    /// hold both grilles again.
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
    /// The speaker held at, and the newest samples of the hold.
    holding: Option<(usize, Hold)>,
    /// Periods the running hold has dropped while the mic was elsewhere.
    waited: u32,
    /// The finished hold at the left speaker, until the right one fits it.
    left: Option<Hold>,
    locator: Option<LiveLocator>,
    /// The clicks are stopped: chunks are dropped.
    paused: bool,
    /// Samples since the clicks resumed, from a capture index on, until their
    /// new phase is found.
    reacquiring: Option<(u64, Vec<f64>)>,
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
            waited: 0,
            left: None,
            locator: None,
            paused: false,
            reacquiring: None,
            last_fix: None,
            moved_from: None,
        }
    }

    /// Wait for the mic at `speaker`'s grille (0 left, then 1 right) from the
    /// next chunk on. Live updates stop until both grilles are held again.
    pub fn start_hold(&mut self, speaker: usize) {
        let speaker = speaker.min(1);
        self.locator = None;
        self.reacquiring = None;
        self.last_fix = None;
        self.moved_from = None;
        self.waited = 0;
        if speaker == 0 {
            self.left = None;
        }
        self.holding = Some((speaker, Hold::default()));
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
            self.reacquiring = Some((from_sample, Vec::new()));
            self.moved_from = Some(self.last_fix.map(|(fix, _)| fix));
            return None;
        }
        let cut = self.holding.take().is_some() | self.left.take().is_some();
        cut.then_some(TrackingEvent::GrilleFailed)
    }

    /// Add capture samples that start at capture index `start`. A short gap
    /// inside a hold is filled with silence.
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
        self.push_hold(start, chunk)
    }

    /// Add samples to the running hold and end it once the mic stood at the
    /// speaker for [`HOLD_PERIODS`]. Until then the oldest period is dropped,
    /// so there is time to bring the mic there.
    fn push_hold(&mut self, start: u64, chunk: &[f64]) -> Vec<TrackingEvent> {
        let Some((speaker, mut hold)) = self.holding.take() else {
            return Vec::new();
        };
        let gap = start.saturating_sub(hold.first + hold.samples.len() as u64) as usize;
        // After a gap longer than the samples so far, start over.
        if hold.samples.is_empty() || gap > hold.samples.len() {
            hold = Hold {
                first: start,
                ..Hold::default()
            };
        } else {
            hold.samples.resize(hold.samples.len() + gap, 0.0);
        }
        let skip = (hold.first + hold.samples.len() as u64).saturating_sub(start) as usize;
        hold.samples
            .extend_from_slice(chunk.get(skip..).unwrap_or_default());
        while hold.next_period(&self.click, &self.schedule) {
            if hold.periods < HOLD_PERIODS as usize {
                continue;
            }
            if let Some(events) = self.finish_hold(speaker, &hold) {
                return events;
            }
            self.waited += 1;
            if self.waited > WAIT_PERIODS {
                self.left = None;
                return vec![TrackingEvent::GrilleFailed];
            }
            hold.drop_period(&self.schedule);
        }
        self.holding = Some((speaker, hold));
        Vec::new()
    }

    /// Accept `hold` when the mic stood at one grille for all of it. The right
    /// hold must also fit the left one, so a mic still at the left speaker
    /// does not count; live locating then starts with the samples after it.
    fn finish_hold(&mut self, speaker: usize, hold: &Hold) -> Option<Vec<TrackingEvent>> {
        hold.still_clicks(&self.schedule)?;
        let held = TrackingEvent::Held { speaker };
        if speaker == 0 {
            self.left = Some(hold.clone());
            return Some(vec![held]);
        }
        let (grille, spacing_m) = fit_grille(
            [self.left.as_ref()?, hold],
            &self.click,
            &self.schedule,
            self.grille_m,
            self.sample_rate,
        )?;
        self.left = None;
        let geometry = PairGeometry {
            left: [0.0, 0.0],
            right: [spacing_m, 0.0],
            speaker_height_m: self.speaker_height_m,
            ear_height_m: self.ear_height_m,
            listener_side: [spacing_m / 2.0, 1.0],
        };
        let used = hold.periods * self.schedule.period_samples as usize + self.click.in_phase.len();
        let from_sample = hold.first + used as u64;
        let mut locator = LiveLocator::new(
            self.click.clone(),
            self.schedule,
            grille,
            geometry,
            self.sample_rate,
            from_sample,
        );
        let updates = locator.push(from_sample, &hold.samples[used..]);
        self.locator = Some(locator);
        let mut events = vec![held, TrackingEvent::Grille { grille, spacing_m }];
        events.extend(self.live_events(updates));
        Some(events)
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
        let (Some((mut first, mut samples)), Some(old)) =
            (self.reacquiring.take(), self.locator.as_ref())
        else {
            return Vec::new();
        };
        if start > first + samples.len() as u64 {
            samples.clear();
            first = start;
        }
        let skip = (first + samples.len() as u64).saturating_sub(start) as usize;
        samples.extend_from_slice(chunk.get(skip..).unwrap_or_default());
        let period = (old.schedule.period_samples * old.grille.clock_ratio).floor() as usize;
        let ranges = self.last_fix.map(|(_, ranges)| ranges);
        while samples.len() >= old.reanchor_len() {
            if let Some(grille) = old.reanchor(&samples, first, ranges) {
                let mut locator = LiveLocator::new(
                    old.click.clone(),
                    old.schedule,
                    grille,
                    old.geometry,
                    old.sample_rate,
                    first,
                );
                let updates = locator.push(first, &samples);
                self.locator = Some(locator);
                return updates;
            }
            samples.drain(..period);
            first += period as u64;
        }
        self.reacquiring = Some((first, samples));
        Vec::new()
    }
}
