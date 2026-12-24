//! A sink can stay in the graph while nothing is plugged into its card, such as
//! the HDMI port of a laptop. WirePlumber plays on another output then, and so
//! does Neutrafi: at the start, in the probe and while it runs.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::card::{Card, Plug};
use common::client::{self, Client};
use common::pipe;
use common::session::{await_graph, options, restore_path, wait_for_sinks, Gain, WAIT};
use nf_audio_linux::{LinuxAudioSession, SessionOptions};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Adds the HDMI sink of `card`, which is the user's choice, and waits until the
/// session manager plays on `effective`.
fn choose_hdmi(client: &Client, card: &Card, effective: &str) -> pipewire::node::Node {
    let hdmi = client.create_card_sink("hdmi", 2000, card.id);
    client.set_configured(Some("hdmi"));
    await_graph("the session manager knows the card", |snap| {
        snap.id("hdmi").is_some()
            && snap
                .defaults
                .get("default.audio.sink")
                .is_some_and(|value| value.contains(effective))
    });
    hdmi
}

#[test]
fn a_start_never_plays_into_an_output_that_is_not_plugged_in() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let card = Card::start(Plug::Out);
    let hdmi = choose_hdmi(&client, &card, "fake-speakers");

    let probe = LinuxAudioSession::probe().expect("probe");
    assert_eq!(probe.target, "fake-speakers");
    let session = LinuxAudioSession::start(Box::new(Gain(1.0)), options(&pipe)).expect("start");
    assert_eq!(session.info().target, "fake-speakers");
    let saved = std::fs::read_to_string(restore_path(&pipe)).expect("restore file");
    assert!(saved.contains("hdmi"), "the choice of the user stays saved");

    // A choice in the system settings does not play there either.
    client.set_configured(Some("fake-headphones"));
    pipe::wait_for(WAIT, || session.info().target == "fake-headphones").expect("the choice");
    client.set_configured(Some("hdmi"));
    await_graph("neutrafi is the default again", |snap| {
        snap.configured().as_deref() == Some("neutrafi")
    });
    assert_eq!(session.info().target, "fake-headphones");
    card.plug(Plug::In);
    pipe::wait_for(WAIT, || session.info().target == "hdmi").expect("now it is plugged in");

    session.stop();
    assert_eq!(client::snapshot().configured().as_deref(), Some("hdmi"));
    client.destroy(hdmi);
}

#[test]
fn the_sound_leaves_an_output_that_is_unplugged_while_it_plays() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let card = Card::start(Plug::Unknown);
    let hdmi = choose_hdmi(&client, &card, "hdmi");
    let named = Arc::new(Mutex::new(Vec::new()));
    let seen = named.clone();
    let options = SessionOptions {
        on_output: Some(Box::new(move |name| {
            seen.lock().expect("names").push(name.to_string());
        })),
        ..options(&pipe)
    };
    let session = LinuxAudioSession::start(Box::new(Gain(1.0)), options).expect("start");
    assert_eq!(
        session.info().target,
        "hdmi",
        "unknown counts as plugged in"
    );

    // A card says "not plugged in" for a moment while it changes its port.
    card.plug(Plug::Out);
    std::thread::sleep(Duration::from_millis(50));
    card.plug(Plug::In);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(*named.lock().expect("names"), ["hdmi"], "the sound stayed");

    card.plug(Plug::Out);
    await_graph("the sound moved to the speakers", |snap| {
        snap.linked("neutrafi-output", "fake-speakers")
    });
    card.plug(Plug::In);
    await_graph("the sound is back", |snap| {
        snap.linked("neutrafi-output", "hdmi")
    });
    assert!(session.is_running());
    session.stop();
    client.destroy(hdmi);
}
