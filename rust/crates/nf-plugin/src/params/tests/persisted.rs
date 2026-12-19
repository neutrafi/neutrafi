//! The persisted editor size: the 760x480 default, round trips, and reads and
//! writes that still work after a panic poisoned the size lock.

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use crate::params::persisted::PersistedEditorState;

#[test]
fn the_editor_opens_at_the_default_size_until_it_is_resized() {
    let state = PersistedEditorState::default();

    assert_eq!(state.size(), (760, 480));
}

#[test]
fn a_stored_size_is_read_back() {
    let state = PersistedEditorState::default();

    state.set_size((1024, 700));

    assert_eq!(state.size(), (1024, 700));
}

#[test]
fn size_reads_and_writes_survive_a_poisoned_lock() {
    let state = Arc::new(PersistedEditorState::default());
    let clone = Arc::clone(&state);
    let _ = panic::catch_unwind(AssertUnwindSafe(move || {
        let _guard = clone.size.lock().expect("lock before poisoning");
        panic!("poison the size lock");
    }));
    assert!(state.size.is_poisoned(), "test setup must poison the lock");

    assert_eq!(state.size(), (760, 480), "the last stored value is kept");
    state.set_size((900, 600));
    assert_eq!(state.size(), (900, 600));
}
