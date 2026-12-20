//! The render thread: writes a mono timeline onto the chosen output channels of
//! a shared-mode render stream. Used for the room sweep and for the phone
//! survey's playback.

use super::com::{com_error, Com};
use super::endpoints::{endpoint, enumerator};
use super::route::output_mask;
use super::stream::{open, Mmcss, Stream};
use super::threads::{Ready, Shared};
use nf_measure::{render_output, MeasureError, OutputRoute};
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
/// `IAudioClock` positions are in 100 ns units.
const HUNDRED_NS: u64 = 100;

/// What the render thread plays.
pub(super) struct RenderJob {
    pub(super) uid: String,
    pub(super) sample_rate: u32,
    pub(super) route: OutputRoute,
    /// Mono timeline; its length is the number of frames to play.
    pub(super) timeline: Vec<f32>,
    /// Finish once the device has played the timeline (playback), or keep
    /// writing silence until stopped (a measurement that records meanwhile).
    pub(super) drain: bool,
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
        mask,
    } = setup;
    let total = job.timeline.len();
    let mut position = 0_usize;
    // Fill the engine buffer before Start so the first callback has data.
    match write_frames(
        &render,
        &stream,
        &job.timeline,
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
            if let Some(nanoseconds) = clock.as_ref().and_then(clock_ns) {
                shared.set_first_callback_ns(nanoseconds);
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
        match write_frames(&render, &stream, &job.timeline, position, free, &mask) {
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
    clock: Option<IAudioClock>,
    mask: Vec<u8>,
}

fn prepare(job: &RenderJob) -> Result<Setup, MeasureError> {
    let enumerator = enumerator()?;
    let device = endpoint(&enumerator, &job.uid, eRender, "output device not found")?;
    let stream = open(&device, job.sample_rate, false)?;
    let mask = output_mask(&job.route, stream.channels as u32)?;
    // SAFETY: the stream is initialised; GetService writes one owned render client.
    let render: IAudioRenderClient = unsafe { stream.client.GetService() }
        .map_err(|error| com_error("render service", &error))?;
    // The clock is optional: without it the first callback time is reported as unknown.
    // SAFETY: GetService writes one owned clock or fails; the failure is not an error here.
    let clock: Option<IAudioClock> = unsafe { stream.client.GetService() }.ok();
    Ok(Setup {
        stream,
        render,
        clock,
        mask,
    })
}

/// Writes the timeline's next frames into the free part of the engine buffer.
fn write_frames(
    render: &IAudioRenderClient,
    stream: &Stream,
    timeline: &[f32],
    position: usize,
    free: u32,
    mask: &[u8],
) -> Result<usize, u32> {
    let remaining = timeline.len().saturating_sub(position);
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
    render_output(timeline, position, out, channels, 0, mask);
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

/// The clock's current position on the QueryPerformanceCounter timeline, in nanoseconds.
fn clock_ns(clock: &IAudioClock) -> Option<u64> {
    let mut device_position = 0_u64;
    let mut qpc = 0_u64;
    // SAFETY: both out pointers are locals that GetPosition writes once each.
    unsafe { clock.GetPosition(&raw mut device_position, Some(&raw mut qpc)) }.ok()?;
    (qpc != 0).then(|| qpc.saturating_mul(HUNDRED_NS))
}

fn hresult(error: windows::core::Error) -> u32 {
    error.code().0 as u32
}
