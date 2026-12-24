//! Live locating on the desktop (calibration v2, C4): a worker turns the
//! phone's mic stream into grille results and live positions while the
//! speakers play the click train.
//!
//! Positions only guide the user: nothing here weights,
//! selects or starts captures.

use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;

use nf_remote_proto::{LocateBand, PositionUpdate, Tracking};
use nf_room::live::{LiveTracking, TrackingEvent};
use nf_room::locate::TrackingState;
use serde::Serialize;

use crate::survey_session::{MAP_SEAT_M, MAP_SIZE_M, MAP_SPEAKERS_M};

/// Desktop event that carries every [`TrackingNotice`].
pub const TRACKING_EVENT: &str = "room://tracking";
/// How far in front of each grille the user holds the mic, in metres.
pub const GRILLE_DISTANCE_M: f64 = 0.02;
/// Speaker height used until the user gives one, in metres.
pub const DEFAULT_SPEAKER_HEIGHT_M: f64 = 1.0;
/// Ear height at the seat used until the user gives one, in metres.
pub const DEFAULT_EAR_HEIGHT_M: f64 = 1.1;

/// What one tracking session reports to the desktop UI.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TrackingNotice {
    /// The hold at one speaker's grille (0 left, 1 right) has its clicks.
    #[serde(rename_all = "camelCase")]
    Held { speaker: usize },
    /// Both holds fitted; positions follow.
    #[serde(rename_all = "camelCase")]
    Grille { spacing_m: f64, swapped: bool },
    /// The mic was not heard at a grille in time; hold both grilles again.
    GrilleFailed,
    /// One click period.
    Position(TrackingPosition),
    /// Clicks resumed after a measurement sweep. `moved_m` is how far the
    /// first fix after the sweep lies from the last fix before it, `None`
    /// without a fix on both sides.
    #[serde(rename_all = "camelCase")]
    Resumed { moved_m: Option<f64> },
    /// The session is over. `reason` is `stopped`, how the mic stream ended
    /// or why the clicks did not restart after a sweep.
    #[serde(rename_all = "camelCase")]
    Ended { reason: String },
}

/// One click period of live locating. The floor plan has the left speaker at
/// the origin, +x towards the right speaker and +y towards the listener.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackingPosition {
    /// Range to each speaker (0 left, 1 right), when its click was heard.
    pub ranges_m: [Option<f64>; 2],
    /// The smoothed live dot, once there is one.
    pub dot: Option<Dot>,
    /// The mic has held still for about a second (timing only).
    pub still: bool,
}

/// The live dot on the floor plan.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dot {
    pub x_m: f64,
    pub y_m: f64,
    /// 1-sigma radius in metres.
    pub uncertainty_m: f64,
    pub tracking: Tracking,
}

/// Room geometry the solver assumes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackingSetup {
    /// Rate of the click train and of the mic stream.
    pub sample_rate: u32,
    pub speaker_height_m: f64,
    pub ear_height_m: f64,
}

/// A session's locating state kept after its mic stream ended, so a new
/// stream can carry on without new grille holds.
pub struct KeptTracking {
    tracking: LiveTracking,
    /// First stream sample after the last chunk the session saw.
    next_sample: u64,
    spacing_m: f64,
    swapped: bool,
}

impl KeptTracking {
    /// Speaker spacing from the kept grille, in metres.
    pub fn spacing_m(&self) -> f64 {
        self.spacing_m
    }
}

/// Receives every notice on the worker thread.
pub type NoticeSink = Arc<dyn Fn(&TrackingNotice) + Send + Sync>;

enum Input {
    Chunk(u64, Vec<f32>),
    Hold(usize),
    Pause,
    Resume,
    End(String),
}

/// One tracking session on its own thread. Dropping it ends the session.
pub struct TrackingWorker {
    input: mpsc::Sender<Input>,
    thread: Option<JoinHandle<Option<KeptTracking>>>,
}

impl TrackingWorker {
    /// Start a session with no holds yet.
    pub fn start(setup: TrackingSetup, sink: NoticeSink) -> std::io::Result<Self> {
        let tracking = LiveTracking::new(
            setup.sample_rate,
            GRILLE_DISTANCE_M,
            setup.speaker_height_m,
            setup.ear_height_m,
        );
        Self::spawn(move |inputs| run(tracking, Carry::default(), inputs, sink))
    }

    /// Start from `kept`, as after a pause: no new holds. The new stream's
    /// samples are numbered on after the kept ones, one second later, and
    /// the grille is reported again first.
    pub fn start_kept(
        setup: TrackingSetup,
        sink: NoticeSink,
        kept: KeptTracking,
    ) -> std::io::Result<Self> {
        Self::spawn(move |inputs| {
            sink(&TrackingNotice::Grille {
                spacing_m: kept.spacing_m,
                swapped: kept.swapped,
            });
            let mut tracking = kept.tracking;
            tracking.pause();
            let carry = Carry {
                offset: kept.next_sample + u64::from(setup.sample_rate),
                resuming: true,
                grille: Some((kept.spacing_m, kept.swapped)),
            };
            run(tracking, carry, inputs, sink)
        })
    }

    fn spawn(
        body: impl FnOnce(mpsc::Receiver<Input>) -> Option<KeptTracking> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (input, inputs) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("nf-live-tracking".to_string())
            .spawn(move || body(inputs))?;
        Ok(Self {
            input,
            thread: Some(thread),
        })
    }

    /// Mic samples starting at stream sample `first_sample`. Returns at once.
    pub fn push(&self, first_sample: u64, samples: Vec<f32>) {
        let _ = self.input.send(Input::Chunk(first_sample, samples));
    }

    /// A sink that pushes chunks from another thread, such as a wired input's
    /// drain thread. Chunks sent after the session ended are dropped.
    pub fn chunk_sender(&self) -> impl FnMut(u64, Vec<f32>) + Send + 'static {
        let input = self.input.clone();
        move |first_sample, samples| {
            let _ = input.send(Input::Chunk(first_sample, samples));
        }
    }

    /// Record a hold at `speaker`'s grille (0 left, 1 right) from the next chunk.
    pub fn hold(&self, speaker: usize) {
        let _ = self.input.send(Input::Hold(speaker));
    }

    /// The clicks stopped: drop mic samples until [`Self::resume`]. The
    /// grille holds stay.
    pub fn pause(&self) {
        let _ = self.input.send(Input::Pause);
    }

    /// The clicks restarted: locate again from the next chunk on.
    pub fn resume(&self) {
        let _ = self.input.send(Input::Resume);
    }

    /// End the session after the samples already pushed, and wait for it.
    pub fn end(mut self, reason: &str) {
        self.finish(reason);
    }

    /// End the session like [`Self::end`] and return its locating state when
    /// the grille was found, so a later stream can carry on.
    pub fn end_keeping(mut self, reason: &str) -> Option<KeptTracking> {
        let _ = self.input.send(Input::End(reason.to_string()));
        self.thread
            .take()
            .and_then(|thread| thread.join().ok())
            .flatten()
    }

    fn finish(&mut self, reason: &str) {
        let _ = self.input.send(Input::End(reason.to_string()));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for TrackingWorker {
    fn drop(&mut self) {
        self.finish("stopped");
    }
}

/// What a run carries over from a kept session.
#[derive(Default)]
struct Carry {
    /// Added to every chunk's first sample.
    offset: u64,
    /// Re-anchor at the first chunk.
    resuming: bool,
    /// Spacing and wiring of the grille found so far.
    grille: Option<(f64, bool)>,
}

fn run(
    mut tracking: LiveTracking,
    carry: Carry,
    inputs: mpsc::Receiver<Input>,
    sink: NoticeSink,
) -> Option<KeptTracking> {
    // A resume anchors at the first chunk after it.
    let Carry {
        offset,
        mut resuming,
        mut grille,
    } = carry;
    let mut next_sample = offset;
    for input in inputs {
        match input {
            Input::Chunk(start, samples) => {
                let start = start + offset;
                next_sample = next_sample.max(start + samples.len() as u64);
                if std::mem::take(&mut resuming) {
                    if let Some(event) = tracking.resume(start) {
                        sink(&notice(event));
                    }
                }
                let samples: Vec<f64> = samples.into_iter().map(f64::from).collect();
                for event in tracking.push(start, &samples) {
                    match event {
                        TrackingEvent::Grille {
                            grille: found,
                            spacing_m,
                        } => {
                            grille = Some((spacing_m, found.swapped));
                        }
                        TrackingEvent::GrilleFailed => grille = None,
                        _ => {}
                    }
                    sink(&notice(event));
                }
            }
            Input::Hold(speaker) => {
                grille = None;
                tracking.start_hold(speaker);
            }
            Input::Pause => {
                resuming = false;
                tracking.pause();
            }
            Input::Resume => resuming = true,
            Input::End(reason) => {
                sink(&TrackingNotice::Ended { reason });
                return kept(tracking, next_sample, grille);
            }
        }
    }
    kept(tracking, next_sample, grille)
}

/// The kept state, only when live locating had its grille.
fn kept(
    tracking: LiveTracking,
    next_sample: u64,
    grille: Option<(f64, bool)>,
) -> Option<KeptTracking> {
    let (spacing_m, swapped) = grille?;
    tracking.has_grille().then_some(KeptTracking {
        tracking,
        next_sample,
        spacing_m,
        swapped,
    })
}

fn notice(event: TrackingEvent) -> TrackingNotice {
    match event {
        TrackingEvent::Held { speaker } => TrackingNotice::Held { speaker },
        TrackingEvent::Grille { grille, spacing_m } => TrackingNotice::Grille {
            spacing_m,
            swapped: grille.swapped,
        },
        TrackingEvent::GrilleFailed => TrackingNotice::GrilleFailed,
        TrackingEvent::Resumed { moved_m } => TrackingNotice::Resumed { moved_m },
        TrackingEvent::Update(update) => TrackingNotice::Position(TrackingPosition {
            ranges_m: update.ranges_m,
            dot: update.track.map(|track| Dot {
                x_m: track.x_m,
                y_m: track.y_m,
                uncertainty_m: track.uncertainty_m,
                tracking: match track.tracking {
                    TrackingState::Ok => Tracking::Ok,
                    TrackingState::Searching => Tracking::Searching,
                    TrackingState::Lost => Tracking::Lost,
                },
            }),
            still: update.still,
        }),
    }
}

/// The phone's `position_update` for `position`, placed on the survey map by
/// matching the measured speakers, `spacing_m` apart, to the map's speakers.
/// The map is a schematic with wide-set speakers, so depth has its own scale:
/// a listener `depth_m` in front of the speakers is as deep as the map's seat,
/// where one scale for both axes would push every seat off the map. `None`
/// without a dot.
pub fn phone_position(
    survey_id: &str,
    spacing_m: f64,
    depth_m: f64,
    position: &TrackingPosition,
) -> Option<PositionUpdate> {
    let dot = position.dot?;
    let [left, right] = MAP_SPEAKERS_M;
    let scale = (right[0] - left[0]).hypot(right[1] - left[1]) / spacing_m;
    let depth_scale = (MAP_SEAT_M[1] - left[1]) / depth_m;
    if !scale.is_finite() || scale <= 0.0 || !depth_scale.is_finite() {
        return None;
    }
    // The map's speakers sit on one horizontal line with +y towards the seat.
    let x_m = (left[0] + dot.x_m * scale).clamp(0.0, MAP_SIZE_M[0]);
    let y_m = (left[1] + dot.y_m * depth_scale).clamp(0.0, MAP_SIZE_M[1]);
    Some(PositionUpdate {
        survey_id: survey_id.to_string(),
        x_m,
        y_m,
        uncertainty_m: (dot.uncertainty_m * scale).min(100.0),
        tracking: dot.tracking,
        still: position.still,
        band: Some(LocateBand::B),
    })
}

#[cfg(test)]
mod tests;
