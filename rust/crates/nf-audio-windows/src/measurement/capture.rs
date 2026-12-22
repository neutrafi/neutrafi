//! The capture thread: reads the selected input channels from a shared-mode
//! capture stream into the sink until the plan's frames are recorded.
//!
//! The stream starts only after the render has put the timeline on the device.
//! The first packet's QPC position gives when the capture began; the recording
//! is then padded with zeros or trimmed so that its sample 0 is the render's
//! frame 0.

use super::align::{start_offset_frames, start_shift, stream_origin_hns};
use super::com::{com_error, Com};
use super::endpoints::{endpoint, enumerator};
use super::route::input_selection;
use super::stream::{open, Mmcss, Stream};
use super::threads::{Ready, Shared};
use nf_measure::{CaptureSink, MeasureError};
use std::sync::Arc;
use windows::Win32::Foundation::WAIT_FAILED;
use windows::Win32::Media::Audio::{
    eCapture, IAudioCaptureClient, IAudioClock, AUDCLNT_BUFFERFLAGS_SILENT,
};
use windows::Win32::System::Threading::WaitForSingleObject;

/// Longest wait for the next buffer before the stop flag is looked at again.
const WAIT_MS: u32 = 100;
/// `E_FAIL`: a capture call returned something the loop cannot use.
const E_FAIL: u32 = 0x8000_4005;

/// What the capture thread needs from the backend.
pub(super) struct CaptureJob {
    pub(super) uid: String,
    pub(super) sample_rate: u32,
    pub(super) input_channel: u32,
    pub(super) loopback_channel: Option<u32>,
    pub(super) total_frames: usize,
    pub(super) sink: Arc<CaptureSink>,
}

/// Thread body: setup, the wait for the render start, then the capture loop.
pub(super) fn run(job: CaptureJob, shared: Arc<Shared>, ready: Ready) {
    let _com = Com::init();
    let _mmcss = Mmcss::enter();
    let setup = match prepare(&job) {
        Ok(setup) => setup,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    shared.set_processed_input(setup.stream.processed);
    let _ = ready.send(Ok(()));
    let Some(render_start) = shared.wait_for_render_start() else {
        return;
    };
    let Setup {
        stream,
        capture,
        selected,
        frequency,
    } = setup;
    // SAFETY: the client is initialised and idle; Start takes no pointers.
    if let Err(code) = unsafe { stream.client.Start() } {
        shared.fail(code.code().0 as u32, true);
        return;
    }
    let mut scratch = vec![0.0_f32; stream.buffer_frames as usize * selected.len()];
    let timing = Timing {
        render_start,
        frequency,
    };
    if let Err(code) = record(
        &job,
        &stream,
        &capture,
        &selected,
        timing,
        &mut scratch,
        &shared,
    ) {
        shared.fail(code, true);
    }
    // SAFETY: the client was started above on this thread; Stop takes no pointers and its result
    // does not change what was recorded.
    let _ = unsafe { stream.client.Stop() };
}

/// Everything the loop holds, built on the capture thread before the render start.
struct Setup {
    stream: Stream,
    capture: IAudioCaptureClient,
    selected: Vec<usize>,
    /// Capture clock frequency in frames a second.
    frequency: u64,
}

/// The clock facts the alignment needs.
#[derive(Clone, Copy)]
struct Timing {
    /// QPC time (100 ns units) of the render timeline's frame 0.
    render_start: u64,
    /// Capture clock frequency in frames a second.
    frequency: u64,
}

fn prepare(job: &CaptureJob) -> Result<Setup, MeasureError> {
    let enumerator = enumerator()?;
    let device = endpoint(&enumerator, &job.uid, eCapture, "input device not found")?;
    let stream = open(&device, job.sample_rate, true)?;
    let selected = input_selection(
        job.input_channel,
        job.loopback_channel,
        stream.channels as u32,
    )?;
    // SAFETY: the stream is initialised; GetService writes one owned capture client.
    let capture: IAudioCaptureClient = unsafe { stream.client.GetService() }
        .map_err(|error| com_error("capture service", &error))?;
    // SAFETY: GetService writes one owned clock or fails.
    let clock: IAudioClock = unsafe { stream.client.GetService() }
        .map_err(|error| com_error("capture clock", &error))?;
    // SAFETY: GetFrequency takes no pointers and returns one u64.
    let frequency = unsafe { clock.GetFrequency() }
        .map_err(|error| com_error("capture clock frequency", &error))?;
    if frequency == 0 {
        return Err(MeasureError::Backend(
            "the capture clock reports no frequency".to_string(),
        ));
    }
    Ok(Setup {
        stream,
        capture,
        selected,
        frequency,
    })
}

/// Reads buffers until `total_frames` are recorded or the stop flag is set. Each
/// buffer is copied into `scratch` (no allocation) and pushed to the sink. The
/// first packet fixes the shift: zeros go in front when capture began after the
/// render, and frames are dropped when it began before. Returns the HRESULT of a
/// failed call.
fn record(
    job: &CaptureJob,
    stream: &Stream,
    capture: &IAudioCaptureClient,
    selected: &[usize],
    timing: Timing,
    scratch: &mut [f32],
    shared: &Shared,
) -> Result<(), u32> {
    let width = selected.len();
    let channels = stream.channels;
    let scratch_frames = stream.buffer_frames as usize;
    let total = job.total_frames;
    let mut recorded = 0_usize;
    let (mut pad, mut skip, mut aligned) = (0_usize, 0_usize, false);
    while recorded < total && !shared.stopped() {
        // SAFETY: the event belongs to `stream`, which outlives this loop.
        if unsafe { WaitForSingleObject(stream.event.raw(), WAIT_MS) } == WAIT_FAILED {
            return Err(E_FAIL);
        }
        loop {
            // SAFETY: the capture client is live on this thread; GetNextPacketSize writes one u32.
            let packet = unsafe { capture.GetNextPacketSize() }.map_err(hresult)?;
            if packet == 0 || recorded >= total {
                break;
            }
            let mut data = std::ptr::null_mut::<u8>();
            let mut frames = 0_u32;
            let mut flags = 0_u32;
            let mut device_position = 0_u64;
            let mut qpc = 0_u64;
            // SAFETY: GetBuffer writes the buffer pointer, frame count, flags, device position and
            // QPC position through the out pointers. The buffer stays valid until ReleaseBuffer.
            unsafe {
                capture.GetBuffer(
                    &raw mut data,
                    &raw mut frames,
                    &raw mut flags,
                    Some(&raw mut device_position),
                    Some(&raw mut qpc),
                )
            }
            .map_err(hresult)?;
            let frame_count = frames as usize;
            if frame_count > scratch_frames {
                // SAFETY: the buffer was obtained above and is released now, unchanged.
                let _ = unsafe { capture.ReleaseBuffer(frames) };
                return Err(E_FAIL);
            }
            if !aligned {
                // The first packet's QPC position is the time its first frame was captured.
                aligned = true;
                let capture_start = stream_origin_hns(qpc, device_position, timing.frequency);
                let offset = start_offset_frames(
                    i128::from(timing.render_start),
                    capture_start,
                    job.sample_rate,
                );
                let shift = start_shift(offset);
                (pad, skip) = (shift.pad, shift.skip);
            }
            while pad > 0 && recorded < total {
                let zeros = pad.min(scratch_frames).min(total - recorded);
                scratch[..zeros * width].fill(0.0);
                job.sink.push_interleaved(&scratch[..zeros * width]);
                recorded += zeros;
                pad -= zeros;
            }
            let start = skip.min(frame_count);
            skip -= start;
            let take = (frame_count - start).min(total - recorded);
            if take > 0 {
                let out = &mut scratch[..take * width];
                if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                    out.fill(0.0);
                } else {
                    // SAFETY: the engine delivers `frames` frames of `channels` float32 samples at
                    // `data` until ReleaseBuffer; the slice covers exactly those samples.
                    let input = unsafe {
                        std::slice::from_raw_parts(data.cast::<f32>(), frame_count * channels)
                    };
                    super::route::select_frames(
                        &input[start * channels..],
                        channels,
                        selected,
                        out,
                    );
                }
                job.sink.push_interleaved(out);
                recorded += take;
            }
            // SAFETY: releases the buffer GetBuffer returned, with the frame count it returned.
            unsafe { capture.ReleaseBuffer(frames) }.map_err(hresult)?;
        }
    }
    Ok(())
}

fn hresult(error: windows::core::Error) -> u32 {
    error.code().0 as u32
}
