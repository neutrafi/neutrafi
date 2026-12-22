//! The continuous microphone stream for live locating, with the Linux backend
//! on a private PipeWire and a virtual microphone.
#![allow(clippy::panic)] // the tests report failures with panics
#![cfg(target_os = "linux")]

mod common;

use common::loopback;
use common::pipe::{self, wait_for};
use nf_audio_linux::measurement::PLATFORM;
use nf_measure::{install_platform, start_live_input, LiveInputConfig};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const SAMPLE_RATE: u32 = 48_000;

#[test]
fn the_stream_records_until_it_is_stopped_or_the_microphone_goes() {
    let Some(_pipe) = pipe::start() else { return };
    loopback::wait_for_sinks();
    let Some(mut mic) = loopback::start("fake-mic", "fake-speakers") else {
        return;
    };
    mic.await_node("fake-mic");
    install_platform(&PLATFORM);
    let (lost, reports) = std::sync::mpsc::channel();
    let received = Arc::new(AtomicU64::new(0));
    let count = Arc::clone(&received);
    let input = start_live_input(
        &LiveInputConfig {
            output_uid: "fake-speakers".to_string(),
            input_uid: "fake-mic".to_string(),
            input_channel: 0,
            sample_rate: SAMPLE_RATE,
        },
        None,
        Box::new(move |first, samples| {
            count.store(first + samples.len() as u64, Ordering::SeqCst);
        }),
        Box::new(move |error| lost.send(error.to_string()).unwrap()),
    )
    .expect("the stream starts");
    // One second of sound; a person holds the microphone still for longer.
    let wanted = u64::from(SAMPLE_RATE);
    let enough = wait_for(Duration::from_secs(5), || {
        received.load(Ordering::SeqCst) >= wanted
    });
    assert!(
        enough.is_some(),
        "the stream stopped after {} samples",
        received.load(Ordering::SeqCst)
    );
    assert!(reports.try_recv().is_err(), "a running stream was lost");
    mic.kill();
    let report = reports
        .recv_timeout(Duration::from_secs(8))
        .expect("the unplugged microphone is reported");
    assert!(report.contains("stopped sending sound"), "{report}");
    assert!(input.stop().is_err());
}
