//! The channels of a route on a private PipeWire: what each channel of the
//! device really gets. See `common::pipe`.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe;
use common::session::{await_graph, options, wait_for_sinks, WAIT};
use nf_audio_linux::{LinuxAudioSession, StereoProcessor};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Passes the sound on to a pair that the test can change.
struct Route(Arc<[AtomicU16; 2]>);

impl StereoProcessor for Route {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        output.copy_from_slice(input);
    }

    fn channels(&self) -> [u16; 2] {
        self.0.each_ref().map(|c| c.load(Ordering::Relaxed))
    }
}

fn route(left: u16, right: u16) -> Arc<[AtomicU16; 2]> {
    Arc::new([AtomicU16::new(left), AtomicU16::new(right)])
}

/// The peak of each channel of `sink` while left plays at 0.4 and right at 0.2.
fn peaks(sink: &str, channels: u32) -> Vec<f32> {
    let player = client::play_sides(3, [0.4, 0.2]);
    std::thread::sleep(Duration::from_millis(1500));
    let samples = client::record_channels(sink, 2, channels);
    player.join().expect("sine player");
    let count = channels as usize;
    (0..count)
        .map(|channel| {
            // The first half second is links that settle.
            let settled = samples.iter().skip(24_000 * count + channel).step_by(count);
            settled.fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        })
        .collect()
}

fn assert_peaks(got: &[f32], wanted: &[f32]) {
    assert_eq!(got.len(), wanted.len());
    let near = |(got, wanted): (&f32, &f32)| (got - wanted).abs() < 0.01;
    assert!(got.iter().zip(wanted).all(near), "{got:?} not {wanted:?}");
}

#[test]
fn a_route_plays_on_its_pair_of_a_device_with_six_channels() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let six = client.create_sink_with("six", 2000, "[ FL FR RL RR FC LFE ]");
    await_graph("the sink is up", |snap| snap.id("six").is_some());
    client.set_configured(Some("six"));
    let pair = route(0, 1);
    let session = LinuxAudioSession::start(Box::new(Route(pair.clone())), options(&pipe))
        .expect("start the session");
    assert_eq!(session.info().target, "six");
    assert_peaks(&peaks("six", 6), &[0.4, 0.2, 0.0, 0.0, 0.0, 0.0]);

    pair[0].store(2, Ordering::Relaxed);
    pair[1].store(3, Ordering::Relaxed);
    assert_peaks(&peaks("six", 6), &[0.0, 0.0, 0.4, 0.2, 0.0, 0.0]);

    // The stream follows the channels of the next device, and comes back.
    client.set_configured(Some("fake-headphones"));
    pipe::wait_for(WAIT, || session.info().target == "fake-headphones").expect("moved");
    assert_peaks(&peaks("fake-headphones", 2), &[0.4, 0.2]);
    client.set_configured(Some("six"));
    pipe::wait_for(WAIT, || session.info().target == "six").expect("moved back");
    assert_peaks(&peaks("six", 6), &[0.0, 0.0, 0.4, 0.2, 0.0, 0.0]);
    session.stop();
    client.destroy(six);
}

#[test]
fn a_device_that_appears_while_neutrafi_runs_gets_all_its_channels() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let session = LinuxAudioSession::start(Box::new(Route(route(2, 3))), options(&pipe))
        .expect("start the session");
    for name in ["fake-speakers", "fake-headphones"] {
        let id = client::snapshot().id(name).expect("sink id");
        let _ = client.registry.destroy_global(id);
        client.sync();
    }
    pipe::wait_for(WAIT, || session.info().target.is_empty()).expect("no output is left");
    let four = client.create_sink_with("four", 2000, "[ AUX0 AUX1 AUX2 AUX3 ]");
    pipe::wait_for(WAIT, || session.info().target == "four").expect("the new output is used");
    assert_peaks(&peaks("four", 4), &[0.0, 0.0, 0.4, 0.2]);
    session.stop();
    client.destroy(four);
}

#[test]
fn a_mono_device_plays_both_sides() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let mono = client.create_sink_with("mono", 2000, "[ MONO ]");
    await_graph("the sink is up", |snap| snap.id("mono").is_some());
    client.set_configured(Some("mono"));
    let session = LinuxAudioSession::start(Box::new(Route(route(0, 1))), options(&pipe))
        .expect("start the session");
    assert_eq!(session.info().target, "mono");
    assert_peaks(&peaks("mono", 1), &[0.3]);
    session.stop();
    client.destroy(mono);
}
