//! Application streams: a PCM stream pinned to another output moves through
//! Neutrafi while it runs, whether it was pinned before or after the start, and
//! goes back on stop. (Encoded streams need a real IEC958 output; see the README.)
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe;
use common::session::{await_graph, options, wait_for_sinks, WAIT};
use nf_audio_linux::LinuxAudioSession;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Waits until the node called `name` exists, and returns its id.
fn node_id(name: &str) -> u32 {
    let deadline = std::time::Instant::now() + WAIT;
    loop {
        if let Some(id) = client::snapshot().id(name) {
            return id;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{name} never appeared: {:?}",
            client::snapshot().nodes
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn a_pinned_stream_moves_through_neutrafi_and_back_on_stop() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let stop = Arc::new(AtomicBool::new(false));
    let held = client::hold_stream("neutrafi-test-pinned", stop.clone());
    let id = node_id("neutrafi-test-pinned");
    let headphones = client::snapshot()
        .serial("fake-headphones")
        .expect("serial");
    Client::connect().set_target(id, Some(&headphones.to_string()));
    await_graph("the stream plays into fake-headphones", |snap| {
        snap.linked("neutrafi-test-pinned", "fake-headphones")
    });

    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options(&pipe))
        .expect("start the session");
    await_graph("the stream plays through neutrafi", |snap| {
        snap.linked("neutrafi-test-pinned", "neutrafi")
    });
    assert_eq!(session.info().moved_streams, 1);
    assert_eq!(session.info().passthrough_streams, 0);
    let neutrafi = client::snapshot().serial("neutrafi").expect("serial");
    await_graph("the pin points at neutrafi", |snap| {
        snap.targets.get(&id).map(String::as_str) == Some(neutrafi.to_string().as_str())
    });

    session.stop();
    await_graph("the stream is back on fake-headphones", |snap| {
        snap.linked("neutrafi-test-pinned", "fake-headphones")
            && snap.targets.get(&id).map(String::as_str) == Some(headphones.to_string().as_str())
    });
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    held.join().expect("held stream");
}

#[test]
fn a_stream_pinned_while_neutrafi_runs_is_moved_too() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options(&pipe))
        .expect("start the session");
    let stop = Arc::new(AtomicBool::new(false));
    let held = client::hold_stream("neutrafi-test-late", stop.clone());
    let id = node_id("neutrafi-test-late");
    let headphones = client::snapshot()
        .serial("fake-headphones")
        .expect("serial");
    Client::connect().set_target(id, Some(&headphones.to_string()));
    await_graph("the late stream plays through neutrafi", |snap| {
        snap.linked("neutrafi-test-late", "neutrafi")
    });
    pipe::wait_for(WAIT, || session.info().moved_streams == 1).expect("one stream moved");
    session.stop();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    held.join().expect("held stream");
}

#[test]
fn a_stream_the_user_moves_away_keeps_the_new_route_on_stop() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let stop = Arc::new(AtomicBool::new(false));
    let held = client::hold_stream("neutrafi-test-retaken", stop.clone());
    let id = node_id("neutrafi-test-retaken");
    let headphones = client::snapshot()
        .serial("fake-headphones")
        .expect("serial");
    Client::connect().set_target(id, Some(&headphones.to_string()));
    await_graph("the stream plays on fake-headphones", |snap| {
        snap.linked("neutrafi-test-retaken", "fake-headphones")
    });

    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options(&pipe))
        .expect("start the session");
    await_graph("the stream plays through neutrafi", |snap| {
        snap.linked("neutrafi-test-retaken", "neutrafi")
    });
    let speakers = client::snapshot().serial("fake-speakers").expect("serial");
    Client::connect().set_target(id, Some(&speakers.to_string()));
    await_graph("the user sent the stream to fake-speakers", |snap| {
        snap.linked("neutrafi-test-retaken", "fake-speakers")
    });
    pipe::wait_for(WAIT, || session.info().moved_streams == 0).expect("not moved anymore");

    session.stop();
    await_graph("the stream stays on fake-speakers", |snap| {
        snap.linked("neutrafi-test-retaken", "fake-speakers")
            && snap.targets.get(&id).map(String::as_str) == Some(speakers.to_string().as_str())
    });
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    held.join().expect("held stream");
}
