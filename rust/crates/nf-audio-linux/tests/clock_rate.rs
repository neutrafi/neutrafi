//! The sound stays whole when the graph runs at another rate than the session,
//! as it does when the user allows several rates and an app plays at one that
//! the output did not have at the start.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client;
use common::pipe;
use common::session::{await_graph, settled_peak, start_session, wait_for_sinks};
use nf_audio_linux::dropout_snapshot;
use std::time::Duration;

/// The largest distance of one sample from the sine that its neighbours are on.
fn largest_jump(samples: &[f32]) -> f64 {
    let turn = 2.0 * (std::f64::consts::TAU * 1000.0 / 48_000.0).cos();
    let left: Vec<f64> = samples.iter().step_by(2).map(|s| f64::from(*s)).collect();
    left.windows(3)
        .map(|at| (at[0] + at[2] - turn * at[1]).abs())
        .fold(0.0, f64::max)
}

#[test]
fn a_graph_at_another_rate_plays_without_gaps() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let session = start_session(&pipe, 1.0);
    await_graph("the output is linked", |snap| {
        snap.linked("neutrafi-output", "fake-speakers")
    });
    client::set_setting("clock.allowed-rates", "[ 48000 44100 ]");
    client::set_setting("clock.force-rate", "44100");
    let player = client::play_sine(6, 0.25);
    std::thread::sleep(Duration::from_millis(1500));
    let before = dropout_snapshot().underruns;
    let samples = client::record_monitor("fake-speakers", 4);
    let underruns = dropout_snapshot().underruns - before;
    player.join().expect("sine player");
    let frames = session.info().buffer_frames;
    assert!([557, 558].contains(&frames), "a block had {frames} frames");
    assert!(settled_peak(&samples) > 0.2, "the sine plays");
    let jump = largest_jump(&samples[48_000..]);
    assert!(
        underruns == 0 && jump < 0.001,
        "{underruns} underruns, a jump of {jump}"
    );
    session.stop();
}
