//! Volume keys on macOS: the event tap of `macos.m` and its permission.

use super::{decode, dispatch, Mode};
use std::sync::mpsc;
use std::time::Duration;

pub const NAME: &str = "macos";
pub const SUPPORTED: bool = true;

const FLAG_SHIFT: u64 = 0x0002_0000; // kCGEventFlagMaskShift
const FLAG_OPTION: u64 = 0x0008_0000; // kCGEventFlagMaskAlternate

extern "C" {
    fn nf_ax_trusted(prompt: bool) -> bool;
    fn nf_listen_trusted(prompt: bool) -> bool;
    fn nf_media_keys_create(handler: extern "C" fn(i64, u64) -> bool, listen: bool) -> i32;
    fn nf_media_keys_run();
    fn nf_media_keys_enabled() -> bool;
    fn nf_media_keys_stop();
    fn nf_media_keys_release();
}

extern "C" fn on_event(data1: i64, flags: u64) -> bool {
    let Some(event) = decode(data1) else {
        return false;
    };
    let fine = flags & FLAG_SHIFT != 0 && flags & FLAG_OPTION != 0;
    dispatch(event, fine)
}

/// Input Monitoring. `prompt` asks macOS, which adds Neutrafi to the list. Call
/// it before the tap: a tap without the permission stores a refusal.
pub fn may_listen(prompt: bool) -> bool {
    // SAFETY: the shim takes only a bool and returns a bool.
    unsafe { nf_listen_trusted(prompt) }
}

/// `prompt` asks macOS when untrusted: a dialog up to 27.2, and from 27.3
/// only an entry under Recently Requested.
pub fn may_take_over(prompt: bool) -> bool {
    // SAFETY: the shim takes only a bool, builds its options dictionary itself, and returns a
    // bool.
    unsafe { nf_ax_trusted(prompt) }
}

/// Remove this app's own entry from the list of `service`. Needs no password.
pub fn clear(service: &str, identifier: &str) {
    let result = std::process::Command::new("/usr/bin/tccutil")
        .args(["reset", service, identifier])
        .output();
    match result {
        Ok(output) if output.status.success() => {}
        // Also the answer when there is no entry, so asking goes on.
        Ok(output) => tracing::info!("tccutil reset ended with {}", output.status),
        Err(error) => tracing::warn!("tccutil could not run: {error}"),
    }
}

pub fn active() -> bool {
    // SAFETY: the shim takes no pointers. It loads its tap handle atomically, and a stopped tap is
    // never released, so the port it queries stays valid. The answer is a snapshot.
    unsafe { nf_media_keys_enabled() }
}

pub fn start(mode: Mode) -> Option<std::thread::JoinHandle<()>> {
    let (ready, created) = mpsc::channel();
    let handle = std::thread::Builder::new()
        .name("neutrafi-volume-key-tap".into())
        .spawn(move || {
            // SAFETY: `on_event` is a plain extern "C" fn with a 'static lifetime, matching the
            // shim's handler type. The shim creates the tap on this thread's run loop, which is
            // the one run below.
            let code = unsafe { nf_media_keys_create(on_event, mode == Mode::Listen) };
            let _ = ready.send(code);
            if code == 0 {
                // SAFETY: nf_media_keys_run takes no pointers and runs the run loop of this
                // thread, where the tap was created.
                unsafe { nf_media_keys_run() };
            }
            // SAFETY: no pointers. The shim releases the run-loop reference it retained in
            // create, on the thread that created it, after the run loop has returned.
            unsafe { nf_media_keys_release() };
        })
        .ok()?;
    match created.recv_timeout(Duration::from_secs(2)) {
        Ok(0) => Some(handle),
        Ok(code) => {
            tracing::error!("volume key tap could not be created ({code})");
            let _ = handle.join();
            None
        }
        Err(_) => {
            tracing::error!("volume key tap did not start");
            None
        }
    }
}

pub fn stop() {
    // SAFETY: nf_media_keys_stop takes no pointers. It schedules the teardown on the tap's own
    // run loop, so it may be called from any thread.
    unsafe { nf_media_keys_stop() };
}
