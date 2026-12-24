//! Microphones that change the sound themselves: noise suppression, echo
//! cancellation and automatic gain, against plain microphones in real rooms.

use super::*;
use nf_room::scenario::{Scenario, Speaker};
use nf_room::NoiseSpec;

/// A microphone at the seat of a simulated room, then `process` on what it heard.
struct RoomMic {
    room: Scenario,
    snr_db: f64,
    latency: usize,
    process: fn(&mut [f64]),
    recording: Vec<f32>,
    sink: Option<Arc<CaptureSink>>,
}

impl RoomMic {
    fn new(room: Scenario, snr_db: f64, process: fn(&mut [f64])) -> Self {
        Self {
            room,
            snr_db,
            latency: 0,
            process,
            recording: Vec::new(),
            sink: None,
        }
    }
}

impl MeasurementBackend for RoomMic {
    fn start(&mut self, plan: &CapturePlan, sink: Arc<CaptureSink>) -> Result<(), MeasureError> {
        let played: Vec<f64> = plan.playback.iter().map(|s| f64::from(*s)).collect();
        let noise = NoiseSpec {
            snr_db: self.snr_db,
            seed: 11,
        };
        let mut heard = vec![0.0; self.latency];
        heard.extend(played);
        let mut heard = self
            .room
            .record(Speaker::Left, self.room.seat, &heard, Some(noise), 0.0)
            .expect("room");
        heard.resize(plan.total_frames, 0.0);
        (self.process)(&mut heard);
        self.recording = heard.iter().map(|sample| *sample as f32).collect();
        self.sink = Some(sink);
        Ok(())
    }

    fn wait(
        &mut self,
        _cancel: &CancelToken,
        monitor: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError> {
        let sink = self.sink.as_ref().expect("started");
        for chunk in self.recording.chunks(4_096) {
            sink.push_interleaved(chunk);
        }
        monitor(sink);
        Ok(())
    }

    fn stop(&mut self) {}
}

fn plain(_: &mut [f64]) {}

/// Exact zeros until the sound gets loud, as a noise gate sends them.
fn gated(heard: &mut [f64]) {
    let opens = heard.iter().position(|s| s.abs() > 0.02).unwrap_or(0);
    heard[..opens].fill(0.0);
}

/// The second half arrives 19 dB quieter: what a laptop microphone with noise
/// suppression did to the second of two equal sweeps.
fn suppressed_later(heard: &mut [f64]) {
    let half = heard.len() / 2;
    for sample in &mut heard[half..] {
        *sample *= 0.11;
    }
}

/// The second half loses its treble, at the same overall level.
fn muffled_later(heard: &mut [f64]) {
    let half = heard.len() / 2;
    let mut state = 0.0;
    for sample in &mut heard[half..] {
        state += 0.1 * (*sample - state);
        *sample = state;
    }
}

/// Automatic gain that climbs 4 dB a second.
fn automatic_gain(heard: &mut [f64]) {
    for (index, sample) in heard.iter_mut().enumerate() {
        *sample *= 10.0_f64.powf(4.0 * index as f64 / 48_000.0 / 20.0);
    }
}

fn measure(repeats: u16, mic: RoomMic) -> Result<MeasurementResult, MeasureError> {
    let config = MeasureConfig {
        output_uid: "speakers".to_string(),
        input_uid: "mic".to_string(),
        repeats,
        sweep_spec: SweepSpec {
            duration_s: 2.0,
            ..SweepSpec::default()
        },
        ..MeasureConfig::default()
    };
    let options = SessionOptions::new().with_backend(Box::new(mic));
    let session = MeasurementSession::start_with(config, options).expect("start");
    session.wait()
}

fn warnings(repeats: u16, mic: RoomMic) -> Vec<MeasureWarning> {
    measure(repeats, mic).expect("measurement").warnings
}

#[test]
fn a_plain_microphone_in_an_ordinary_room_is_trusted() {
    for (room, snr_db) in [
        (Scenario::living_room(), 40.0),
        (Scenario::living_room(), 12.0),
        (Scenario::small_room(), 20.0),
    ] {
        let found = warnings(2, RoomMic::new(room, snr_db, plain));
        assert!(!found.contains(&MeasureWarning::ProcessedMic), "{snr_db}");
        assert!(!found.contains(&MeasureWarning::TakesDisagree), "{snr_db}");
    }
}

#[test]
fn digital_silence_before_the_sweep_is_reported() {
    let found = warnings(1, RoomMic::new(Scenario::living_room(), 40.0, gated));
    assert!(found.contains(&MeasureWarning::ProcessedMic), "{found:?}");
}

#[test]
fn takes_that_differ_in_level_or_shape_are_reported() {
    for process in [suppressed_later as fn(&mut [f64]), muffled_later] {
        let found = warnings(2, RoomMic::new(Scenario::living_room(), 40.0, process));
        assert!(found.contains(&MeasureWarning::TakesDisagree), "{found:?}");
    }
}

#[test]
fn an_output_that_plays_too_late_is_named_as_the_cause() {
    for repeats in [1, 2] {
        let late_by = |latency| {
            let mut mic = RoomMic::new(Scenario::living_room(), 30.0, plain);
            mic.latency = latency;
            measure(repeats, mic).map(|result| result.warnings)
        };
        let found = late_by(28_800).expect("0.6 s late");
        assert!(!found.contains(&MeasureWarning::TakesDisagree), "{found:?}");
        assert!(!found.contains(&MeasureWarning::TooQuiet), "{found:?}");
        for latency in [52_800, 96_000] {
            let found = late_by(latency).map_err(|error| error.code());
            assert_eq!(found, Err("measure.output_late"), "{latency}, {repeats}");
        }
    }
}

fn level(mic: RoomMic) -> LevelCheckResult {
    let config = LevelCheckConfig {
        output_uid: "speakers".to_string(),
        input_uid: "mic".to_string(),
        ..LevelCheckConfig::default()
    };
    level_check(&config, SessionOptions::new().with_backend(Box::new(mic))).expect("level check")
}

#[test]
fn the_level_check_trusts_a_plain_microphone() {
    for (room, snr_db, latency) in [
        (Scenario::living_room(), 40.0, 0),
        (Scenario::living_room(), 10.0, 0),
        (Scenario::small_room(), 20.0, 0),
        // Bluetooth speakers play about a third of a second late.
        (Scenario::living_room(), 30.0, 16_000),
    ] {
        let mut mic = RoomMic::new(room, snr_db, plain);
        mic.latency = latency;
        let result = level(mic);
        assert!(!result.processed, "{snr_db} dB, {latency}: {result:?}");
    }
}

#[test]
fn the_level_check_notices_a_microphone_that_changes_the_sound() {
    for process in [gated as fn(&mut [f64]), suppressed_later, automatic_gain] {
        let result = level(RoomMic::new(Scenario::living_room(), 40.0, process));
        assert!(result.processed, "{result:?}");
    }
}
