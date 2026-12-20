//! Output-only playback (the phone survey's sweep and noise burst) and the
//! timeline renderer that the capture backend shares. The renderer runs on
//! the PipeWire data thread: it reads a preallocated timeline and writes
//! through `nf-measure`'s channel renderer. It never allocates or locks.

use super::devices;
use super::stream::{check_channels, connect, flags, listen, props, stream};
use super::worker::Worker;
use crate::rt::{write_f32le, CallbackGuard, MAX_FRAMES};
use nf_measure::{render_output, CancelToken, MeasureError, PlaybackBackend, PlaybackPlan};
use pipewire::core::CoreRc;
use pipewire::spa::utils::Direction;
use pipewire::stream::{Stream, StreamListener, StreamRc};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Bytes in one F32 sample.
const SAMPLE_BYTES: usize = 4;
/// Extra time past the sweep's length that playback may take to report done.
const FINISH_MARGIN: Duration = Duration::from_secs(2);
/// Poll interval of the wait loop.
const POLL: Duration = Duration::from_millis(5);

/// Counters a timeline publishes for the control side.
#[derive(Clone, Default)]
pub(super) struct Counters {
    /// Frames of the timeline handed to the device, capped at its length.
    pub(super) played: Arc<AtomicUsize>,
    /// `now` of the first callback, in the monotonic clock's nanoseconds; 0 until set.
    pub(super) first_ns: Arc<AtomicU64>,
}

/// A timeline on fixed output channels, and the position playback has reached.
pub(super) struct Timeline {
    samples: Vec<f32>,
    total: usize,
    position: usize,
    mask: Vec<u8>,
    channels: usize,
    /// One block of interleaved output, preallocated.
    scratch: Box<[f32]>,
    counters: Counters,
}

impl Timeline {
    pub(super) fn new(
        samples: Vec<f32>,
        total: usize,
        mask: Vec<u8>,
        channels: usize,
        counters: Counters,
    ) -> Self {
        Self {
            samples,
            total,
            position: 0,
            mask,
            channels,
            scratch: vec![0.0; MAX_FRAMES * channels].into_boxed_slice(),
            counters,
        }
    }

    /// Records the stream clock at the first callback.
    fn note_first(&self, stream: &Stream) {
        if self.counters.first_ns.load(Ordering::Relaxed) != 0 {
            return;
        }
        if let Ok(time) = stream.time() {
            let now = time.now();
            if now > 0 {
                self.counters.first_ns.store(now as u64, Ordering::Relaxed);
            }
        }
    }
}

/// Output callback: renders the timeline into each block, silence past its
/// end. Realtime path.
pub(super) fn render_process(stream: &Stream, timeline: &mut Timeline) {
    let _guard = CallbackGuard::enter();
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    let requested = buffer.requested() as usize;
    timeline.note_first(stream);
    let channels = timeline.channels;
    let stride = channels * SAMPLE_BYTES;
    let Some(data) = buffer.datas_mut().first_mut() else {
        return;
    };
    let Some(bytes) = data.data() else {
        return;
    };
    let capacity = bytes.len() / stride;
    let frames = if requested == 0 {
        capacity
    } else {
        requested.min(capacity)
    };
    let mut done = 0;
    while done < frames {
        let block = (frames - done).min(MAX_FRAMES);
        let out = &mut timeline.scratch[..block * channels];
        render_output(
            &timeline.samples,
            timeline.position,
            out,
            channels,
            0,
            &timeline.mask,
        );
        let Some(dst) = bytes.get_mut(done * stride..(done + block) * stride) else {
            break;
        };
        write_f32le(out, dst);
        timeline.position = timeline.position.saturating_add(block);
        done += block;
    }
    timeline
        .counters
        .played
        .store(timeline.position.min(timeline.total), Ordering::Release);
    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = stride as i32;
    *chunk.size_mut() = (done * stride) as u32;
}

/// The PipeWire playback backend for sweep and noise playback.
pub(super) struct PipeWirePlayback;

impl PipeWirePlayback {
    pub(super) fn new() -> Self {
        Self
    }
}

impl PlaybackBackend for PipeWirePlayback {
    fn play(
        &mut self,
        plan: &PlaybackPlan,
        cancel: &CancelToken,
    ) -> Result<Option<u64>, MeasureError> {
        if plan.looping || plan.second_playback.is_some() {
            return Err(MeasureError::Unsupported(
                "Looping click playback is not available on this system yet.".to_string(),
            ));
        }
        plan.check_lengths()?;
        let output = devices::output_node(&plan.output_uid)?;
        check_channels(output.channels)?;
        plan.output_route.validate(output.channels)?;
        let channels = output.channels as usize;
        let mut mask = vec![0_u8; channels];
        for &channel in plan.output_route.channels() {
            if let Some(slot) = mask.get_mut(usize::from(channel)) {
                *slot = 1;
            }
        }
        let counters = Counters::default();
        let timeline = Timeline::new(
            plan.playback.clone(),
            plan.total_frames,
            mask,
            channels,
            counters.clone(),
        );
        let job = Job {
            output_uid: plan.output_uid.clone(),
            channels: output.channels,
            rate: plan.sample_rate,
            timeline,
        };
        let mut worker = Worker::start(1, move |core, status| build(core, job, status.clone()))?;
        let status = worker.status();
        let total = plan.total_frames;
        let deadline =
            Instant::now() + Duration::from_millis(u64::from(plan.duration_ms())) + FINISH_MARGIN;
        let outcome = loop {
            if cancel.is_cancelled() {
                break Err(MeasureError::Cancelled);
            }
            if counters.played.load(Ordering::Acquire) >= total {
                break Ok(());
            }
            if let Some(message) = status.failure() {
                break Err(MeasureError::Backend(message));
            }
            if Instant::now() > deadline {
                break Err(MeasureError::Backend(
                    "sweep playback did not finish in time".to_string(),
                ));
            }
            std::thread::sleep(POLL);
        };
        worker.stop();
        outcome?;
        let first = counters.first_ns.load(Ordering::Relaxed);
        Ok((first != 0).then_some(first))
    }

    fn stop(&mut self) {}
}

/// What the playback thread keeps: the stream and its listener.
struct Keep {
    _listener: StreamListener<Timeline>,
    playback: StreamRc,
}

impl Drop for Keep {
    fn drop(&mut self) {
        let _ = self.playback.disconnect();
    }
}

/// Job for the playback thread.
struct Job {
    output_uid: String,
    channels: u32,
    rate: u32,
    timeline: Timeline,
}

fn build(
    core: &CoreRc,
    job: Job,
    status: Arc<super::worker::Status>,
) -> Result<Keep, MeasureError> {
    let name = "neutrafi-measure-playback";
    let playback = stream(
        core,
        name,
        props(name, "Neutrafi sweep playback", &job.output_uid),
    )?;
    let listener = listen(&playback, job.timeline, status, render_process)?;
    connect(
        &playback,
        Direction::Output,
        flags(),
        job.channels,
        job.rate,
    )?;
    Ok(Keep {
        _listener: listener,
        playback,
    })
}
