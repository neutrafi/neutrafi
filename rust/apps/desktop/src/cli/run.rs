use super::{
    control_ipc, launch_hidden, plain_action_change, plain_app_list, plain_output_list,
    plain_profile_list, plain_status, volume_line, Action, AppCommand, ClientError, Duration,
    EffectCommand, Instant, OutputCommand, Parser, Path, PathBuf, ProfileCommand, Query, StateArg,
    Subcommand, Value, VolumeCommand,
};
use serde_json::json;

pub(super) const START_TIMEOUT: Duration = Duration::from_secs(10);
/// Exit code when the app is not running, so scripts can tell it apart from a failed action.
pub(super) const EXIT_NOT_RUNNING: i32 = 3;
pub(super) const CODE_NOT_RUNNING: &str = "not_running";
/// The app's answer when the person keeps it open at the quit confirmation.
const CODE_CANCELLED: &str = "cancelled";

/// A failed CLI request. `code` is stable for `--json` callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CliError {
    pub(crate) code: String,
    pub(crate) message: String,
}

impl CliError {
    pub(super) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }

    pub(super) fn not_running() -> Self {
        Self::new(CODE_NOT_RUNNING, "Neutrafi is not running.")
    }

    pub(super) fn exit_code(&self) -> i32 {
        if self.code == CODE_NOT_RUNNING {
            EXIT_NOT_RUNNING
        } else {
            1
        }
    }
}

impl From<ClientError> for CliError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Remote { code, message } => Self { code, message },
            ClientError::Unavailable(_) => Self::not_running(),
            ClientError::Io(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                Self::new(
                    "timeout",
                    "Neutrafi did not answer in time. If the computer shows a permission or \
                     confirmation dialog, answer it and try again.",
                )
            }
            other => Self::new("control_error", other.to_string()),
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "neutrafi",
    version,
    about = "Neutrafi global EQ desktop app and command-line control"
)]
pub struct Cli {
    #[command(subcommand)]
    pub(super) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Print the running app's status.
    ///
    /// Does not start Neutrafi; exits with code 3 if it is not running.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// List or switch the active output.
    Output {
        #[command(subcommand)]
        command: OutputCommand,
    },
    /// Read or change the active output's volume.
    Volume {
        #[command(subcommand)]
        command: VolumeCommand,
    },
    /// Mute or unmute the active output.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Mute {
        action: StateArg,
        #[arg(long)]
        json: bool,
    },
    /// Turn Neutrafi on.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    On {
        #[arg(long)]
        json: bool,
    },
    /// Turn Neutrafi off. You hear the original sound, and the app keeps running.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Off {
        #[arg(long)]
        json: bool,
    },
    /// Turn Neutrafi on or off.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Toggle {
        #[arg(long)]
        json: bool,
    },
    /// List or activate Profiles.
    Profile {
        #[command(subcommand)]
        command: ProfileCommand,
    },
    /// List or control per-app levels.
    App {
        #[command(subcommand)]
        command: AppCommand,
    },
    /// Show the running app's main window.
    ///
    /// Starts Neutrafi if it is not running.
    Open,
    /// Quit the running app.
    ///
    /// Does not start Neutrafi; exits with code 3 if it is not running. While a
    /// survey is running the app asks first: exits 1 with "cancelled" if you keep it open.
    Quit,
    /// Offline EQ and Profile file tools.
    Tools {
        #[command(subcommand)]
        command: nf_cli::ToolsCommand,
    },
    /// Set up, remove or show the Windows effect.
    Effect {
        #[command(subcommand)]
        command: EffectCommand,
    },
}

pub(crate) enum Request {
    Query(Query),
    Action(Action),
}

impl Request {
    pub(super) fn send_at(&self, path: &Path) -> Result<Value, ClientError> {
        match self {
            Self::Query(query) => control_ipc::query_at(path, *query),
            Self::Action(action) => control_ipc::action_at(path, action.clone()),
        }
    }
}

impl Command {
    /// Whether `--json` was given. Commands without the flag print plain text.
    pub(super) fn json(&self) -> bool {
        match self {
            Command::Status { json }
            | Command::Mute { json, .. }
            | Command::On { json }
            | Command::Off { json }
            | Command::Toggle { json } => *json,
            Command::Output { command } => command.json(),
            Command::Volume { command } => command.json(),
            Command::Profile { command } => command.json(),
            Command::App { command } => command.json(),
            Command::Effect { command } => command.json(),
            Command::Open | Command::Quit | Command::Tools { .. } => false,
        }
    }

    /// Map a parsed command to its action. Queries, tools and anything that is
    /// not an action are refused; shortcuts share this grammar with the CLI.
    pub(super) fn into_action(self) -> Result<Action, String> {
        match self {
            Command::Output { command } => match command {
                OutputCommand::Set { target, .. } => Ok(Action::OutputSet { target }),
                OutputCommand::Next { .. } => Ok(Action::OutputNext),
                OutputCommand::Previous { .. } => Ok(Action::OutputPrevious),
                OutputCommand::SwitchPair { .. } => Ok(Action::OutputSwitchPair),
                OutputCommand::List { .. } => Err("queries are not actions".to_string()),
            },
            Command::Volume { command } => match command {
                VolumeCommand::Set { percent, .. } => Ok(Action::VolumeSet { percent }),
                VolumeCommand::Up { step, .. } => Ok(Action::VolumeUp { step }),
                VolumeCommand::Down { step, .. } => Ok(Action::VolumeDown { step }),
                VolumeCommand::Get { .. } => Err("queries are not actions".to_string()),
            },
            Command::Mute { action, .. } => Ok(match action {
                StateArg::On => Action::MuteOn,
                StateArg::Off => Action::MuteOff,
                StateArg::Toggle => Action::MuteToggle,
            }),
            Command::On { .. } => Ok(Action::NeutrafiOn),
            Command::Off { .. } => Ok(Action::NeutrafiOff),
            Command::Toggle { .. } => Ok(Action::NeutrafiToggle),
            Command::Profile { command } => match command {
                ProfileCommand::Use { target, .. } => Ok(Action::ProfileUse { target }),
                ProfileCommand::List { .. } => Err("queries are not actions".to_string()),
            },
            Command::App { command } => match command {
                AppCommand::Volume { app, percent, .. } => Ok(Action::AppVolume { app, percent }),
                AppCommand::Mute { app, action, .. } => Ok(match action {
                    StateArg::On => Action::AppMuteOn { app },
                    StateArg::Off => Action::AppMuteOff { app },
                    StateArg::Toggle => Action::AppMuteToggle { app },
                }),
                AppCommand::List { .. } => Err("queries are not actions".to_string()),
            },
            Command::Open => Ok(Action::WindowShow),
            Command::Quit => Ok(Action::AppQuit),
            Command::Status { .. } => Err("queries are not actions".to_string()),
            Command::Tools { .. } => Err("tools are not actions".to_string()),
            Command::Effect { .. } => Err("effect commands are not actions".to_string()),
        }
    }
}

impl Cli {
    pub fn run(self) -> i32 {
        let json = self.command.json();
        match self.command {
            Command::Status { .. } => emit_query(Query::Status, json, false, plain_status),
            Command::Output {
                command: OutputCommand::List { .. },
            } => emit_query(Query::OutputList, json, true, plain_output_list),
            Command::Volume {
                command: VolumeCommand::Get { .. },
            } => volume_get(json),
            Command::Profile {
                command: ProfileCommand::List { .. },
            } => emit_query(Query::ProfileList, json, true, plain_profile_list),
            Command::App {
                command: AppCommand::List { .. },
            } => emit_query(Query::AppList, json, true, plain_app_list),
            Command::Tools { command } => match command.run() {
                Ok(()) => 0,
                Err(error) => fail(format!("{error:#}")),
            },
            Command::Effect { command } => match command.run() {
                Ok(()) => 0,
                Err(error) => emit_error(&error, json),
            },
            Command::Quit => emit_quit(),
            command => run_cli_action(command.into_action().expect("action command"), json),
        }
    }
}

/// `quit` waits for the survey dialog. If nobody answers before the control
/// reply times out, say so instead of a generic timeout: the dialog may still
/// quit the app later.
fn emit_quit() -> i32 {
    let result = send_request(Request::Action(Action::AppQuit), false).map_err(quit_failure);
    emit(result, false, |_| Ok(Vec::new()))
}

/// Replace a reply timeout during `quit` with the message that says what to do.
pub(super) fn quit_failure(error: CliError) -> CliError {
    if error.code == "timeout" {
        CliError::new(
            "quit_pending",
            "Neutrafi is still asking whether to quit; answer the dialog on the computer.",
        )
    } else {
        error
    }
}

pub(super) fn run_cli_action(action: Action, json: bool) -> i32 {
    // `quit` never starts the app, so a stopped app is simply reported.
    let allow_start = !matches!(action, Action::AppQuit);
    let plain_action = action.clone();
    emit_action(action, allow_start, json, move |value| {
        plain_action_change(&plain_action, value)
    })
}

pub(super) fn endpoint_path() -> Result<PathBuf, String> {
    control_ipc::default_socket_path()
        .ok_or_else(|| "the Neutrafi control endpoint is unavailable on this platform".to_string())
}

fn send_request(request: Request, allow_start: bool) -> Result<Value, CliError> {
    let path = endpoint_path().map_err(|message| CliError::new("unsupported", message))?;
    send_with_start(request, path, allow_start, START_TIMEOUT, &launch_hidden)
}

pub(super) fn send_with_start(
    request: Request,
    path: PathBuf,
    allow_start: bool,
    timeout: Duration,
    launcher: &dyn Fn() -> Result<(), String>,
) -> Result<Value, CliError> {
    match request.send_at(&path) {
        Ok(value) => Ok(value),
        Err(ClientError::Unavailable(_)) => {
            if !allow_start {
                return Err(CliError::not_running());
            }
            launcher().map_err(|message| CliError::new("launch_failed", message))?;
            let deadline = Instant::now() + timeout;
            loop {
                match request.send_at(&path) {
                    Ok(value) => return Ok(value),
                    Err(ClientError::Unavailable(error)) => {
                        if Instant::now() >= deadline {
                            return Err(CliError::new(
                                "start_timeout",
                                format!(
                                    "Neutrafi did not start within {} seconds ({error})",
                                    timeout.as_secs()
                                ),
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn fail(message: impl AsRef<str>) -> i32 {
    eprintln!("error: {}", message.as_ref());
    1
}

pub(super) fn print_lines(lines: Vec<String>) -> i32 {
    for line in lines {
        nf_cli::say!("{line}");
    }
    0
}

pub(super) fn print_json(value: &Value) -> i32 {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            nf_cli::say!("{text}");
            0
        }
        Err(error) => fail(format!("could not encode JSON: {error}")),
    }
}

/// With `--json` a failure is a JSON object on stdout; the exit code still says it failed.
pub(super) fn error_json(error: &CliError) -> Value {
    json!({"error": {"code": error.code, "message": error.message}})
}

fn emit_error(error: &CliError, json: bool) -> i32 {
    if json {
        print_json(&error_json(error));
    } else if error.code == CODE_CANCELLED {
        eprintln!("cancelled");
    } else {
        eprintln!("error: {}", error.message);
    }
    error.exit_code()
}

fn emit(
    result: Result<Value, CliError>,
    json: bool,
    plain: impl FnOnce(&Value) -> Result<Vec<String>, String>,
) -> i32 {
    match result {
        Ok(value) if json => print_json(&value),
        Ok(value) => match plain(&value) {
            Ok(lines) => print_lines(lines),
            Err(message) => fail(message),
        },
        Err(error) => emit_error(&error, json),
    }
}

pub(super) fn emit_query(
    query: Query,
    json: bool,
    allow_start: bool,
    plain: impl FnOnce(&Value) -> Result<Vec<String>, String>,
) -> i32 {
    emit(
        send_request(Request::Query(query), allow_start),
        json,
        plain,
    )
}

pub(super) fn emit_action(
    action: Action,
    allow_start: bool,
    json: bool,
    plain: impl FnOnce(&Value) -> Result<Vec<String>, String>,
) -> i32 {
    emit(
        send_request(Request::Action(action), allow_start),
        json,
        plain,
    )
}

pub(crate) fn volume_get(json: bool) -> i32 {
    let result =
        send_request(Request::Query(Query::Status), true).and_then(|value| volume_of(&value));
    emit(result, json, |volume| Ok(vec![volume_line(volume)]))
}

/// The volume and mute of a status report, or why they are not known.
pub(super) fn volume_of(status: &Value) -> Result<Value, CliError> {
    if let Some(reason) = status.get("outputsError").and_then(Value::as_str) {
        return Err(CliError::new("outputs.unavailable", reason));
    }
    let mut volume = status.get("volume").cloned().unwrap_or(Value::Null);
    if let Some(object) = volume.as_object_mut() {
        object.insert(
            "muted".to_string(),
            status.get("mute").cloned().unwrap_or(Value::Bool(false)),
        );
    }
    Ok(volume)
}
