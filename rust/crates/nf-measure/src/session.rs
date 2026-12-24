//! Measurement session: control handles, backend and hook overrides, and the
//! session that owns one capture worker.

use super::CapturePlan;
use super::CaptureSink;
use super::MeasureConfig;
use super::MeasureError;
use super::MeasureStage;
use super::MeasurementResult;
use super::OutputRoute;
use super::ProgressEvent;
use super::SessionEvent;
use super::{run_worker, WorkerJob, WorkerLinks};
use crate::platform::installed;
use nf_room::sweep::Sweep;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// Stops and restores the live playback tap around a measurement.
///
/// `suspend` is called once synchronously before the capture starts. `restore`
/// is called exactly once on every exit path, including cancel, device error and
/// a dropped session. Implementations run on the measurement worker thread.
pub trait LiveTapHook: Send + Sync {
    fn suspend(&self) -> Result<(), MeasureError>;
    fn restore(&self);
}

/// Pluggable low-level capture backend. The real implementation drives Core
/// Audio; tests inject a fake backend.
pub trait MeasurementBackend: Send {
    /// Create the aggregate device and start streaming.
    fn start(&mut self, plan: &CapturePlan, sink: Arc<CaptureSink>) -> Result<(), MeasureError>;
    /// Block until `plan.total_frames` are captured or cancellation is
    /// requested. `monitor` is called periodically from this control thread.
    fn wait(
        &mut self,
        cancel: &CancelToken,
        monitor: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError>;
    /// Stop streaming and release the device. Must be idempotent.
    fn stop(&mut self);
    /// Whether the system may change the input's sound before it is recorded, by removing
    /// noise for instance. Known once `start` has succeeded.
    fn input_is_processed(&self) -> bool {
        false
    }
}

/// Cancellation token shared by the command, session and worker.
#[derive(Clone, Debug)]
pub struct CancelToken {
    pub(super) control: Arc<SessionControl>,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    /// A fresh, uncancelled token that a caller can share with a playback.
    pub fn new() -> Self {
        Self {
            control: SessionControl::new(),
        }
    }

    pub fn cancel(&self) {
        self.control.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.control.is_cancelled()
    }
}

/// Shared session state visible to the UI.
#[derive(Debug)]
pub struct SessionControl {
    cancelled: AtomicBool,
    pub(super) finished: AtomicBool,
}

impl SessionControl {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            cancelled: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }
}

/// Hook and backend overrides for [`MeasurementSession::start`].
#[derive(Default)]
pub struct SessionOptions {
    pub(super) route: Option<OutputRoute>,
    pub(super) hook: Option<Arc<dyn LiveTapHook>>,
    pub(super) backend: Option<Box<dyn MeasurementBackend>>,
    cancel: Option<CancelToken>,
}

impl std::fmt::Debug for SessionOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SessionOptions")
            .field("has_hook", &self.hook.is_some())
            .field("has_backend", &self.backend.is_some())
            .finish()
    }
}

impl SessionOptions {
    pub fn with_output_route(mut self, route: OutputRoute) -> Self {
        self.route = Some(route);
        self
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_hook(mut self, hook: Arc<dyn LiveTapHook>) -> Self {
        self.hook = Some(hook);
        self
    }

    pub fn with_backend(mut self, backend: Box<dyn MeasurementBackend>) -> Self {
        self.backend = Some(backend);
        self
    }

    /// A token that can stop the measurement before the session exists.
    pub fn with_cancel(mut self, cancel: CancelToken) -> Self {
        self.cancel = Some(cancel);
        self
    }
}

pub(super) struct HookGuard {
    hook: Option<Arc<dyn LiveTapHook>>,
}

impl HookGuard {
    pub(super) fn suspend(hook: Option<Arc<dyn LiveTapHook>>) -> Result<Self, MeasureError> {
        if let Some(active) = &hook {
            active.suspend()?;
        }
        Ok(Self { hook })
    }

    pub(super) fn restore(&mut self) {
        if let Some(hook) = self.hook.take() {
            hook.restore();
        }
    }
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// The installed platform's capture backend, or one that reports Unsupported.
pub(crate) fn default_backend() -> Box<dyn MeasurementBackend> {
    match installed() {
        Some(platform) => (platform.measurement_backend)(),
        None => Box::new(UnsupportedBackend),
    }
}

pub(super) struct UnsupportedBackend;

impl MeasurementBackend for UnsupportedBackend {
    fn start(&mut self, _: &CapturePlan, _: Arc<CaptureSink>) -> Result<(), MeasureError> {
        Err(MeasureError::Unsupported(
            "Room measurement is not available on this system.".to_string(),
        ))
    }

    fn wait(
        &mut self,
        _: &CancelToken,
        _: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError> {
        Err(MeasureError::Unsupported(
            "Room measurement is not available on this system.".to_string(),
        ))
    }

    fn stop(&mut self) {}
}

/// Running measurement session.
pub struct MeasurementSession {
    control: Arc<SessionControl>,
    events: Receiver<SessionEvent>,
    worker: Option<JoinHandle<()>>,
}

impl MeasurementSession {
    /// Start a measurement with the default Core Audio backend and no live-tap
    /// hook.
    pub fn start(config: MeasureConfig) -> Result<Self, MeasureError> {
        Self::start_with(config, SessionOptions::new())
    }

    /// Validate the config, suspend live playback, build the sweep timeline and
    /// start the capture worker. Device errors arrive as
    /// [`SessionEvent::Error`].
    pub fn start_with(
        config: MeasureConfig,
        mut options: SessionOptions,
    ) -> Result<Self, MeasureError> {
        config.validate()?;
        let sweep = Sweep::new(config.sweep_spec)?;
        let mut plan = CapturePlan::build(&config, &sweep)?;
        if let Some(route) = options.route.take() {
            route.validate(1024)?;
            plan.output_route = route;
        }
        let hook = options.hook.take();
        let backend = options.backend.take().unwrap_or_else(default_backend);
        let (sink, consumer) = CaptureSink::new(
            plan.record_channels,
            plan.total_frames.saturating_add(16_384),
        );
        let control = options.cancel.take().unwrap_or_default().control;
        if control.is_cancelled() {
            return Err(MeasureError::Cancelled);
        }
        let guard = HookGuard::suspend(hook)?;
        let (sender, events) = mpsc::channel();
        let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
            MeasureStage::Preparing,
            0.0,
            0,
            plan.total_frames,
        )));
        let worker_control = Arc::clone(&control);
        let worker = std::thread::Builder::new()
            .name("nf-measurement".to_string())
            .spawn(move || {
                run_worker(
                    WorkerJob {
                        backend,
                        guard,
                        plan,
                        sweep,
                    },
                    WorkerLinks {
                        sink,
                        consumer,
                        control: worker_control,
                        sender,
                    },
                );
            })
            .map_err(|error| {
                MeasureError::Backend(format!("cannot start measurement worker: {error}"))
            })?;
        Ok(Self {
            control,
            events,
            worker: Some(worker),
        })
    }

    pub fn control(&self) -> Arc<SessionControl> {
        Arc::clone(&self.control)
    }

    pub fn cancel_token(&self) -> CancelToken {
        CancelToken {
            control: Arc::clone(&self.control),
        }
    }

    pub fn cancel(&self) {
        self.control.cancel();
    }

    pub fn is_finished(&self) -> bool {
        self.control.is_finished()
    }

    pub fn recv(&self) -> Result<SessionEvent, RecvTimeoutError> {
        self.events
            .recv()
            .map_err(|_| RecvTimeoutError::Disconnected)
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<SessionEvent, RecvTimeoutError> {
        self.events.recv_timeout(timeout)
    }

    /// Drain events until the terminal one and return the result.
    pub fn wait(mut self) -> Result<MeasurementResult, MeasureError> {
        let outcome = loop {
            match self.events.recv() {
                Ok(SessionEvent::Done(result)) => break Ok(result),
                Ok(SessionEvent::Error(error)) => break Err(error),
                Ok(_) => {}
                Err(_) => {
                    break Err(MeasureError::Backend(
                        "measurement worker exited without a result".to_string(),
                    ))
                }
            }
        };
        self.join_thread();
        outcome
    }

    /// Join the worker without inspecting events.
    pub fn join(mut self) -> Result<(), MeasureError> {
        self.join_thread();
        Ok(())
    }

    pub(super) fn join_thread(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for MeasurementSession {
    fn drop(&mut self) {
        self.control.cancel();
        self.join_thread();
    }
}
