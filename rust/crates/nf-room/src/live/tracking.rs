use super::{
    grille_result, grille_spacing_m, loudest_arrivals, ClickSchedule, GrilleResult, LiveLocator,
    LiveUpdate,
};
use crate::locate::{click, Click, ClickBand, Fix, PairGeometry};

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
