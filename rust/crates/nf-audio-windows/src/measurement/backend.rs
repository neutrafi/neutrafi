//! The WASAPI room-measurement backend: one render thread plays the sweep on
//! the plan's output channels while one capture thread records the input.

use super::capture::{self, CaptureJob};
use super::privacy;
use super::render::{self, RenderJob};
use super::route::run_deadline;
use super::threads::{spawn, AudioThread, Shared};
use nf_measure::{
    CancelToken, CapturePlan, CaptureSink, MeasureError, MeasurementBackend, PermissionStatus,
};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MONITOR_EVERY: Duration = Duration::from_millis(25);
const POLL: Duration = Duration::from_millis(5);

/// Records one capture. Created by `nf-measure` for each measurement.
pub(super) struct WasapiMeasurementBackend {
    shared: Arc<Shared>,
    capture: Option<AudioThread>,
    render: Option<AudioThread>,
    sink: Option<Arc<CaptureSink>>,
    total_frames: usize,
    deadline: Duration,
}

impl WasapiMeasurementBackend {
    pub(super) fn new() -> Self {
        Self {
            shared: Arc::new(Shared::default()),
            capture: None,
            render: None,
            sink: None,
            total_frames: 0,
            deadline: Duration::ZERO,
        }
    }
}

impl MeasurementBackend for WasapiMeasurementBackend {
    fn start(&mut self, plan: &CapturePlan, sink: Arc<CaptureSink>) -> Result<(), MeasureError> {
        self.stop();
        // A denied microphone is reported before any stream opens, so the error is a
        // permission error and not a generic device failure.
        if privacy::permission_status() == PermissionStatus::Denied {
            return Err(MeasureError::PermissionDenied);
        }
        self.shared = Arc::new(Shared::default());
        let capture_job = CaptureJob {
            uid: plan.input_uid.clone(),
            sample_rate: plan.sample_rate,
            input_channel: plan.input_channel,
            loopback_channel: plan.loopback_channel,
            record_limit: plan.record_limit(),
            sink: Arc::clone(&sink),
        };
        let render_job = RenderJob {
            uid: plan.output_uid.clone(),
            sample_rate: plan.sample_rate,
            route: plan.output_route.clone(),
            timeline: plan.playback.clone(),
            second: None,
            second_channel: 0,
            looping: false,
            drain: false,
        };
        let shared = Arc::clone(&self.shared);
        self.capture = Some(spawn("nf-measure-capture", move |ready| {
            capture::run(capture_job, shared, ready)
        })?);
        let shared = Arc::clone(&self.shared);
        self.render = Some(spawn("nf-measure-render", move |ready| {
            render::run(render_job, shared, ready)
        })?);
        let capture_ready = self.capture.as_ref().map(AudioThread::ready);
        let render_ready = self.render.as_ref().map(AudioThread::ready);
        for outcome in [capture_ready, render_ready].into_iter().flatten() {
            if let Err(error) = outcome {
                self.stop();
                return Err(error);
            }
        }
        self.shared.release();
        self.sink = Some(sink);
        self.total_frames = plan.total_frames;
        self.deadline = run_deadline(plan.total_frames, plan.sample_rate);
        Ok(())
    }

    fn wait(
        &mut self,
        cancel: &CancelToken,
        monitor: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError> {
        let Some(sink) = self.sink.clone() else {
            return Err(MeasureError::Backend(
                "measurement backend was not started".to_string(),
            ));
        };
        let deadline = Instant::now() + self.deadline;
        let mut last_monitor = Instant::now() - MONITOR_EVERY;
        loop {
            if cancel.is_cancelled() {
                self.stop();
                return Err(MeasureError::Cancelled);
            }
            if last_monitor.elapsed() >= MONITOR_EVERY {
                monitor(&sink);
                last_monitor = Instant::now();
            }
            if let Some(error) = self.shared.failure() {
                self.stop();
                return Err(error);
            }
            if sink.frames() >= self.total_frames {
                self.stop();
                return Ok(());
            }
            if Instant::now() > deadline {
                self.stop();
                return Err(MeasureError::Backend(
                    "capture did not finish in time".to_string(),
                ));
            }
            thread::sleep(POLL);
        }
    }

    fn stop(&mut self) {
        self.shared.stop();
        if let Some(mut capture) = self.capture.take() {
            capture.join();
        }
        if let Some(mut render) = self.render.take() {
            render.join();
        }
        self.sink = None;
    }

    fn input_is_processed(&self) -> bool {
        self.shared.processed_input()
    }
}

impl Drop for WasapiMeasurementBackend {
    fn drop(&mut self) {
        self.stop();
    }
}
