//! Silence for the apps while no IOProc of Neutrafi plays them.
//!
//! The live taps mute an app only while Neutrafi reads them. From the stop of
//! one IOProc to the start of the next, every app would play past the software
//! volume and mute, at full level.

use crate::shim::{nf_mute_create, nf_mute_destroy};
use crate::{excluded_bundles, exclusions_supported, last_error, lock, resolve_bundles};
use std::sync::Mutex;

static TAPS: Mutex<Taps> = Mutex::new(Taps {
    held: Vec::new(),
    quit: false,
});

struct Taps {
    /// The taps of all guards, so that a quit can end them.
    held: Vec<u32>,
    /// The app ends, so nobody would drop another guard.
    quit: bool,
}

/// Keeps every app silent that Neutrafi plays. Dropping it gives the apps their
/// sound back, so a start that fails, is refused or panics leaves none muted.
#[must_use = "the apps are heard again when this is dropped"]
#[derive(Debug)]
pub struct MuteGuard(u32);

impl MuteGuard {
    /// Leaves the process objects `excluded` and Neutrafi itself audible. `None`
    /// when macOS refuses: the apps are then heard until the next start.
    ///
    /// Only for a session that runs or ran. Before the first one macOS asks for
    /// permission, and until the answer nothing could remove the tap.
    pub(crate) fn new(excluded: &[u32]) -> Option<Self> {
        let mut tap = 0;
        let mut err = [0_i8; 512];
        let mut taps = lock(&TAPS);
        if taps.quit {
            return None;
        }
        // SAFETY: `excluded` is a live slice for its length. `tap` and `err` are locals, and the
        // shim writes `tap` only on success.
        let code = unsafe {
            nf_mute_create(
                excluded.as_ptr(),
                excluded.len() as u32,
                &mut tap,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if code != 0 {
            tracing::warn!(
                "live tap: the apps are not muted during this restart: {}",
                last_error(&err)
            );
            return None;
        }
        taps.held.push(tap);
        Some(Self(tap))
    }

    /// As [`Self::new`], with the saved exclusions.
    ///
    /// shortcut: they are resolved once, so an excluded app that starts while
    /// the guard is held stays silent until then; follow the process list if a
    /// guard is ever held for longer than a measurement.
    pub(crate) fn with_saved_exclusions() -> Option<Self> {
        if !exclusions_supported() {
            return Self::new(&[]);
        }
        match resolve_bundles(&excluded_bundles()) {
            Ok(excluded) => Self::new(&excluded),
            Err(error) => {
                tracing::warn!("live tap: the apps are not muted during this restart: {error}");
                None
            }
        }
    }
}

impl Drop for MuteGuard {
    fn drop(&mut self) {
        let held = &mut lock(&TAPS).held;
        if let Some(index) = held.iter().position(|tap| *tap == self.0) {
            destroy(held.swap_remove(index));
        }
    }
}

/// End every guard and refuse new ones. Only for a quit: a thread that holds one
/// may not get to drop it.
pub fn unmute_apps() {
    let mut taps = lock(&TAPS);
    taps.quit = true;
    taps.held.drain(..).for_each(destroy);
}

fn destroy(tap: u32) {
    // SAFETY: the shim takes the id of a tap by value. TAPS held it, so it is destroyed once.
    let status = unsafe { nf_mute_destroy(tap) };
    if status != 0 {
        tracing::error!("live tap: macOS did not remove the mute tap (status {status})");
    }
}

#[cfg(test)]
mod tests;
