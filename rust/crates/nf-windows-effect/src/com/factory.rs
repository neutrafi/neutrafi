//! The class factories and the DLL's two exports. One factory per effect CLSID.

use super::object::{new_apo, Kind, LIVE_OBJECTS};
use super::unknown::interface_for;
use super::{
    guarded, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_NOINTERFACE,
    E_POINTER, IID_ICLASSFACTORY, IID_IUNKNOWN, S_FALSE, S_OK,
};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use windows::core::{IUnknown_Vtbl, GUID, HRESULT};

/// IClassFactory's vtable, as the engine calls it.
#[repr(C)]
struct IClassFactoryVtbl {
    base: IUnknown_Vtbl,
    CreateInstance: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    LockServer: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
}

/// A class factory. Its first word is the vtable pointer, as COM requires.
#[repr(C)]
struct ClassFactory {
    vtbl: *const IClassFactoryVtbl,
    refcount: AtomicU32,
    kind: Kind,
}

// SAFETY: the vtable pointer is fixed at compile time and the count is atomic, so the statics are safe to share.
unsafe impl Sync for ClassFactory {}

/// Factory locks held, which keep the DLL loaded.
static FACTORY_LOCKS: AtomicI64 = AtomicI64::new(0);

static FACTORY_VTBL: IClassFactoryVtbl = IClassFactoryVtbl {
    base: IUnknown_Vtbl {
        QueryInterface: factory_qi,
        AddRef: factory_addref,
        Release: factory_release,
    },
    CreateInstance: factory_create_instance,
    LockServer: factory_lock_server,
};

static FACTORIES: [ClassFactory; 3] = [
    ClassFactory {
        vtbl: &raw const FACTORY_VTBL,
        refcount: AtomicU32::new(1),
        kind: Kind::Endpoint,
    },
    ClassFactory {
        vtbl: &raw const FACTORY_VTBL,
        refcount: AtomicU32::new(1),
        kind: Kind::Stream,
    },
    ClassFactory {
        vtbl: &raw const FACTORY_VTBL,
        refcount: AtomicU32::new(1),
        kind: Kind::Mode,
    },
];

extern "system" fn factory_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    guarded(E_FAIL, || {
        if ppv.is_null() {
            return E_POINTER;
        }
        // SAFETY: `ppv` is non-null and writable, as the engine passes it.
        unsafe { *ppv = ptr::null_mut() };
        if riid.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: `riid` is non-null and points at a GUID.
        let iid = unsafe { *riid };
        if iid == IID_IUNKNOWN || iid == IID_ICLASSFACTORY {
            // SAFETY: `this` is one of the static factories.
            unsafe { *ppv = this };
            factory_addref(this);
            S_OK
        } else {
            E_NOINTERFACE
        }
    })
}

extern "system" fn factory_addref(this: *mut c_void) -> u32 {
    guarded(0, || {
        if this.is_null() {
            return 0;
        }
        // SAFETY: `this` is one of the static factories.
        unsafe {
            (*this.cast::<ClassFactory>())
                .refcount
                .fetch_add(1, Ordering::Relaxed)
                + 1
        }
    })
}

extern "system" fn factory_release(this: *mut c_void) -> u32 {
    guarded(0, || {
        if this.is_null() {
            return 0;
        }
        // SAFETY: `this` is one of the static factories; they are never freed.
        let count = unsafe { &(*this.cast::<ClassFactory>()).refcount };
        let previous = count.fetch_sub(1, Ordering::Relaxed);
        if previous <= 1 {
            count.store(1, Ordering::Relaxed);
            1
        } else {
            previous - 1
        }
    })
}

/// # Safety
/// `this` is a static factory, `outer` is null or the controlling unknown, and
/// `riid` and `ppv` are the engine's, valid for the call.
unsafe fn create_instance(
    this: *mut c_void,
    outer: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: `ppv` is writable, as the engine passes it.
    unsafe { *ppv = ptr::null_mut() };
    if riid.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: `riid` is non-null and points at a GUID.
    let iid = unsafe { *riid };
    let aggregated = !outer.is_null();
    if aggregated && iid != IID_IUNKNOWN {
        return CLASS_E_NOAGGREGATION;
    }
    // SAFETY: `this` is one of the static factories.
    let kind = unsafe { (*this.cast::<ClassFactory>()).kind };
    let wanted = if aggregated { IID_IUNKNOWN } else { iid };
    let probe = new_apo(kind, outer);
    // SAFETY: `probe` is the object just created, which nothing else holds yet.
    let Some(pointer) = (unsafe { interface_for(probe, &wanted) }) else {
        // SAFETY: the object was created above with one reference and has no other holder; releasing it frees it.
        unsafe { drop(Box::from_raw(probe)) };
        LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
        return E_NOINTERFACE;
    };
    // SAFETY: `ppv` is writable, as above.
    unsafe { *ppv = pointer };
    S_OK
}

extern "system" fn factory_create_instance(
    this: *mut c_void,
    outer: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    guarded(E_FAIL, || {
        if this.is_null() {
            return E_POINTER;
        }
        // SAFETY: the engine's arguments are valid for this call, as COM requires.
        unsafe { create_instance(this, outer, riid, ppv) }
    })
}

extern "system" fn factory_lock_server(_this: *mut c_void, lock: i32) -> HRESULT {
    guarded(E_FAIL, || {
        if lock != 0 {
            FACTORY_LOCKS.fetch_add(1, Ordering::SeqCst);
        } else {
            FACTORY_LOCKS.fetch_sub(1, Ordering::SeqCst);
        }
        S_OK
    })
}

/// Hands out the class factory for `rclsid`.
///
/// # Safety
/// `rclsid`, `riid` and `ppv` must be the engine's pointers, valid for the call.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    guarded(E_FAIL, || {
        if ppv.is_null() {
            return E_POINTER;
        }
        // SAFETY: `ppv` is writable, as the engine passes it.
        unsafe { *ppv = ptr::null_mut() };
        if rclsid.is_null() || riid.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: both pointers are non-null and point at GUIDs.
        let (clsid, iid) = unsafe { (*rclsid, *riid) };
        let index = match Kind::from_clsid(&clsid) {
            Some(Kind::Endpoint) => 0,
            Some(Kind::Stream) => 1,
            Some(Kind::Mode) => 2,
            None => return CLASS_E_CLASSNOTAVAILABLE,
        };
        if iid != IID_ICLASSFACTORY && iid != IID_IUNKNOWN {
            return E_NOINTERFACE;
        }
        FACTORIES[index].refcount.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `ppv` is writable; the factory is static, so the pointer stays valid.
        unsafe { *ppv = (&raw const FACTORIES[index]).cast_mut().cast() };
        S_OK
    })
}

/// The DLL stays loaded while any object or factory lock is held.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    guarded(S_FALSE, || {
        if LIVE_OBJECTS.load(Ordering::SeqCst) == 0 && FACTORY_LOCKS.load(Ordering::SeqCst) == 0 {
            S_OK
        } else {
            S_FALSE
        }
    })
}
