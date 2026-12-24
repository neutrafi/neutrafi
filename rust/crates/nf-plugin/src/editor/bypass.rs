//! Hold-to-bypass: a press engages the host `bypass` parameter, a release
//! restores it, and a hold past 600 ms latches it until the next press. Space
//! or Enter on the focused control counts as a press. Mirrors the desktop's
//! Correction bypass (rust/ui/src/hooks/useCorrection.tsx).
#![allow(clippy::wildcard_imports)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::MutexGuard;
use std::time::Duration;

use super::*;

/// A hold longer than this latches the bypass on.
const LATCH_SECONDS: f64 = 0.6;

/// Press bookkeeping for the hold-to-bypass control.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct HoldBypass {
    /// Set once a hold passes 600 ms; the bypass then stays on until the next press.
    pub(super) latched: bool,
    /// Time the current press began, while the control is pressed.
    pub(super) press_started: Option<f64>,
}

/// What the caller must do after one frame of the hold control.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum HoldAction {
    /// Save the current bypass value and turn the bypass on.
    Engage,
    /// Restore the saved bypass value.
    Release,
    /// Still inside the hold; repaint when it can latch.
    Wait,
    Nothing,
}

/// Advance the hold state by one frame. `engaged` is whether the bypass is
/// currently on because of this control; `now` is seconds on the UI clock.
pub(super) fn step(hold: &mut HoldBypass, engaged: bool, pressed: bool, now: f64) -> HoldAction {
    match (pressed, hold.press_started) {
        (true, None) => {
            hold.press_started = Some(now);
            if engaged {
                // A press while latched releases the bypass.
                hold.latched = false;
                HoldAction::Release
            } else {
                HoldAction::Engage
            }
        }
        (true, Some(started)) => {
            if !engaged || hold.latched {
                HoldAction::Nothing
            } else if now - started >= LATCH_SECONDS {
                hold.latched = true;
                HoldAction::Nothing
            } else {
                HoldAction::Wait
            }
        }
        (false, Some(_)) => {
            hold.press_started = None;
            if engaged && !hold.latched {
                HoldAction::Release
            } else {
                HoldAction::Nothing
            }
        }
        (false, None) => HoldAction::Nothing,
    }
}

/// Drive the hold-to-bypass control from its pointer or keyboard press.
pub(super) fn drive_hold_bypass(
    ui: &egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    hold: &Response,
) {
    let (now, key_down) = ui.input(|input| {
        (
            input.time,
            input.key_down(egui::Key::Space) || input.key_down(egui::Key::Enter),
        )
    });
    let pressed = hold.is_pointer_button_down_on() || (hold.has_focus() && key_down);
    match step(&mut state.bypass_hold, state.held_bypass, pressed, now) {
        HoldAction::Engage => {
            state.held_bypass = true;
            state.previous_bypass = state.params.bypass.value();
            setter.begin_set_parameter(&state.params.bypass);
            setter.set_parameter(&state.params.bypass, true);
            setter.end_set_parameter(&state.params.bypass);
        }
        HoldAction::Release => {
            setter.begin_set_parameter(&state.params.bypass);
            setter.set_parameter(&state.params.bypass, state.previous_bypass);
            setter.end_set_parameter(&state.params.bypass);
            state.held_bypass = false;
        }
        HoldAction::Wait => {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(LATCH_SECONDS));
        }
        HoldAction::Nothing => {}
    }
    // A hold that latched goes on without the window.
    let ends_with_window = state.held_bypass && !state.bypass_hold.latched;
    *lock(&state.open_hold) = ends_with_window.then_some(state.previous_bypass);
}

fn lock(open_hold: &Mutex<Option<bool>>) -> MutexGuard<'_, Option<bool>> {
    open_hold
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Ends a hold whose window closes before the button is released. The window
/// takes its egui context with it, and the context takes this guard:
/// nice-plug-egui 0.6.0 never calls `editor_closed`.
struct HoldGuard {
    open_hold: Arc<Mutex<Option<bool>>>,
    params: Arc<PluginParams>,
    gui_context: GuiContext,
}

impl Drop for HoldGuard {
    fn drop(&mut self) {
        let Some(previous) = lock(&self.open_hold).take() else {
            return;
        };
        // nice-plug panics when the instance is gone already. Then there is no
        // bypass left to end, and a panic must not reach the host.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let setter = self.gui_context.param_setter();
            setter.begin_set_parameter(&self.params.bypass);
            setter.set_parameter(&self.params.bypass, previous);
            setter.end_set_parameter(&self.params.bypass);
        }));
    }
}

/// Start the hold control of a new window: no press is under way, and one that
/// is when the window closes ends with it.
pub(super) fn open_hold_control(
    state: &mut EditorState,
    ctx: &egui::Context,
    gui_context: GuiContext,
) {
    if !state.bypass_hold.latched {
        state.held_bypass = false;
        state.bypass_hold = HoldBypass::default();
    }
    let guard = Arc::new(HoldGuard {
        open_hold: Arc::clone(&state.open_hold),
        params: Arc::clone(&state.params),
        gui_context,
    });
    ctx.data_mut(|data| data.insert_temp(egui::Id::NULL, guard));
}
