//! macOS check-sweep run tracking: one active run, its guard and the stop flag.

#[cfg(target_os = "macos")]
#[allow(clippy::wildcard_imports)]
use super::*;

// ---------------------------------------------------------------------------
// Shared run slot: one diagnostic audio job at a time, with a Stop handle.
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
#[derive(Default)]
struct ActiveRun {
    stop_requested: bool,
    token: Option<CancelToken>,
}

#[cfg(target_os = "macos")]
static ACTIVE: Mutex<Option<ActiveRun>> = Mutex::new(None);

/// Marks an audio check as running; releases the slot on drop.
#[cfg(target_os = "macos")]
pub(super) struct RunGuard;

#[cfg(target_os = "macos")]
impl RunGuard {
    pub(super) fn begin() -> Result<Self, CommandError> {
        let mut slot = ACTIVE
            .lock()
            .map_err(|_| CommandError::internal("hardware check lock poisoned"))?;
        if slot.is_some() {
            return Err(CommandError::new(
                "diagnostics.busy",
                "Another hardware check is already playing audio.",
            ));
        }
        *slot = Some(ActiveRun::default());
        Ok(Self)
    }
}

#[cfg(target_os = "macos")]
impl Drop for RunGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = ACTIVE.lock() {
            *slot = None;
        }
    }
}

/// Hand the running playback or session to the Stop control.
#[cfg(target_os = "macos")]
pub(super) fn attach(token: CancelToken) {
    if let Ok(mut slot) = ACTIVE.lock() {
        if let Some(run) = slot.as_mut() {
            if run.stop_requested {
                token.cancel();
            }
            run.token = Some(token);
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn stop_requested() -> bool {
    ACTIVE
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|run| run.stop_requested))
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
pub(super) fn request_stop() -> bool {
    let Ok(mut slot) = ACTIVE.lock() else {
        return false;
    };
    match slot.as_mut() {
        Some(run) => {
            run.stop_requested = true;
            if let Some(token) = &run.token {
                token.cancel();
            }
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Check results (the UI sends these back when exporting)
// ---------------------------------------------------------------------------
