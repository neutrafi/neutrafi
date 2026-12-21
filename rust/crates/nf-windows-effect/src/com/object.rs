//! The audio processing object: its layout, its three kinds and its destruction.

use super::apo::{APO_VTBL, CFG_VTBL, RT_VTBL};
use super::fx::FX_VTBL;
use super::unknown::{inner_addref_entry, inner_qi, inner_release_entry};
use super::{CLSID_ENDPOINT, CLSID_MODE, CLSID_STREAM};
use crate::render::Render;
use crate::worker::Worker;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicPtr, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use windows::core::{IUnknown_Vtbl, GUID};

/// Objects alive now. `DllCanUnloadNow` reads it.
pub static LIVE_OBJECTS: AtomicI64 = AtomicI64::new(0);

/// Which effect an object is: the correction, or a pass-through host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The endpoint effect: plays the correction for one output.
    Endpoint,
    /// Passes the stream through; the maker's stream effects will run here later.
    Stream,
    /// Passes the mode through; the maker's mode effects will run here later.
    Mode,
}

impl Kind {
    pub fn from_clsid(clsid: &GUID) -> Option<Self> {
        if *clsid == CLSID_ENDPOINT {
            Some(Self::Endpoint)
        } else if *clsid == CLSID_STREAM {
            Some(Self::Stream)
        } else if *clsid == CLSID_MODE {
            Some(Self::Mode)
        } else {
            None
        }
    }

    pub fn clsid(self) -> GUID {
        match self {
            Self::Endpoint => CLSID_ENDPOINT,
            Self::Stream => CLSID_STREAM,
            Self::Mode => CLSID_MODE,
        }
    }

    /// The name the engine and the registry show, as `nf_audio_windows` registers it.
    pub fn friendly_name(self) -> &'static str {
        match self {
            Self::Endpoint => "Neutrafi endpoint effect",
            Self::Stream => "Neutrafi stream host",
            Self::Mode => "Neutrafi mode host",
        }
    }
}

/// An interface pointer: a vtable pointer, then the object it belongs to.
#[repr(C)]
pub struct Iface {
    pub vtbl: *const c_void,
    pub owner: *mut Apo,
}

/// Non-real-time state: the endpoint the object was initialised for, and its worker.
#[derive(Default)]
pub struct Control {
    /// The endpoint key, such as `b0a636dc-...`, from the device collection.
    pub endpoint: Option<String>,
    pub worker: Option<Worker>,
}

#[repr(C)]
pub struct Apo {
    pub(super) inner: Iface,
    pub(super) apo: Iface,
    pub(super) rt: Iface,
    pub(super) cfg: Iface,
    pub(super) fx: Iface,
    /// The controlling unknown when aggregated, otherwise null. Not reference counted:
    /// the outer object owns this one and outlives it.
    pub(super) outer: *mut c_void,
    pub(super) refcount: AtomicU32,
    pub(super) kind: Kind,
    /// True between LockForProcess and UnlockForProcess.
    pub(super) locked: AtomicBool,
    pub(super) channels: AtomicU32,
    pub(super) max_frames: AtomicU32,
    /// The chain the real-time callback runs, or null: the block then passes through.
    /// Written and freed only by the lock and unlock calls, never by the callback.
    pub(super) render: AtomicPtr<Render>,
    pub(super) control: Mutex<Control>,
    /// Set by a panicking `APOProcess`; the worker reports it and stops processing.
    pub(super) faulted: Arc<AtomicBool>,
}

static INNER_VTBL: IUnknown_Vtbl = IUnknown_Vtbl {
    QueryInterface: inner_qi,
    AddRef: inner_addref_entry,
    Release: inner_release_entry,
};

impl Apo {
    /// Locks the control state, recovering from a poisoned lock: a panic elsewhere must not stop cleanup.
    pub(super) fn control(&self) -> MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Creates an object of `kind`, with one reference held by the caller. `outer` is the
/// controlling unknown for an aggregated object, or null.
pub(super) fn new_apo(kind: Kind, outer: *mut c_void) -> *mut Apo {
    let owner = Box::into_raw(Box::new(Apo {
        inner: Iface {
            vtbl: ptr::null(),
            owner: ptr::null_mut(),
        },
        apo: Iface {
            vtbl: ptr::null(),
            owner: ptr::null_mut(),
        },
        rt: Iface {
            vtbl: ptr::null(),
            owner: ptr::null_mut(),
        },
        cfg: Iface {
            vtbl: ptr::null(),
            owner: ptr::null_mut(),
        },
        fx: Iface {
            vtbl: ptr::null(),
            owner: ptr::null_mut(),
        },
        outer,
        refcount: AtomicU32::new(1),
        kind,
        locked: AtomicBool::new(false),
        channels: AtomicU32::new(0),
        max_frames: AtomicU32::new(0),
        render: AtomicPtr::new(ptr::null_mut()),
        control: Mutex::new(Control::default()),
        faulted: Arc::new(AtomicBool::new(false)),
    }));
    // SAFETY: `owner` came from Box::into_raw just above and no other pointer to it exists yet.
    unsafe {
        (*owner).inner = Iface {
            vtbl: (&raw const INNER_VTBL).cast(),
            owner,
        };
        (*owner).apo = Iface {
            vtbl: (&raw const APO_VTBL).cast(),
            owner,
        };
        (*owner).rt = Iface {
            vtbl: (&raw const RT_VTBL).cast(),
            owner,
        };
        (*owner).cfg = Iface {
            vtbl: (&raw const CFG_VTBL).cast(),
            owner,
        };
        (*owner).fx = Iface {
            vtbl: (&raw const FX_VTBL).cast(),
            owner,
        };
    }
    LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
    owner
}

impl Drop for Apo {
    fn drop(&mut self) {
        // The worker stops first: nothing it feeds may be freed while it runs.
        let control = self
            .control
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        control.worker.take();
        let render = self.render.swap(ptr::null_mut(), Ordering::AcqRel);
        if !render.is_null() {
            // SAFETY: the pointer came from Box::into_raw in lifecycle::lock, and the swap
            // takes it out so nothing else frees it.
            drop(unsafe { Box::from_raw(render) });
        }
    }
}
