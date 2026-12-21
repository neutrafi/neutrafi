//! The worker thread: runs the supervisor every [`TICK`] until it is stopped,
//! then reports unlock. It never touches an audio buffer.

use crate::liveness::LockProbe;
use crate::log::EventLog;
use crate::supervisor::{ParamSink, SettingsSource, Supervisor, TICK};
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

/// A running worker. Dropping it stops the thread, reports unlock and waits.
pub struct Worker {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn start<S, P, K, L>(mut supervisor: Supervisor<S, P, K, L>) -> io::Result<Self>
    where
        S: SettingsSource + 'static,
        P: LockProbe + 'static,
        K: ParamSink + 'static,
        L: EventLog + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("neutrafi-effect-worker".to_string())
            .spawn(move || {
                while !flag.load(Ordering::Acquire) {
                    // A panic must not unwind into audiodg; the chain keeps its last settings.
                    let outcome =
                        panic::catch_unwind(AssertUnwindSafe(|| supervisor.tick(Instant::now())));
                    if outcome.is_err() {
                        supervisor.note_fault();
                    }
                    // `stop` unparks, so unlocking a stream never waits out a tick.
                    thread::park_timeout(TICK);
                }
                supervisor.unlock();
            })?;
        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }

    /// Stops the thread, waits for its current tick and reports unlock.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}
