//! Check-sweep run tracking: one active run, its guard and the stop flag.

#[allow(clippy::wildcard_imports)]
use super::*;

// ---------------------------------------------------------------------------
// Shared run slot: one diagnostic audio job at a time, with a Stop handle.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ActiveRun {
    stop_requested: bool,
    token: Option<CancelToken>,
}

static ACTIVE: Mutex<Option<ActiveRun>> = Mutex::new(None);

/// Marks an audio check as running; releases the slot on drop.
pub(super) struct RunGuard;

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

impl Drop for RunGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = ACTIVE.lock() {
            *slot = None;
        }
    }
}

/// Hand the running playback or session to the Stop control.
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

pub(super) fn stop_requested() -> bool {
    ACTIVE
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|run| run.stop_requested))
        .unwrap_or(false)
}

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
