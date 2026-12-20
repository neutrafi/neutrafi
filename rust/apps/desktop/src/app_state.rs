use super::{capture_store, Arc, CorrectionControl, GlobalEq, Mutex};
#[cfg(target_os = "macos")]
use crate::correction_commands;
#[cfg(target_os = "macos")]
use nf_audio_macos::{MacAudioSession, StereoProcessor};

pub(crate) struct AppState {
    pub(super) settings: Mutex<GlobalEq>,
    /// Shared with the remote backend and the plugin IPC endpoint so phone,
    /// DAW and desktop UI Correction commands drive the same live stage.
    pub(crate) correction: Arc<Mutex<CorrectionControl>>,
    /// Live survey IRs kept on the desktop side; only handles cross IPC.
    pub(crate) captures: Arc<capture_store::CaptureStore>,
    #[cfg(target_os = "macos")]
    pub(super) live: Mutex<Option<MacAudioSession>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            settings: Mutex::new(GlobalEq::default()),
            correction: Arc::new(Mutex::new(CorrectionControl::default())),
            captures: Arc::new(capture_store::CaptureStore::new()),
            #[cfg(target_os = "macos")]
            live: Mutex::new(None),
        }
    }
}

impl AppState {
    /// The live chain as plain params, for the engine that rebuilds it. Reading
    /// a poisoned lock is safe here: nothing is written.
    // No production caller until the Windows engine task; tests call it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn live_params(&self) -> nf_live::LiveParams {
        self.correction
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .live_params()
    }
}

#[cfg(target_os = "macos")]
pub(crate) struct LiveEqProcessor(nf_live::LiveChain);

#[cfg(target_os = "macos")]
impl LiveEqProcessor {
    /// The EQ comes from the runtime, which the control side built from its
    /// current EQ at the session rate.
    pub(super) fn new(runtime: correction_commands::CorrectionRuntime) -> Self {
        Self(nf_live::LiveChain::new(runtime))
    }
}

#[cfg(target_os = "macos")]
impl StereoProcessor for LiveEqProcessor {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.0.prepare(sample_rate, max_frames);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.0.process(input, output, frames);
    }
}
