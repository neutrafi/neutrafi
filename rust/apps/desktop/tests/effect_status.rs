//! `neutrafi effect status --json` as a script runs it.
#![cfg(not(windows))]

use std::process::Command;

#[test]
fn effect_status_prints_its_failure_as_json_on_stdout() {
    let run = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_neutrafi"))
            .args(arguments)
            .output()
            .expect("run neutrafi")
    };
    let json = run(&["effect", "status", "--json"]);
    assert_eq!(json.status.code(), Some(1));
    let answer: serde_json::Value = serde_json::from_slice(&json.stdout).expect("JSON on stdout");
    assert_eq!(answer["error"]["code"], "unsupported");
    assert!(json.stderr.is_empty());

    let plain = run(&["effect", "remove"]);
    assert_eq!(plain.status.code(), Some(1));
    assert!(plain.stdout.is_empty() && !plain.stderr.is_empty());
}
