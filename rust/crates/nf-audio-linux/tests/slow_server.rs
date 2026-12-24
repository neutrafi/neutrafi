//! A sound server that hangs: it accepts the connection and does not answer.
//! Nobody waits for it without a limit.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::Client;
use common::pipe;
use common::session::{await_graph, restore_path, start_session, wait_for_sinks};
use nf_audio_linux::{restore_after_crash, LinuxAudioError, LinuxAudioSession};
use std::sync::mpsc;
use std::time::Duration;

/// Longer than any limit in the engine for one answer.
const LIMIT: Duration = Duration::from_secs(8);

/// Runs `work` on a thread and fails when it does not return in time.
fn within_the_limit<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    result.recv_timeout(LIMIT).expect("it returned in time")
}

#[test]
fn a_server_that_does_not_answer_never_holds_the_app() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(Some("fake-headphones"));
    let session = start_session(&pipe, 1.0);
    let old = pipe.dir().join("old.json");
    std::fs::write(&old, r#"{"previous":"fake-speakers"}"#).expect("write");

    pipe.signal("pipewire", "STOP");
    let probe = std::thread::spawn(|| within_the_limit(LinuxAudioSession::probe));
    let restored = std::thread::spawn(|| within_the_limit(move || restore_after_crash(&old)));
    let stop = std::thread::spawn(|| within_the_limit(move || session.stop()));
    let unavailable = |err| matches!(err, LinuxAudioError::Unavailable(_));
    let probe = probe.join().expect("the probe returns");
    assert!(probe.is_err_and(unavailable));
    let restored = restored.join().expect("the restore returns");
    assert!(restored.is_err_and(unavailable));
    stop.join().expect("the stop returns");

    // The next start puts back what the stop could not, once the server goes on.
    pipe.signal("pipewire", "CONT");
    await_graph("the session is gone", |snap| snap.id("neutrafi").is_none());
    restore_after_crash(&restore_path(&pipe)).expect("restore");
    await_graph("the default of the user is back", |snap| {
        snap.configured().as_deref() == Some("fake-headphones")
    });
    let probe = LinuxAudioSession::probe().expect("probe");
    assert_eq!(probe.target, "fake-headphones");
}
