//! The WASAPI output backend for the sweep and noise playback of the phone
//! survey. Click trains loop on two channels and are not supported on Windows.

use super::render::{self, RenderJob};
use super::route::run_deadline;
use super::threads::{spawn, AudioThread, Shared};
use nf_measure::{CancelToken, MeasureError, PlaybackBackend, PlaybackPlan};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(5);

/// Plays one timeline and reports when the device started it.
pub(super) struct WasapiPlaybackBackend {
    shared: Arc<Shared>,
    thread: Option<AudioThread>,
}

impl WasapiPlaybackBackend {
    pub(super) fn new() -> Self {
        Self {
            shared: Arc::new(Shared::default()),
            thread: None,
        }
    }
}

impl PlaybackBackend for WasapiPlaybackBackend {
    fn play(
        &mut self,
        plan: &PlaybackPlan,
        cancel: &CancelToken,
    ) -> Result<Option<u64>, MeasureError> {
        self.stop();
        if plan.looping || plan.second_playback.is_some() {
            return Err(MeasureError::Unsupported(
                "click trains are implemented for macOS 14.2+ only".to_string(),
            ));
        }
        plan.check_lengths()?;
        self.shared = Arc::new(Shared::default());
        let job = RenderJob {
            uid: plan.output_uid.clone(),
            sample_rate: plan.sample_rate,
            route: plan.output_route.clone(),
            timeline: plan.playback.clone(),
            drain: true,
        };
        let shared = Arc::clone(&self.shared);
        let thread = spawn("nf-playback", move |ready| render::run(job, shared, ready))?;
        let ready = thread.ready();
        self.thread = Some(thread);
        if let Err(error) = ready {
            self.stop();
            return Err(error);
        }
        self.shared.release();
        let deadline = Instant::now() + run_deadline(plan.total_frames, plan.sample_rate);
        loop {
            if cancel.is_cancelled() {
                self.stop();
                return Err(MeasureError::Cancelled);
            }
            if let Some(error) = self.shared.failure() {
                self.stop();
                return Err(error);
            }
            if self.shared.drained() {
                break;
            }
            if Instant::now() > deadline {
                self.stop();
                return Err(MeasureError::Backend(
                    "sweep playback did not finish in time".to_string(),
                ));
            }
            thread::sleep(POLL);
        }
        let start = self.shared.first_callback_ns();
        self.stop();
        Ok(start)
    }

    fn stop(&mut self) {
        self.shared.stop();
        if let Some(mut thread) = self.thread.take() {
            thread.join();
        }
    }
}

impl Drop for WasapiPlaybackBackend {
    fn drop(&mut self) {
        self.stop();
    }
}
