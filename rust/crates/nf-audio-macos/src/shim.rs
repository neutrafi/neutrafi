//! The Objective-C side of the two engines: live.m, live_listeners.m,
//! app_taps.m, mute.m and group.m. The unit tests replace every call that
//! reaches Core Audio with `double`, so no test opens a device.

use crate::app_mix::{AudioBufferList, InputStream};
use std::ffi::{c_char, c_void};

#[cfg(not(test))]
mod core_audio;
#[cfg(not(test))]
pub(crate) use core_audio::*;
#[cfg(test)]
pub(crate) mod double;
#[cfg(test)]
pub(crate) use double::*;

const LIVE_BUNDLE_MAX: usize = 256;

pub(crate) type LayoutFn = unsafe extern "C" fn(*const InputStream, u32, u32, u32, f64) -> i32;
pub(crate) type MixFn =
    unsafe extern "C" fn(*mut c_void, *const AudioBufferList, *mut f32, u32) -> u32;
pub(crate) type ProcessFn = unsafe extern "C" fn(*mut c_void, *mut f32, *mut f32, u32);
pub(crate) type RenderFn = unsafe extern "C" fn(
    *mut c_void,
    *const crate::group::AudioBufferList,
    *mut crate::group::AudioBufferList,
);

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FfiLiveProcess {
    pub(crate) object_id: u32,
    pub(crate) pid: i32,
    pub(crate) bundle_id: [c_char; LIVE_BUNDLE_MAX],
}

impl Default for FfiLiveProcess {
    fn default() -> Self {
        Self {
            object_id: 0,
            pid: 0,
            bundle_id: [0; LIVE_BUNDLE_MAX],
        }
    }
}

// These open nothing, so the tests call them too.
unsafe extern "C" {
    pub(crate) fn nf_live_set_app_taps(
        objects: *const u32,
        lengths: *const u32,
        count: u32,
        layout: Option<LayoutFn>,
        mix: Option<MixFn>,
    );
    pub(crate) fn nf_live_exclusions_supported() -> bool;
    pub(crate) fn nf_live_tap_description_probe(
        objects: *const u32,
        count: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
}
