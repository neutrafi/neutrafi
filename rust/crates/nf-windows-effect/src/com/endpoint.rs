//! Finds the endpoint an effect was initialised for. The engine passes the
//! output's device collection in the init structure; the output is its last device.

use nf_audio_windows::ids::{endpoint_key, render_guid};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use windows::Win32::Media::Audio::IMMDeviceCollection;
use windows::Win32::System::Com::CoTaskMemFree;

/// The endpoint key (lower case, no braces) of the last device in `collection`, if it is a render endpoint.
///
/// # Safety
/// The collection must be the engine's, valid for the duration of the call.
pub(super) unsafe fn last_endpoint_key(
    collection: &ManuallyDrop<Option<IMMDeviceCollection>>,
) -> Option<String> {
    let collection: &IMMDeviceCollection = collection.as_ref()?;
    // SAFETY: the collection is valid for the call, as the caller guarantees.
    let count = unsafe { collection.GetCount() }.ok()?;
    let last = count.checked_sub(1)?;
    // SAFETY: `last` is below the count.
    let device = unsafe { collection.Item(last) }.ok()?;
    // SAFETY: the device is valid; GetId returns a string the caller frees.
    let id = unsafe { device.GetId() }.ok()?;
    // SAFETY: the string is valid until it is freed below.
    let text = unsafe { id.to_string() }.ok();
    // SAFETY: the string came from GetId and is freed exactly once.
    unsafe { CoTaskMemFree(Some(id.0.cast_const().cast::<c_void>())) };
    render_guid(&text?).map(endpoint_key)
}
