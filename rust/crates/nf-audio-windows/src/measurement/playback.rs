//! The WASAPI output backend for the sweep and noise playback of the phone
//! survey, and for the looping click train used by live locating.

use super::align::to_nanoseconds;
use super::render::{self, RenderJob};
use super::route::run_deadline;
use super::threads::{spawn, AudioThread, Shared};
use nf_measure::{CancelToken, MeasureError, PlaybackBackend, PlaybackPlan};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(5);

/// Plays one timeline and reports when it started at the device.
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
    /// A single playback returns when the device has played the timeline. A looping
    /// one plays until `cancel`, and a cancel then returns `Ok`, as on macOS.
    fn play(
        &mut self,
        plan: &PlaybackPlan,
        cancel: &CancelToken,
    ) -> Result<Option<u64>, MeasureError> {
        self.stop();
        plan.check_lengths()?;
        self.shared = Arc::new(Shared::default());
        let job = RenderJob {
            uid: plan.output_uid.clone(),
            sample_rate: plan.sample_rate,
            route: plan.output_route.clone(),
            timeline: plan.playback.clone(),
            second: plan.second_playback.clone(),
            second_channel: plan.second_channel,
            looping: plan.looping,
            drain: !plan.looping,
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
        let deadline = (!plan.looping)
            .then(|| Instant::now() + run_deadline(plan.total_frames, plan.sample_rate));
        loop {
            if cancel.is_cancelled() {
                self.stop();
                return if plan.looping {
                    Ok(self.start_ns())
                } else {
                    Err(MeasureError::Cancelled)
                };
            }
            if let Some(error) = self.shared.failure() {
                self.stop();
                return Err(error);
            }
            if self.shared.drained() {
                break;
            }
            if deadline.is_some_and(|deadline| Instant::now() > deadline) {
                self.stop();
                return Err(MeasureError::Backend(
                    "sweep playback did not finish in time".to_string(),
                ));
            }
            thread::sleep(POLL);
        }
        let start = self.start_ns();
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

impl WasapiPlaybackBackend {
    /// When frame 0 reached the device, in nanoseconds of the QPC clock.
    fn start_ns(&self) -> Option<u64> {
        self.shared.render_start().map(to_nanoseconds)
    }
}

impl Drop for WasapiPlaybackBackend {
    fn drop(&mut self) {
        self.stop();
    }
}
