//! Live Neutrafi correction on Linux, through PipeWire.
//!
//! Two streams in one graph cycle, as PipeWire's own module-loopback does: a
//! capture stream that is the `neutrafi` sink, and a playback stream that feeds
//! the real output. The data callbacks run the processor. See README.md.

#![cfg(target_os = "linux")]

mod conn;
mod dropouts;
mod engine;
mod format;
mod graph;
pub mod measurement;
mod restore;
mod routes;
mod rt;
mod session;
mod streams;
mod volume;

pub use dropouts::{dropout_snapshot, DropoutCounts};
pub use engine::OutputCallback;
pub use measurement::live::waits_for_output;
pub use rt::in_audio_callback;
pub use session::{available, restore_after_crash, LinuxAudioSession, SessionOptions};
pub use volume::SinkVolume;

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
    /// The device channels, counted from 0, that carry left and right of the
    /// block `process` just made. The others stay silent. Realtime, as `process`.
    fn channels(&self) -> [u16; 2] {
        [0, 1]
    }
    /// The gain of the software volume and mute, for a block that goes past
    /// `process` after a fault. Reads atomics only.
    fn volume(&self) -> f32 {
        1.0
    }
}

/// The live route: the output in use, its rate, the graph quantum, and how
/// many application streams Neutrafi carries or leaves on their device.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveInfo {
    pub sample_rate: f64,
    pub buffer_frames: u32,
    pub target: String,
    pub target_description: String,
    /// Application streams moved into Neutrafi while it runs.
    pub moved_streams: u32,
    /// Encoded streams (IEC958, Dolby, DTS) left on their device, uncorrected.
    pub passthrough_streams: u32,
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
