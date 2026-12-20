//! The PipeWire thread of one measurement or one playback. The thread owns a
//! main loop, its core and the streams, which PipeWire does not let it share.
//! The control side talks to it through a stop channel and a [`Status`] that
//! the stream callbacks update.

use super::backend;
use nf_measure::MeasureError;
use pipewire::channel::{channel, Sender};
use pipewire::context::ContextRc;
use pipewire::core::CoreRc;
use pipewire::main_loop::MainLoopRc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long the streams may take to come up before the start fails.
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// Poll interval of the start wait.
const POLL: Duration = Duration::from_millis(5);

/// What the stream callbacks report to the control side.
#[derive(Default)]
pub(super) struct Status {
    up: AtomicUsize,
    failed: AtomicBool,
    failure: Mutex<String>,
}

impl Status {
    /// One stream came up.
    pub(super) fn set_up(&self) {
        self.up.fetch_add(1, Ordering::AcqRel);
    }

    /// A stream failed. The first message is kept.
    pub(super) fn fail(&self, message: String) {
        let mut slot = self
            .failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.is_empty() {
            *slot = message;
        }
        self.failed.store(true, Ordering::Release);
    }

    /// The failure message, once a stream has failed.
    pub(super) fn failure(&self) -> Option<String> {
        if !self.failed.load(Ordering::Acquire) {
            return None;
        }
        let slot = self
            .failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Some(slot.clone())
    }

    fn up_count(&self) -> usize {
        self.up.load(Ordering::Acquire)
    }
}

/// A running PipeWire thread. Dropping it, or calling [`Worker::stop`],
/// disconnects the streams and joins the thread.
pub(super) struct Worker {
    status: Arc<Status>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Starts the thread, builds its streams there with `build`, and waits
    /// until `streams` of them are up. A failure before that returns an error
    /// and leaves nothing running.
    pub(super) fn start<K: 'static>(
        streams: usize,
        build: impl FnOnce(&CoreRc, &Arc<Status>) -> Result<K, MeasureError> + Send + 'static,
    ) -> Result<Self, MeasureError> {
        let status = Arc::new(Status::default());
        let (stop, stop_rx) = channel::<()>();
        let thread_status = status.clone();
        let thread = std::thread::Builder::new()
            .name("neutrafi-measure".into())
            .spawn(move || run(thread_status, stop_rx, build))
            .map_err(|err| {
                MeasureError::Backend(format!("cannot start the PipeWire thread: {err}"))
            })?;
        let mut worker = Self {
            status,
            stop: Some(stop),
            thread: Some(thread),
        };
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            if let Some(message) = worker.status.failure() {
                worker.stop();
                return Err(MeasureError::Backend(message));
            }
            if worker.status.up_count() >= streams {
                return Ok(worker);
            }
            if Instant::now() >= deadline {
                worker.stop();
                return Err(MeasureError::Backend(
                    "PipeWire did not start the streams in 5 s".into(),
                ));
            }
            std::thread::sleep(POLL);
        }
    }

    /// The status the stream callbacks update.
    pub(super) fn status(&self) -> Arc<Status> {
        self.status.clone()
    }

    /// Stops the streams and joins the thread. Calling it again does nothing.
    pub(super) fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            // The thread may already have exited after a failure; then the
            // message is dropped, which is fine.
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Body of the PipeWire thread: connect, build, run until the stop message,
/// then drop the streams before the core.
fn run<K>(
    status: Arc<Status>,
    stop: pipewire::channel::Receiver<()>,
    build: impl FnOnce(&CoreRc, &Arc<Status>) -> Result<K, MeasureError>,
) {
    let pipe = match Pipe::open() {
        Ok(pipe) => pipe,
        Err(err) => {
            status.fail(detail(&err));
            return;
        }
    };
    let keep = match build(&pipe.core, &status) {
        Ok(keep) => keep,
        Err(err) => {
            status.fail(detail(&err));
            return;
        }
    };
    let quit = pipe.ml.clone();
    let attached = stop.attach(pipe.ml.loop_(), move |()| quit.quit());
    pipe.ml.run();
    drop(attached);
    drop(keep);
    drop(pipe);
}

/// The message of an error without its variant's prefix, so the caller does
/// not wrap it twice.
fn detail(err: &MeasureError) -> String {
    match err {
        MeasureError::Backend(message) => message.clone(),
        other => other.to_string(),
    }
}

/// A connection to the server on this thread.
struct Pipe {
    core: CoreRc,
    _context: ContextRc,
    ml: MainLoopRc,
}

impl Pipe {
    fn open() -> Result<Self, MeasureError> {
        crate::conn::init();
        let ml = MainLoopRc::new(None).map_err(backend)?;
        let context = ContextRc::new(&ml, None).map_err(backend)?;
        let core = context.connect_rc(None).map_err(backend)?;
        Ok(Self {
            core,
            _context: context,
            ml,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_failure_message_is_kept_and_counts_are_separate() {
        let status = Status::default();
        assert!(status.failure().is_none());
        status.set_up();
        status.fail("first".to_owned());
        status.fail("second".to_owned());
        assert_eq!(status.failure().as_deref(), Some("first"));
        assert_eq!(status.up_count(), 1);
    }

    #[test]
    fn a_backend_error_is_passed_on_without_its_prefix() {
        let err = MeasureError::Backend("input device not found: x".to_owned());
        assert_eq!(detail(&err), "input device not found: x");
        assert_eq!(
            detail(&MeasureError::Cancelled),
            MeasureError::Cancelled.to_string()
        );
    }
}
