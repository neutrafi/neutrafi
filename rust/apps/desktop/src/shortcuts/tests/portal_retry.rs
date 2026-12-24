use super::super::portal::{next, next_retry, Next};
use super::super::*;
use futures_util::stream::{self, StreamExt};
use std::time::Duration;

#[test]
fn the_pause_before_a_retry_doubles_up_to_five_minutes() {
    let mut pauses = Vec::new();
    let mut last = None;
    for _ in 0..7 {
        let pause = next_retry(last);
        pauses.push(pause.as_secs());
        last = Some(pause);
    }
    assert_eq!(pauses, [10, 20, 40, 80, 160, 300, 300]);
}

#[test]
fn a_failed_portal_is_tried_again_after_a_pause_or_a_change() {
    let (sender, mut receiver) = futures_channel::mpsc::unbounded();
    let soon = Some(Duration::from_millis(1));
    let late = Some(Duration::from_secs(2));
    let mut ends = stream::pending().boxed();
    tauri::async_runtime::block_on(async {
        assert!(matches!(
            next(&mut receiver, soon, &mut ends).await,
            Next::Retry
        ));
        // A changed shortcut does not wait for the pause to end.
        let config = ShortcutsConfig([("F13".to_string(), "status".to_string())].into());
        sender.unbounded_send(desired_from_config(&config)).unwrap();
        let Next::Changed(desired) = next(&mut receiver, late, &mut ends).await else {
            panic!("the change was lost");
        };
        assert!(desired.contains_key("F13"));
        drop(sender);
        assert!(matches!(
            next(&mut receiver, late, &mut ends).await,
            Next::Ended
        ));
    });
}
