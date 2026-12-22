//! A wired mic streamed continuously for live locating.
//!
//! A short silent timeline starts the measurement engine, which then records
//! until it is stopped. A worker thread drains the capture ring every
//! [`DRAIN_INTERVAL`]. Nothing here runs on the audio thread.

use super::{
    default_backend, CancelToken, CapturePlan, CaptureSink, MeasureError, MeasurementBackend,
    OutputRoute,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often the ring is drained.
pub const DRAIN_INTERVAL: Duration = Duration::from_millis(20);
/// A stream without samples for this long is lost, as when its microphone is
/// unplugged. A Bluetooth microphone may take two seconds to begin.
const STALL: Duration = Duration::from_secs(3);
/// Ring size in seconds; a stalled reader overflows after this long.
const RING_SECONDS: usize = 4;
/// Length of the silent timeline that starts the engine.
const SILENT_FRAMES: usize = 4_800;

/// Where to record.
#[derive(Clone, Debug)]
pub struct LiveInputConfig {
    /// Output device the engine is clocked with (it plays silence there).
    pub output_uid: String,
    pub input_uid: String,
    pub input_channel: u32,
    pub sample_rate: u32,
}

/// Receives mono samples: the index of the first one since the start, and the samples.
pub type LiveInputSink = Box<dyn FnMut(u64, Vec<f32>) + Send>;

/// Called once when the stream ends by itself. It runs on the stream's own
/// thread, so it must not stop or drop the [`LiveInput`], which waits for it.
pub type LiveInputLost = Box<dyn FnOnce(&MeasureError) + Send>;

/// A running wired input stream. Dropping it stops it.
pub struct LiveInput {
    cancel: CancelToken,
    worker: Option<std::thread::JoinHandle<Result<(), MeasureError>>>,
}

impl LiveInput {
    /// Stop recording and report how the stream ended.
    pub fn stop(mut self) -> Result<(), MeasureError> {
        self.finish()
    }

    fn finish(&mut self) -> Result<(), MeasureError> {
        self.cancel.cancel();
        match self.worker.take().map(|worker| worker.join()) {
            None => Ok(()),
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(MeasureError::Backend(
                "live input thread panicked".to_string(),
            )),
        }
    }
}

impl Drop for LiveInput {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// Start streaming `config`'s input to `sink` on a worker thread. `on_lost`
/// hears of a stream that ends before it is stopped.
/// `backend` is for tests; `None` uses the platform engine.
pub fn start_live_input(
    config: &LiveInputConfig,
    backend: Option<Box<dyn MeasurementBackend>>,
    mut sink: LiveInputSink,
    on_lost: LiveInputLost,
) -> Result<LiveInput, MeasureError> {
    if config.output_uid.trim().is_empty() || config.input_uid.trim().is_empty() {
        return Err(MeasureError::InvalidConfig(
            "input and output device UIDs must not be empty".to_string(),
        ));
    }
    if !(8_000..=192_000).contains(&config.sample_rate) {
        return Err(MeasureError::InvalidConfig(format!(
            "sample rate {} is outside 8000-192000 Hz",
            config.sample_rate
        )));
    }
    if config.input_channel >= 1024 {
        return Err(MeasureError::InvalidConfig(
            "channel index is out of range".to_string(),
        ));
    }
    let sample_rate = config.sample_rate;
    let plan = CapturePlan {
        output_uid: config.output_uid.clone(),
        input_uid: config.input_uid.clone(),
        output_channel: 0,
        output_route: OutputRoute::Channel(0),
        input_channel: config.input_channel,
        loopback_channel: None,
        sample_rate,
        record_channels: 1,
        total_frames: SILENT_FRAMES,
        until_stopped: true,
        pre_roll_frames: 0,
        sweep_frames: 0,
        gap_frames: 0,
        sweep_starts: Vec::new(),
        playback: vec![0.0; SILENT_FRAMES],
    };
    let (capture, ring) = CaptureSink::new(1, RING_SECONDS * sample_rate as usize);
    let mut backend = backend.unwrap_or_else(default_backend);
    backend.start(&plan, Arc::clone(&capture))?;
    let cancel = CancelToken::new();
    let worker_cancel = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("nf-live-input".to_string())
        .spawn(move || {
            let mut next: u64 = 0;
            let mut heard = Instant::now();
            let result = loop {
                let samples = ring.drain();
                if !samples.is_empty() {
                    let count = samples.len() as u64;
                    sink(next, samples);
                    next += count;
                    heard = Instant::now();
                }
                if capture.overflowed() {
                    break Err(MeasureError::RingOverflow);
                }
                if worker_cancel.is_cancelled() {
                    break Ok(());
                }
                if heard.elapsed() > STALL {
                    break Err(MeasureError::Backend(
                        "the microphone stopped sending sound".to_string(),
                    ));
                }
                std::thread::sleep(DRAIN_INTERVAL);
            };
            backend.stop();
            if let Err(error) = &result {
                on_lost(error);
            }
            result
        })
        .map_err(|error| MeasureError::Backend(format!("cannot start the live input: {error}")))?;
    Ok(LiveInput {
        cancel,
        worker: Some(worker),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::thread;

    struct PushBackend {
        samples: Vec<f32>,
    }

    impl MeasurementBackend for PushBackend {
        fn start(&mut self, _: &CapturePlan, sink: Arc<CaptureSink>) -> Result<(), MeasureError> {
            sink.push_interleaved(&self.samples);
            Ok(())
        }

        fn wait(
            &mut self,
            _: &CancelToken,
            _: &mut dyn FnMut(&CaptureSink),
        ) -> Result<(), MeasureError> {
            Ok(())
        }

        fn stop(&mut self) {}
    }

    struct FailingBackend;

    impl MeasurementBackend for FailingBackend {
        fn start(&mut self, _: &CapturePlan, _: Arc<CaptureSink>) -> Result<(), MeasureError> {
            Err(MeasureError::Backend("x".into()))
        }

        fn wait(
            &mut self,
            _: &CancelToken,
            _: &mut dyn FnMut(&CaptureSink),
        ) -> Result<(), MeasureError> {
            Ok(())
        }

        fn stop(&mut self) {}
    }

    fn config() -> LiveInputConfig {
        LiveInputConfig {
            output_uid: "out".to_string(),
            input_uid: "in".to_string(),
            input_channel: 0,
            sample_rate: 48_000,
        }
    }

    fn no_op_sink() -> LiveInputSink {
        Box::new(|_, _| {})
    }

    fn never_lost() -> LiveInputLost {
        Box::new(|error| panic!("the stream was lost: {error}"))
    }

    #[test]
    fn the_stream_delivers_samples_in_order() {
        let samples: Vec<f32> = (0..10_000).map(|i| i as f32 / 10_000.0).collect();
        let received = Arc::new(Mutex::new(Vec::<(u64, Vec<f32>)>::new()));
        let sink: LiveInputSink = {
            let received = Arc::clone(&received);
            Box::new(move |index: u64, chunk: Vec<f32>| {
                received.lock().unwrap().push((index, chunk));
            })
        };
        let input = start_live_input(
            &config(),
            Some(Box::new(PushBackend {
                samples: samples.clone(),
            })),
            sink,
            never_lost(),
        )
        .unwrap();
        thread::sleep(Duration::from_millis(100));
        input.stop().unwrap();
        let chunks = received.lock().unwrap().clone();
        let mut joined = Vec::new();
        let mut next: u64 = 0;
        for (index, chunk) in &chunks {
            assert_eq!(*index, next);
            next += chunk.len() as u64;
            joined.extend_from_slice(chunk);
        }
        assert_eq!(joined, samples);
    }

    #[test]
    fn blank_devices_are_rejected() {
        let config = LiveInputConfig {
            input_uid: "  ".to_string(),
            ..config()
        };
        let result = start_live_input(
            &config,
            Some(Box::new(PushBackend { samples: vec![] })),
            no_op_sink(),
            never_lost(),
        );
        assert!(matches!(result, Err(MeasureError::InvalidConfig(_))));
    }

    #[test]
    fn a_start_failure_is_returned() {
        let result = start_live_input(
            &config(),
            Some(Box::new(FailingBackend)),
            no_op_sink(),
            never_lost(),
        );
        assert!(matches!(result, Err(MeasureError::Backend(_))));
    }

    #[test]
    fn a_microphone_that_goes_silent_is_reported_once() {
        let (lost, reports) = std::sync::mpsc::channel();
        let input = start_live_input(
            &config(),
            Some(Box::new(PushBackend {
                samples: vec![0.1; 480],
            })),
            no_op_sink(),
            Box::new(move |error| lost.send(error.to_string()).unwrap()),
        )
        .unwrap();
        let report = reports.recv_timeout(STALL * 2).unwrap();
        assert!(report.contains("stopped sending sound"), "{report}");
        assert!(input.stop().is_err());
        assert!(reports.recv().is_err());
    }
}
