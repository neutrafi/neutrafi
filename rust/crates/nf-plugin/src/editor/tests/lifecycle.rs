//! Window lifecycle callbacks: a resize is stored once the initial restore is
//! done, is not stored while the restore is pending, and closing the editor
//! ends any pending restore.

use nice_plug::editor::dpi::{LogicalSize, PhysicalSize};
use nice_plug_egui::baseview::WindowSize;

use super::*;

fn window_size(width: f64, height: f64) -> WindowSize {
    WindowSize {
        physical: PhysicalSize::new(width as u32, height as u32),
        logical: LogicalSize::new(width, height),
        scale_factor: 1.0,
    }
}

#[test]
fn a_resize_after_the_restore_is_stored_rounded_to_whole_pixels() {
    let (mut state, _commands) = test_state();
    state.params.editor_state.set_size((760, 480));
    state.restore_size_pending = false;

    state.resized(window_size(812.4, 533.6));

    assert_eq!(state.params.editor_state.size(), (812, 534));
}

#[test]
fn a_resize_while_the_restore_is_pending_keeps_the_saved_size() {
    let (mut state, _commands) = test_state();
    state.params.editor_state.set_size((900, 600));
    state.restore_size_pending = true;

    state.resized(window_size(760.0, 480.0));

    assert_eq!(state.params.editor_state.size(), (900, 600));
    assert!(
        state.restore_size_pending,
        "only the first frame ends the restore"
    );
}

#[test]
fn closing_the_editor_ends_a_pending_restore_without_storing_a_size() {
    let (mut state, _commands) = test_state();
    state.params.editor_state.set_size((900, 600));
    state.restore_size_pending = true;

    state.editor_closed();

    assert!(!state.restore_size_pending);
    assert!(state.gui_context.is_none());
    assert_eq!(state.params.editor_state.size(), (900, 600));
}
