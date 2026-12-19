//! Latest-value-wins write coalescer for fast control streams.
//!
//! A range slider can produce a CoreAudio property write for every input
//! event. Those writes are expensive, racy with the property listener that
//! feeds `device://changed`, and pointless: only the value the user releases
//! on matters. [`Coalescer`] keeps one worker per sink, writes the first
//! request immediately (so a single click is never delayed), then writes at
//! most once per `interval` with whatever value arrived last. The last value
//! submitted is always written, even when it lands inside the throttle window.
//!
//! This is a control-path helper, not audio-thread code: it may allocate and
//! lock. The worker never runs on the realtime IOProc.

use crate::types::DeviceError;
use std::collections::BTreeMap;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The destination for coalesced values. `key` is a device UID or any other
/// stable identifier; `value` is the latest requested level.
pub trait CoalesceSink: Send + Sync + 'static {
    fn write(&self, key: &str, value: f32) -> Result<(), DeviceError>;
}

impl<T> CoalesceSink for Arc<T>
where
    T: CoalesceSink + ?Sized,
{
    fn write(&self, key: &str, value: f32) -> Result<(), DeviceError> {
        (**self).write(key, value)
    }
}

enum Request {
    Value { key: String, value: f32 },
    Flush(Sender<()>),
}

/// A running latest-value-wins writer. Cheap to share behind an `Arc`.
pub struct Coalescer<S: CoalesceSink> {
    sender: Option<Sender<Request>>,
    worker: Option<JoinHandle<()>>,
    interval: Duration,
    sink: Arc<S>,
}

impl<S: CoalesceSink> Coalescer<S> {
    /// Start the worker. `interval` is the minimum time between write bursts;
    /// 30 ms is the product default.
    ///
    /// # Panics
    ///
    /// Panics if the operating system cannot start the worker thread.
    pub fn new(sink: S, interval: Duration) -> Self {
        let sink = Arc::new(sink);
        let (sender, receiver) = mpsc::channel::<Request>();
        let worker_sink = Arc::clone(&sink);
        let worker = thread::Builder::new()
            .name("nf-coalesce".to_string())
            .spawn(move || worker_loop(worker_sink.as_ref(), receiver, interval))
            .expect("spawn coalescer worker");
        Self {
            sender: Some(sender),
            worker: Some(worker),
            interval,
            sink,
        }
    }

    /// Submit the newest value for `key`. Never blocks for more than the
    /// channel send; repeated calls within one interval collapse to one write.
    pub fn submit(&self, key: impl Into<String>, value: f32) {
        if let Some(sender) = self.sender.as_ref() {
            // A dead worker means the process is shutting down; losing a
            // control write is preferable to panicking a command thread.
            let _ = sender.send(Request::Value {
                key: key.into(),
                value,
            });
        }
    }

    /// Ask the worker to write everything pending and acknowledge. Tests use
    /// this to make timing deterministic; the app calls it when a drag ends.
    pub fn flush(&self) {
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        let (done, wait) = mpsc::channel();
        if sender.send(Request::Flush(done)).is_ok() {
            let _ = wait.recv_timeout(self.interval.saturating_mul(20));
        }
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn sink(&self) -> &S {
        self.sink.as_ref()
    }
}

impl<S: CoalesceSink> Drop for Coalescer<S> {
    fn drop(&mut self) {
        if let Some(sender) = self.sender.take() {
            let (done, wait) = mpsc::channel();
            if sender.send(Request::Flush(done)).is_ok() {
                let _ = wait.recv_timeout(Duration::from_secs(2));
            }
            drop(sender);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn write_pending<S: CoalesceSink + ?Sized>(sink: &S, pending: &mut BTreeMap<String, f32>) {
    for (key, value) in std::mem::take(pending) {
        if let Err(error) = sink.write(&key, value) {
            // The command layer pre-validates writability, so a failure here
            // is a device that disappeared between the click and the worker.
            // Do not retry: the next event or a device refresh will follow.
            tracing::warn!("coalesced volume write for `{key}` failed: {error}");
        }
    }
}

fn worker_loop<S: CoalesceSink + ?Sized>(
    sink: &S,
    receiver: mpsc::Receiver<Request>,
    interval: Duration,
) {
    let mut pending: BTreeMap<String, f32> = BTreeMap::new();

    loop {
        // Block until there is work, so an idle session costs no polling.
        match receiver.recv() {
            Ok(Request::Value { key, value }) => {
                pending.insert(key, value);
            }
            Ok(Request::Flush(done)) => {
                write_pending(sink, &mut pending);
                let _ = done.send(());
                continue;
            }
            Err(_) => break,
        }

        // Write the first value at once: a single click should not wait for
        // the throttle window.
        write_pending(sink, &mut pending);

        // Collect everything that arrives inside the window, then write only
        // the latest value per key.
        let deadline = Instant::now() + interval;
        loop {
            match deadline.checked_duration_since(Instant::now()) {
                Some(remaining) if !remaining.is_zero() => match receiver.recv_timeout(remaining) {
                    Ok(Request::Value { key, value }) => {
                        pending.insert(key, value);
                    }
                    Ok(Request::Flush(done)) => {
                        write_pending(sink, &mut pending);
                        let _ = done.send(());
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => {
                        write_pending(sink, &mut pending);
                        return;
                    }
                },
                _ => break,
            }
        }
        write_pending(sink, &mut pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    struct RecordingSink {
        writes: Arc<Mutex<Vec<(String, f32)>>>,
        failures: Arc<AtomicUsize>,
    }

    impl RecordingSink {
        fn snapshot(&self) -> Vec<(String, f32)> {
            self.writes.lock().expect("writes").clone()
        }

        fn last(&self) -> Option<(String, f32)> {
            self.snapshot().last().cloned()
        }

        fn wait_for_last(&self, key: &str, value: f32) -> bool {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if self.last() == Some((key.to_string(), value)) {
                    return true;
                }
                thread::sleep(Duration::from_millis(2));
            }
            self.last() == Some((key.to_string(), value))
        }
    }

    impl CoalesceSink for RecordingSink {
        fn write(&self, key: &str, value: f32) -> Result<(), DeviceError> {
            if key == "fail" {
                self.failures.fetch_add(1, Ordering::SeqCst);
                return Err(DeviceError::NotFound(key.to_string()));
            }
            self.writes
                .lock()
                .expect("writes")
                .push((key.to_string(), value));
            Ok(())
        }
    }

    #[test]
    fn a_single_value_is_written_immediately() {
        let sink = RecordingSink::default();
        let coalescer = Coalescer::new(sink.clone(), Duration::from_millis(30));
        coalescer.submit("dev-a", 0.42);
        coalescer.flush();
        assert_eq!(sink.last(), Some(("dev-a".to_string(), 0.42)));
    }

    #[test]
    fn rapid_writes_are_bounded_and_the_last_value_wins() {
        let sink = RecordingSink::default();
        let coalescer = Coalescer::new(sink.clone(), Duration::from_millis(40));
        for step in 0..=200 {
            coalescer.submit("dev-a", step as f32 / 200.0);
        }
        coalescer.flush();
        let writes = sink.snapshot();
        assert!(
            writes.len() <= 12,
            "200 rapid writes should coalesce, got {}",
            writes.len()
        );
        assert_eq!(writes.last(), Some(&("dev-a".to_string(), 1.0)));
        // The throttle must not leave an intermediate value as the final write.
        assert_eq!(coalescer.sink().last(), Some(("dev-a".to_string(), 1.0)));
    }

    #[test]
    fn pending_values_for_distinct_devices_all_reach_the_sink() {
        let sink = RecordingSink::default();
        let coalescer = Coalescer::new(sink.clone(), Duration::from_millis(30));
        coalescer.submit("dev-a", 0.1);
        coalescer.submit("dev-b", 0.2);
        coalescer.submit("dev-a", 0.9);
        coalescer.flush();
        let writes = sink.snapshot();
        assert!(writes
            .iter()
            .any(|(key, value)| key == "dev-b" && (*value - 0.2).abs() < f32::EPSILON));
        let last_a = writes
            .iter()
            .rev()
            .find(|(key, _)| key == "dev-a")
            .map(|(_, value)| *value);
        assert_eq!(last_a, Some(0.9));
    }

    #[test]
    fn a_value_arriving_inside_the_throttle_window_is_not_lost() {
        let sink = RecordingSink::default();
        let coalescer = Coalescer::new(sink.clone(), Duration::from_millis(60));
        coalescer.submit("dev-a", 0.1);
        thread::sleep(Duration::from_millis(10));
        coalescer.submit("dev-a", 0.75);
        assert!(sink.wait_for_last("dev-a", 0.75));
        assert_eq!(sink.last(), Some(("dev-a".to_string(), 0.75)));
    }

    #[test]
    fn failures_do_not_stop_later_writes() {
        let sink = RecordingSink::default();
        let coalescer = Coalescer::new(sink.clone(), Duration::from_millis(20));
        coalescer.submit("fail", 0.5);
        coalescer.submit("dev-a", 0.3);
        coalescer.flush();
        assert_eq!(sink.failures.load(Ordering::SeqCst), 1);
        assert_eq!(sink.last(), Some(("dev-a".to_string(), 0.3)));
    }

    #[test]
    fn fake_backend_receives_only_the_last_level() {
        use crate::fake::{sample_output, FakeBackend};
        use crate::service::DeviceBackend;

        let backend = FakeBackend::with_devices(vec![sample_output("dev-a", "Main")]);
        let coalescer = Coalescer::new(backend.clone(), Duration::from_millis(20));
        for step in 0..100 {
            coalescer.submit("dev-a", step as f32 / 100.0);
        }
        coalescer.flush();
        let level = backend
            .get_volume("dev-a")
            .expect("volume")
            .expect("present")
            .level;
        assert!((level - 0.99).abs() < f32::EPSILON);
    }

    #[test]
    fn dropping_the_coalescer_flushes_the_final_value() {
        let sink = RecordingSink::default();
        {
            let coalescer = Coalescer::new(sink.clone(), Duration::from_millis(50));
            coalescer.submit("dev-a", 0.2);
            coalescer.submit("dev-a", 0.8);
        }
        assert_eq!(sink.last(), Some(("dev-a".to_string(), 0.8)));
    }
}

#[cfg(test)]
#[path = "coalesce/tests/more.rs"]
mod more;
