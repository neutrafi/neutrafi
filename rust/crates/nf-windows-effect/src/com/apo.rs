//! The per-object interfaces the audio engine calls: IAudioProcessingObject
//! (format and setup), IAudioProcessingObjectConfiguration (lock and unlock) and
//! IAudioProcessingObjectRT (the real-time callback).

use super::endpoint::last_endpoint_key;
use super::lifecycle;
use super::object::Apo;
use super::unknown::{iface_addref, iface_qi, iface_release, owner_of};
use super::wave;
use super::{
    guarded, APOERR_FORMAT_NOT_SUPPORTED, APOERR_NOT_INITIALIZED, BUFFER_SILENT, BUFFER_VALID,
    E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, IID_IAPO, S_OK,
};
use crate::format::accepts;
use std::ffi::c_void;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::Ordering;
use windows::core::Interface;
use windows::core::{IUnknown_Vtbl, HRESULT};
use windows::Win32::Media::Audio::Apo::{
    APOInitSystemEffects, APOInitSystemEffects2, APOInitSystemEffects3, IAudioMediaType,
    IAudioProcessingObjectConfiguration_Vtbl, IAudioProcessingObjectRT_Vtbl,
    IAudioProcessingObject_Vtbl, APO_BUFFER_FLAGS, APO_CONNECTION_DESCRIPTOR,
    APO_CONNECTION_PROPERTY, APO_FLAG, APO_FLAG_DEFAULT, APO_FLAG_INPLACE, APO_REG_PROPERTIES,
};
use windows::Win32::System::Com::CoTaskMemAlloc;

pub(super) static APO_VTBL: IAudioProcessingObject_Vtbl = IAudioProcessingObject_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: iface_qi,
        AddRef: iface_addref,
        Release: iface_release,
    },
    Reset: apo_reset,
    GetLatency: apo_get_latency,
    GetRegistrationProperties: apo_get_registration_properties,
    Initialize: apo_initialize,
    IsInputFormatSupported: apo_is_input_format_supported,
    IsOutputFormatSupported: apo_is_output_format_supported,
    GetInputChannelCount: apo_get_input_channel_count,
};

pub(super) static RT_VTBL: IAudioProcessingObjectRT_Vtbl = IAudioProcessingObjectRT_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: iface_qi,
        AddRef: iface_addref,
        Release: iface_release,
    },
    APOProcess: apo_process,
    CalcInputFrames: apo_calc_frames,
    CalcOutputFrames: apo_calc_frames,
};

pub(super) static CFG_VTBL: IAudioProcessingObjectConfiguration_Vtbl =
    IAudioProcessingObjectConfiguration_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: iface_qi,
            AddRef: iface_addref,
            Release: iface_release,
        },
        LockForProcess: apo_lock_for_process,
        UnlockForProcess: apo_unlock_for_process,
    };

/// Reset has no state to clear: the chain clears its memory itself when the process switch turns on.
extern "system" fn apo_reset(_this: *mut c_void) -> HRESULT {
    guarded(E_FAIL, || S_OK)
}

/// Reports no latency. The limiter's 1.5 ms lookahead is not reported yet.
extern "system" fn apo_get_latency(_this: *mut c_void, ptime: *mut i64) -> HRESULT {
    guarded(E_FAIL, || {
        if ptime.is_null() {
            return E_POINTER;
        }
        // SAFETY: the engine passes a writable pointer to one i64.
        unsafe { *ptime = 0 };
        S_OK
    })
}

fn copy_wide(dst: &mut [u16; 256], text: &str) {
    let mut written = 0;
    for unit in text.encode_utf16().take(255) {
        dst[written] = unit;
        written += 1;
    }
    dst[written] = 0;
}

extern "system" fn apo_get_registration_properties(
    this: *mut c_void,
    pprops: *mut *mut APO_REG_PROPERTIES,
) -> HRESULT {
    guarded(E_FAIL, || {
        if pprops.is_null() {
            return E_POINTER;
        }
        // SAFETY: `this` is an interface pointer of a live object, as the engine calls it.
        let kind = unsafe { (*owner_of(this)).kind };
        // SAFETY: the engine passes a writable out pointer; CoTaskMemAlloc returns memory the caller frees.
        unsafe {
            *pprops = ptr::null_mut();
            let mem = CoTaskMemAlloc(std::mem::size_of::<APO_REG_PROPERTIES>());
            if mem.is_null() {
                return E_OUTOFMEMORY;
            }
            let props = mem.cast::<APO_REG_PROPERTIES>();
            ptr::write_bytes(
                mem.cast::<u8>(),
                0,
                std::mem::size_of::<APO_REG_PROPERTIES>(),
            );
            (*props).clsid = kind.clsid();
            (*props).Flags = APO_FLAG(APO_FLAG_DEFAULT.0 | APO_FLAG_INPLACE.0);
            copy_wide(&mut (*props).szFriendlyName, kind.friendly_name());
            copy_wide(&mut (*props).szCopyrightInfo, "Neutrafi");
            (*props).u32MajorVersion = 1;
            (*props).u32MinorVersion = 0;
            (*props).u32MinInputConnections = 1;
            (*props).u32MaxInputConnections = 1;
            (*props).u32MinOutputConnections = 1;
            (*props).u32MaxOutputConnections = 1;
            (*props).u32MaxInstances = u32::MAX;
            (*props).u32NumAPOInterfaces = 1;
            (*props).iidAPOInterfaceList = [IID_IAPO];
            *pprops = props;
        }
        S_OK
    })
}

/// Reads the init structure. Its size says which version the engine speaks. The
/// endpoint comes from the device collection of versions 2 and 3.
extern "system" fn apo_initialize(this: *mut c_void, size: u32, data: *const u8) -> HRESULT {
    guarded(E_FAIL, || {
        if data.is_null() || (size as usize) < std::mem::size_of::<u32>() {
            return E_INVALIDARG;
        }
        // SAFETY: `this` is an interface pointer of a live object.
        let owner: &Apo = unsafe { &*owner_of(this) };
        // SAFETY: the size check above covers the base structure's `cbSize` field.
        let base_size = unsafe { data.cast::<u32>().read_unaligned() };
        let v1 = std::mem::size_of::<APOInitSystemEffects>() as u32;
        let v2 = std::mem::size_of::<APOInitSystemEffects2>() as u32;
        let v3 = std::mem::size_of::<APOInitSystemEffects3>() as u32;
        if base_size != size || ![v1, v2, v3].contains(&size) {
            return E_INVALIDARG;
        }
        let endpoint = if size == v3 {
            // SAFETY: the size matches `APOInitSystemEffects3`, so the pointer is that structure.
            let init = unsafe { &*data.cast::<APOInitSystemEffects3>() };
            // SAFETY: the engine's collection is valid for the duration of this call.
            unsafe { last_endpoint_key(&init.pDeviceCollection) }
        } else if size == v2 {
            // SAFETY: the size matches `APOInitSystemEffects2`, so the pointer is that structure.
            let init = unsafe { &*data.cast::<APOInitSystemEffects2>() };
            // SAFETY: the engine's collection is valid for the duration of this call.
            unsafe { last_endpoint_key(&init.pDeviceCollection) }
        } else {
            None
        };
        lifecycle::initialized(owner, endpoint);
        S_OK
    })
}

/// Negotiation: the format must be float32 and match the other side exactly.
/// The requested format is returned with one reference, as the engine expects.
///
/// # Safety
/// The format pointers are the engine's media types, valid for the call only.
unsafe fn negotiate(
    opposite: *mut c_void,
    requested: *mut c_void,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: `out` is writable, as the engine passes it.
    unsafe { *out = ptr::null_mut() };
    // SAFETY: the engine's media types are valid for the call; they are only read and never released.
    let Some(requested_type) = (unsafe { IAudioMediaType::from_raw_borrowed(&requested) }) else {
        return E_INVALIDARG;
    };
    // SAFETY: as above; a null opposite side means the engine has none to match.
    let opposite_type = unsafe { IAudioMediaType::from_raw_borrowed(&opposite) };
    let Some(requested_format) = wave::read(requested_type) else {
        return APOERR_FORMAT_NOT_SUPPORTED;
    };
    let opposite_format = opposite_type.and_then(wave::read);
    if accepts(opposite_format.as_ref(), &requested_format) {
        // SAFETY: `out` is writable; the share takes one reference that the caller now owns.
        unsafe { *out = wave::share(requested_type) };
        S_OK
    } else {
        APOERR_FORMAT_NOT_SUPPORTED
    }
}

extern "system" fn apo_is_input_format_supported(
    _this: *mut c_void,
    opposite: *mut c_void,
    requested: *mut c_void,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the engine passes format pointers and an out pointer for this call only.
    guarded(E_FAIL, || unsafe { negotiate(opposite, requested, out) })
}

extern "system" fn apo_is_output_format_supported(
    _this: *mut c_void,
    opposite: *mut c_void,
    requested: *mut c_void,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: as in `apo_is_input_format_supported`.
    guarded(E_FAIL, || unsafe { negotiate(opposite, requested, out) })
}

extern "system" fn apo_get_input_channel_count(this: *mut c_void, count: *mut u32) -> HRESULT {
    guarded(E_FAIL, || {
        if count.is_null() {
            return E_POINTER;
        }
        // SAFETY: `this` is an interface pointer of a live object.
        let owner = unsafe { &*owner_of(this) };
        if !owner.locked.load(Ordering::Acquire) {
            return APOERR_NOT_INITIALIZED;
        }
        // SAFETY: the engine passes a writable pointer to one u32.
        unsafe { *count = owner.channels.load(Ordering::Relaxed) };
        S_OK
    })
}

extern "system" fn apo_lock_for_process(
    this: *mut c_void,
    num_in: u32,
    pp_in: *const *const APO_CONNECTION_DESCRIPTOR,
    num_out: u32,
    pp_out: *const *const APO_CONNECTION_DESCRIPTOR,
) -> HRESULT {
    guarded(E_FAIL, || {
        // SAFETY: `this` is an interface pointer of a live object.
        let owner = unsafe { &*owner_of(this) };
        lifecycle::lock(owner, num_in, pp_in, num_out, pp_out)
    })
}

extern "system" fn apo_unlock_for_process(this: *mut c_void) -> HRESULT {
    guarded(E_FAIL, || {
        // SAFETY: `this` is an interface pointer of a live object.
        let owner = unsafe { &*owner_of(this) };
        lifecycle::unlock(owner)
    })
}

extern "system" fn apo_calc_frames(_this: *mut c_void, frames: u32) -> u32 {
    guarded(0, || frames)
}

/// The real-time callback entry. Unwinds become silence, and nothing is logged here.
extern "system" fn apo_process(
    this: *mut c_void,
    num_in: u32,
    pp_in: *const *const APO_CONNECTION_PROPERTY,
    num_out: u32,
    pp_out: *mut *mut APO_CONNECTION_PROPERTY,
) {
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the engine passes the interface pointer and connection arrays for this call only.
        unsafe { process_block(this, num_in, pp_in, num_out, pp_out) };
    }));
    if result.is_err() {
        if !this.is_null() {
            // SAFETY: `this` is the engine's live interface pointer for the call; the flag is shared
            // with the worker, which reports the fault on its thread. No file or OS call here.
            unsafe { (*owner_of(this)).faulted.store(true, Ordering::Release) };
        }
        // SAFETY: as above; the output array is only written to set its flags.
        unsafe { set_flags(pp_out, num_out, BUFFER_SILENT) };
    }
}

/// Sets the flags of the first output connection, when there is one.
///
/// # Safety
/// `pp_out` must be the engine's output array of `num_out` entries, or null.
unsafe fn set_flags(pp_out: *mut *mut APO_CONNECTION_PROPERTY, num_out: u32, flags: i32) {
    if pp_out.is_null() || num_out == 0 {
        return;
    }
    // SAFETY: the array has at least one entry, and the entry is a writable property.
    unsafe {
        let out = *pp_out;
        if !out.is_null() {
            (*out).u32BufferFlags = APO_BUFFER_FLAGS(flags);
        }
    }
}

/// One block, with no allocation, locking, logging or OS call.
///
/// # Safety
/// The engine's arguments must be valid for the call, as APOProcess requires.
unsafe fn process_block(
    this: *mut c_void,
    num_in: u32,
    pp_in: *const *const APO_CONNECTION_PROPERTY,
    num_out: u32,
    pp_out: *mut *mut APO_CONNECTION_PROPERTY,
) {
    if pp_out.is_null() || pp_in.is_null() || num_in != 1 || num_out != 1 {
        // SAFETY: the output array is the engine's, checked for null above.
        unsafe { set_flags(pp_out, num_out, BUFFER_SILENT) };
        return;
    }
    // SAFETY: the arrays hold one pointer each, checked above.
    let (input_ptr, output_ptr) = unsafe { (*pp_in, *pp_out) };
    if input_ptr.is_null() || output_ptr.is_null() {
        return;
    }
    // Copied out first: an engine that hands one property to both sides must not make a shared
    // and a mutable reference to it.
    // SAFETY: the engine's input connection is valid for the call.
    let input = unsafe { *input_ptr };
    // SAFETY: the engine's output connection is valid and only this call uses it.
    let output = unsafe { &mut *output_ptr };
    // SAFETY: `this` is an interface pointer of a live object.
    let owner = unsafe { &*owner_of(this) };
    let frames = input.u32ValidFrameCount;
    if !owner.locked.load(Ordering::Acquire) || frames > owner.max_frames.load(Ordering::Relaxed) {
        output.u32BufferFlags = APO_BUFFER_FLAGS(BUFFER_SILENT);
        return;
    }
    output.u32ValidFrameCount = frames;
    let channels = owner.channels.load(Ordering::Relaxed) as usize;
    let count = frames as usize * channels;
    let silent_in = match input.u32BufferFlags.0 {
        BUFFER_VALID => false,
        BUFFER_SILENT => true,
        _ => {
            output.u32BufferFlags = APO_BUFFER_FLAGS(BUFFER_SILENT);
            return;
        }
    };
    if input.pBuffer == 0 || output.pBuffer == 0 {
        output.u32BufferFlags = APO_BUFFER_FLAGS(BUFFER_SILENT);
        return;
    }
    // A chain that panicked is not run again: it could panic on every block, and each one is
    // silence. The worker clears the fault when the app writes new settings.
    let faulted = owner.faulted.load(Ordering::Acquire);
    let render = owner.render.load(Ordering::Acquire);
    if render.is_null() || faulted {
        if silent_in {
            output.u32BufferFlags = APO_BUFFER_FLAGS(BUFFER_SILENT);
            return;
        }
        // SAFETY: both buffers hold `count` samples for this block; `copy` handles the in-place
        // case where they are the same memory.
        unsafe {
            ptr::copy(
                input.pBuffer as *const f32,
                output.pBuffer as *mut f32,
                count,
            );
        }
        output.u32BufferFlags = APO_BUFFER_FLAGS(BUFFER_VALID);
        return;
    }
    // SAFETY: the render is live while the object is locked, and only this callback uses it now.
    let render = unsafe { &mut *render };
    if silent_in && render.is_dry() {
        output.u32BufferFlags = APO_BUFFER_FLAGS(BUFFER_SILENT);
        return;
    }
    if !silent_in {
        // SAFETY: the input holds `count` samples; the copy ends before the output is borrowed,
        // so in-place buffers never alias a live reference.
        render
            .fill_input(unsafe { std::slice::from_raw_parts(input.pBuffer as *const f32, count) });
    }
    // SAFETY: the output holds `count` samples for this block and nothing else borrows it.
    let out = unsafe { std::slice::from_raw_parts_mut(output.pBuffer as *mut f32, count) };
    render.render(silent_in, out, frames as usize);
    output.u32BufferFlags = APO_BUFFER_FLAGS(BUFFER_VALID);
}
