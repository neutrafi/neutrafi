//! Live locating on the desktop (calibration v2, C4): a worker turns the
//! phone's mic stream into grille results and live positions while the
//! speakers play the click train.
//!
//! Positions only guide the user (positioning rule R1, R2): nothing here weights,
//! selects or starts captures.

use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;

use nf_remote_proto::{LocateBand, PositionUpdate, Tracking};
use nf_room::live::{LiveTracking, TrackingEvent};
use nf_room::locate::TrackingState;
use serde::Serialize;

use crate::survey_session::{MAP_SIZE_M, MAP_SPEAKERS_M};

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
    /// The holds gave no steady clicks; hold both grilles again.
    GrilleFailed,
    /// One click period.
    Position(TrackingPosition),
    /// Clicks resumed after a measurement sweep. `moved_m` is how far the
    /// first fix after the sweep lies from the last fix before it, `None`
    /// without a fix on both sides.
    #[serde(rename_all = "camelCase")]
    Resumed { moved_m: Option<f64> },
    /// The session is over. `reason` is `stopped` or how the mic stream ended.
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

/// Receives every notice on the worker thread.
pub type NoticeSink = Arc<dyn Fn(&TrackingNotice) + Send + Sync>;

enum Input {
    Chunk(u64, Vec<f32>),
    Hold(usize),
    End(String),
}

/// One tracking session on its own thread. Dropping it ends the session.
pub struct TrackingWorker {
    input: mpsc::Sender<Input>,
    thread: Option<JoinHandle<()>>,
}

impl TrackingWorker {
    /// Start a session with no holds yet.
    pub fn start(setup: TrackingSetup, sink: NoticeSink) -> std::io::Result<Self> {
        let (input, inputs) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("nf-live-tracking".to_string())
            .spawn(move || run(setup, inputs, sink))?;
        Ok(Self {
            input,
            thread: Some(thread),
        })
    }

    /// Mic samples starting at stream sample `first_sample`. Returns at once.
    pub fn push(&self, first_sample: u64, samples: Vec<f32>) {
        let _ = self.input.send(Input::Chunk(first_sample, samples));
    }

    /// Record a hold at `speaker`'s grille (0 left, 1 right) from the next chunk.
    pub fn hold(&self, speaker: usize) {
        let _ = self.input.send(Input::Hold(speaker));
    }

    /// End the session after the samples already pushed, and wait for it.
    pub fn end(mut self, reason: &str) {
        self.finish(reason);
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

fn run(setup: TrackingSetup, inputs: mpsc::Receiver<Input>, sink: NoticeSink) {
    let mut tracking = LiveTracking::new(
        setup.sample_rate,
        GRILLE_DISTANCE_M,
        setup.speaker_height_m,
        setup.ear_height_m,
    );
    for input in inputs {
        match input {
            Input::Chunk(start, samples) => {
                let samples: Vec<f64> = samples.into_iter().map(f64::from).collect();
                for event in tracking.push(start, &samples) {
                    sink(&notice(event));
                }
            }
            Input::Hold(speaker) => tracking.start_hold(speaker),
            Input::End(reason) => {
                sink(&TrackingNotice::Ended { reason });
                return;
            }
        }
    }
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
/// `None` without a dot.
pub fn phone_position(
    survey_id: &str,
    spacing_m: f64,
    position: &TrackingPosition,
) -> Option<PositionUpdate> {
    let dot = position.dot?;
    let [left, right] = MAP_SPEAKERS_M;
    let scale = (right[0] - left[0]).hypot(right[1] - left[1]) / spacing_m;
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    // The map's speakers sit on one horizontal line with +y towards the seat.
    let x_m = (left[0] + dot.x_m * scale).clamp(0.0, MAP_SIZE_M[0]);
    let y_m = (left[1] + dot.y_m * scale).clamp(0.0, MAP_SIZE_M[1]);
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
mod tests {
    use super::*;
    use nf_room::image_source::{add_white_noise, Vec3};
    use nf_room::live::ClickSchedule;
    use nf_room::locate::{click, ClickBand};
    use nf_room::scenario::{apply_clock_drift, Scenario, Speaker};
    use std::sync::Mutex;

    const FS: u32 = 48_000;

    /// The phone stream: held at each grille, then at one seat spot. 50 ppm
    /// drift and 30 dB noise; the stream starts 7 777 samples into playback.
    fn phone_stream(scenario: &Scenario, seat: Vec3) -> Vec<f32> {
        let at_grille = |speaker: Speaker| {
            let source = scenario.speaker(speaker);
            Vec3::new(source.x, source.y + GRILLE_DISTANCE_M, source.z)
        };
        let segments = [
            (at_grille(Speaker::Left), 11),
            (at_grille(Speaker::Right), 12),
            (seat, 12),
        ];
        let schedule = ClickSchedule::new(FS);
        let channels = schedule.render(&click(ClickBand::B, FS), 35);
        let period = schedule.period_samples as usize;
        let mut mix = vec![0.0; channels[0].len()];
        let mut start = 0;
        for (mic, periods) in segments {
            let end = (start + periods * period).min(channels[0].len());
            for (speaker, channel) in [(Speaker::Left, 0), (Speaker::Right, 1)] {
                let heard = scenario
                    .record(speaker, mic, &channels[channel][start..end], None, 0.0)
                    .expect("record");
                for (slot, sample) in mix[start..].iter_mut().zip(heard) {
                    *slot += sample;
                }
            }
            start = end;
        }
        let noisy = add_white_noise(&apply_clock_drift(&mix, 50.0), 30.0, 3).expect("noise");
        noisy[7_777..].iter().map(|sample| *sample as f32).collect()
    }

    #[test]
    fn a_session_turns_the_phone_stream_into_grille_and_positions() {
        let scenario = Scenario::living_room();
        let seat = scenario.seat_cluster()[0];
        let stream = phone_stream(&scenario, seat);
        let left = scenario.speaker(Speaker::Left);
        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink: NoticeSink = {
            let notices = Arc::clone(&notices);
            Arc::new(move |notice| notices.lock().unwrap().push(notice.clone()))
        };
        let worker = TrackingWorker::start(
            TrackingSetup {
                sample_rate: FS,
                speaker_height_m: left.z,
                ear_height_m: scenario.seat.z,
            },
            sink,
        )
        .expect("worker");

        // 20 ms frames, as the phone sends them; the user holds each grille.
        let period = ClickSchedule::new(FS).period_samples;
        for (index, frame) in stream.chunks(960).enumerate() {
            let start = index * 960;
            if start == 960 {
                worker.hold(0);
            }
            if start == (11.5 * period) as usize / 960 * 960 {
                worker.hold(1);
            }
            worker.push(start as u64, frame.to_vec());
        }
        worker.end("stopped");

        let notices = notices.lock().unwrap();
        assert_eq!(notices[0], TrackingNotice::Held { speaker: 0 });
        assert_eq!(notices[1], TrackingNotice::Held { speaker: 1 });
        let TrackingNotice::Grille { spacing_m, swapped } = notices[2] else {
            panic!("no grille: {:?}", notices[2]);
        };
        assert!((spacing_m - 2.0).abs() <= 0.02, "spacing {spacing_m}");
        assert!(!swapped);
        assert_eq!(
            notices.last(),
            Some(&TrackingNotice::Ended {
                reason: "stopped".to_string()
            })
        );
        // The last positions settle on the seat spot.
        let dots: Vec<Dot> = notices
            .iter()
            .filter_map(|notice| match notice {
                TrackingNotice::Position(position) => position.dot,
                _ => None,
            })
            .collect();
        let last = dots.last().expect("dots");
        let error = (last.x_m - (seat.x - left.x)).hypot(last.y_m - (seat.y - left.y));
        assert!(error <= 0.10, "dot {last:?} is {error} m off");
        assert_eq!(last.tracking, Tracking::Ok);

        let update = phone_position(
            "srv_1",
            spacing_m,
            &TrackingPosition {
                ranges_m: [None, None],
                dot: Some(*last),
                still: true,
            },
        )
        .expect("phone position");
        assert!(update.x_m > MAP_SPEAKERS_M[0][0] && update.x_m < MAP_SPEAKERS_M[1][0]);
        assert!(update.y_m > MAP_SPEAKERS_M[0][1]);
        assert!(update.still);
    }

    #[test]
    fn phone_positions_follow_the_map_speakers() {
        let at = |x_m: f64, y_m: f64| TrackingPosition {
            ranges_m: [Some(1.0), Some(1.0)],
            dot: Some(Dot {
                x_m,
                y_m,
                uncertainty_m: 0.05,
                tracking: Tracking::Searching,
            }),
            still: false,
        };
        let [left, right] = MAP_SPEAKERS_M;
        let spacing = 2.0;
        let on_left = phone_position("srv_1", spacing, &at(0.0, 0.0)).expect("left");
        assert_eq!((on_left.x_m, on_left.y_m), (left[0], left[1]));
        let on_right = phone_position("srv_1", spacing, &at(spacing, 0.0)).expect("right");
        assert!((on_right.x_m - right[0]).abs() < 1e-9);
        let scale = (right[0] - left[0]) / spacing;
        assert!((on_right.uncertainty_m - 0.05 * scale).abs() < 1e-9);
        assert_eq!(on_right.tracking, Tracking::Searching);
        // Positions off the map are kept on its edge.
        let far = phone_position("srv_1", spacing, &at(-5.0, 9.0)).expect("far");
        assert_eq!((far.x_m, far.y_m), (0.0, MAP_SIZE_M[1]));
        let no_dot = TrackingPosition {
            dot: None,
            ..at(0.0, 0.0)
        };
        assert!(phone_position("srv_1", spacing, &no_dot).is_none());
        assert!(phone_position("srv_1", 0.0, &at(0.0, 0.0)).is_none());
    }
}
