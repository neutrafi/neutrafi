//! The capture thread: reads the selected input channels from a shared-mode
//! capture stream into the sink until the plan's frames are recorded.

use super::com::{com_error, Com};
use super::endpoints::{endpoint, enumerator};
use super::route::input_selection;
use super::stream::{open, Mmcss, Stream};
use super::threads::{Ready, Shared};
use nf_measure::{CaptureSink, MeasureError};
use std::sync::Arc;
use windows::Win32::Foundation::WAIT_FAILED;
use windows::Win32::Media::Audio::{eCapture, IAudioCaptureClient, AUDCLNT_BUFFERFLAGS_SILENT};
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

/// Thread body: setup, the go signal, then the capture loop.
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
    let _ = ready.send(Ok(()));
    if !shared.wait_for_release() {
        return;
    }
    let Setup {
        stream,
        capture,
        selected,
    } = setup;
    // SAFETY: the client is initialised and idle; Start takes no pointers.
    if let Err(code) = unsafe { stream.client.Start() } {
        shared.fail(code.code().0 as u32, true);
        return;
    }
    let mut scratch = vec![0.0_f32; stream.buffer_frames as usize * selected.len()];
    if let Err(code) = record(&job, &stream, &capture, &selected, &mut scratch, &shared) {
        shared.fail(code, true);
    }
    // SAFETY: the client was started above on this thread; Stop takes no pointers and its result
    // does not change what was recorded.
    let _ = unsafe { stream.client.Stop() };
}

/// Everything the loop holds, built on the capture thread before the go signal.
struct Setup {
    stream: Stream,
    capture: IAudioCaptureClient,
    selected: Vec<usize>,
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
    Ok(Setup {
        stream,
        capture,
        selected,
    })
}

/// Reads buffers until `total_frames` are recorded or the stop flag is set. Each
/// buffer is copied into `scratch` (no allocation) and pushed to the sink.
/// Returns the HRESULT of a failed call.
fn record(
    job: &CaptureJob,
    stream: &Stream,
    capture: &IAudioCaptureClient,
    selected: &[usize],
    scratch: &mut [f32],
    shared: &Shared,
) -> Result<(), u32> {
    let width = selected.len();
    let channels = stream.channels;
    let scratch_frames = stream.buffer_frames as usize;
    let mut recorded = 0_usize;
    while recorded < job.total_frames && !shared.stopped() {
        // SAFETY: the event belongs to `stream`, which outlives this loop.
        if unsafe { WaitForSingleObject(stream.event.raw(), WAIT_MS) } == WAIT_FAILED {
            return Err(E_FAIL);
        }
        loop {
            // SAFETY: the capture client is live on this thread; GetNextPacketSize writes one u32.
            let packet = unsafe { capture.GetNextPacketSize() }.map_err(hresult)?;
            if packet == 0 || recorded >= job.total_frames {
                break;
            }
            let mut data = std::ptr::null_mut::<u8>();
            let mut frames = 0_u32;
            let mut flags = 0_u32;
            // SAFETY: GetBuffer writes the buffer pointer, its frame count and flags through the
            // out pointers. The buffer stays valid until ReleaseBuffer below.
            unsafe {
                capture.GetBuffer(&raw mut data, &raw mut frames, &raw mut flags, None, None)
            }
            .map_err(hresult)?;
            let frame_count = frames as usize;
            if frame_count > scratch_frames {
                // SAFETY: the buffer was obtained above and is released now, unchanged.
                let _ = unsafe { capture.ReleaseBuffer(frames) };
                return Err(E_FAIL);
            }
            let take = frame_count.min(job.total_frames - recorded);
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
                    super::route::select_frames(input, channels, selected, out);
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
