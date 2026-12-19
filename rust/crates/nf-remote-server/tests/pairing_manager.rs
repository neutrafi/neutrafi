//! Pairing manager: arming, the rate limit, expiry, attempt counting and burns.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

use nf_remote_server::{PairingManager, VerifyResult};
use std::time::Duration;

fn wrong_code_for(code: &str) -> &'static str {
    if code == "000000" {
        "111111"
    } else {
        "000000"
    }
}

#[test]
fn armed_ticket_has_six_digit_code_and_43_char_token() {
    let manager = PairingManager::new(Duration::from_secs(120));
    let ticket = manager.arm().expect("armed");
    assert_eq!(ticket.code.len(), 6);
    assert!(ticket.code.bytes().all(|byte| byte.is_ascii_digit()));
    assert_eq!(
        ticket.token.len(),
        43,
        "32 bytes, base64url without padding"
    );
    assert_eq!(ticket.expires_in_sec, 120);
    assert!(manager.is_armed());
    let current = manager.current().expect("still armed");
    assert_eq!((current.code, current.token), (ticket.code, ticket.token));
}

#[test]
fn correct_code_is_accepted_once() {
    let manager = PairingManager::new(Duration::from_secs(120));
    let ticket = manager.arm().unwrap();
    assert_eq!(manager.verify_code(&ticket.code), VerifyResult::Accepted);
    assert_eq!(manager.verify_code(&ticket.code), VerifyResult::Missing);
    assert!(!manager.is_armed());
}

#[test]
fn correct_token_is_accepted_once_and_burns_the_session() {
    let manager = PairingManager::new(Duration::from_secs(120));
    let ticket = manager.arm().unwrap();
    assert_eq!(manager.verify_token(&ticket.token), VerifyResult::Accepted);
    assert_eq!(manager.verify_token(&ticket.token), VerifyResult::Missing);
    assert_eq!(manager.verify_code(&ticket.code), VerifyResult::Missing);
}

#[test]
fn malformed_credentials_are_counted_as_invalid() {
    let bad_codes = ["", "12345", "1234567", "abcdef"];
    for bad in bad_codes {
        let manager = PairingManager::new(Duration::from_secs(120));
        let ticket = manager.arm().unwrap();
        assert_eq!(
            manager.verify_code(bad),
            VerifyResult::Invalid,
            "code {bad:?}"
        );
        assert_eq!(manager.verify_code(&ticket.code), VerifyResult::Accepted);
    }
    for bad in ["", "not-the-token"] {
        let manager = PairingManager::new(Duration::from_secs(120));
        let ticket = manager.arm().unwrap();
        assert_eq!(
            manager.verify_token(bad),
            VerifyResult::Invalid,
            "token {bad:?}"
        );
        assert_eq!(manager.verify_token(&ticket.token), VerifyResult::Accepted);
    }
}

#[test]
fn fifth_wrong_attempt_burns_the_session() {
    let manager = PairingManager::new(Duration::from_secs(120));
    let ticket = manager.arm().unwrap();
    let wrong = wrong_code_for(&ticket.code);
    for _ in 0..4 {
        assert_eq!(manager.verify_code(wrong), VerifyResult::Invalid);
    }
    assert_eq!(manager.verify_code(wrong), VerifyResult::Burned);
    assert_eq!(manager.verify_code(&ticket.code), VerifyResult::Missing);
    assert!(!manager.is_armed());
}

#[test]
fn wrong_attempts_do_not_stop_a_later_correct_token() {
    let manager = PairingManager::new(Duration::from_secs(120));
    let ticket = manager.arm().unwrap();
    for _ in 0..3 {
        assert_eq!(manager.verify_token("wrong"), VerifyResult::Invalid);
    }
    assert_eq!(manager.verify_token(&ticket.token), VerifyResult::Accepted);
}

#[test]
fn arming_again_replaces_the_previous_credentials() {
    let manager = PairingManager::new(Duration::from_secs(120));
    let first = manager.arm().unwrap();
    let second = manager.arm().unwrap();
    assert_ne!(first.token, second.token);
    assert_eq!(manager.verify_token(&first.token), VerifyResult::Invalid);
    assert_eq!(manager.verify_token(&second.token), VerifyResult::Accepted);
}

#[test]
fn eleventh_session_in_an_hour_is_refused() {
    let manager = PairingManager::new(Duration::from_secs(120));
    for attempt in 1..=10 {
        assert!(manager.arm().is_some(), "session {attempt} should arm");
    }
    assert!(manager.arm().is_none(), "eleventh session is rate limited");
}

#[test]
fn zero_length_window_reports_expired_and_never_armed() {
    let manager = PairingManager::new(Duration::ZERO);
    let ticket = manager.arm().unwrap();
    assert_eq!(ticket.expires_in_sec, 0);
    assert!(!manager.is_armed());
    assert!(manager.current().is_none());
    assert_eq!(manager.verify_code(&ticket.code), VerifyResult::Expired);
    assert_eq!(manager.verify_code(&ticket.code), VerifyResult::Missing);
}

#[test]
fn burn_clears_any_armed_session() {
    let manager = PairingManager::new(Duration::from_secs(120));
    let ticket = manager.arm().unwrap();
    manager.burn();
    assert!(!manager.is_armed());
    assert_eq!(manager.verify_token(&ticket.token), VerifyResult::Missing);
}

#[test]
fn burn_if_matches_clears_only_on_a_matching_credential() {
    let cases: [(Option<&str>, Option<&str>, bool); 5] = [
        (None, None, false),
        (Some("wrong"), None, false),
        (None, Some("000001"), false),
        (Some("MATCH"), None, true),
        (None, Some("MATCH"), true),
    ];
    for (token, code, should_clear) in cases {
        let manager = PairingManager::new(Duration::from_secs(120));
        let ticket = manager.arm().unwrap();
        let token = token.map(|value| {
            if value == "MATCH" {
                ticket.token.as_str()
            } else {
                value
            }
        });
        let code = code.map(|value| {
            if value == "MATCH" {
                ticket.code.as_str()
            } else {
                value
            }
        });
        manager.burn_if_matches(token, code);
        assert_eq!(
            !manager.is_armed(),
            should_clear,
            "token {token:?} code {code:?}"
        );
    }
}
