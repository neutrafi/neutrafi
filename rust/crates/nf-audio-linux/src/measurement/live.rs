//! The device the live engine plays to. The engine publishes it whenever its
//! output changes. A measurement reads it when the default output is Neutrafi's
//! own sink, which has no hardware behind it.

use std::sync::Mutex;

static TARGET: Mutex<Option<String>> = Mutex::new(None);

/// Records the live output, or `None` when the engine has no output.
pub(crate) fn set_target(target: Option<&str>) {
    let mut slot = TARGET
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *slot = target.map(str::to_owned);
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
