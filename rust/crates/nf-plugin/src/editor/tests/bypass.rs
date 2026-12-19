//! Hold-to-bypass timing: a tap is momentary, a hold past 600 ms latches, and
//! a press while latched releases. The keyboard path feeds the same steps.

use super::*;

fn press(hold: &mut HoldBypass, engaged: bool, now: f64) -> HoldAction {
    step(hold, engaged, true, now)
}

fn let_go(hold: &mut HoldBypass, engaged: bool, now: f64) -> HoldAction {
    step(hold, engaged, false, now)
}

#[test]
fn a_tap_engages_then_releases_without_latching() {
    let mut hold = HoldBypass::default();
    assert_eq!(press(&mut hold, false, 1.0), HoldAction::Engage);
    assert_eq!(press(&mut hold, true, 1.2), HoldAction::Wait);
    assert_eq!(let_go(&mut hold, true, 1.3), HoldAction::Release);
    assert!(!hold.latched);
    assert_eq!(hold.press_started, None);
}

#[test]
fn a_hold_past_600_ms_latches_and_stays_on_after_release() {
    let mut hold = HoldBypass::default();
    assert_eq!(press(&mut hold, false, 1.0), HoldAction::Engage);
    assert_eq!(press(&mut hold, true, 1.599), HoldAction::Wait);
    assert_eq!(press(&mut hold, true, 1.6), HoldAction::Nothing);
    assert!(hold.latched);
    assert_eq!(let_go(&mut hold, true, 2.0), HoldAction::Nothing);
    assert!(hold.latched, "release keeps a latched bypass on");
}

#[test]
fn a_press_while_latched_releases_the_bypass() {
    let mut hold = HoldBypass::default();
    press(&mut hold, false, 0.0);
    press(&mut hold, true, 1.0);
    let_go(&mut hold, true, 1.1);
    assert_eq!(press(&mut hold, true, 5.0), HoldAction::Release);
    assert!(!hold.latched);
    assert_eq!(let_go(&mut hold, false, 5.1), HoldAction::Nothing);
}

#[test]
fn no_press_does_nothing() {
    let mut hold = HoldBypass::default();
    assert_eq!(let_go(&mut hold, false, 0.0), HoldAction::Nothing);
    assert_eq!(hold, HoldBypass::default());
}
