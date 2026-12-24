//! Device queries of the Linux measurement backend on a private PipeWire: the
//! input list, the default output, its channel count, and the live engine's
//! output while Neutrafi is the default. Each test starts its own instance.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::loopback;
use common::pipe::{self, wait_for};
use nf_audio_linux::measurement::PLATFORM;
use nf_audio_linux::{LinuxAudioSession, SessionOptions, StereoProcessor};
use nf_measure::{
    install_platform, play_sweep, MeasureError, PermissionStatus, PlaybackOptions,
    SweepPlaybackConfig,
};
use std::thread::{sleep, spawn};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);

/// Passes audio through unchanged.
struct Unity;

impl StereoProcessor for Unity {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        output.copy_from_slice(input);
    }
}

#[test]
fn lists_the_source_and_not_the_monitors_or_sinks() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    let Some(mic) = loopback::start("fake-mic", "fake-speakers") else {
        return;
    };
    mic.await_node("fake-mic");

    let inputs = (PLATFORM.list_input_devices)().expect("list the inputs");
    let uids: Vec<&str> = inputs.iter().map(|device| device.uid.as_str()).collect();
    assert!(uids.contains(&"fake-mic"), "inputs were {uids:?}");
    assert!(
        uids.iter()
            .all(|uid| !uid.ends_with(".monitor") && *uid != "fake-speakers"),
        "inputs were {uids:?}"
    );
    let device = inputs
        .iter()
        .find(|device| device.uid == "fake-mic")
        .expect("fake-mic is listed");
    assert_eq!(device.input_channels, 2);
    assert_eq!(device.output_channels, 0);
    assert_eq!(device.nominal_sample_rate, 48_000.0);
    assert!(device.available_sample_rates.is_empty());
    drop(pipe);
}

#[test]
fn the_default_output_and_its_channels_come_from_the_graph() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    wait_for(WAIT, || {
        (PLATFORM.default_output_uid)().is_ok_and(|uid| uid == "fake-speakers")
    })
    .expect("the highest priority sink is the default output");
    assert_eq!(
        (PLATFORM.output_channel_count)("fake-speakers").expect("channels"),
        2
    );
    let missing = (PLATFORM.output_channel_count)("no-such-sink");
    assert!(
        matches!(&missing, Err(MeasureError::Backend(message)) if message.contains("no-such-sink")),
        "missing sink gave {missing:?}"
    );
    assert_eq!((PLATFORM.permission_status)(), PermissionStatus::Authorized);
    assert_eq!(
        (PLATFORM.request_permission)(Duration::ZERO),
        PermissionStatus::Authorized
    );
    drop(pipe);
}

#[test]
fn while_live_runs_the_default_output_is_the_device_it_plays_to() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    wait_for(WAIT, || {
        (PLATFORM.default_output_uid)().is_ok_and(|uid| uid == "fake-speakers")
    })
    .expect("the highest priority sink is the default output");
    let session = LinuxAudioSession::start(
        Box::new(Unity),
        SessionOptions {
            restore_file: pipe.dir().join("state/neutrafi/restore.json"),
            ..SessionOptions::default()
        },
    )
    .expect("start the live session");
    wait_for(WAIT, || {
        client::snapshot()
            .defaults
            .get("default.audio.sink")
            .is_some_and(|value| value.contains("neutrafi"))
    })
    .expect("neutrafi is the effective default");

    assert_eq!(
        (PLATFORM.default_output_uid)().expect("the live output"),
        "fake-speakers"
    );

    session.stop();
    wait_for(WAIT, || {
        (PLATFORM.default_output_uid)().is_ok_and(|uid| uid == "fake-speakers")
    })
    .expect("the default output is a device again after the live session stops");
    drop(pipe);
}

/// The highest sample that sink `node` gets while a sweep plays on `output_uid`.
fn sweep_peak(output_uid: &str, node: &'static str) -> f32 {
    let recorder = spawn(move || client::record_monitor(node, 3));
    sleep(Duration::from_millis(500));
    play_sweep(&sweep(output_uid, 1.0), PlaybackOptions::new()).expect("play the sweep");
    let samples = recorder.join().expect("recorder");
    samples.iter().fold(0.0, |peak, s| s.abs().max(peak))
}

fn sweep(output_uid: &str, seconds: f64) -> SweepPlaybackConfig {
    let mut sweep = SweepPlaybackConfig {
        output_uid: output_uid.to_string(),
        ..SweepPlaybackConfig::default()
    };
    sweep.sweep_spec.duration_s = seconds;
    sweep
}

/// PipeWire names a Bluetooth sink `bluez_output.<address>.1`. Every other part
/// of Neutrafi knows it without the number.
#[test]
fn an_output_with_a_number_after_its_name_is_measured_by_its_base_name() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    install_platform(&PLATFORM);
    let client = Client::connect();
    let headset = client.create_sink("fake.1", 2000);
    client.set_configured(Some("fake.1"));
    wait_for(WAIT, || {
        client::snapshot()
            .defaults
            .get("default.audio.sink")
            .is_some_and(|value| value.contains("fake.1"))
    })
    .expect("the sink is the default output");

    assert_eq!((PLATFORM.default_output_uid)().expect("the output"), "fake");
    let channels = (PLATFORM.output_channel_count)("fake").expect("its channels");
    assert_eq!(channels, 2);
    let peak = sweep_peak("fake", "fake.1");
    assert!(peak > 0.05, "the sweep does not play there: peak {peak}");
    client.destroy(headset);
    drop(pipe);
}

#[test]
fn a_volume_set_on_a_measurement_stream_does_not_change_the_next_one() {
    let Some(pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    install_platform(&PLATFORM);
    let full = sweep_peak("fake-speakers", "fake-speakers");

    let player = spawn(|| play_sweep(&sweep("fake-speakers", 3.0), PlaybackOptions::new()));
    wait_for(WAIT, || {
        client::snapshot().id("neutrafi-measure-playback").is_some()
    })
    .expect("the sweep stream");
    Client::connect().set_node_volume("neutrafi-measure-playback", &[0.1, 0.1], false);
    player.join().expect("player").expect("the sweep ends");

    let next = sweep_peak("fake-speakers", "fake-speakers");
    assert!(
        (next / full - 1.0).abs() < 0.05,
        "the next sweep peaks at {next}, not {full}"
    );
    drop(pipe);
}
