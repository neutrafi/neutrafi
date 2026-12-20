//! The render thread: writes a mono timeline onto the chosen output channels of
//! a shared-mode render stream. Used for the room sweep, the phone survey's
//! playback and the looping click train.

use super::align::stream_origin_hns;
use super::com::{com_error, Com};
use super::endpoints::{endpoint, enumerator};
use super::route::output_mask;
use super::stream::{open, Mmcss, Stream};
use super::threads::{Ready, Shared};
use nf_measure::{render_loop, render_output, LoopRoute, LoopSignal, MeasureError, OutputRoute};
use std::sync::Arc;
use windows::Win32::Foundation::WAIT_FAILED;
use windows::Win32::Media::Audio::{eRender, IAudioClock, IAudioRenderClient};
use windows::Win32::System::Threading::WaitForSingleObject;

/// Longest wait for the next buffer before the stop flag is looked at again.
const WAIT_MS: u32 = 100;
/// Longest time to wait for the device's own latency after the last frame.
const MAX_LATENCY_TAIL_MS: u64 = 1_000;
/// `E_FAIL`: a render call returned something the loop cannot use.
const E_FAIL: u32 = 0x8000_4005;
/// No second channel: no device channel index matches it.
const NO_SECOND_CHANNEL: usize = usize::MAX;

/// What the render thread plays.
pub(super) struct RenderJob {
    pub(super) uid: String,
    pub(super) sample_rate: u32,
    pub(super) route: OutputRoute,
    /// Mono timeline; its length is the number of frames to play, or one period when looping.
    pub(super) timeline: Vec<f32>,
    /// Second timeline, as long as `timeline`, played on `second_channel`.
    pub(super) second: Option<Vec<f32>>,
    pub(super) second_channel: u16,
    /// Repeat the timeline until stopped (the click train).
    pub(super) looping: bool,
    /// Finish once the device has played the timeline (playback); a measurement
    /// keeps running until stopped, because it records meanwhile.
    pub(super) drain: bool,
}

/// The timelines a render writes: `first` on the route channels, `second` on
/// `second_channel`. Without a second timeline the channel index matches nothing.
struct Feed<'a> {
    first: &'a [f32],
    second: &'a [f32],
    second_channel: usize,
    looping: bool,
}

/// Thread body: setup, the go signal, then the render loop.
pub(super) fn run(job: RenderJob, shared: Arc<Shared>, ready: Ready) {
    let _com = Com::init();
    let _mmcss = Mmcss::enter();
    let setup = match prepare(&job) {
        Ok(setup) => setup,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    if !shared.wait_for_release() {
        return;
    }
    let Setup {
        stream,
        render,
        clock,
        frequency,
        mask,
    } = setup;
    let feed = Feed {
        first: &job.timeline,
        second: job.second.as_deref().unwrap_or(&[]),
        second_channel: job
            .second
            .as_ref()
            .map_or(NO_SECOND_CHANNEL, |_| usize::from(job.second_channel)),
        looping: job.looping,
    };
    let total = job.timeline.len();
    let mut position = 0_usize;
    // Fill the engine buffer before Start so the first callback has data.
    match write_frames(
        &render,
        &stream,
        &feed,
        position,
        stream.buffer_frames,
        &mask,
    ) {
        Ok(next) => position = next,
        Err(code) => {
            shared.fail(code, false);
            return;
        }
    }
    // SAFETY: the client is initialised and the buffer is filled; Start takes no pointers.
    if let Err(error) = unsafe { stream.client.Start() } {
        shared.fail(error.code().0 as u32, false);
        return;
    }
    let mut first_callback = true;
    while !shared.stopped() {
        // SAFETY: the event belongs to `stream`, which outlives this loop.
        if unsafe { WaitForSingleObject(stream.event.raw(), WAIT_MS) } == WAIT_FAILED {
            shared.fail(E_FAIL, false);
            break;
        }
        if first_callback {
            first_callback = false;
            match render_origin(&clock, frequency) {
                Ok(origin) => match u64::try_from(origin) {
                    Ok(hns) if hns > 0 => shared.set_render_start(hns),
                    _ => {
                        shared.fail(E_FAIL, false);
                        break;
                    }
                },
                Err(code) => {
                    shared.fail(code, false);
                    break;
                }
            }
        }
        // SAFETY: the client is live on this thread; GetCurrentPadding writes one u32.
        let padding = match unsafe { stream.client.GetCurrentPadding() } {
            Ok(padding) => padding,
            Err(error) => {
                shared.fail(error.code().0 as u32, false);
                break;
            }
        };
        if job.drain && position >= total && padding == 0 {
            // Everything queued has left the engine. Wait out the device latency too.
            shared.mark_drained();
            latency_tail(&stream);
            break;
        }
        let free = stream.buffer_frames.saturating_sub(padding);
        match write_frames(&render, &stream, &feed, position, free, &mask) {
            Ok(next) => position = next,
            Err(code) => {
                shared.fail(code, false);
                break;
            }
        }
    }
    // SAFETY: the client was started above on this thread; Stop takes no pointers.
    let _ = unsafe { stream.client.Stop() };
}

/// Everything the loop holds, built on the render thread before the go signal.
struct Setup {
    stream: Stream,
    render: IAudioRenderClient,
    clock: IAudioClock,
    /// Clock frequency in frames a second, for converting clock positions to time.
    frequency: u64,
    mask: Vec<u8>,
}

fn prepare(job: &RenderJob) -> Result<Setup, MeasureError> {
    let enumerator = enumerator()?;
    let device = endpoint(&enumerator, &job.uid, eRender, "output device not found")?;
    let stream = open(&device, job.sample_rate, false)?;
    let channels = stream.channels;
    let mask = output_mask(&job.route, channels as u32)?;
    if job.second.is_some() && usize::from(job.second_channel) >= channels {
        return Err(MeasureError::InvalidConfig(format!(
            "second channel {} is out of range for device with {channels} channels",
            job.second_channel
        )));
    }
    // SAFETY: the stream is initialised; GetService writes one owned render client.
    let render: IAudioRenderClient = unsafe { stream.client.GetService() }
        .map_err(|error| com_error("render service", &error))?;
    // The clock fixes the start time of the recording, so it is required.
    // SAFETY: GetService writes one owned clock or fails.
    let clock: IAudioClock =
        unsafe { stream.client.GetService() }.map_err(|error| com_error("render clock", &error))?;
    // SAFETY: GetFrequency takes no pointers and returns one u64.
    let frequency = unsafe { clock.GetFrequency() }
        .map_err(|error| com_error("render clock frequency", &error))?;
    if frequency == 0 {
        return Err(MeasureError::Backend(
            "the render clock reports no frequency".to_string(),
        ));
    }
    Ok(Setup {
        stream,
        render,
        clock,
        frequency,
        mask,
    })
}

/// Writes the feed's next frames into the free part of the engine buffer. A looping
/// feed fills all of it; a single feed stops at its end and writes nothing after.
fn write_frames(
    render: &IAudioRenderClient,
    stream: &Stream,
    feed: &Feed<'_>,
    position: usize,
    free: u32,
    mask: &[u8],
) -> Result<usize, u32> {
    let remaining = if feed.looping {
        usize::MAX
    } else {
        feed.first.len().saturating_sub(position)
    };
    let frames = (free as usize).min(remaining);
    if frames == 0 {
        return Ok(position);
    }
    let channels = stream.channels;
    // SAFETY: GetBuffer for `frames` frames returns a buffer of frames * channels float32 samples
    // that stays valid until ReleaseBuffer below. `frames` fits in the free space the engine
    // reported, so the slice stays inside the buffer.
    let raw = unsafe { render.GetBuffer(frames as u32) }.map_err(hresult)?;
    // SAFETY: `raw` points at `frames * channels` float32 slots that the engine reserved for this
    // call and that stay valid until ReleaseBuffer below; nothing else touches them meanwhile.
    let out = unsafe { std::slice::from_raw_parts_mut(raw.cast::<f32>(), frames * channels) };
    if feed.looping {
        let signal = LoopSignal {
            first: feed.first,
            second: feed.second,
            position,
        };
        let route = LoopRoute {
            channels,
            base: 0,
            mask,
            second_channel: feed.second_channel,
        };
        render_loop(signal, out, route);
    } else {
        render_output(feed.first, position, out, channels, 0, mask);
    }
    // SAFETY: releases the buffer GetBuffer returned, with the frame count it was asked for.
    unsafe { render.ReleaseBuffer(frames as u32, 0) }.map_err(hresult)?;
    Ok(position + frames)
}

/// Sleeps for the stream latency, capped, so the last frames have left the device.
fn latency_tail(stream: &Stream) {
    // SAFETY: the client is live; GetStreamLatency writes one i64 (100 ns units) through an out
    // pointer.
    let latency = unsafe { stream.client.GetStreamLatency() }
        .unwrap_or(0)
        .max(0) as u64;
    let milliseconds = (latency / 10_000).min(MAX_LATENCY_TAIL_MS);
    std::thread::sleep(std::time::Duration::from_millis(milliseconds));
}

/// QPC time (100 ns units) at which the timeline's frame 0 reached the device, from the
/// clock's current position: the position is frames played since the stream started.
fn render_origin(clock: &IAudioClock, frequency: u64) -> Result<i128, u32> {
    let mut position = 0_u64;
    let mut qpc = 0_u64;
    // SAFETY: both out pointers are locals that GetPosition writes once each.
    unsafe { clock.GetPosition(&raw mut position, Some(&raw mut qpc)) }.map_err(hresult)?;
    Ok(stream_origin_hns(qpc, position, frequency))
}

fn hresult(error: windows::core::Error) -> u32 {
    error.code().0 as u32
}
