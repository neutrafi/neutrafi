//! Live Neutrafi correction on Linux, through PipeWire.
//!
//! Two streams in one graph cycle, as PipeWire's own module-loopback does: a
//! capture stream that is the `neutrafi` sink, and a playback stream that feeds
//! the real output. The data callbacks run the processor. See README.md.

#![cfg(target_os = "linux")]

mod conn;
mod engine;
mod graph;
mod restore;
mod rt;
mod session;
mod streams;

pub use rt::in_audio_callback;
pub use session::{available, restore_after_crash, LinuxAudioSession, SessionOptions};

/// The sink Neutrafi publishes as the default output.
pub const SINK_NODE_NAME: &str = "neutrafi";
/// The stream that feeds the real output.
pub const OUTPUT_NODE_NAME: &str = "neutrafi-output";

/// Realtime stereo processor. `process` runs on PipeWire's data thread: it must
/// not allocate, lock, log, print or panic.
pub trait StereoProcessor: Send {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        let _ = (sample_rate, max_frames);
    }
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize);
}

/// The live route: the output in use, its rate and the graph quantum.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveInfo {
    pub sample_rate: f64,
    pub buffer_frames: u32,
    pub target: String,
    pub target_description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LinuxAudioError {
    #[error("PipeWire is unavailable: {0}")]
    Unavailable(String),
    #[error("a live session is already running")]
    AlreadyRunning,
    #[error("no output device to take over")]
    NoOutput,
    #[error("PipeWire: {0}")]
    PipeWire(String),
}
