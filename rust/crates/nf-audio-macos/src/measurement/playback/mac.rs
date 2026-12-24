use crate::check_sweep::CHECK;
use nf_measure::{CancelToken, MeasureError, PlaybackBackend, PlaybackPlan};
use std::time::{Duration, Instant};

/// How long a loop may play nothing before it counts as stopped.
#[cfg(target_os = "macos")]
const LOOP_STALL: Duration = Duration::from_secs(2);

#[cfg(target_os = "macos")]
#[repr(C)]
struct FfiPlaybackRequest {
    output_uid: *const std::ffi::c_char,
    output_channel: u32,
    route_channels: *const u16,
    route_count: u32,
    sample_rate: f64,
    playback: *const f32,
    total_frames: u32,
    second_playback: *const f32,
    second_channel: u32,
    looping: u32,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn nf_playback_start(
        request: *const FfiPlaybackRequest,
        err: *mut std::ffi::c_char,
        err_len: usize,
    ) -> i32;
    fn nf_playback_start_host_time_ns() -> u64;
    fn nf_playback_frames_played() -> u32;
    fn nf_playback_is_running() -> bool;
    fn nf_playback_stop();
}

#[cfg(target_os = "macos")]
pub(crate) struct MacPlaybackBackend {
    output_uid: std::ffi::CString,
    running: bool,
}

#[cfg(target_os = "macos")]
impl MacPlaybackBackend {
    pub(crate) fn new() -> Self {
        Self {
            output_uid: std::ffi::CString::new("").expect("empty CString"),
            running: false,
        }
    }
}

#[cfg(target_os = "macos")]
impl PlaybackBackend for MacPlaybackBackend {
    fn play(
        &mut self,
        plan: &PlaybackPlan,
        cancel: &CancelToken,
    ) -> Result<Option<u64>, MeasureError> {
        self.stop();
        self.output_uid = std::ffi::CString::new(plan.output_uid.as_str())
            .map_err(|_| MeasureError::InvalidConfig("output UID contains a NUL".to_string()))?;
        plan.check_lengths()?;
        let request = FfiPlaybackRequest {
            output_uid: self.output_uid.as_ptr(),
            output_channel: plan.output_channel,
            route_channels: plan.output_route.channels().as_ptr(),
            route_count: plan.output_route.channels().len() as u32,
            sample_rate: f64::from(plan.sample_rate),
            playback: plan.playback.as_ptr(),
            total_frames: plan.total_frames as u32,
            second_playback: plan
                .second_playback
                .as_ref()
                .map_or(std::ptr::null(), |second| second.as_ptr()),
            second_channel: u32::from(plan.second_channel),
            looping: u32::from(plan.looping),
        };
        let mut err = [0_i8; 512];
        if !plan.looping {
            // SAFETY: `plan` is borrowed for all of `play`, and every return after this call
            // reaches `stop`, which clears the check.
            unsafe { CHECK.offer(&plan.playback, plan.output_route.channels()) };
        }
        // SAFETY: `request` is a local whose pointers stay valid for the call. The shim keeps
        // `playback` and `second_playback` after it returns, so `plan` is borrowed for all of
        // `play`, and every return after this call reaches `stop`. `route_channels` is read only
        // during the call. `err` is a local array passed with its length.
        let code = unsafe { nf_playback_start(&request, err.as_mut_ptr(), err.len()) };
        if code != 0 {
            self.stop();
            // SAFETY: the shim wrote `err` with snprintf on failure, so it ends in a NUL inside its
            // 512 bytes.
            let message = unsafe {
                std::ffi::CStr::from_ptr(err.as_ptr())
                    .to_string_lossy()
                    .into_owned()
            };
            return Err(MeasureError::CoreAudio(message));
        }
        self.running = true;

        // Wait for the first output callback so the host time is the real start,
        // not the time setup returned.
        let start_deadline = Instant::now() + Duration::from_secs(2);
        let mut start_host_time_ns = 0_u64;
        while start_host_time_ns == 0 {
            if cancel.is_cancelled() {
                self.stop();
                return Err(MeasureError::Cancelled);
            }
            // SAFETY: the shim takes no pointers and reads an atomic host time, which is 0 until
            // the first output callback.
            start_host_time_ns = unsafe { nf_playback_start_host_time_ns() };
            if start_host_time_ns != 0 {
                break;
            }
            if Instant::now() > start_deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        if plan.looping {
            // A loop plays until it is cancelled; cancelling is the normal stop.
            // Core Audio only stops calling back when the device goes away.
            let mut progress = (0_u32, Instant::now());
            while !cancel.is_cancelled() {
                // SAFETY: the shim takes no pointers and reads an atomic frame counter.
                let played = unsafe { nf_playback_frames_played() };
                if played != progress.0 {
                    progress = (played, Instant::now());
                } else if progress.1.elapsed() > LOOP_STALL {
                    self.stop();
                    return Err(MeasureError::Backend(
                        "the output stopped playing; check that it is still connected".to_string(),
                    ));
                }
                // SAFETY: the shim takes no pointers and reads an atomic running flag.
                if !unsafe { nf_playback_is_running() } {
                    self.stop();
                    return Err(MeasureError::Backend(
                        "click playback stopped unexpectedly".to_string(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            self.stop();
            return Ok((start_host_time_ns != 0).then_some(start_host_time_ns));
        }

        let expected = Duration::from_millis(u64::from(plan.duration_ms()));
        let deadline = Instant::now() + expected + Duration::from_secs(2);
        let total = plan.total_frames as u32;
        loop {
            if cancel.is_cancelled() {
                self.stop();
                return Err(MeasureError::Cancelled);
            }
            // SAFETY: the shim takes no pointers and reads an atomic frame counter.
            let played = unsafe { nf_playback_frames_played() };
            if played >= total {
                break;
            }
            // SAFETY: the shim takes no pointers and reads an atomic running flag.
            if !unsafe { nf_playback_is_running() } {
                break;
            }
            if Instant::now() > deadline {
                self.stop();
                return Err(MeasureError::Backend(
                    "sweep playback did not finish in time".to_string(),
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.stop();
        Ok((start_host_time_ns != 0).then_some(start_host_time_ns))
    }

    fn stop(&mut self) {
        CHECK.clear_after(|| {
            if self.running {
                // SAFETY: nf_playback_stop takes no pointers. It returns before `play` does, so
                // the plan buffers the shim read are still alive while it runs.
                unsafe { nf_playback_stop() };
                self.running = false;
            }
        });
    }
}

#[cfg(target_os = "macos")]
impl Drop for MacPlaybackBackend {
    fn drop(&mut self) {
        self.stop();
    }
}
