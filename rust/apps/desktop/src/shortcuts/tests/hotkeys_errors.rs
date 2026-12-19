//! Friendly messages for hotkey registration failures.

use super::super::hotkeys::friendly_register_error;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::Error;

#[test]
fn duplicate_registrations_get_a_plain_message() {
    let hotkey = HotKey::new(Some(Modifiers::CONTROL), Code::KeyA);
    let table = [
        (Error::AlreadyRegistered(hotkey), true),
        (
            Error::FailedToRegister("Already registered by another client".to_string()),
            true,
        ),
        (
            Error::FailedToRegister("permission denied".to_string()),
            false,
        ),
        (Error::FailedToWatchMediaKeyEvent, false),
    ];
    for (error, friendly) in table {
        let message = friendly_register_error(&error);
        if friendly {
            assert_eq!(message, "Another app already uses this combination.");
        } else {
            assert_eq!(message, error.to_string());
        }
    }
}

#[test]
fn unregistered_and_failed_registrations_keep_their_detail() {
    let message = friendly_register_error(&Error::FailedToRegister("bus gone".to_string()));
    assert_eq!(message, "Unable to register hotkey: bus gone");
}
