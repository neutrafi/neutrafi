//! `--json` on action commands and the JSON error object with exit codes.

use super::super::run::quit_failure;
use super::super::*;
use super::parse;

#[test]
fn action_commands_accept_json_and_keep_the_action() {
    for args in [
        vec!["neutrafi", "output", "next", "--json"],
        vec!["neutrafi", "output", "set", "Desk", "--json"],
        vec!["neutrafi", "volume", "set", "40", "--json"],
        vec!["neutrafi", "volume", "up", "--json"],
        vec!["neutrafi", "volume", "down", "5", "--json"],
        vec!["neutrafi", "mute", "toggle", "--json"],
        vec!["neutrafi", "correction", "on", "--json"],
        vec!["neutrafi", "profile", "use", "Flat", "--json"],
        vec!["neutrafi", "app", "volume", "Spotify", "35", "--json"],
        vec!["neutrafi", "app", "mute", "Spotify", "on", "--json"],
    ] {
        let cli = parse(&args).unwrap_or_else(|error| panic!("{args:?}: {error}"));
        assert!(cli.command.json(), "{args:?}");
        assert!(cli.command.into_action().is_ok(), "{args:?}");
    }
    // Without the flag the command stays plain text.
    assert!(!parse(&["neutrafi", "mute", "on"]).unwrap().command.json());
    // `open` and `quit` have no change object, so they refuse the flag.
    assert!(parse(&["neutrafi", "quit", "--json"]).is_err());
    assert!(parse(&["neutrafi", "open", "--json"]).is_err());
}

#[test]
fn not_running_has_its_own_exit_code_and_a_stable_json_code() {
    let error = CliError::not_running();
    assert_eq!(error.exit_code(), 3);
    assert_eq!(
        error_json(&error),
        serde_json::json!({"error": {"code": "not_running", "message": "Neutrafi is not running."}})
    );
    assert!(!error.message.contains('/'), "no paths in CLI messages");
}

#[test]
fn other_failures_exit_one_and_keep_the_remote_code() {
    let remote = CliError::from(ClientError::Remote {
        code: "cancelled".to_string(),
        message: "cancelled".to_string(),
    });
    assert_eq!(remote.code, "cancelled");
    assert_eq!(remote.exit_code(), 1);
    let protocol = CliError::from(ClientError::Protocol("bad reply".to_string()));
    assert_eq!(protocol.code, "control_error");
    assert_eq!(protocol.exit_code(), 1);
}

#[test]
fn tools_platform_accepts_only_the_documented_values() {
    let import = |platform: &str| {
        parse(&[
            "neutrafi",
            "tools",
            "headphone",
            "import",
            "eq.txt",
            "--name",
            "x",
            "--out",
            "out.json",
            "--platform",
            platform,
        ])
    };
    for platform in ["any", "macos", "windows", "linux"] {
        assert!(import(platform).is_ok(), "{platform}");
    }
    assert_eq!(import("ios").expect_err("ios").exit_code(), 2);
}

#[test]
fn a_quit_still_waiting_for_the_dialog_says_so() {
    let timeout = CliError::from(ClientError::Io(std::io::Error::from(
        std::io::ErrorKind::TimedOut,
    )));
    assert_eq!(timeout.code, "timeout");
    assert_eq!(
        timeout.message,
        "Neutrafi did not answer in time. If the computer shows a permission or \
         confirmation dialog, answer it and try again."
    );
    let pending = quit_failure(timeout);
    assert_eq!(pending.code, "quit_pending");
    assert_eq!(pending.exit_code(), 1);
    assert!(pending
        .message
        .contains("answer the dialog on the computer"));
    // Any other failure keeps its own message.
    let other = quit_failure(CliError {
        code: "cancelled".to_string(),
        message: "cancelled".to_string(),
    });
    assert_eq!(other.code, "cancelled");
}
