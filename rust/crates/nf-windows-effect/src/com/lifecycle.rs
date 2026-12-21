//! Initialize, LockForProcess and UnlockForProcess: the object's life cycle.
//! None of this runs on the audio thread.

use super::object::{Apo, Kind};
use super::session;
use super::wave;
use super::{
    log_event, report_once, APOERR_ALREADY_UNLOCKED, APOERR_FORMAT_NOT_SUPPORTED,
    APOERR_NUM_CONNECTIONS_INVALID, E_FAIL, S_OK,
};
use crate::format::accepts;
use std::ptr;
use std::sync::atomic::Ordering;
use windows::core::HRESULT;
use windows::Win32::Media::Audio::Apo::APO_CONNECTION_DESCRIPTOR;

/// Records the endpoint from Initialize, for LockForProcess to read.
pub(super) fn initialized(owner: &Apo, endpoint: Option<String>) {
    let text = match &endpoint {
        Some(key) => format!(
            "{} initialised for endpoint {key}",
            owner.kind.friendly_name()
        ),
        None => format!(
            "{} initialised without an endpoint in the device collection",
            owner.kind.friendly_name()
        ),
    };
    owner.control().endpoint = endpoint;
    log_event(&text);
}

/// LockForProcess: checks the formats, prepares the buffers and, for the endpoint
/// effect, builds the chain and starts the worker.
pub(super) fn lock(
    owner: &Apo,
    num_in: u32,
    pp_in: *const *const APO_CONNECTION_DESCRIPTOR,
    num_out: u32,
    pp_out: *const *const APO_CONNECTION_DESCRIPTOR,
) -> HRESULT {
    if num_in != 1 || num_out != 1 || pp_in.is_null() || pp_out.is_null() {
        report_once(
            "lock-connections",
            "LockForProcess: connection counts are not one",
        );
        return APOERR_NUM_CONNECTIONS_INVALID;
    }
    // SAFETY: the engine passes one descriptor pointer in each array.
    let (din_ptr, dout_ptr) = unsafe { (*pp_in, *pp_out) };
    if din_ptr.is_null() || dout_ptr.is_null() {
        return APOERR_NUM_CONNECTIONS_INVALID;
    }
    // SAFETY: the descriptors are valid for the call.
    let (din, dout) = unsafe { (&*din_ptr, &*dout_ptr) };
    let (Some(in_media), Some(out_media)) = (din.pFormat.as_ref(), dout.pFormat.as_ref()) else {
        return APOERR_FORMAT_NOT_SUPPORTED;
    };
    let (Some(input), Some(output)) = (wave::read(in_media), wave::read(out_media)) else {
        return APOERR_FORMAT_NOT_SUPPORTED;
    };
    let max_frames = din.u32MaxFrameCount.min(dout.u32MaxFrameCount);
    if !accepts(Some(&output), &input) || max_frames == 0 {
        report_once("lock-format", "LockForProcess: format refused");
        return APOERR_FORMAT_NOT_SUPPORTED;
    }
    if owner.locked.load(Ordering::Acquire) {
        report_once("lock-twice", "LockForProcess: already locked");
        return E_FAIL;
    }
    let channels = usize::from(input.channels);
    let max = max_frames as usize;
    let mut control = owner.control();
    let mut render_ptr = ptr::null_mut();
    if owner.kind == Kind::Endpoint {
        match control.endpoint.clone() {
            None => log_event("locked without an endpoint: sound passes through"),
            Some(key) => match session::start(
                &key,
                input.rate,
                channels,
                max,
                std::sync::Arc::clone(&owner.faulted),
            ) {
                Ok((render, worker)) => {
                    control.worker = Some(worker);
                    render_ptr = Box::into_raw(Box::new(render));
                    log_event(&format!(
                        "locked endpoint {key}: {} Hz, {channels} channels, up to {max} frames",
                        input.rate
                    ));
                }
                Err(error) => {
                    report_once(
                        "lock-chain",
                        &format!("LockForProcess: chain not built: {error}"),
                    );
                    log_event("locked without a chain: sound passes through");
                }
            },
        }
    } else {
        log_event(&format!(
            "locked {}: {} Hz, {channels} channels, up to {max} frames",
            owner.kind.friendly_name(),
            input.rate
        ));
    }
    drop(control);
    owner.render.store(render_ptr, Ordering::Release);
    owner.channels.store(channels as u32, Ordering::Relaxed);
    owner.max_frames.store(max_frames, Ordering::Relaxed);
    owner.locked.store(true, Ordering::Release);
    S_OK
}

/// UnlockForProcess: stops the worker, then frees the chain. The audio thread is
/// told first, so it never reads a chain that is being freed.
pub(super) fn unlock(owner: &Apo) -> HRESULT {
    if !owner.locked.swap(false, Ordering::AcqRel) {
        return APOERR_ALREADY_UNLOCKED;
    }
    let mut control = owner.control();
    control.worker.take();
    let render = owner.render.swap(ptr::null_mut(), Ordering::AcqRel);
    drop(control);
    if !render.is_null() {
        // SAFETY: the pointer came from Box::into_raw in `lock`, and the swap takes it out once.
        drop(unsafe { Box::from_raw(render) });
    }
    owner.channels.store(0, Ordering::Relaxed);
    owner.max_frames.store(0, Ordering::Relaxed);
    log_event(&format!("unlocked {}", owner.kind.friendly_name()));
    S_OK
}
