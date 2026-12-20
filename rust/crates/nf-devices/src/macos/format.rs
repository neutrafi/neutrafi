//! Buffer size and bit depth through `shim_format.m`: the buffer-frame
//! properties and the output stream's physical format.

use super::{last_error, mapped_error};
use crate::types::{DeviceError, FrameRange, OutputFormat};
use std::ffi::{c_char, CString};

const DEPTH_MAX: usize = 8;

/// Mirrors `NFFormatInfo` in `shim_private.h`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfiFormat {
    channels: u32,
    has_buffer: u8,
    buffer_settable: u8,
    buffer_frames: u32,
    has_buffer_range: u8,
    buffer_min: u32,
    buffer_max: u32,
    has_bit_depth: u8,
    bit_depth_settable: u8,
    bit_depth: u32,
    depth_count: u32,
    depths: [u32; DEPTH_MAX],
}

impl FfiFormat {
    fn into_format(self) -> OutputFormat {
        let count = (self.depth_count as usize).min(DEPTH_MAX);
        let mut available_bit_depths = self.depths[..count].to_vec();
        available_bit_depths.sort_unstable();
        OutputFormat {
            channels: self.channels,
            buffer_frames: (self.has_buffer != 0).then_some(self.buffer_frames),
            buffer_frames_range: (self.has_buffer_range != 0).then_some(FrameRange {
                min: self.buffer_min,
                max: self.buffer_max,
            }),
            buffer_writable: self.buffer_settable != 0,
            bit_depth: (self.has_bit_depth != 0).then_some(self.bit_depth),
            available_bit_depths,
            bit_depth_writable: self.bit_depth_settable != 0,
            read_only_reason: None,
        }
    }
}

unsafe extern "C" {
    fn nf_devices_format(
        uid: *const c_char,
        out: *mut FfiFormat,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_set_buffer_frames(
        uid: *const c_char,
        frames: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_set_bit_depth(
        uid: *const c_char,
        bits: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
}

fn uid_value(uid: &str) -> Result<CString, DeviceError> {
    CString::new(uid).map_err(|_| DeviceError::Invalid("device UID contains a NUL".to_string()))
}

pub(super) fn read(uid: &str) -> Result<OutputFormat, DeviceError> {
    let value = uid_value(uid)?;
    let mut out = FfiFormat::default();
    let mut err = [0_i8; 512];
    // SAFETY: `value` is a NUL-terminated CString that lives past the call. `out` is a local
    // the shim fills only on success. `err` is passed with its length.
    let code = unsafe { nf_devices_format(value.as_ptr(), &mut out, err.as_mut_ptr(), err.len()) };
    if code != 0 {
        return Err(mapped_error(code, last_error(&err), Some(uid)));
    }
    Ok(out.into_format())
}

pub(super) fn set_buffer_frames(uid: &str, frames: u32) -> Result<(), DeviceError> {
    let value = uid_value(uid)?;
    let mut err = [0_i8; 512];
    // SAFETY: `value` is a NUL-terminated CString that lives past the call. The shim checks
    // `frames` against the device range before writing. `err` is passed with its length.
    let code = unsafe {
        nf_devices_set_buffer_frames(value.as_ptr(), frames, err.as_mut_ptr(), err.len())
    };
    if code != 0 {
        return Err(mapped_error(code, last_error(&err), Some(uid)));
    }
    Ok(())
}

pub(super) fn set_bit_depth(uid: &str, bits: u32) -> Result<(), DeviceError> {
    let value = uid_value(uid)?;
    let mut err = [0_i8; 512];
    // SAFETY: `value` is a NUL-terminated CString that lives past the call. The shim only
    // selects a format the device offers. `err` is passed with its length.
    let code =
        unsafe { nf_devices_set_bit_depth(value.as_ptr(), bits, err.as_mut_ptr(), err.len()) };
    if code != 0 {
        return Err(mapped_error(code, last_error(&err), Some(uid)));
    }
    Ok(())
}
