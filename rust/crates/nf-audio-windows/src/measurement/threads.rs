//! The audio threads and the state they share with their backend. A thread owns
//! its COM objects, reports its setup result, then waits for the go signal
//! before it starts its stream. The loops touch only atomics: no locks.

use super::errors::stream_error;
use nf_measure::MeasureError;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread::JoinHandle;
use std::time::Duration;

/// Sent by a thread once its setup has succeeded or failed.
pub(super) type Ready = SyncSender<Result<(), MeasureError>>;

const GO_POLL: Duration = Duration::from_millis(1);

/// State shared by a backend and its audio threads.
#[derive(Default)]
pub(super) struct Shared {
    stop: AtomicBool,
    go: AtomicBool,
    /// HRESULT of a failed loop call; 0 while the loops run cleanly.
    failure: AtomicU32,
    failure_in_capture: AtomicBool,
    /// Set by the playback loop once the device has played the whole timeline.
    drained: AtomicBool,
    /// QPC time (100 ns units) at which the render timeline's frame 0 reached the
    /// device; 0 when unknown. Capture starts only after this is set.
    render_start: AtomicU64,
    /// Set in setup when Windows may change the microphone's sound before it is recorded.
    processed_input: AtomicBool,
}

impl Shared {
    pub(super) fn set_processed_input(&self, processed: bool) {
        self.processed_input.store(processed, Ordering::SeqCst);
    }

    pub(super) fn processed_input(&self) -> bool {
        self.processed_input.load(Ordering::SeqCst)
    }

    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub(super) fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Lets the threads start their streams.
    pub(super) fn release(&self) {
        self.go.store(true, Ordering::SeqCst);
    }

    /// Blocks in setup until released. False when stopped first, so the thread
    /// must not start its stream.
    pub(super) fn wait_for_release(&self) -> bool {
        loop {
            if self.go.load(Ordering::SeqCst) {
                return true;
            }
            if self.stopped() {
                return false;
            }
            std::thread::sleep(GO_POLL);
        }
    }

    /// Records the HRESULT of a failed loop call. Only the first failure is kept.
    pub(super) fn fail(&self, code: u32, capture: bool) {
        if self.failure.load(Ordering::SeqCst) == 0 {
            self.failure_in_capture.store(capture, Ordering::SeqCst);
            self.failure.store(code, Ordering::SeqCst);
        }
    }

    /// The recorded loop failure as a measurement error, if any.
    pub(super) fn failure(&self) -> Option<MeasureError> {
        let code = self.failure.load(Ordering::SeqCst);
        (code != 0).then(|| stream_error(code, self.failure_in_capture.load(Ordering::SeqCst)))
    }

    pub(super) fn mark_drained(&self) {
        self.drained.store(true, Ordering::SeqCst);
    }

    pub(super) fn drained(&self) -> bool {
        self.drained.load(Ordering::SeqCst)
    }

    pub(super) fn set_render_start(&self, hns: u64) {
        self.render_start.store(hns, Ordering::SeqCst);
    }

    /// The render start time, or `None` when it is not known yet.
    pub(super) fn render_start(&self) -> Option<u64> {
        match self.render_start.load(Ordering::SeqCst) {
            0 => None,
            hns => Some(hns),
        }
    }

    /// Blocks until the render start is known. `None` when stopped or failed first.
    pub(super) fn wait_for_render_start(&self) -> Option<u64> {
        loop {
            if let Some(hns) = self.render_start() {
                return Some(hns);
            }
            if self.stopped() || self.failure.load(Ordering::SeqCst) != 0 {
                return None;
            }
            std::thread::sleep(GO_POLL);
        }
    }
}

/// One audio thread: its join handle and the receiver for its setup result.
pub(super) struct AudioThread {
    handle: Option<JoinHandle<()>>,
    ready: Receiver<Result<(), MeasureError>>,
}

/// Starts a named audio thread that runs `body` with its setup channel.
pub(super) fn spawn(
    name: &'static str,
    body: impl FnOnce(Ready) + Send + 'static,
) -> Result<AudioThread, MeasureError> {
    let (ready, receiver) = sync_channel(1);
    let handle = std::thread::Builder::new()
        .name(name.to_string())
        .spawn(move || body(ready))
        .map_err(|error| MeasureError::Backend(format!("cannot start {name}: {error}")))?;
    Ok(AudioThread {
        handle: Some(handle),
        ready: receiver,
    })
}

impl AudioThread {
    /// Waits for the thread's setup result. A thread that ends without one is a backend error.
    pub(super) fn ready(&self) -> Result<(), MeasureError> {
        self.ready.recv().unwrap_or_else(|_| {
            Err(MeasureError::Backend(
                "audio thread ended during setup".to_string(),
            ))
        })
    }

    /// Waits for the thread to end. Call only after the shared stop flag is set.
    pub(super) fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
