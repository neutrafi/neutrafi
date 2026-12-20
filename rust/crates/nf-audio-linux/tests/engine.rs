//! Integration tests on a private PipeWire instance. Each test starts its own
//! instance (see `common::pipe`); when the tools are missing the test says so
//! and passes, unless NF_PIPEWIRE_TESTS=require.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe::{self, Pipe};
use nf_audio_linux::{
    available, restore_after_crash, LinuxAudioError, LinuxAudioSession, SessionOptions,
    StereoProcessor,
};
use std::path::PathBuf;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);

/// Multiplies every sample by a fixed gain.
struct Gain(f32);

impl StereoProcessor for Gain {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        for (out, sample) in output.iter_mut().zip(input) {
            *out = sample * self.0;
        }
    }
}

fn start_session(pipe: &Pipe, gain: f32) -> LinuxAudioSession {
    let options = SessionOptions {
        restore_file: restore_path(pipe),
    };
    LinuxAudioSession::start(Box::new(Gain(gain)), options).expect("start the session")
}

fn restore_path(pipe: &Pipe) -> PathBuf {
    pipe.dir().join("state/neutrafi/restore.json")
}

/// Polls the graph until `check` holds. On timeout it panics with the last
/// graph, so a failure shows what PipeWire actually had.
fn await_graph(what: &str, check: impl Fn(&client::Snapshot) -> bool) {
    let deadline = std::time::Instant::now() + WAIT;
    loop {
        let snap = client::snapshot();
        if check(&snap) {
            return;
        }
        if std::time::Instant::now() > deadline {
            panic!("{what}: graph was {snap:#?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until the sinks the tests use are registered.
fn wait_for_sinks() {
    await_graph("fake sinks and the default metadata are up", |snap| {
        snap.default_metadata
            && snap.id("fake-speakers").is_some()
            && snap.id("fake-headphones").is_some()
    });
}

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
        Box::new(Gain(1.0)),
        SessionOptions {
            restore_file: restore_path(&pipe),
        },
    );
    assert!(matches!(second, Err(LinuxAudioError::AlreadyRunning)));
    session.stop();
}

// Blocked: in the private graph nothing drives the capture group, so the
// capture callback never runs and no audio reaches the playback stream.
// Playback runs when the sink's driver schedules it (checked), and the
// capture-side scheduling is unresolved. Remove the ignore once it passes.
#[ignore = "capture group has no driver in the private graph; see crate README"]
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
    session.stop();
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
