//! Output-only playback (the phone survey's sweep and noise burst, and the
//! looping click train) and the timeline renderer that the capture backend
//! shares. The renderer runs on the PipeWire data thread: it reads a
//! preallocated timeline and writes through `nf-measure`'s channel renderers.
//! It never allocates or locks.

use super::devices;
use super::stream::{check_channels, connect, flags, listen, props, stream};
use super::worker::Worker;
use crate::rt::{write_f32le, CallbackGuard, MAX_FRAMES};
use nf_measure::{
    render_loop, render_output, CancelToken, LoopRoute, LoopSignal, MeasureError, PlaybackBackend,
    PlaybackPlan,
};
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

/// Periods that looping timelines have completed, in all playbacks since start.
static LOOP_PERIODS: AtomicUsize = AtomicUsize::new(0);

/// Periods that looping playback has completed since the process started. The
/// tests wait on it instead of on the clock.
pub fn loop_periods() -> usize {
    LOOP_PERIODS.load(Ordering::Acquire)
}

/// Counters a timeline publishes for the control side.
#[derive(Clone, Default)]
pub(super) struct Counters {
    /// Frames of the timeline handed to the device, capped at its length.
    pub(super) played: Arc<AtomicUsize>,
    /// `now` of the first callback, in the monotonic clock's nanoseconds; 0 until set.
    pub(super) first_ns: Arc<AtomicU64>,
}

/// The second timeline of a looping plan, and the device channel it plays on.
pub(super) struct Second {
    samples: Vec<f32>,
    channel: usize,
}

/// A timeline on fixed output channels, and the position playback has reached.
/// A looping timeline repeats its `total` frames until it is dropped.
pub(super) struct Timeline {
    samples: Vec<f32>,
    total: usize,
    position: usize,
    mask: Vec<u8>,
    channels: usize,
    looping: bool,
    second: Option<Second>,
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
            looping: false,
            second: None,
            scratch: vec![0.0; MAX_FRAMES * channels].into_boxed_slice(),
            counters,
        }
    }

    /// Makes the timeline repeat, with `second` on its own device channel.
    pub(super) fn looped(mut self, second: Option<Second>) -> Self {
        self.looping = true;
        self.second = second;
        self
    }

    /// Renders the next `out.len() / channels` frames at the position.
    fn render(&self, out: &mut [f32]) {
        if !self.looping {
            render_output(
                &self.samples,
                self.position,
                out,
                self.channels,
                0,
                &self.mask,
            );
            return;
        }
        let (second, second_channel) = match &self.second {
            Some(second) => (second.samples.as_slice(), second.channel),
            None => (&[][..], usize::MAX),
        };
        render_loop(
            LoopSignal {
                first: &self.samples,
                second,
                position: self.position,
            },
            out,
            LoopRoute {
                channels: self.channels,
                base: 0,
                mask: &self.mask,
                second_channel,
            },
        );
    }

    /// Moves past `frames` rendered frames. A loop wraps at its period.
    fn advance(&mut self, frames: usize) {
        let next = self.position.saturating_add(frames);
        if self.looping && self.total > 0 {
            LOOP_PERIODS.fetch_add(next / self.total, Ordering::AcqRel);
            self.position = next % self.total;
        } else {
            self.position = next;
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
/// end unless it loops. Realtime path.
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
    // Taken out so the timeline can be read while a block renders. An empty
    // box does not allocate.
    let mut scratch = std::mem::take(&mut timeline.scratch);
    let mut done = 0;
    while done < frames {
        let block = (frames - done).min(MAX_FRAMES);
        let out = &mut scratch[..block * channels];
        timeline.render(out);
        let Some(dst) = bytes.get_mut(done * stride..(done + block) * stride) else {
            break;
        };
        write_f32le(out, dst);
        timeline.advance(block);
        done += block;
    }
    timeline.scratch = scratch;
    timeline
        .counters
        .played
        .store(timeline.position.min(timeline.total), Ordering::Release);
    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = stride as i32;
    *chunk.size_mut() = (done * stride) as u32;
}

/// The PipeWire playback backend for sweep, noise and click-train playback.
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
        plan.check_lengths()?;
        if plan.total_frames == 0 {
            return Err(MeasureError::InvalidConfig(
                "playback has no frames".to_string(),
            ));
        }
        if plan.second_playback.is_some() && !plan.looping {
            return Err(MeasureError::InvalidConfig(
                "a second timeline needs a looping plan".to_string(),
            ));
        }
        let output = devices::output_node(&plan.output_uid)?;
        check_channels(output.channels)?;
        plan.output_route.validate(output.channels)?;
        let second = match &plan.second_playback {
            Some(samples) => {
                if u32::from(plan.second_channel) >= output.channels {
                    return Err(MeasureError::InvalidConfig(format!(
                        "second channel {} is out of range for a device with {} channels",
                        plan.second_channel, output.channels
                    )));
                }
                Some(Second {
                    samples: samples.clone(),
                    channel: usize::from(plan.second_channel),
                })
            }
            None => None,
        };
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
        let timeline = if plan.looping {
            timeline.looped(second)
        } else {
            timeline
        };
        let job = Job {
            output: output.name,
            channels: output.channels,
            rate: plan.sample_rate,
            timeline,
        };
        let mut worker = Worker::start(1, move |core, status| build(core, job, status.clone()))?;
        let status = worker.status();
        let total = plan.total_frames;
        let looping = plan.looping;
        let deadline =
            Instant::now() + Duration::from_millis(u64::from(plan.duration_ms())) + FINISH_MARGIN;
        let outcome = loop {
            if cancel.is_cancelled() {
                // A loop runs until it is cancelled, which is its normal end.
                break if looping {
                    Ok(())
                } else {
                    Err(MeasureError::Cancelled)
                };
            }
            if !looping && counters.played.load(Ordering::Acquire) >= total {
                break Ok(());
            }
            if let Some(message) = status.failure() {
                break Err(MeasureError::Backend(message));
            }
            if !looping && Instant::now() > deadline {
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
    /// Full node name of the sink, which `target.object` needs.
    output: String,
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
        props(name, "Neutrafi sweep playback", &job.output),
    )?;
    let listener = listen(
        &playback,
        job.channels,
        job.timeline,
        status,
        render_process,
    )?;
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

#[cfg(test)]
mod tests;
