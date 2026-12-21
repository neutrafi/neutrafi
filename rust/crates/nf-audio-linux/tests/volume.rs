//! The Neutrafi sink's volume: a user change reaches the callback without
//! moving the audio level, mute is silence, and the caller's device volume is
//! mirrored onto the sink without an echo.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client, VolumeWatch};
use common::pipe;
use common::session::{drop_db, options, settled_peak, start_session, wait_for_sinks};
use nf_audio_linux::{LinuxAudioSession, SinkVolume};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// Starts a session whose callback sends every user volume to a channel.
fn session_with_callback(pipe: &pipe::Pipe) -> (LinuxAudioSession, Receiver<SinkVolume>) {
    let (tx, rx) = mpsc::channel();
    let mut options = options(pipe);
    options.on_sink_volume = Some(Box::new(move |volume| {
        let _ = tx.send(volume);
    }));
    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options)
        .expect("start the session");
    (session, rx)
}

/// Waits for a callback report that matches `wanted`, or panics.
fn expect_report(rx: &Receiver<SinkVolume>, wanted: &[f32], mute: bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if let Ok(volume) = rx.recv_timeout(Duration::from_millis(100)) {
            if volume.mute == mute
                && volume.volumes.len() == wanted.len()
                && volume
                    .volumes
                    .iter()
                    .zip(wanted)
                    .all(|(a, b)| (a - b).abs() < 1e-3)
            {
                return;
            }
        }
    }
    panic!("no callback with {wanted:?} mute {mute}");
}

/// Plays a 1 kHz sine at -12 dBFS into the default output and returns its peak
/// at the fake speakers.
fn level_through_engine() -> f32 {
    let player = client::play_sine(3, 0.25);
    std::thread::sleep(Duration::from_millis(1500));
    let samples = client::record_monitor("fake-speakers", 3);
    player.join().expect("sine player");
    settled_peak(&samples)
}

#[test]
fn a_user_volume_change_reaches_the_callback_and_not_the_level() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let (session, rx) = session_with_callback(&pipe);
    let before = level_through_engine();

    Client::connect().set_node_volume("neutrafi", &[0.3, 0.3], false);
    expect_report(&rx, &[0.3, 0.3], false);
    let after = level_through_engine();

    let change = drop_db(before, after);
    assert!(change.abs() < 0.5, "the level moved by {change} dB");
    session.stop();
}

#[test]
fn mute_on_the_sink_is_silence_through_the_engine() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let (session, rx) = session_with_callback(&pipe);

    Client::connect().set_node_volume("neutrafi", &[0.3, 0.3], true);
    expect_report(&rx, &[0.3, 0.3], true);
    let player = client::play_sine(3, 0.25);
    std::thread::sleep(Duration::from_millis(1500));
    let samples = client::record_monitor("fake-speakers", 3);
    player.join().expect("sine player");
    let peak = settled_peak(&samples);
    assert!(peak < 1e-3, "muted sink let {peak} through");
    session.stop();
}

#[test]
fn set_sink_volume_shows_on_the_sink_without_the_callback() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let (session, rx) = session_with_callback(&pipe);
    while rx.try_recv().is_ok() {}
    let sink = VolumeWatch::new("neutrafi").expect("the sink exists");

    session.set_sink_volume(SinkVolume {
        volumes: vec![0.6, 0.6],
        mute: false,
    });
    pipe::wait_for(Duration::from_secs(5), || {
        sink.current()
            .is_some_and(|(volumes, _)| volumes.iter().all(|v| (v - 0.6).abs() < 1e-3))
    })
    .expect("the sink reports 0.6");
    std::thread::sleep(Duration::from_secs(1));
    let came_back: Vec<SinkVolume> = rx.try_iter().collect();
    assert!(
        came_back.is_empty(),
        "the mirrored value came back as a change: {came_back:?}"
    );
    session.stop();
}

#[test]
fn start_mirrors_the_device_volume_and_leaves_the_device_alone() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_node_volume("fake-speakers", &[0.4, 0.4], false);
    let device = VolumeWatch::new("fake-speakers").expect("the device exists");
    let at_0_4 = |volume: Option<(Vec<f32>, bool)>| {
        volume.is_some_and(|(volumes, _)| volumes.iter().all(|v| (v - 0.4).abs() < 1e-3))
    };
    pipe::wait_for(Duration::from_secs(5), || at_0_4(device.current()))
        .expect("the device reports 0.4");

    let session = start_session(&pipe, 1.0);
    let sink = VolumeWatch::new("neutrafi").expect("the sink exists");
    pipe::wait_for(Duration::from_secs(5), || at_0_4(sink.current()))
        .expect("the sink mirrors the device at 0.4");
    std::thread::sleep(Duration::from_secs(1));
    let device = device.current().expect("device volume");
    assert!(
        device.0.iter().all(|v| (v - 0.4).abs() < 1e-3),
        "the device moved to {device:?}"
    );
    session.stop();
}

#[test]
fn a_saved_neutrafi_volume_does_not_reset_the_sink_or_the_device() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let state = pipe.dir().join("state/wireplumber");
    std::fs::create_dir_all(&state).expect("state folder");
    std::fs::write(
        state.join("restore-stream"),
        "[restore-stream]\n\
Audio/Sink:media.name:neutrafi:channelMap=FL;FR;\n\
Audio/Sink:media.name:neutrafi:channelVolumes=0.30000001192093;0.30000001192093;\n\
Audio/Sink:media.name:neutrafi:mute=false\n\
Audio/Sink:media.name:neutrafi:volume=1.0\n",
    )
    .expect("saved state");
    let client = Client::connect();
    client.set_node_volume("fake-speakers", &[0.8, 0.8], false);
    let device = VolumeWatch::new("fake-speakers").expect("device");
    pipe::wait_for(Duration::from_secs(5), || {
        device
            .current()
            .is_some_and(|(volumes, _)| volumes.iter().all(|v| (v - 0.8).abs() < 1e-3))
    })
    .expect("device at 0.8");

    let (tx, rx) = mpsc::channel();
    let mut options = options(&pipe);
    options.on_sink_volume = Some(Box::new(move |volume| {
        let _ = tx.send(volume);
    }));
    let session = LinuxAudioSession::start(Box::new(common::session::Gain(1.0)), options)
        .expect("start the session");
    std::thread::sleep(Duration::from_millis(1200));
    let sink = VolumeWatch::new("neutrafi")
        .expect("sink")
        .current()
        .expect("sink volume");
    let device = device.current().expect("device volume");
    assert!(
        sink.0.iter().all(|v| (v - 0.8).abs() < 1e-3),
        "the sink showed the saved 0.3: {sink:?}"
    );
    assert!(
        device.0.iter().all(|v| (v - 0.8).abs() < 1e-3),
        "the device moved to {device:?}"
    );
    let reports: Vec<SinkVolume> = rx.try_iter().collect();
    assert!(reports.is_empty(), "the saved volume reported {reports:?}");
    session.stop();
}

#[test]
fn wireplumber_does_not_save_the_neutrafi_sink_props() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let (session, rx) = session_with_callback(&pipe);
    Client::connect().set_node_volume("neutrafi", &[0.3, 0.3], false);
    expect_report(&rx, &[0.3, 0.3], false);
    std::thread::sleep(Duration::from_millis(1400));
    let state = pipe.dir().join("state/wireplumber");
    if let Ok(entries) = std::fs::read_dir(&state) {
        for entry in entries.flatten() {
            let path = entry.path();
            if matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some("restore-stream" | "stream-properties")
            ) {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let sink_saved = text.contains("Audio/Sink:media.name:neutrafi")
                    || text.contains("Audio/Sink:node.name:neutrafi");
                assert!(
                    !sink_saved,
                    "{} saved the Neutrafi sink: {text}",
                    path.display()
                );
            }
        }
    }
    session.stop();
}
