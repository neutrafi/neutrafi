//! The calls that reach Core Audio.

use super::{FfiLiveProcess, ProcessFn, RenderFn};
use crate::group::layout::{DeviceFacts, FfiLayout};
use crate::LiveInfo;
use std::ffi::{c_char, c_void};

unsafe extern "C" {
    pub(crate) fn nf_live_probe(info: *mut LiveInfo, err: *mut c_char, err_len: usize) -> i32;
    pub(crate) fn nf_live_start_excluding(
        objects: *const u32,
        count: u32,
        process: Option<ProcessFn>,
        ctx: *mut c_void,
        info: *mut LiveInfo,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    pub(crate) fn nf_live_rebuild(
        objects: *const u32,
        count: u32,
        info: *mut LiveInfo,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    pub(crate) fn nf_live_stop();
    pub(crate) fn nf_live_is_running() -> bool;
    pub(crate) fn nf_live_output_changed(rate: f64) -> bool;
    pub(crate) fn nf_live_follow_buffer() -> u32;
    pub(crate) fn nf_live_list_processes(
        out: *mut FfiLiveProcess,
        capacity: u32,
        count: *mut u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    pub(crate) fn nf_live_process_listener_start(
        callback: Option<unsafe extern "C" fn(*mut c_void)>,
        ctx: *mut c_void,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    pub(crate) fn nf_live_process_listener_stop();

    pub(crate) fn nf_mute_create(
        excluded: *const u32,
        count: u32,
        tap: *mut u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    pub(crate) fn nf_mute_destroy(tap: u32) -> i32;

    pub(crate) fn nf_group_probe_device(uid: *const c_char, out: *mut DeviceFacts) -> i32;
    pub(crate) fn nf_group_create(
        uids: *const *const c_char,
        count: u32,
        excluded: *const u32,
        excluded_count: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    pub(crate) fn nf_group_read_layout(layout: *mut FfiLayout) -> i32;
    pub(crate) fn nf_group_start(
        render: Option<RenderFn>,
        ctx: *mut c_void,
        input_streams: u32,
        tap_stream: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    pub(crate) fn nf_group_follow_buffer() -> u32;
    pub(crate) fn nf_group_stop();
}
