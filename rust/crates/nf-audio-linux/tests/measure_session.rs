//! Full measurement sessions and sweep playback with the Linux backend on a
//! private PipeWire. A virtual source carries the output back to the input, so
//! the capture can be checked for its delay and level. Each test starts its own
//! instance and installs the platform, which is process-wide.
#![allow(clippy::panic)] // the tests report failures with panics
#![cfg(target_os = "linux")]

mod common;

use common::client;
use common::loopback::{self, Loopback};
use common::pipe::{self, wait_for, Pipe};
use common::session::start_session;
use nf_audio_linux::measurement::{loop_periods, PLATFORM};
use nf_audio_linux::SINK_NODE_NAME;
use nf_measure::{
    install_platform, play_noise_burst, play_sweep, CancelToken, MeasureConfig, MeasureError,
    MeasureWarning, MeasurementSession, NoiseBurstConfig, PlaybackOptions, PlaybackPlan,
    SweepPlaybackConfig,
};
use std::time::{Duration, Instant};

const SAMPLE_RATE: f64 = 48_000.0;
const WAIT: Duration = Duration::from_secs(5);
/// Longest a test waits for an event on a loaded machine.
const EVENT_WAIT: Duration = Duration::from_secs(10);

/// Sets up a private graph with a virtual microphone that carries the
/// output back. Returns `None` when the tools are missing.
fn setup() -> Option<(Pipe, Loopback)> {
    let pipe = pipe::start()?;
    loopback::wait_for_sinks();
    let mic = loopback::start("fake-mic", "fake-speakers")?;
    mic.await_node("fake-mic");
    install_platform(&PLATFORM);
    Some((pipe, mic))
}

/// A measurement of `input` through the fake speakers, with a short sweep.
fn config(input: &str) -> MeasureConfig {
    let mut config = MeasureConfig {
        output_uid: "fake-speakers".to_string(),
        input_uid: input.to_string(),
        ..MeasureConfig::default()
    };
    config.sweep_spec.duration_s = 1.0;
    config
}

/// Waits until the measurement's capture stream is in the graph.
fn wait_for_capture() {
    wait_for(EVENT_WAIT, || {
        client::snapshot().id("neutrafi-measure-input").is_some()
    })
    .expect("the capture stream appears in the graph");
}

/// Waits until no node of a measurement or a playback remains in the graph.
fn no_measurement_nodes_left() {
    let left = |snap: &client::Snapshot| {
        snap.nodes
            .values()
            .filter(|name| name.starts_with("neutrafi-measure"))
            .cloned()
            .collect::<Vec<String>>()
    };
    if wait_for(WAIT, || left(&client::snapshot()).is_empty()).is_none() {
        panic!(
            "measurement nodes left behind: {:?}",
            left(&client::snapshot())
        );
    }
}

/// The check of a saved Correction plays its sweep on the sink of Neutrafi. A
/// sweep on the device itself goes past live audio.
#[test]
fn a_sweep_on_our_sink_plays_through_live_audio() {
    let Some((pipe, _mic)) = setup() else { return };
    let live = start_session(&pipe, 0.25);
    let peak_db = |output: &str| {
        let mut config = config("fake-mic");
        config.output_uid = output.to_string();
        let result = MeasurementSession::start(config)
            .expect("start the session")
            .wait()
            .expect("the measurement finishes");
        result.takes[0].analysis.peak_db
    };
    let through = peak_db(SINK_NODE_NAME) - peak_db("fake-speakers");
    assert!(
        (through - -12.04).abs() < 0.5,
        "live audio changed the sweep by {through:.2} dB, its gain is -12.04 dB"
    );
    drop(live);
}

#[test]
fn a_session_finds_the_loopback_delay_and_the_played_level() {
    let Some((pipe, mic)) = setup() else { return };
    let mut delays = Vec::new();
    for _ in 0..5 {
        let result = MeasurementSession::start(config("fake-mic"))
            .expect("start the session")
            .wait()
            .expect("the measurement finishes");
        let take = &result.takes[0];
        let latency_ms = take.direct_delay_samples * 1000.0 / SAMPLE_RATE;
        let peak = result
            .recorded_input
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        let peak_dbfs = 20.0 * f64::from(peak).log10();
        eprintln!(
            "loopback latency {latency_ms:.2} ms, recorded peak {peak_dbfs:.2} dBFS, IR peak {:.2} dB",
            take.analysis.peak_db
        );
        // The sweep is played after the pre-roll, so the direct sound comes
        // that many samples later, plus the graph's latency.
        assert!(
            (0.0..200.0).contains(&latency_ms),
            "direct sound arrived {latency_ms:.2} ms after the pre-roll"
        );
        assert!(
            (peak_dbfs - -20.0).abs() < 1.0,
            "recorded peak {peak_dbfs:.2} dBFS, played at -20 dBFS"
        );
        // nf-room scales the IR to the played level, so a unity path reads -20 dB.
        assert!(
            (take.analysis.peak_db - -20.0).abs() < 1.0,
            "IR peak {:.2} dB, expected the played -20 dB through a unity loopback",
            take.analysis.peak_db
        );
        // Different devices, no loopback reference: the existing warning stays.
        assert!(
            result
                .warnings
                .iter()
                .any(|warning| matches!(warning, MeasureWarning::DriftWithoutReference)),
            "warnings were {:?}",
            result.warnings
        );
        delays.push(latency_ms);
    }
    let spread = delays.iter().fold(0.0_f64, |spread, delay| {
        spread.max((delay - delays[0]).abs())
    });
    // The playback stream is triggered by the capture callback and both share
    // one node group, so the sweep and the recording start in one cycle. Before
    // the trigger, one run in five moved by one quantum (21.33 ms).
    eprintln!("latency spread over 5 runs: {spread:.3} ms");
    assert!(spread <= 1.0, "latency moved {spread:.3} ms between runs");
    no_measurement_nodes_left();
    drop(mic);
    drop(pipe);
}

#[test]
fn cancel_stops_the_capture_and_leaves_no_nodes_behind() {
    let Some((pipe, mic)) = setup() else { return };
    let mut long = config("fake-mic");
    long.sweep_spec.duration_s = 4.0;
    let session = MeasurementSession::start(long).expect("start the session");
    wait_for_capture();
    let cancelled_at = Instant::now();
    session.cancel();
    match session.wait() {
        Err(MeasureError::Cancelled) => {}
        Err(other) => panic!("cancel gave {other:?}"),
        Ok(_) => panic!("the cancelled measurement finished"),
    }
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(1),
        "cancel took {:?}",
        cancelled_at.elapsed()
    );
    no_measurement_nodes_left();
    drop(mic);
    drop(pipe);
}

#[test]
fn a_missing_input_device_is_an_error_and_leaves_no_nodes_behind() {
    let Some((pipe, mic)) = setup() else { return };
    match MeasurementSession::start(config("no-such-mic"))
        .expect("start the session")
        .wait()
    {
        Err(MeasureError::Backend(message)) if message.contains("no-such-mic") => {}
        Err(other) => panic!("a missing input gave {other:?}"),
        Ok(_) => panic!("a missing input measured"),
    }
    no_measurement_nodes_left();
    drop(mic);
    drop(pipe);
}

#[test]
fn a_channel_the_device_lacks_is_an_invalid_config() {
    let Some((pipe, mic)) = setup() else { return };
    let mut wrong = config("fake-mic");
    wrong.input_channel = 5;
    match MeasurementSession::start(wrong)
        .expect("start the session")
        .wait()
    {
        Err(MeasureError::InvalidConfig(message)) => {
            assert!(message.contains("out of range"), "{message}");
        }
        Err(other) => panic!("channel 5 gave {other:?}"),
        Ok(_) => panic!("channel 5 measured"),
    }
    no_measurement_nodes_left();
    drop(mic);
    drop(pipe);
}

#[test]
fn a_device_that_goes_away_during_capture_fails_the_measurement() {
    let Some((pipe, mut mic)) = setup() else {
        return;
    };
    let mut long = config("fake-mic");
    long.sweep_spec.duration_s = 3.0;
    let session = MeasurementSession::start(long).expect("start the session");
    wait_for_capture();
    mic.kill();
    match session.wait() {
        Err(MeasureError::Backend(message)) => eprintln!("device removed: {message}"),
        Err(other) => panic!("a removed device gave {other:?}"),
        Ok(_) => panic!("a removed device still measured"),
    }
    no_measurement_nodes_left();
    drop(pipe);
}

#[test]
fn sweep_and_noise_play_on_the_linux_output() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    install_platform(&PLATFORM);
    let mut sweep = SweepPlaybackConfig {
        output_uid: "fake-speakers".to_string(),
        ..SweepPlaybackConfig::default()
    };
    sweep.sweep_spec.duration_s = 1.0;
    let played = play_sweep(&sweep, PlaybackOptions::new()).expect("play the sweep");
    assert_eq!(
        played.total_frames,
        played.pre_roll_frames + played.sweep_frames + played.tail_frames
    );
    assert!(
        played.start_host_time_ns.is_some(),
        "no first callback time"
    );
    let burst = NoiseBurstConfig {
        output_uid: "fake-speakers".to_string(),
        sample_rate: 48_000,
        level_dbfs: -20.0,
        burst_s: 0.5,
        pad_s: 0.1,
    };
    play_noise_burst(&burst, PlaybackOptions::new()).expect("play the noise burst");
    no_measurement_nodes_left();
    drop(pipe);
}

#[test]
fn playback_to_a_missing_output_is_an_error() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    install_platform(&PLATFORM);
    let mut sweep = SweepPlaybackConfig {
        output_uid: "no-such-sink".to_string(),
        ..SweepPlaybackConfig::default()
    };
    sweep.sweep_spec.duration_s = 1.0;
    match play_sweep(&sweep, PlaybackOptions::new()) {
        Err(MeasureError::Backend(message)) if message.contains("no-such-sink") => {}
        Err(other) => panic!("a missing output gave {other:?}"),
        Ok(_) => panic!("a missing output played"),
    }
    drop(pipe);
}

/// A looping click-train plan on `fake-speakers`: one 100 ms period, the
/// first timeline on channel 0 and the second on channel 1.
fn click_plan(second_channel: u16) -> PlaybackPlan {
    PlaybackPlan {
        output_uid: "fake-speakers".to_string(),
        output_channel: 0,
        output_route: nf_measure::OutputRoute::Channel(0),
        sample_rate: 48_000,
        total_frames: 4_800,
        pre_roll_frames: 0,
        sweep_frames: 4_800,
        tail_frames: 0,
        playback: vec![0.5; 4_800],
        second_playback: Some(vec![0.5; 4_800]),
        second_channel,
        looping: true,
    }
}

#[test]
fn a_looping_plan_plays_past_its_period_until_it_is_cancelled() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    let cancel = CancelToken::new();
    let worker_cancel = cancel.clone();
    let plan = click_plan(1);
    let before = loop_periods();
    // Six periods of 100 ms: a one-shot plan would have finished by now. The
    // wait ends early if the playback fails, and the asserts report that.
    let player = std::thread::spawn(move || {
        let mut backend = (PLATFORM.playback_backend)();
        let outcome = backend.play(&plan, &worker_cancel);
        backend.stop();
        backend.stop();
        outcome
    });
    wait_for(EVENT_WAIT, || {
        loop_periods() >= before + 6 || player.is_finished()
    });
    assert!(
        loop_periods() >= before + 6,
        "the loop completed {} periods",
        loop_periods() - before
    );
    assert!(
        !player.is_finished(),
        "the loop stopped before it was cancelled"
    );
    cancel.cancel();
    match player.join().expect("playback thread") {
        Ok(first) => assert!(first.is_some(), "the loop reported no first callback"),
        Err(other) => panic!("cancelling the loop gave {other:?}"),
    }
    no_measurement_nodes_left();
    drop(pipe);
}

#[test]
fn a_second_channel_the_device_lacks_is_an_invalid_config() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    let mut backend = (PLATFORM.playback_backend)();
    match backend.play(&click_plan(7), &CancelToken::new()) {
        Err(MeasureError::InvalidConfig(_)) => {}
        other => panic!("a missing second channel gave {other:?}"),
    }
    let mut one_shot = click_plan(1);
    one_shot.looping = false;
    match backend.play(&one_shot, &CancelToken::new()) {
        Err(MeasureError::InvalidConfig(_)) => {}
        other => panic!("a second timeline without a loop gave {other:?}"),
    }
    backend.stop();
    drop(pipe);
}

#[test]
fn an_empty_playback_plan_is_refused_before_the_device_opens() {
    let mut backend = (PLATFORM.playback_backend)();
    let plan = PlaybackPlan {
        output_uid: "fake-speakers".to_string(),
        output_channel: 0,
        output_route: nf_measure::OutputRoute::Channel(0),
        sample_rate: 48_000,
        total_frames: 0,
        pre_roll_frames: 0,
        sweep_frames: 0,
        tail_frames: 0,
        playback: Vec::new(),
        second_playback: None,
        second_channel: 0,
        looping: false,
    };
    match backend.play(&plan, &CancelToken::new()) {
        Err(MeasureError::InvalidConfig(message)) if message.contains("no frames") => {}
        other => panic!("an empty plan gave {other:?}"),
    }
}

#[test]
fn a_loop_without_a_second_timeline_repeats_the_first() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    let mut plan = click_plan(0);
    plan.second_playback = None;
    let cancel = CancelToken::new();
    let worker_cancel = cancel.clone();
    let before = loop_periods();
    let player = std::thread::spawn(move || {
        let mut backend = (PLATFORM.playback_backend)();
        let outcome = backend.play(&plan, &worker_cancel);
        backend.stop();
        outcome
    });
    wait_for(EVENT_WAIT, || {
        loop_periods() >= before + 2 || player.is_finished()
    })
    .expect("the loop ran twice");
    assert!(
        loop_periods() >= before + 2,
        "the loop completed only {} periods",
        loop_periods() - before
    );
    cancel.cancel();
    match player.join().expect("playback thread") {
        Ok(first) => assert!(first.is_some(), "no first callback time"),
        Err(other) => panic!("a single-timeline loop gave {other:?}"),
    }
    drop(pipe);
}

#[test]
fn cancelling_a_one_shot_playback_reports_cancelled() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    let cancel = CancelToken::new();
    let worker_cancel = cancel.clone();
    let mut plan = click_plan(1);
    plan.looping = false;
    plan.second_playback = None;
    plan.total_frames = 480_000;
    plan.sweep_frames = 480_000;
    plan.playback = vec![0.0; 480_000];
    let player = std::thread::spawn(move || {
        let mut backend = (PLATFORM.playback_backend)();
        let outcome = backend.play(&plan, &worker_cancel);
        backend.stop();
        outcome
    });
    wait_for(EVENT_WAIT, || {
        client::snapshot().id("neutrafi-measure-playback").is_some() || player.is_finished()
    })
    .expect("the playback stream appeared");
    cancel.cancel();
    match player.join().expect("playback thread") {
        Err(MeasureError::Cancelled) => {}
        other => panic!("cancelling one-shot playback gave {other:?}"),
    }
    drop(pipe);
}

#[test]
fn a_devices_removal_during_playback_is_a_backend_error() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    install_platform(&PLATFORM);
    let client = client::Client::connect();
    let runtime = client.create_sink("runtime-playback", 2000);
    wait_for(EVENT_WAIT, || {
        client::snapshot().id("runtime-playback").is_some()
    })
    .expect("the runtime sink exists");
    let player = std::thread::spawn(|| {
        let mut sweep = SweepPlaybackConfig {
            output_uid: "runtime-playback".to_string(),
            ..SweepPlaybackConfig::default()
        };
        sweep.sweep_spec.duration_s = 3.0;
        play_sweep(&sweep, PlaybackOptions::new())
    });
    wait_for(EVENT_WAIT, || {
        client::snapshot().id("neutrafi-measure-playback").is_some()
    })
    .expect("the sweep stream appeared");
    client.destroy(runtime);
    match player.join().expect("playback thread") {
        Err(MeasureError::Backend(message)) => {
            assert!(!message.is_empty(), "a playback failure has a reason");
        }
        other => panic!("a removed output gave {other:?}"),
    }
    drop(pipe);
}

#[test]
fn capture_wait_before_start_and_loopback_errors_are_refused() {
    let mut capture = (PLATFORM.measurement_backend)();
    match capture.wait(&CancelToken::new(), &mut |_| {}) {
        Err(MeasureError::Backend(message)) if message.contains("not started") => {}
        other => panic!("wait before start gave {other:?}"),
    }
    capture.stop();
    capture.stop();

    let Some((pipe, mic)) = setup() else { return };
    let mut loopback = config("fake-mic");
    loopback.loopback_channel = Some(5);
    match MeasurementSession::start(loopback)
        .expect("start the session")
        .wait()
    {
        Err(MeasureError::InvalidConfig(message)) => {
            assert!(message.contains("loopback"), "{message}");
        }
        other => panic!("loopback channel 5 gave {other:?}"),
    }
    no_measurement_nodes_left();
    drop(mic);
    drop(pipe);
}
