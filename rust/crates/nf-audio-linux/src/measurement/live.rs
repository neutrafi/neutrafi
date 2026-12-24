//! The device the live engine plays to. The engine publishes it whenever its
//! output changes. A measurement reads it when the default output is Neutrafi's
//! own sink, which has no hardware behind it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static TARGET: Mutex<Option<String>> = Mutex::new(None);
static WAITS: AtomicBool = AtomicBool::new(false);

/// Records the live output, or `None` when the engine has no output.
pub(crate) fn set_target(target: Option<&str>) {
    let mut slot = TARGET
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *slot = target.map(str::to_owned);
}

/// Records whether the engine waits for its output to come back.
pub(crate) fn set_waits(waits: bool) {
    WAITS.store(waits, Ordering::Release);
}

/// True while the engine plays nothing because its output went away for what
/// is probably a moment. A new output chosen now would take the sound for good.
pub fn waits_for_output() -> bool {
    WAITS.load(Ordering::Acquire)
}

/// The output the live engine plays to, if it runs.
pub(super) fn target() -> Option<String> {
    TARGET
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_clears_the_live_target() {
        set_target(Some("fake-speakers"));
        assert_eq!(target().as_deref(), Some("fake-speakers"));
        set_target(None);
        assert_eq!(target(), None);
    }
}
