//! IUnknown for the object. The inner unknown is non-delegating: it is what an
//! aggregating caller receives. Every other interface shows a delegating
//! unknown that forwards to the controlling unknown when the object is
//! aggregated, and to the object's own count when it is not.

use super::object::{Apo, Iface, LIVE_OBJECTS};
use super::{
    guarded, E_FAIL, E_INVALIDARG, E_NOINTERFACE, E_POINTER, IID_IAPO, IID_IAPOCFG, IID_IAPORT,
    IID_ISYSEFFECTS, IID_ISYSEFFECTS2, IID_ISYSEFFECTS3, IID_IUNKNOWN, S_OK,
};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::Ordering;
use windows::core::{IUnknown_Vtbl, GUID, HRESULT};

/// The object an interface pointer belongs to.
///
/// # Safety
/// `this` must be an interface pointer of a live object from this module.
pub(super) unsafe fn owner_of(this: *mut c_void) -> *mut Apo {
    // SAFETY: the caller passes an interface pointer, which is an `Iface` subobject.
    unsafe { (*this.cast::<Iface>()).owner }
}

/// Adds a reference to the object's own count.
///
/// # Safety
/// `owner` must be live.
unsafe fn inner_addref(owner: *mut Apo) -> u32 {
    // SAFETY: the caller keeps the object alive; the count is atomic.
    unsafe { (*owner).refcount.fetch_add(1, Ordering::Relaxed) + 1 }
}

/// Drops a reference to the object's own count, destroying it at zero.
///
/// # Safety
/// `owner` must be a live object that this module created.
unsafe fn inner_release(owner: *mut Apo) -> u32 {
    // SAFETY: the caller holds a reference, so the object is live until the count reaches zero.
    let previous = unsafe { (*owner).refcount.fetch_sub(1, Ordering::AcqRel) };
    if previous == 1 {
        // SAFETY: the count reached zero, so no interface pointer is in use; the object came from Box::into_raw.
        drop(unsafe { Box::from_raw(owner) });
        // Last: dropping waits for the object's worker thread, which runs this DLL's code.
        LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
        0
    } else {
        previous - 1
    }
}

/// The interface pointer for `iid` on `owner`, or `None` when the object has no such interface.
///
/// # Safety
/// `owner` must be live.
pub(super) unsafe fn interface_for(owner: *mut Apo, iid: &GUID) -> Option<*mut c_void> {
    // SAFETY: `owner` is live, so the subobject addresses are valid.
    unsafe {
        if *iid == IID_IUNKNOWN {
            Some((&raw mut (*owner).inner).cast())
        } else if *iid == IID_IAPO {
            Some((&raw mut (*owner).apo).cast())
        } else if *iid == IID_IAPORT {
            Some((&raw mut (*owner).rt).cast())
        } else if *iid == IID_IAPOCFG {
            Some((&raw mut (*owner).cfg).cast())
        } else if *iid == IID_ISYSEFFECTS || *iid == IID_ISYSEFFECTS2 || *iid == IID_ISYSEFFECTS3 {
            Some((&raw mut (*owner).fx).cast())
        } else {
            None
        }
    }
}

/// Answers a query for `riid` on the object itself.
///
/// # Safety
/// `owner` must be live; `ppv` must be writable when non-null.
unsafe fn nondelegating_qi(owner: *mut Apo, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: `ppv` is non-null and the caller says it is writable.
    unsafe { *ppv = ptr::null_mut() };
    if riid.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: `riid` is non-null and points at a GUID.
    let iid = unsafe { *riid };
    // SAFETY: `owner` is live, as the caller guarantees.
    let Some(target) = (unsafe { interface_for(owner, &iid) }) else {
        return E_NOINTERFACE;
    };
    // SAFETY: `ppv` is writable, as above.
    unsafe { *ppv = target };
    // SAFETY: `owner` is live. The inner unknown counts on the object itself; the
    // other interfaces count on the controlling unknown when aggregated.
    unsafe {
        let outer = (*owner).outer;
        if iid == IID_IUNKNOWN || outer.is_null() {
            inner_addref(owner);
        } else {
            outer_addref(outer);
        }
    }
    S_OK
}

/// The controlling unknown's vtable.
///
/// # Safety
/// `outer` must be a live COM object.
unsafe fn outer_vtable(outer: *mut c_void) -> *const IUnknown_Vtbl {
    // SAFETY: a COM object starts with its vtable pointer.
    unsafe { *outer.cast::<*const IUnknown_Vtbl>() }
}

/// # Safety
/// `outer` must be a live COM object and `riid`/`ppv` must be valid as for QueryInterface.
unsafe fn outer_qi(outer: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    // SAFETY: the controlling unknown's vtable is valid for its own object.
    unsafe { ((*outer_vtable(outer)).QueryInterface)(outer, riid, ppv) }
}

/// # Safety
/// `outer` must be a live COM object.
unsafe fn outer_addref(outer: *mut c_void) -> u32 {
    // SAFETY: as in `outer_qi`.
    unsafe { ((*outer_vtable(outer)).AddRef)(outer) }
}

/// # Safety
/// `outer` must be a live COM object.
unsafe fn outer_release(outer: *mut c_void) -> u32 {
    // SAFETY: as in `outer_qi`.
    unsafe { ((*outer_vtable(outer)).Release)(outer) }
}

/// Delegating QueryInterface shared by every interface except the inner unknown.
pub(super) extern "system" fn iface_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    guarded(E_FAIL, || {
        if this.is_null() {
            return E_POINTER;
        }
        // SAFETY: `this` is an interface pointer of a live object.
        let owner = unsafe { owner_of(this) };
        // SAFETY: `owner` is live.
        let outer = unsafe { (*owner).outer };
        if outer.is_null() {
            // SAFETY: as above; `riid` and `ppv` are the caller's.
            unsafe { nondelegating_qi(owner, riid, ppv) }
        } else {
            // SAFETY: the controlling unknown is live while the object is.
            unsafe { outer_qi(outer, riid, ppv) }
        }
    })
}

pub(super) extern "system" fn iface_addref(this: *mut c_void) -> u32 {
    guarded(0, || {
        if this.is_null() {
            return 0;
        }
        // SAFETY: `this` is an interface pointer of a live object.
        let owner = unsafe { owner_of(this) };
        // SAFETY: `owner` is live.
        let outer = unsafe { (*owner).outer };
        if outer.is_null() {
            // SAFETY: `owner` is live.
            unsafe { inner_addref(owner) }
        } else {
            // SAFETY: the controlling unknown is live.
            unsafe { outer_addref(outer) }
        }
    })
}

pub(super) extern "system" fn iface_release(this: *mut c_void) -> u32 {
    guarded(0, || {
        if this.is_null() {
            return 0;
        }
        // SAFETY: `this` is an interface pointer of a live object.
        let owner = unsafe { owner_of(this) };
        // SAFETY: `owner` is live.
        let outer = unsafe { (*owner).outer };
        if outer.is_null() {
            // SAFETY: `owner` is live and the caller holds a reference.
            unsafe { inner_release(owner) }
        } else {
            // SAFETY: the controlling unknown is live.
            unsafe { outer_release(outer) }
        }
    })
}

pub(super) extern "system" fn inner_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    guarded(E_FAIL, || {
        if this.is_null() {
            return E_POINTER;
        }
        // SAFETY: `this` is the inner unknown of a live object.
        let owner = unsafe { owner_of(this) };
        // SAFETY: `owner` is live; `riid` and `ppv` are the caller's.
        unsafe { nondelegating_qi(owner, riid, ppv) }
    })
}

pub(super) extern "system" fn inner_addref_entry(this: *mut c_void) -> u32 {
    guarded(0, || {
        if this.is_null() {
            return 0;
        }
        // SAFETY: `this` is the inner unknown of a live object.
        unsafe { inner_addref(owner_of(this)) }
    })
}

pub(super) extern "system" fn inner_release_entry(this: *mut c_void) -> u32 {
    guarded(0, || {
        if this.is_null() {
            return 0;
        }
        // SAFETY: `this` is the inner unknown of a live object.
        unsafe { inner_release(owner_of(this)) }
    })
}
