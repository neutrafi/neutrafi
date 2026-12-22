//! Integration tests on a private PipeWire instance. Each test starts its own
//! instance (see `common::pipe`); when the tools are missing the test says so
//! and passes, unless NF_PIPEWIRE_TESTS=require.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe;
use common::session::{await_graph, options, restore_path, start_session, wait_for_sinks, WAIT};
use nf_audio_linux::{
    available, restore_after_crash, LinuxAudioError, LinuxAudioSession, SessionOptions,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn start_takes_the_default_and_links_the_output() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let session = start_session(&pipe, 1.0);
    assert!(session.is_running());
    assert_eq!(session.info().target, "fake-speakers");
    assert_eq!(session.info().sample_rate, 48_000.0);
    assert_eq!(session.info().target_description, "Fake speakers");
    await_graph("neutrafi is the default and feeds fake-speakers", |snap| {
        snap.configured().as_deref() == Some("neutrafi")
            && snap.linked("neutrafi-output", "fake-speakers")
    });
    let second = LinuxAudioSession::start(
        Box::new(common::session::Gain(1.0)),
        SessionOptions {
            restore_file: restore_path(&pipe),
            ..Default::default()
        },
    );
    assert!(matches!(second, Err(LinuxAudioError::AlreadyRunning)));
    session.stop();
}

#[test]
fn processing_applies_the_gain_to_the_live_signal() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let peak_with = |gain: f32| {
        let session = start_session(&pipe, gain);
        let player = client::play_sine(3, 0.25);
        std::thread::sleep(Duration::from_millis(1500));
        let samples = client::record_monitor("fake-speakers", 3);
        player.join().expect("sine player");
        session.stop();
        // Skip the first half second: links and the graph are still settling.
        samples[48_000..]
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
    };
    let unity = peak_with(1.0);
    let half = peak_with(0.5);
    let unity_drop = 20.0 * (0.25_f32 / unity).log10();
    let half_drop = 20.0 * (0.25_f32 / half).log10();
    assert!(
        unity_drop.abs() < 0.5,
        "unity gain changed the level by {unity_drop} dB"
    );
    assert!(
        (half_drop - 6.02).abs() < 0.5,
        "gain 0.5 dropped the level by {half_drop} dB, expected 6.02"
    );
}

#[test]
fn stop_gives_back_the_previous_default() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(Some("fake-speakers"));
    let session = start_session(&pipe, 1.0);
    session.stop();
    await_graph("the previous default is back", |snap| {
        snap.configured().as_deref() == Some("fake-speakers")
    });
    assert!(!restore_path(&pipe).exists(), "the restore file is removed");
}

#[test]
fn stop_clears_the_default_when_none_was_set() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(None);
    let session = start_session(&pipe, 1.0);
    session.stop();
    pipe::wait_for(WAIT, || {
        !client::snapshot()
            .defaults
            .contains_key("default.configured.audio.sink")
    })
    .expect("the key is cleared again");
}

#[test]
fn a_user_default_change_moves_the_output_and_neutrafi_takes_the_default_back() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(None);
    let session = start_session(&pipe, 1.0);
    client.set_configured(Some("fake-headphones"));
    await_graph(
        "output moved to fake-headphones and neutrafi is the default again",
        |snap| {
            snap.linked("neutrafi-output", "fake-headphones")
                && snap.configured().as_deref() == Some("neutrafi")
        },
    );
    assert_eq!(session.info().target, "fake-headphones");
    session.stop();
}

#[test]
fn each_output_is_named_once_before_it_plays() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(None);
    let named = Arc::new(Mutex::new(Vec::new()));
    let seen = named.clone();
    let mut options = options(&pipe);
    options.on_output = Some(Box::new(move |name| {
        seen.lock().expect("names").push(name.to_string());
    }));
    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options)
        .expect("start the session");
    assert_eq!(*named.lock().expect("names"), ["fake-speakers"]);
    client.set_configured(Some("fake-headphones"));
    await_graph("the output moved to fake-headphones", |snap| {
        snap.linked("neutrafi-output", "fake-headphones")
    });
    assert_eq!(
        *named.lock().expect("names"),
        ["fake-speakers", "fake-headphones"]
    );
    session.stop();
}

#[test]
fn a_runtime_target_that_goes_away_moves_the_output_to_the_next_sink() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    // The runtime sink exists before it is named as the user's default, so
    // WirePlumber keeps the setting and it becomes the output's target.
    let runtime = client.create_sink("runtime-sink", 2000);
    await_graph("runtime sink is up", |snap| {
        snap.id("runtime-sink").is_some()
    });
    client.set_configured(Some("runtime-sink"));
    let session = start_session(&pipe, 1.0);
    assert_eq!(session.info().target, "runtime-sink");
    client.destroy(runtime);
    pipe::wait_for(WAIT, || session.info().target == "fake-speakers").expect("the target moved");
    await_graph("output moved to fake-speakers", |snap| {
        snap.linked("neutrafi-output", "fake-speakers")
    });
    assert!(session.is_running(), "the session goes on after the move");
    session.stop();
}

#[test]
fn an_output_that_appears_after_every_output_left_is_used() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let session = start_session(&pipe, 1.0);
    for name in ["fake-speakers", "fake-headphones"] {
        let id = client::snapshot().id(name).expect("sink id");
        let _ = client.registry.destroy_global(id);
        client.sync();
    }
    pipe::wait_for(WAIT, || session.info().target.is_empty()).expect("no output is left");

    let runtime = client.create_sink("runtime-sink", 500);
    pipe::wait_for(WAIT, || session.info().target == "runtime-sink")
        .expect("the new output is used");
    await_graph("the output links to the new sink", |snap| {
        snap.linked("neutrafi-output", "runtime-sink")
    });
    assert!(session.is_running(), "the session goes on after the gap");
    session.stop();
    client.destroy(runtime);
}

#[test]
fn restore_after_crash_undoes_a_takeover_that_was_left_behind() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(Some("neutrafi"));
    std::fs::create_dir_all(restore_path(&pipe).parent().expect("parent")).expect("dir");
    std::fs::write(restore_path(&pipe), r#"{"previous":"fake-headphones"}"#).expect("write");

    assert_eq!(restore_after_crash(&restore_path(&pipe)), Ok(true));
    assert_eq!(
        client::snapshot().configured().as_deref(),
        Some("fake-headphones")
    );
    assert!(!restore_path(&pipe).exists());
    assert_eq!(restore_after_crash(&restore_path(&pipe)), Ok(false));
}

#[test]
fn restore_after_crash_does_nothing_while_a_session_runs() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let session = start_session(&pipe, 1.0);
    assert_eq!(restore_after_crash(&restore_path(&pipe)), Ok(false));
    assert!(
        restore_path(&pipe).exists(),
        "the live session's file stays"
    );
    session.stop();
    assert!(!restore_path(&pipe).exists());
}

#[test]
fn a_restore_file_naming_neutrafi_never_makes_neutrafi_its_own_output() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(Some("neutrafi"));
    std::fs::create_dir_all(restore_path(&pipe).parent().expect("parent")).expect("dir");
    std::fs::write(restore_path(&pipe), r#"{"previous":"neutrafi"}"#).expect("write");

    let session = start_session(&pipe, 1.0);
    assert_eq!(session.info().target, "fake-speakers");
    await_graph("output is fake-speakers", |snap| {
        snap.linked("neutrafi-output", "fake-speakers")
    });
    session.stop();
    assert_ne!(
        client::snapshot().configured().as_deref(),
        Some("neutrafi"),
        "stop must not leave neutrafi as its own default"
    );
}

#[test]
fn probe_reports_the_output_and_changes_nothing() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(None);
    assert!(available());
    let info = LinuxAudioSession::probe().expect("probe");
    assert_eq!(info.target, "fake-speakers");
    assert_eq!(info.sample_rate, 48_000.0);
    assert_eq!(info.buffer_frames, 1024);
    assert_eq!(client::snapshot().configured(), None);
    drop(pipe);
}

#[test]
fn a_suffixed_sink_is_stored_by_base_name_and_resolved_full() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let runtime = client.create_sink("runtime-sink.2", 2000);
    await_graph("the suffixed sink is up", |snap| {
        snap.id("runtime-sink.2").is_some()
    });
    client.set_configured(Some("runtime-sink.2"));
    let probe = LinuxAudioSession::probe().expect("probe");
    assert_eq!(probe.target, "runtime-sink");
    assert_eq!(probe.target_description, "runtime-sink.2");

    let named = Arc::new(Mutex::new(Vec::new()));
    let seen = named.clone();
    let mut options = options(&pipe);
    options.on_output = Some(Box::new(move |name| {
        seen.lock().expect("names").push(name.to_string());
    }));
    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options)
        .expect("start the session");
    assert_eq!(session.info().target, "runtime-sink");
    // The owner keeps a sound under this name, and the suffix can change.
    assert_eq!(*named.lock().expect("names"), ["runtime-sink"]);
    await_graph("output links to the suffixed node", |snap| {
        snap.linked("neutrafi-output", "runtime-sink.2")
    });
    let saved = std::fs::read_to_string(restore_path(&pipe)).expect("restore file");
    let saved: serde_json::Value = serde_json::from_str(&saved).expect("restore json");
    assert_eq!(saved["previous"], "runtime-sink");
    session.stop();

    client.destroy(runtime);
    await_graph("the old suffix is gone", |snap| {
        snap.id("runtime-sink.2").is_none()
    });
    let runtime = client.create_sink("runtime-sink.7", 2000);
    await_graph("the sink comes back with another suffix", |snap| {
        snap.id("runtime-sink.7").is_some()
    });
    client.set_configured(Some("neutrafi"));
    std::fs::create_dir_all(restore_path(&pipe).parent().expect("parent")).expect("dir");
    std::fs::write(restore_path(&pipe), r#"{"previous":"runtime-sink"}"#).expect("write");
    assert_eq!(restore_after_crash(&restore_path(&pipe)), Ok(true));
    await_graph("restore uses the current full node name", |snap| {
        snap.configured().as_deref() == Some("runtime-sink.7")
    });
    client.destroy(runtime);
}
