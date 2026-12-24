//! The room-measurement backend. One PipeWire thread runs a playback stream on
//! the plan's output and a capture stream on its input, both at the plan rate
//! and in one node group. The capture callback triggers the playback stream
//! and records the selected input channels into the [`CaptureSink`], so each
//! sweep block plays in the same graph cycle as the block that records it.
//! Neither callback allocates, locks, logs or panics.

use super::devices;
use super::playback::{render_process, Counters, Timeline};
use super::stream::{check_channels, connect, flags, listen, props, stream, triggered_flags};
use super::worker::{Status, Worker};
use crate::rt::{CallbackGuard, MAX_FRAMES};
use nf_measure::{CancelToken, CapturePlan, CaptureSink, MeasureError, MeasurementBackend};
use pipewire::core::CoreRc;
use pipewire::spa::utils::Direction;
use pipewire::stream::{Stream, StreamListener, StreamRc};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Bytes in one F32 sample.
const SAMPLE_BYTES: usize = 4;
/// Extra time, past the sweep's length, that a measurement may take.
const FINISH_MARGIN: Duration = Duration::from_secs(5);
/// Interval of the level and progress reports to the control side.
const MONITOR_EVERY: Duration = Duration::from_millis(25);
/// Poll interval of the wait loop.
const POLL: Duration = Duration::from_millis(5);

/// The PipeWire measurement backend. One instance runs one capture at a time.
pub(super) struct PipeWireCapture {
    worker: Option<Worker>,
    sink: Option<Arc<CaptureSink>>,
    total: usize,
    duration: Duration,
}

impl PipeWireCapture {
    pub(super) fn new() -> Self {
        Self {
            worker: None,
            sink: None,
            total: 0,
            duration: Duration::ZERO,
        }
    }
}

/// What the PipeWire thread needs to start one capture.
struct Job {
    input_uid: String,
    /// Full node name of the sink, which `target.object` needs.
    output: String,
    input_channels: u32,
    output_channels: u32,
    mic: usize,
    loopback: Option<usize>,
    mask: Vec<u8>,
    rate: u32,
    total: usize,
    record_limit: usize,
    timeline: Vec<f32>,
    sink: Arc<CaptureSink>,
}

/// The objects one measurement keeps alive on the PipeWire thread. The
/// listeners go before the streams they belong to.
struct Keep {
    _capture_listener: StreamListener<CaptureState>,
    _playback_listener: StreamListener<Timeline>,
    capture: StreamRc,
    playback: StreamRc,
}

impl Drop for Keep {
    fn drop(&mut self) {
        let _ = self.capture.disconnect();
        let _ = self.playback.disconnect();
    }
}

/// User data of the capture callback.
struct CaptureState {
    sink: Arc<CaptureSink>,
    /// The sweep stream, triggered once per captured block.
    playback: StreamRc,
    record_limit: usize,
    stride: usize,
    mic: usize,
    loopback: Option<usize>,
    /// One block of interleaved sink frames, preallocated.
    scratch: Box<[f32]>,
}

impl MeasurementBackend for PipeWireCapture {
    fn start(&mut self, plan: &CapturePlan, sink: Arc<CaptureSink>) -> Result<(), MeasureError> {
        self.stop();
        let input = devices::input_node(&plan.input_uid)?;
        let output = devices::output_node(&plan.output_uid)?;
        check_channels(input.channels)?;
        check_channels(output.channels)?;
        check_channel(plan.input_channel, input.channels, "input")?;
        if let Some(loopback) = plan.loopback_channel {
            check_channel(loopback, input.channels, "loopback")?;
        }
        plan.output_route.validate(output.channels)?;
        let mut mask = vec![0_u8; output.channels as usize];
        for &channel in plan.output_route.channels() {
            if let Some(slot) = mask.get_mut(usize::from(channel)) {
                *slot = 1;
            }
        }
        let job = Job {
            input_uid: plan.input_uid.clone(),
            output: output.name,
            input_channels: input.channels,
            output_channels: output.channels,
            mic: plan.input_channel as usize,
            loopback: plan.loopback_channel.map(|channel| channel as usize),
            mask,
            rate: plan.sample_rate,
            total: plan.total_frames,
            record_limit: plan.record_limit(),
            timeline: plan.playback.clone(),
            sink: sink.clone(),
        };
        let worker = Worker::start(2, move |core, status| build(core, status, job))?;
        self.worker = Some(worker);
        self.sink = Some(sink);
        self.total = plan.total_frames;
        self.duration =
            Duration::from_secs_f64(plan.total_frames as f64 / f64::from(plan.sample_rate));
        Ok(())
    }

    fn wait(
        &mut self,
        cancel: &CancelToken,
        monitor: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError> {
        let (Some(status), Some(sink)) =
            (self.worker.as_ref().map(Worker::status), self.sink.clone())
        else {
            return Err(MeasureError::Backend(
                "measurement backend was not started".to_string(),
            ));
        };
        let deadline = Instant::now() + self.duration + FINISH_MARGIN;
        let mut last_monitor = Instant::now() - Duration::from_secs(1);
        loop {
            if cancel.is_cancelled() {
                self.stop();
                return Err(MeasureError::Cancelled);
            }
            if last_monitor.elapsed() >= MONITOR_EVERY {
                monitor(&sink);
                last_monitor = Instant::now();
            }
            if sink.frames() >= self.total {
                self.stop();
                return Ok(());
            }
            if sink.overflowed() {
                self.stop();
                return Err(MeasureError::RingOverflow);
            }
            if let Some(message) = status.failure() {
                self.stop();
                return Err(MeasureError::Backend(message));
            }
            if Instant::now() > deadline {
                self.stop();
                return Err(MeasureError::Backend(
                    "the measurement did not finish in time".to_string(),
                ));
            }
            std::thread::sleep(POLL);
        }
    }

    fn stop(&mut self) {
        // Dropping the worker disconnects both streams and joins its thread.
        self.worker = None;
        self.sink = None;
    }
}

fn check_channel(channel: u32, channels: u32, what: &str) -> Result<(), MeasureError> {
    if channel >= channels {
        return Err(MeasureError::InvalidConfig(format!(
            "{what} channel {channel} is out of range for a device with {channels} channels"
        )));
    }
    Ok(())
}

/// Creates and connects both streams on the PipeWire thread.
fn build(core: &CoreRc, status: &Arc<Status>, job: Job) -> Result<Keep, MeasureError> {
    let playback_name = "neutrafi-measure-output";
    let playback = stream(
        core,
        playback_name,
        props(
            playback_name,
            "Neutrafi room measurement output",
            &job.output,
        ),
    )?;
    let timeline = Timeline::new(
        job.timeline,
        job.total,
        job.mask,
        job.output_channels as usize,
        Counters::default(),
    );
    let playback_listener = listen(
        &playback,
        job.output_channels,
        timeline,
        status.clone(),
        render_process,
    )?;

    let capture_name = "neutrafi-measure-input";
    let capture = stream(
        core,
        capture_name,
        props(
            capture_name,
            "Neutrafi room measurement input",
            &job.input_uid,
        ),
    )?;
    let record = job.sink.channels();
    let capture_state = CaptureState {
        sink: job.sink,
        playback: playback.clone(),
        record_limit: job.record_limit,
        stride: job.input_channels as usize,
        mic: job.mic,
        loopback: job.loopback,
        scratch: vec![0.0; MAX_FRAMES * record].into_boxed_slice(),
    };
    let capture_listener = listen(
        &capture,
        job.input_channels,
        capture_state,
        status.clone(),
        capture_process,
    )?;
    connect(
        &playback,
        Direction::Output,
        triggered_flags(),
        job.output_channels,
        job.rate,
    )?;
    connect(
        &capture,
        Direction::Input,
        flags(),
        job.input_channels,
        job.rate,
    )?;

    Ok(Keep {
        _capture_listener: capture_listener,
        _playback_listener: playback_listener,
        capture,
        playback,
    })
}

/// Capture callback: triggers the sweep for this cycle, then copies the
/// selected channels of the device frame into the sink, up to the record
/// limit. A block whose trigger fails is dropped, so the recording starts
/// exactly when the sweep does. Realtime path.
fn capture_process(stream: &Stream, state: &mut CaptureState) {
    let _guard = CallbackGuard::enter();
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    if state.playback.trigger_process().is_err() {
        return;
    }
    let Some(data) = buffer.datas_mut().first_mut() else {
        return;
    };
    let (offset, size) = {
        let chunk = data.chunk();
        (chunk.offset() as usize, chunk.size() as usize)
    };
    let end = offset.saturating_add(size);
    let Some(bytes) = data.data().and_then(|bytes| bytes.get(offset..end)) else {
        return;
    };
    let frame_bytes = state.stride * SAMPLE_BYTES;
    let frames = bytes.len() / frame_bytes;
    let room = state.record_limit.saturating_sub(state.sink.frames());
    let take = frames.min(room);
    let record = state.sink.channels();
    let mut done = 0;
    while done < take {
        let block = (take - done).min(MAX_FRAMES);
        let scratch = &mut state.scratch[..block * record];
        for (index, frame) in scratch.chunks_exact_mut(record).enumerate() {
            let at = (done + index) * frame_bytes;
            if let Some(first) = frame.first_mut() {
                *first = sample(bytes, at + state.mic * SAMPLE_BYTES);
            }
            if let (Some(second), Some(loopback)) = (frame.get_mut(1), state.loopback) {
                *second = sample(bytes, at + loopback * SAMPLE_BYTES);
            }
        }
        state.sink.push_interleaved(scratch);
        done += block;
    }
}

/// One little-endian F32 sample at byte `at`, or silence past the buffer.
fn sample(bytes: &[u8], at: usize) -> f32 {
    match bytes.get(at..at + SAMPLE_BYTES) {
        Some(&[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
        _ => 0.0,
    }
}
