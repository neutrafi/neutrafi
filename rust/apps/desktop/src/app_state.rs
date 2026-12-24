use super::{capture_store, Arc, CorrectionControl, Mutex};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::correction_commands;
#[cfg(target_os = "linux")]
use nf_audio_linux::StereoProcessor;
#[cfg(target_os = "macos")]
use nf_audio_macos::StereoProcessor;

/// The platform's live session: the output takeover and its audio callbacks.
#[cfg(target_os = "macos")]
pub(crate) type LiveSession = nf_audio_macos::MacAudioSession;
/// The platform's live session: the PipeWire takeover of the default output.
#[cfg(target_os = "linux")]
pub(crate) type LiveSession = nf_audio_linux::LinuxAudioSession;
/// The platform's live session: settings, lock and state file for the Windows effect.
#[cfg(target_os = "windows")]
pub(crate) type LiveSession = crate::windows_audio::WindowsLiveSession;

pub(crate) struct AppState {
    /// Owns the correction, the EQ and the main switch. Shared with the remote backend and the plugin IPC endpoint so phone,
    /// DAW and desktop UI commands drive the same live stage.
    pub(crate) correction: Arc<Mutex<CorrectionControl>>,
    /// Live survey IRs kept on the desktop side; only handles cross IPC.
    pub(crate) captures: Arc<capture_store::CaptureStore>,
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    pub(super) live: Mutex<Option<LiveSession>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            correction: Arc::new(Mutex::new(CorrectionControl::default())),
            captures: Arc::new(capture_store::CaptureStore::new()),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
            live: Mutex::new(None),
        }
    }
}

impl AppState {
    /// What `output` plays, as plain params for an engine that runs one chain
    /// per output: its own correction, target and EQ, and the main switch. Any
    /// device uid or group id will do; one that was never used is flat. Reading
    /// a poisoned lock is safe here: nothing is written.
    // Only Windows runs a chain for each output.
    #[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
    pub fn live_params_of(&self, output: &str) -> nf_live::LiveParams {
        self.correction
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .live_params_of(output)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) struct LiveEqProcessor(nf_live::LiveChain);

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl LiveEqProcessor {
    /// The EQ comes from the runtime, which the control side built from its
    /// current EQ at the session rate.
    pub(super) fn new(runtime: correction_commands::CorrectionRuntime) -> Self {
        Self(nf_live::LiveChain::new(runtime))
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl StereoProcessor for LiveEqProcessor {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.0.prepare(sample_rate, max_frames);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.0.process(input, output, frames);
    }

    fn channels(&self) -> [u16; 2] {
        self.0.channels()
    }

    #[cfg(target_os = "macos")]
    fn volume(&self) -> f32 {
        self.0.volume()
    }
}
