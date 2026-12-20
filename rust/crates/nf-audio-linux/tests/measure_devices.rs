//! Device queries of the Linux measurement backend on a private PipeWire: the
//! input list, the default output, its channel count, and the live engine's
//! output while Neutrafi is the default. Each test starts its own instance.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client;
use common::loopback;
use common::pipe::{self, wait_for};
use nf_audio_linux::measurement::PLATFORM;
use nf_audio_linux::{LinuxAudioSession, SessionOptions, StereoProcessor};
use nf_measure::{MeasureError, PermissionStatus};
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
