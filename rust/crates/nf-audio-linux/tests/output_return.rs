//! An output that goes away for a moment gets the sound back: a restart of the
//! session manager makes every device again, and a Bluetooth headset that
//! changes its profile is gone for about a second. A choice of the user in
//! between wins, and an output that stays away does not take the sound back.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe::{self, Pipe};
use common::session::{await_graph, start_session, wait_for_sinks, WAIT};
use nf_audio_linux::{waits_for_output, LinuxAudioSession};
use std::time::{Duration, Instant};

/// Longer than the session manager needs to see a new sink.
const MOMENT: Duration = Duration::from_millis(400);

/// Waits until the sound plays on `name`, and checks that it stays there.
fn plays_on(session: &LinuxAudioSession, name: &str) {
    if pipe::wait_for(WAIT, || session.info().target == name).is_none() {
        panic!("the output is {:?}, not {name}", session.info().target);
    }
    await_graph("the output links", |snap| {
        snap.linked("neutrafi-output", name)
    });
    std::thread::sleep(MOMENT);
    assert_eq!(session.info().target, name, "the sound stays there");
    assert!(session.is_running());
}

/// Starts a session on the runtime sink `name`, which is the user's choice.
fn session_on(pipe: &Pipe, client: &Client, name: &str) -> LinuxAudioSession {
    await_graph("the runtime sink is up", |snap| snap.id(name).is_some());
    client.set_configured(Some(name));
    let session = start_session(pipe, 1.0);
    assert_eq!(session.info().target, name);
    session
}

#[test]
fn a_restarted_session_manager_gives_the_sound_back_to_its_output() {
    let Some(mut pipe) = pipe::start() else {
        return;
    };
    wait_for_sinks();
    let client = Client::connect();
    let line = client.create_sink("usb-line", 1500);
    let headphones = client.create_sink("usb-headphones", 1400);
    let session = session_on(&pipe, &client, "usb-headphones");

    // The devices belong to the session manager, so they go with it. It makes
    // them again one after the other, after its metadata.
    pipe.kill("wireplumber");
    client.destroy(headphones);
    client.destroy(line);
    pipe.restart_wireplumber();
    await_graph("neutrafi is the default again", |snap| {
        snap.configured().as_deref() == Some("neutrafi")
    });
    let line = client.create_sink("usb-line", 1500);
    std::thread::sleep(MOMENT);
    let headphones = client.create_sink("usb-headphones", 1400);
    plays_on(&session, "usb-headphones");

    session.stop();
    client.destroy(headphones);
    client.destroy(line);
}

#[test]
fn an_output_that_comes_back_at_once_gets_the_sound_back() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let runtime = client.create_sink("runtime-sink", 2000);
    let session = session_on(&pipe, &client, "runtime-sink");

    client.destroy(runtime);
    plays_on(&session, "fake-speakers");
    let runtime = client.create_sink("runtime-sink", 2000);
    plays_on(&session, "runtime-sink");

    session.stop();
    client.destroy(runtime);
}

#[test]
fn an_output_that_was_away_for_long_does_not_take_the_sound_back() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let runtime = client.create_sink("runtime-sink", 2000);
    let session = session_on(&pipe, &client, "runtime-sink");

    client.destroy(runtime);
    std::thread::sleep(Duration::from_secs(6));
    let runtime = client.create_sink("runtime-sink", 2000);
    std::thread::sleep(MOMENT);
    plays_on(&session, "fake-speakers");

    session.stop();
    client.destroy(runtime);
}

#[test]
fn a_bluetooth_output_that_changes_its_profile_keeps_the_sound() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let headset = client.create_bluetooth_sink("headset.1", 800);
    await_graph("the headset is up", |snap| snap.id("headset.1").is_some());
    client.set_configured(Some("headset.1"));
    let session = start_session(&pipe, 1.0);
    assert_eq!(session.info().target, "headset");

    client.destroy(headset);
    let gone = Instant::now();
    pipe::wait_for(WAIT, || session.info().target != "headset").expect("the headset is gone");
    while gone.elapsed() < Duration::from_millis(1200) {
        assert_eq!(session.info().target, "", "nothing plays elsewhere");
        assert!(
            waits_for_output(),
            "the owner can see that the engine waits"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let headset = client.create_bluetooth_sink("headset.2", 800);
    pipe::wait_for(WAIT, || session.info().target == "headset").expect("the headset plays again");
    await_graph("the output links to the new node", |snap| {
        snap.linked("neutrafi-output", "headset.2")
    });
    assert!(!waits_for_output());

    client.destroy(headset);
    let gone = Instant::now();
    plays_on(&session, "fake-speakers");
    assert!(
        gone.elapsed() > Duration::from_millis(1800),
        "the engine left the headset after {:?}",
        gone.elapsed()
    );
    session.stop();
}

#[test]
fn a_choice_of_the_user_wins_over_the_output_that_comes_back() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let headset = client.create_bluetooth_sink("headset.1", 800);
    let session = {
        await_graph("the headset is up", |snap| snap.id("headset.1").is_some());
        client.set_configured(Some("headset.1"));
        start_session(&pipe, 1.0)
    };
    client.destroy(headset);
    pipe::wait_for(WAIT, || session.info().target.is_empty()).expect("the headset is gone");
    let chosen = Instant::now();
    client.set_configured(Some("fake-headphones"));
    pipe::wait_for(WAIT, || session.info().target == "fake-headphones").expect("the choice plays");
    assert!(
        chosen.elapsed() < Duration::from_millis(1500),
        "the choice does not wait for the headset"
    );
    let headset = client.create_bluetooth_sink("headset.1", 800);
    std::thread::sleep(MOMENT);
    plays_on(&session, "fake-headphones");
    session.stop();
    client.destroy(headset);
    assert_eq!(
        client::snapshot().configured().as_deref(),
        Some("fake-headphones")
    );
}

/// WirePlumber destroys the output stream when it cannot link it at once. The
/// one of Ubuntu 24.04 links nothing else for 2 s after a Bluetooth sink left.
#[test]
fn an_output_stream_that_the_session_manager_destroys_comes_back() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let session = start_session(&pipe, 1.0);
    let old = client::snapshot().serial("neutrafi-output");
    let id = client::snapshot().id("neutrafi-output").expect("stream id");
    let _ = client.registry.destroy_global(id);
    client.sync();
    await_graph("a new output stream plays", |snap| {
        snap.serial("neutrafi-output") != old && snap.linked("neutrafi-output", "fake-speakers")
    });
    assert!(session.is_running());
    session.stop();
}
