//! The session survives a WirePlumber restart: Neutrafi is the default again,
//! audio flows again, the moved streams are pinned again, and the restore file
//! still names the output the user had before. A restart of PipeWire itself ends
//! the session, and what was changed is undone at the next start.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client;
use common::pipe;
use common::session::{await_graph, options, settled_peak, wait_for_sinks, WAIT};
use nf_audio_linux::{restore_after_crash, LinuxAudioSession, SessionOptions};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Kills the child engine process when the test leaves, including on panic.
struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Helper test that runs the engine in a child process so the parent can kill
/// it without a clean stop. Run normally, it has nothing to do.
#[test]
fn crash_engine_child() {
    let Some(ready) = std::env::var_os("NF_CRASH_READY") else {
        return;
    };
    let restore_file = std::env::var_os("NF_CRASH_RESTORE").expect("restore file path");
    let session = LinuxAudioSession::start(
        Box::new(common::session::Gain(1.0)),
        SessionOptions {
            restore_file: restore_file.into(),
            ..Default::default()
        },
    )
    .expect("child session");
    std::fs::write(ready, b"ready").expect("write ready");
    loop {
        let _ = &session;
        std::thread::sleep(Duration::from_secs(10));
    }
}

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

#[test]
fn restore_after_crash_restores_default_and_live_stream_pins() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = client::Client::connect();
    client.set_configured(Some("fake-speakers"));
    let headphones = client::snapshot()
        .serial("fake-headphones")
        .expect("serial");
    let stop = Arc::new(AtomicBool::new(false));
    let held = client::hold_stream("neutrafi-test-crash", stop.clone());
    let gone_stop = Arc::new(AtomicBool::new(false));
    let gone = client::hold_stream("neutrafi-test-gone", gone_stop.clone());
    await_graph("both test streams exist", |snap| {
        snap.id("neutrafi-test-crash").is_some() && snap.id("neutrafi-test-gone").is_some()
    });
    let id = client::snapshot()
        .id("neutrafi-test-crash")
        .expect("stream id");
    let gone_id = client::snapshot()
        .id("neutrafi-test-gone")
        .expect("gone stream id");
    client.set_target(id, Some(&headphones.to_string()));
    client.set_target(gone_id, Some(&headphones.to_string()));

    let restore_path = common::session::restore_path(&pipe);
    let ready = pipe.dir().join("crash-ready");
    let child = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "crash_engine_child", "--nocapture"])
        .env("NF_CRASH_READY", &ready)
        .env("NF_CRASH_RESTORE", &restore_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn the engine child");
    let mut child = ChildGuard(child);
    await_graph(
        "the child took the default and moved both streams",
        |snap| {
            snap.configured().as_deref() == Some("neutrafi")
                && snap.linked("neutrafi-test-crash", "neutrafi")
                && snap.linked("neutrafi-test-gone", "neutrafi")
        },
    );
    pipe::wait_for(WAIT, || {
        let text = std::fs::read_to_string(&restore_path).unwrap_or_default();
        serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| value["pins"].as_array().map(Vec::len))
            == Some(2)
    })
    .expect("the restore file holds both pins");

    let _ = child.0.kill();
    let _ = child.0.wait();
    await_graph("the crash left no neutrafi sink", |snap| {
        snap.id("neutrafi").is_none()
    });
    gone_stop.store(true, Ordering::Relaxed);
    gone.join().expect("gone stream");
    await_graph("the second stream is gone", |snap| {
        snap.id("neutrafi-test-gone").is_none()
    });

    assert_eq!(restore_after_crash(&restore_path), Ok(true));
    assert!(!restore_path.exists(), "the restore file is deleted");
    await_graph("default and the live stream pin are back", |snap| {
        snap.configured().as_deref() == Some("fake-speakers")
            && snap.targets.get(&id).map(String::as_str) == Some(headphones.to_string().as_str())
            && snap.targets.get(&gone_id).map(String::as_str)
                != Some(headphones.to_string().as_str())
    });
    assert_eq!(restore_after_crash(&restore_path), Ok(false));

    // The app that closed before gets its output too, when it opens again.
    let gone_stop = Arc::new(AtomicBool::new(false));
    let gone = client::hold_stream("neutrafi-test-gone", gone_stop.clone());
    await_graph("the second app plays on its own output", |snap| {
        snap.linked("neutrafi-test-gone", "fake-headphones")
    });
    gone_stop.store(true, Ordering::Relaxed);
    gone.join().expect("gone stream");
    stop.store(true, Ordering::Relaxed);
    held.join().expect("held stream");
}

#[test]
fn stopping_without_a_session_manager_keeps_the_previous_default_for_the_next_start() {
    let Some(mut pipe) = pipe::start() else {
        return;
    };
    wait_for_sinks();
    client::Client::connect().set_configured(Some("fake-headphones"));
    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options(&pipe))
        .expect("start the session");
    await_graph("neutrafi is the default", |snap| {
        snap.configured().as_deref() == Some("neutrafi")
    });

    pipe.kill("wireplumber");
    pipe::wait_for(WAIT, || !client::snapshot().default_metadata).expect("no session manager");
    session.stop();
    let path = common::session::restore_path(&pipe);
    assert!(
        path.exists(),
        "the default could not be given back, so its name is kept"
    );

    pipe.start_wireplumber("wireplumber-2");
    wait_for_sinks();
    assert_eq!(restore_after_crash(&path), Ok(true));
    await_graph("the previous default is back", |snap| {
        snap.configured().as_deref() == Some("fake-headphones")
    });
}

#[test]
fn restore_after_crash_keeps_an_output_the_user_chose_since() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    client::Client::connect().set_configured(Some("fake-headphones"));
    let path = common::session::restore_path(&pipe);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(&path, r#"{"previous":"fake-speakers"}"#).expect("write");

    assert_eq!(restore_after_crash(&path), Ok(false));
    assert_eq!(
        client::snapshot().configured().as_deref(),
        Some("fake-headphones"),
        "the newer choice of the user wins"
    );
    assert!(!path.exists(), "the old file is not needed any more");
}

#[test]
fn restore_after_crash_keeps_the_output_the_user_gave_an_app_since() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = client::Client::connect();
    client.set_configured(Some("fake-speakers"));
    let stop = Arc::new(AtomicBool::new(false));
    let held = client::hold_stream("neutrafi-test-moved", stop.clone());
    await_graph("the test stream exists", |snap| {
        snap.id("neutrafi-test-moved").is_some()
    });
    let snap = client::snapshot();
    let id = snap.id("neutrafi-test-moved").expect("stream id");
    let old = snap.serial("fake-speakers").expect("serial");
    let path = common::session::restore_path(&pipe);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    let pin = serde_json::json!({
        "node": id,
        "name": "neutrafi-test-moved",
        "previous": { "type": "Spa:Id", "value": old.to_string() },
    });
    let saved = serde_json::json!({ "previous": "fake-speakers", "pins": [pin] });
    std::fs::write(&path, saved.to_string()).expect("write");
    client.move_stream("neutrafi-test-moved", Some("fake-headphones"));

    assert_eq!(restore_after_crash(&path), Ok(false));
    let headphones = snap.serial("fake-headphones").expect("serial").to_string();
    assert_eq!(client::snapshot().targets.get(&id), Some(&headphones));
    stop.store(true, Ordering::Relaxed);
    held.join().expect("held stream");
}

#[test]
fn a_pipewire_restart_ends_the_session_and_a_new_one_can_start() {
    let Some(mut pipe) = pipe::start() else {
        return;
    };
    // A thread of its own: the metadata handle of the thread dies with PipeWire.
    std::thread::spawn(wait_for_sinks).join().expect("sinks");
    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options(&pipe))
        .expect("start the session");

    pipe.kill_pipewire();
    pipe::wait_for(WAIT, || !session.is_running()).expect("the session reports that it ended");
    let (done, stopped) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        session.stop();
        let _ = done.send(());
    });
    stopped
        .recv_timeout(WAIT)
        .expect("stop returns although PipeWire is gone");

    pipe.start_pipewire();
    pipe.start_wireplumber("wireplumber-2");
    std::thread::spawn(wait_for_sinks).join().expect("sinks");
    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options(&pipe))
        .expect("start a new session");
    assert!(session.is_running());
    assert_eq!(session.info().target, "fake-speakers");
    session.stop();
}
