use super::*;

#[test]
fn a_close_asks_only_until_the_notice_has_been_shown() {
    assert_eq!(close_action(false), CloseAction::Ask);
    assert_eq!(close_action(true), CloseAction::Hide);
}

#[test]
fn the_fallback_hides_only_when_no_reply_came() {
    let pending = AtomicBool::new(true);
    assert!(fallback_hides(&pending), "no reply: hide");
    assert!(!fallback_hides(&pending), "the flag is taken once");

    // A reply clears the flag before the fallback runs, so it does not hide.
    pending.store(true, Ordering::SeqCst);
    pending.store(false, Ordering::SeqCst);
    assert!(!fallback_hides(&pending), "replied: keep the window up");
}
