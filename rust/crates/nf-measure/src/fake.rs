//! Deterministic hardware-free backend used by the unit tests.

use super::{CancelToken, CapturePlan, CaptureSink, LiveTapHook, MeasureError, MeasurementBackend};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// What the fake backend should do during `wait`.
#[derive(Clone, Copy, Debug)]
pub enum FakeBehavior {
    /// Synthesize the planned playback delayed by `delay` samples and scaled by
    /// `gain`, with an optional loopback copy.
    Success { delay: usize, gain: f32 },
    /// Fail during device setup.
    FailStart,
    /// Push `frames` samples and then fail.
    FailAfter { frames: usize },
    /// Stream silence until cancelled.
    CancelForever,
}

/// Test backend.
pub struct FakeBackend {
    behavior: FakeBehavior,
    /// What `input_is_processed` answers.
    pub processed_input: bool,
    /// Frames the input records as digital silence before it delivers `room_noise`.
    pub silent_frames: usize,
    /// Level of the noise the input adds to every later frame; its sign alternates.
    pub room_noise: f32,
    /// Level of the noise a loopback input without a cable records, in place of the playback.
    pub loopback_noise: Option<f32>,
    plan: Option<CapturePlan>,
    sink: Option<Arc<CaptureSink>>,
}

impl FakeBackend {
    pub fn new(behavior: FakeBehavior) -> Self {
        Self {
            behavior,
            processed_input: false,
            silent_frames: 0,
            room_noise: 0.0,
            loopback_noise: None,
            plan: None,
            sink: None,
        }
    }

    fn push_planned(&self, sink: &CaptureSink, plan: &CapturePlan, count: usize, gain: f32) {
        let channels = plan.record_channels;
        let mut interleaved = Vec::with_capacity(count * channels);
        for frame in 0..count {
            let sample = plan.playback.get(frame).copied().unwrap_or(0.0) * gain;
            interleaved.push(sample);
            if channels == 2 {
                interleaved.push(sample);
            }
        }
        for chunk in interleaved.chunks(4096 * channels) {
            sink.push_interleaved(chunk);
        }
    }
}

impl MeasurementBackend for FakeBackend {
    fn start(&mut self, plan: &CapturePlan, sink: Arc<CaptureSink>) -> Result<(), MeasureError> {
        if matches!(self.behavior, FakeBehavior::FailStart) {
            return Err(MeasureError::Backend(
                "fake device setup failure".to_string(),
            ));
        }
        self.plan = Some(plan.clone());
        self.sink = Some(sink);
        Ok(())
    }

    fn wait(
        &mut self,
        cancel: &CancelToken,
        monitor: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError> {
        let sink = self
            .sink
            .clone()
            .ok_or_else(|| MeasureError::Backend("fake backend not started".to_string()))?;
        let plan = self
            .plan
            .clone()
            .ok_or_else(|| MeasureError::Backend("fake plan missing".to_string()))?;
        match self.behavior {
            FakeBehavior::Success { delay, gain } => {
                let mut interleaved = Vec::with_capacity(plan.total_frames * plan.record_channels);
                let mut random = 1_u32;
                for frame in 0..plan.total_frames {
                    let sample = if frame >= delay {
                        plan.playback.get(frame - delay).copied().unwrap_or(0.0) * gain
                    } else {
                        0.0
                    };
                    let noise = match frame {
                        silent if silent < self.silent_frames => 0.0,
                        even if even % 2 == 0 => self.room_noise,
                        _ => -self.room_noise,
                    };
                    interleaved.push(sample + noise);
                    if plan.record_channels == 2 {
                        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        let even = random as f32 / u32::MAX as f32 * 2.0 - 1.0;
                        interleaved.push(self.loopback_noise.map_or(sample, |level| level * even));
                    }
                }
                for (chunk, samples) in interleaved.chunks(4096 * plan.record_channels).enumerate()
                {
                    sink.push_interleaved(samples);
                    if chunk % 4 == 0 {
                        monitor(&sink);
                    }
                }
                monitor(&sink);
                Ok(())
            }
            FakeBehavior::FailAfter { frames } => {
                self.push_planned(&sink, &plan, frames.min(plan.total_frames), 1.0);
                monitor(&sink);
                Err(MeasureError::Backend("fake capture failure".to_string()))
            }
            FakeBehavior::CancelForever => {
                while !cancel.is_cancelled() {
                    monitor(&sink);
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(MeasureError::Cancelled)
            }
            FakeBehavior::FailStart => Err(MeasureError::Backend(
                "fake device setup failure".to_string(),
            )),
        }
    }

    fn stop(&mut self) {
        self.sink = None;
    }

    fn input_is_processed(&self) -> bool {
        self.processed_input
    }
}

/// Counts suspend/restore calls so tests can prove the restoration contract.
#[derive(Debug, Default)]
pub struct FakeHook {
    pub suspended: AtomicUsize,
    pub restored: AtomicUsize,
    pub fail_suspend: AtomicBool,
}

impl FakeHook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn suspend_count(&self) -> usize {
        self.suspended.load(Ordering::SeqCst)
    }

    pub fn restore_count(&self) -> usize {
        self.restored.load(Ordering::SeqCst)
    }
}

impl LiveTapHook for FakeHook {
    fn suspend(&self) -> Result<(), MeasureError> {
        self.suspended.fetch_add(1, Ordering::SeqCst);
        if self.fail_suspend.load(Ordering::SeqCst) {
            return Err(MeasureError::Backend("fake suspend failure".to_string()));
        }
        Ok(())
    }

    fn restore(&self) {
        self.restored.fetch_add(1, Ordering::SeqCst);
    }
}
