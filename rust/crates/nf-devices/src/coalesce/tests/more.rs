//! Coalescer edges: sharing through `Arc`, the accessors, flush-on-demand and
//! latest-value-wins per key.

use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct Log {
    writes: Mutex<Vec<(String, f32)>>,
}

impl Log {
    fn last_for(&self, key: &str) -> Option<f32> {
        self.writes
            .lock()
            .expect("log")
            .iter()
            .rev()
            .find(|(written, _)| written == key)
            .map(|(_, value)| *value)
    }

    fn count(&self) -> usize {
        self.writes.lock().expect("log").len()
    }
}

impl CoalesceSink for Arc<Log> {
    fn write(&self, key: &str, value: f32) -> Result<(), DeviceError> {
        self.writes
            .lock()
            .expect("log")
            .push((key.to_string(), value));
        Ok(())
    }
}

#[test]
fn arc_wrapped_sinks_forward_writes_including_trait_objects() {
    let log = Arc::new(Log::default());
    let direct: Arc<Log> = Arc::clone(&log);
    CoalesceSink::write(&direct, "a", 0.25).unwrap();
    let erased: Arc<dyn CoalesceSink> = Arc::new(Arc::clone(&log));
    erased.write("b", 0.75).unwrap();
    assert_eq!(log.last_for("a"), Some(0.25));
    assert_eq!(log.last_for("b"), Some(0.75));
    assert_eq!(log.count(), 2);
}

#[test]
fn interval_and_sink_report_what_was_given() {
    let log = Arc::new(Log::default());
    let coalescer = Coalescer::new(Arc::clone(&log), Duration::from_millis(7));
    assert_eq!(coalescer.interval(), Duration::from_millis(7));
    coalescer.sink().write("via-accessor", 0.5).unwrap();
    assert_eq!(log.last_for("via-accessor"), Some(0.5));
}

#[test]
fn flush_writes_everything_pending_before_it_returns() {
    let log = Arc::new(Log::default());
    let coalescer = Coalescer::new(Arc::clone(&log), Duration::from_millis(30));
    coalescer.submit("left", 0.1);
    coalescer.submit("right", 0.2);
    coalescer.submit("left", 0.9);
    coalescer.flush();
    assert_eq!(log.last_for("left"), Some(0.9));
    assert_eq!(log.last_for("right"), Some(0.2));
}

#[test]
fn flush_with_nothing_pending_writes_nothing() {
    let log = Arc::new(Log::default());
    let coalescer = Coalescer::new(Arc::clone(&log), Duration::from_millis(30));
    coalescer.flush();
    coalescer.flush();
    assert_eq!(log.count(), 0);
}

#[test]
fn dropping_the_coalescer_writes_the_final_value_of_each_key() {
    let log = Arc::new(Log::default());
    {
        let coalescer = Coalescer::new(Arc::clone(&log), Duration::from_millis(30));
        for step in 0..5 {
            coalescer.submit("only", step as f32 / 10.0);
        }
    }
    assert_eq!(log.last_for("only"), Some(0.4));
}
