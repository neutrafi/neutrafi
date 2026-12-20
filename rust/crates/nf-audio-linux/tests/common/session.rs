//! What the integration tests share: a gain processor, session start, waits
//! on the graph and level measurements.

use super::client::{self, Snapshot};
use super::pipe::Pipe;
use nf_audio_linux::{LinuxAudioSession, SessionOptions, StereoProcessor};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const WAIT: Duration = Duration::from_secs(10);

/// Multiplies every sample by a fixed gain.
pub struct Gain(pub f32);

impl StereoProcessor for Gain {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        for (out, sample) in output.iter_mut().zip(input) {
            *out = sample * self.0;
        }
    }
}

pub fn restore_path(pipe: &Pipe) -> PathBuf {
    pipe.dir().join("state/neutrafi/restore.json")
}

/// Options with the restore file inside the private instance.
pub fn options(pipe: &Pipe) -> SessionOptions {
    SessionOptions {
        restore_file: restore_path(pipe),
        ..Default::default()
    }
}

pub fn start_session(pipe: &Pipe, gain: f32) -> LinuxAudioSession {
    LinuxAudioSession::start(Box::new(Gain(gain)), options(pipe)).expect("start the session")
}

/// Polls the graph until `check` holds. On timeout it panics with the last
/// graph, so a failure shows what PipeWire actually had.
pub fn await_graph(what: &str, check: impl Fn(&Snapshot) -> bool) {
    let deadline = Instant::now() + WAIT;
    loop {
        let snap = client::snapshot();
        if check(&snap) {
            return;
        }
        if Instant::now() > deadline {
            panic!("{what}: graph was {snap:#?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until the sinks the tests use are registered.
pub fn wait_for_sinks() {
    await_graph("fake sinks and the default metadata are up", |snap| {
        snap.default_metadata
            && snap.id("fake-speakers").is_some()
            && snap.id("fake-headphones").is_some()
    });
}

/// Peak level of `samples`, skipping the first half second while links settle.
pub fn settled_peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .skip(48_000)
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
}

/// The drop in dB from `reference` to `measured` (positive when quieter).
pub fn drop_db(reference: f32, measured: f32) -> f32 {
    20.0 * (reference / measured).log10()
}
