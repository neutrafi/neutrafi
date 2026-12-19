//! Command-to-action mapping and the offline `tools` path of `Cli::run`.
//! Nothing here touches the control socket, so no running app is needed.

use super::super::*;

#[test]
fn queries_and_tools_are_refused_as_actions() {
    let table: [(Command, &str); 6] = [
        (
            Command::Output {
                command: OutputCommand::List { json: false },
            },
            "queries are not actions",
        ),
        (
            Command::Volume {
                command: VolumeCommand::Get { json: true },
            },
            "queries are not actions",
        ),
        (
            Command::Profile {
                command: ProfileCommand::List { json: false },
            },
            "queries are not actions",
        ),
        (
            Command::App {
                command: AppCommand::List { json: false },
            },
            "queries are not actions",
        ),
        (Command::Status { json: false }, "queries are not actions"),
        (
            Command::Tools {
                command: nf_cli::ToolsCommand::Demo {
                    output: PathBuf::from("unused.wav"),
                },
            },
            "tools are not actions",
        ),
    ];
    for (command, message) in table {
        assert_eq!(command.into_action(), Err(message.to_string()));
    }
}

#[test]
fn mutating_commands_map_to_their_actions() {
    let table: [(Command, Action); 8] = [
        (
            Command::Mute {
                action: StateArg::Toggle,
                json: false,
            },
            Action::MuteToggle,
        ),
        (
            Command::Correction {
                action: StateArg::Off,
                json: false,
            },
            Action::CorrectionOff,
        ),
        (
            Command::Volume {
                command: VolumeCommand::Set {
                    percent: 40,
                    json: false,
                },
            },
            Action::VolumeSet { percent: 40 },
        ),
        (
            Command::Profile {
                command: ProfileCommand::Use {
                    target: "Desk".to_string(),
                    json: false,
                },
            },
            Action::ProfileUse {
                target: "Desk".to_string(),
            },
        ),
        (
            Command::App {
                command: AppCommand::Mute {
                    app: "Music".to_string(),
                    action: StateArg::On,
                    json: false,
                },
            },
            Action::AppMuteOn {
                app: "Music".to_string(),
            },
        ),
        (
            Command::App {
                command: AppCommand::Mute {
                    app: "Music".to_string(),
                    action: StateArg::Toggle,
                    json: false,
                },
            },
            Action::AppMuteToggle {
                app: "Music".to_string(),
            },
        ),
        (Command::Open, Action::WindowShow),
        (Command::Quit, Action::AppQuit),
    ];
    for (command, action) in table {
        assert_eq!(command.into_action(), Ok(action));
    }
}

#[test]
fn tools_subcommand_runs_offline_and_reports_failures_as_exit_codes() {
    let dir = std::env::temp_dir().join(format!("nf-cli-tools-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let demo = dir.join("demo.wav");
    let code = Cli {
        command: Command::Tools {
            command: nf_cli::ToolsCommand::Demo {
                output: demo.clone(),
            },
        },
    }
    .run();
    assert_eq!(code, 0);
    assert!(demo.exists());

    let missing = dir.join("absent-profile.json");
    let code = Cli {
        command: Command::Tools {
            command: nf_cli::ToolsCommand::Profile {
                command: nf_cli::ProfileCommand::Validate {
                    file: missing,
                    json: false,
                },
            },
        },
    }
    .run();
    assert_eq!(code, 1);
    std::fs::remove_dir_all(dir).ok();
}
