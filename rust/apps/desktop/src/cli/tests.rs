mod args;
mod json;
mod plain;
mod start;
use super::plain::plain_correction_change;
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
    try_parse_from(args.iter().map(OsString::from).collect())
}

#[test]
pub(super) fn parses_every_cli_command() {
    assert!(matches!(
        parse(&["neutrafi", "status", "--json"]).unwrap().command,
        Command::Status { json: true }
    ));
    assert!(matches!(
        parse(&["neutrafi", "output", "next"]).unwrap().command,
        Command::Output {
            command: OutputCommand::Next { json: false }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "output", "previous"]).unwrap().command,
        Command::Output {
            command: OutputCommand::Previous { json: false }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "output", "set", "Desk DAC"]).unwrap().command,
        Command::Output {
            command: OutputCommand::Set { ref target, .. }
        } if target == "Desk DAC"
    ));
    assert!(matches!(
        parse(&["neutrafi", "volume", "get", "--json"])
            .unwrap()
            .command,
        Command::Volume {
            command: VolumeCommand::Get { json: true }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "volume", "set", "42"]).unwrap().command,
        Command::Volume {
            command: VolumeCommand::Set { percent: 42, .. }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "volume", "up"]).unwrap().command,
        Command::Volume {
            command: VolumeCommand::Up { step: None, .. }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "volume", "down", "5"]).unwrap().command,
        Command::Volume {
            command: VolumeCommand::Down { step: Some(5), .. }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "mute", "on"]).unwrap().command,
        Command::Mute {
            action: StateArg::On,
            ..
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "correction", "toggle"])
            .unwrap()
            .command,
        Command::Correction {
            action: StateArg::Toggle,
            ..
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "profile", "use", "Studio room"])
            .unwrap()
            .command,
        Command::Profile {
            command: ProfileCommand::Use { .. }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "app", "volume", "Spotify", "150"])
            .unwrap()
            .command,
        Command::App {
            command: AppCommand::Volume { percent: 150, .. }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "app", "mute", "Spotify", "off"])
            .unwrap()
            .command,
        Command::App {
            command: AppCommand::Mute {
                action: StateArg::Off,
                ..
            }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "open"]).unwrap().command,
        Command::Open
    ));
    assert!(matches!(
        parse(&["neutrafi", "quit"]).unwrap().command,
        Command::Quit
    ));
    assert!(matches!(
        parse(&["neutrafi", "tools", "target", "sample", "--points", "4"])
            .unwrap()
            .command,
        Command::Tools { .. }
    ));
}

#[test]
fn parses_effect_commands() {
    assert!(matches!(
        parse(&["neutrafi", "effect", "setup"]).unwrap().command,
        Command::Effect {
            command: EffectCommand::Setup { output: None }
        }
    ));
    assert!(matches!(
        parse(&[
            "neutrafi",
            "effect",
            "setup",
            "--output",
            "{0.0.0.00000000}.{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}"
        ])
        .unwrap()
        .command,
        Command::Effect {
            command: EffectCommand::Setup { output: Some(_) }
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "effect", "remove"]).unwrap().command,
        Command::Effect {
            command: EffectCommand::Remove
        }
    ));
    assert!(matches!(
        parse(&["neutrafi", "effect", "status", "--json"])
            .unwrap()
            .command,
        Command::Effect {
            command: EffectCommand::Status { json: true }
        }
    ));
    assert!(parse(&["neutrafi", "effect", "setup", "--bogus"]).is_err());
}

#[test]
pub(super) fn parses_shortcut_action_commands_with_quotes_and_refuses_the_rest() {
    assert_eq!(
        parse_action_command("output set 'Desk Speakers'").unwrap(),
        Action::OutputSet {
            target: "Desk Speakers".to_string()
        }
    );
    assert_eq!(
        parse_action_command("volume set 40").unwrap(),
        Action::VolumeSet { percent: 40 }
    );
    assert_eq!(
        parse_action_command("app mute \"Spotify\" toggle").unwrap(),
        Action::AppMuteToggle {
            app: "Spotify".to_string()
        }
    );
    assert_eq!(parse_action_command("quit").unwrap(), Action::AppQuit);
    assert_eq!(parse_action_command("open").unwrap(), Action::WindowShow);
    for text in [
        "status --json",
        "output list",
        "volume get",
        "profile list",
        "app list",
        "tools demo",
        "open --json",
        "unknown",
        "",
        "output set 'unterminated",
    ] {
        assert!(parse_action_command(text).is_err(), "{text}");
    }
}

#[test]
pub(super) fn wrong_usage_is_a_clap_error_with_exit_code_two() {
    for args in [
        vec!["neutrafi", "volume", "set", "101"],
        vec!["neutrafi", "volume", "set", "101", "--json"],
        vec!["neutrafi", "volume", "up", "0"],
        vec!["neutrafi", "mute", "maybe"],
        vec!["neutrafi", "app", "mute", "Spotify"],
        vec!["neutrafi", "app", "volume", "Spotify", "201"],
        vec!["neutrafi", "unknown"],
    ] {
        let error = parse(&args).expect_err("usage error");
        assert_eq!(error.exit_code(), 2, "{args:?}");
    }
}

#[test]
pub(super) fn platform_arguments_are_filtered_and_gui_launches_detected() {
    let mac = filter_platform_args(vec!["neutrafi".into(), "-psn_0_1234".into()]);
    assert_eq!(mac, vec![OsString::from("neutrafi")]);
    assert!(is_gui_invocation(&mac));
    assert!(!wants_hidden(&mac));

    let hidden = vec![OsString::from("neutrafi"), OsString::from("--hidden")];
    assert!(is_gui_invocation(&hidden));
    assert!(wants_hidden(&hidden));

    let cli = vec![OsString::from("neutrafi"), OsString::from("status")];
    assert!(!is_gui_invocation(&cli));
}

#[test]
pub(super) fn bundle_path_finds_the_enclosing_app() {
    assert_eq!(
        bundle_path(Path::new(
            "/Applications/Neutrafi.app/Contents/MacOS/neutrafi"
        )),
        Some(PathBuf::from("/Applications/Neutrafi.app"))
    );
    assert_eq!(bundle_path(Path::new("/tmp/target/debug/neutrafi")), None);

    #[cfg(unix)]
    {
        let root = std::env::temp_dir().join(format!("nf-cli-link-{}", std::process::id()));
        let program = root.join("Neutrafi.app/Contents/MacOS/neutrafi");
        std::fs::create_dir_all(program.parent().expect("folder")).expect("bundle");
        std::fs::write(&program, "").expect("program");
        let link = root.join("neutrafi");
        std::os::unix::fs::symlink(&program, &link).expect("link");
        let found = bundle_path(&link);
        let real = root.canonicalize().expect("root").join("Neutrafi.app");
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(found, Some(real));
    }
}

#[test]
pub(super) fn plain_status_uses_not_running_when_the_engine_is_stopped() {
    let stopped = serde_json::json!({
        "version": "0.1.0",
        "correction": { "enabled": true, "bypassed": false },
        "engine": { "running": false, "sampleRate": 0.0, "bufferFrames": 0, "message": "stopped" }
    });
    let lines = plain_status(&stopped).expect("plain status");
    assert!(
        lines.iter().any(|line| line == "Correction: not running"),
        "{lines:?}"
    );
    let running = serde_json::json!({
        "version": "0.1.0",
        "correction": { "enabled": true, "bypassed": true },
        "engine": { "running": true, "sampleRate": 48000.0, "bufferFrames": 256, "message": "ok" }
    });
    let lines = plain_status(&running).expect("plain status");
    assert!(
        lines.iter().any(|line| line == "Correction: on (bypassed)"),
        "{lines:?}"
    );
}

#[test]
pub(super) fn correction_change_reports_switch_and_path_separately() {
    let off = serde_json::json!({ "enabled": false, "bypassed": false, "running": false });
    assert_eq!(
        plain_correction_change(&off).unwrap(),
        vec!["Correction: off"]
    );
    let idle = serde_json::json!({ "enabled": true, "bypassed": false, "running": false });
    assert_eq!(
        plain_correction_change(&idle).unwrap(),
        vec!["Correction: not running"]
    );
    let on = serde_json::json!({ "enabled": true, "bypassed": false, "running": true });
    assert_eq!(
        plain_correction_change(&on).unwrap(),
        vec!["Correction: on"]
    );
}

#[test]
pub(super) fn status_without_a_running_app_fails_without_starting_it() {
    let root = std::env::temp_dir().join(format!("nf-cli-missing-{}", std::process::id()));
    let path = root.join("control-ipc.sock");
    let launched = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&launched);
    let error = send_with_start(
        Request::Query(Query::Status),
        path,
        false,
        Duration::from_millis(50),
        &move || {
            flag.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .expect_err("not running");
    assert_eq!(error.message, "Neutrafi is not running.");
    assert_eq!(error.exit_code(), EXIT_NOT_RUNNING);
    assert!(!launched.load(Ordering::SeqCst));
}

#[test]
pub(super) fn start_timeout_is_clear_and_calls_the_launcher_once() {
    let root = std::env::temp_dir().join(format!("nf-cli-timeout-{}", std::process::id()));
    let path = root.join("control-ipc.sock");
    let launches = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&launches);
    let error = send_with_start(
        Request::Action(Action::OutputNext),
        path,
        true,
        Duration::from_millis(30),
        &move || {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    )
    .expect_err("timeout");
    assert!(error.message.contains("did not start within"), "{error:?}");
    assert!(
        !error.message.contains("nf-cli-timeout"),
        "no socket path in the message"
    );
    assert_eq!(launches.load(Ordering::SeqCst), 1);
}
mod run_paths;
