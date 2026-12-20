//! The session survives a WirePlumber restart: Neutrafi is the default again,
//! audio flows again, the moved streams are pinned again, and the restore file
//! still names the output the user had before.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client;
use common::pipe;
use common::session::{await_graph, options, settled_peak, wait_for_sinks, WAIT};
use nf_audio_linux::LinuxAudioSession;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn neutrafi_takes_the_default_back_after_a_wireplumber_restart() {
    let Some(mut pipe) = pipe::start() else {
        return;
    };
    wait_for_sinks();
    let stop = Arc::new(AtomicBool::new(false));
    let held = client::hold_stream("neutrafi-test-pinned", stop.clone());
    await_graph("the stream exists", |snap| {
        snap.id("neutrafi-test-pinned").is_some()
    });
    let id = client::snapshot().id("neutrafi-test-pinned").expect("id");
    let headphones = client::snapshot()
        .serial("fake-headphones")
        .expect("serial");
    client::Client::connect().set_target(id, Some(&headphones.to_string()));

    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options(&pipe))
        .expect("start the session");
    await_graph("the stream plays through neutrafi", |snap| {
        snap.linked("neutrafi-test-pinned", "neutrafi")
    });
    let restore_before =
        std::fs::read_to_string(common::session::restore_path(&pipe)).expect("restore file");

    pipe.restart_wireplumber();
    pipe::wait_for(Duration::from_secs(5), || {
        client::snapshot().configured().as_deref() == Some("neutrafi")
    })
    .expect("neutrafi is the default again within 5 s");

    let player = client::play_sine(3, 0.25);
    std::thread::sleep(Duration::from_millis(1500));
    let samples = client::record_monitor("fake-speakers", 3);
    player.join().expect("sine player");
    let peak = settled_peak(&samples);
    assert!(peak > 0.1, "no audio after the restart: peak {peak}");

    await_graph("the stream is through neutrafi again", |snap| {
        snap.linked("neutrafi-test-pinned", "neutrafi")
    });
    assert_eq!(
        std::fs::read_to_string(common::session::restore_path(&pipe)).expect("restore file"),
        restore_before,
        "the restore file keeps the output from before the takeover"
    );
    assert_eq!(session.info().moved_streams, 1);

    session.stop();
    stop.store(true, Ordering::Relaxed);
    held.join().expect("held stream");
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline && client::snapshot().configured().is_some() {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        client::snapshot().configured(),
        None,
        "stop restores the unset default"
    );
}
