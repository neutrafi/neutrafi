//! Error and cleanup paths of the live session on a private PipeWire: a
//! failed start clears the running slot, crash recovery handles unset defaults
//! and stale pins, and a failed restore write leaves app streams alone.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe::{self, wait_for};
use common::session::{await_graph, restore_path, start_session, wait_for_sinks, WAIT};
use nf_audio_linux::{
    LinuxAudioError, LinuxAudioSession, SessionOptions, SinkVolume, StereoProcessor,
};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Passes audio through unchanged.
struct Unity;

impl StereoProcessor for Unity {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        output.copy_from_slice(input);
    }
}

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
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_failed_start_clears_the_active_slot_for_the_next_session() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    assert!(nf_audio_linux::available(), "the private server answers");
    let blocker = pipe.dir().join("blocked-restore");
    fs::write(&blocker, b"not a folder").expect("blocker file");
    let bad = SessionOptions {
        restore_file: blocker.join("restore.json"),
        ..Default::default()
    };
    let Err(error) = LinuxAudioSession::start(Box::new(Unity), bad) else {
        panic!("a bad restore path cannot start a session");
    };
    assert!(matches!(error, LinuxAudioError::PipeWire(_)), "{error:?}");
    assert!(
        client::snapshot().id("neutrafi").is_none(),
        "a failed start leaves no sink behind"
    );

    let session = start_session(&pipe, 1.0);
    assert!(session.is_running());
    assert!(!session.faulted());
    session.set_sink_volume(SinkVolume {
        volumes: vec![0.5, 0.5],
        mute: false,
    });
    assert!(session.is_running());
    session.stop();
    assert!(!restore_path(&pipe).exists());
}

#[test]
fn a_start_that_fails_before_the_takeover_keeps_the_default_and_the_restore_file() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(Some("fake-headphones"));
    let path = restore_path(&pipe);
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(&path, r#"{"previous":"fake-headphones"}"#).expect("write restore file");
    // The temp file cannot be written, so the start stops before it changes
    // the default output.
    fs::create_dir_all(format!("{}.tmp", path.display())).expect("block the temp file");

    let started = LinuxAudioSession::start(
        Box::new(Unity),
        SessionOptions {
            restore_file: path.clone(),
            ..Default::default()
        },
    );
    assert!(started.is_err(), "the restore file cannot be written");
    assert_eq!(
        client::snapshot().configured().as_deref(),
        Some("fake-headphones"),
        "the user's own default output stays"
    );
    assert!(path.exists(), "the file from the crash is still needed");
}

#[test]
fn a_damaged_restore_file_does_not_block_the_start() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    // A crash left Neutrafi as the default and the file is cut short.
    Client::connect().set_configured(Some("neutrafi"));
    let path = restore_path(&pipe);
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(&path, r#"{"previous":"fake-he"#).expect("write restore file");

    let session = start_session(&pipe, 1.0);
    assert_eq!(session.info().target, "fake-speakers");
    session.stop();
    assert_ne!(
        client::snapshot().configured().as_deref(),
        Some("neutrafi"),
        "stop does not leave Neutrafi as the default"
    );
}

#[test]
fn restore_after_crash_clears_an_unset_default_and_skips_stale_pins() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(None);
    let stop = Arc::new(AtomicBool::new(false));
    let held = client::hold_stream("neutrafi-test-live-pin", stop.clone());
    let id = node_id("neutrafi-test-live-pin");
    let path = restore_path(&pipe);
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    let document = serde_json::json!({
        "previous": "unset",
        "pins": [
            {"node": 999_999, "name": "gone", "previous": {"type": "Spa:Id", "value": "1"}},
            {"node": id, "name": "another-name", "previous": {"type": "Spa:Id", "value": "1"}},
            {"node": id, "name": "neutrafi-test-live-pin",
             "previous": {"type": "Spa:Id", "value": "gone-sink.9"}},
            {"node": id, "name": "neutrafi-test-live-pin",
             "previous": {"type": "Spa:Id", "value": "fake-headphones"}}
        ]
    });
    fs::write(&path, document.to_string()).expect("write restore file");

    assert_eq!(nf_audio_linux::restore_after_crash(&path), Ok(true));
    assert!(!path.exists(), "the restore file is removed");
    let snap = client::snapshot();
    assert_eq!(snap.configured(), None, "an unset default stays unset");
    assert_eq!(
        snap.targets.get(&id).map(String::as_str),
        Some("fake-headphones"),
        "the existing pin target is restored by its full node name"
    );
    stop.store(true, Ordering::Relaxed);
    held.join().expect("held stream");
}

#[test]
fn a_failed_restore_write_leaves_a_new_app_stream_on_its_device() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let session = start_session(&pipe, 1.0);
    let path = restore_path(&pipe);
    let blocker = format!("{}.tmp", path.display());
    fs::create_dir_all(&blocker).expect("block the restore temp file");
    let stop = Arc::new(AtomicBool::new(false));
    let held = client::hold_stream("neutrafi-test-unmovable", stop.clone());
    let id = node_id("neutrafi-test-unmovable");
    let headphones = client::snapshot()
        .serial("fake-headphones")
        .expect("serial");
    Client::connect().set_target(id, Some(&headphones.to_string()));
    await_graph("the stream stays on fake-headphones", |snap| {
        snap.linked("neutrafi-test-unmovable", "fake-headphones")
    });
    wait_for(WAIT, || {
        let snap = client::snapshot();
        snap.targets.get(&id).map(String::as_str) == Some(headphones.to_string().as_str())
    })
    .expect("the failed move did not change the stream target");
    assert_eq!(session.info().moved_streams, 0);

    fs::remove_dir_all(&blocker).expect("unblock restore");
    let speakers = client::snapshot().serial("fake-speakers").expect("serial");
    Client::connect().set_target(id, Some(&speakers.to_string()));
    await_graph(
        "the stream moves through neutrafi once the file works",
        |snap| snap.linked("neutrafi-test-unmovable", "neutrafi"),
    );
    wait_for(WAIT, || session.info().moved_streams == 1).expect("one stream moved");

    // A stream that disappears while the restore file cannot be written must
    // still be forgotten and counted out.
    fs::create_dir_all(&blocker).expect("block the restore temp file again");
    stop.store(true, Ordering::Relaxed);
    held.join().expect("held stream");
    wait_for(WAIT, || {
        client::snapshot().id("neutrafi-test-unmovable").is_none()
    })
    .expect("the stream is gone");
    wait_for(WAIT, || session.info().moved_streams == 0)
        .expect("the forgotten stream is no longer counted");
    session.stop();
    let _ = fs::remove_dir_all(&blocker);
}
