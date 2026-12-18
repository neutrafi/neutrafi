//! The `neutrafi` command-line interface. Arguments are parsed before Tauri
//! starts, so CLI commands run headless over SSH and return quickly. With no
//! arguments (or `--hidden`) the same program starts the desktop app.

use crate::control_actions::{Action, Query};
use crate::control_ipc::{self, ClientError};
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};
use std::time::{Duration, Instant};

/// Parse the command part of a `[shortcuts]` entry with the same CLI grammar.
pub(crate) fn parse_action_command(input: &str) -> Result<Action, String> {
    let mut parts = shlex::split(input)
        .ok_or_else(|| "could not parse the command: check the quotes".to_string())?;
    if parts.is_empty() {
        return Err("a shortcut needs a command".to_string());
    }
    parts.insert(0, "neutrafi".to_string());
    let cli = Cli::try_parse_from(parts).map_err(|error| {
        error
            .to_string()
            .lines()
            .next()
            .unwrap_or("invalid command")
            .trim_start_matches("error: ")
            .to_string()
    })?;
    cli.command.into_action()
}

const START_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(target_os = "linux")]
extern "C" {
    fn setsid() -> i32;
}

#[derive(Debug, Parser)]
#[command(
    name = "neutrafi",
    version,
    about = "Neutrafi global EQ desktop app and command-line control"
)]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print the running app's status.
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
    Mute { action: StateArg },
    /// Turn Correction on, off or toggle it.
    Correction { action: StateArg },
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
    Open,
    /// Quit the running app.
    Quit,
    /// Offline EQ and Profile file tools.
    Tools {
        #[command(subcommand)]
        command: nf_cli::ToolsCommand,
    },
}

#[derive(Debug, Subcommand)]
enum OutputCommand {
    /// List connected outputs in backend order.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Switch output by name or id.
    Set { target: String },
    /// Switch to the next connected output, wrapping around.
    Next,
    /// Switch to the previous connected output, wrapping around.
    Previous,
}

#[derive(Debug, Subcommand)]
enum VolumeCommand {
    /// Print the active output's volume and mute state.
    Get {
        #[arg(long)]
        json: bool,
    },
    /// Set volume from 0 to 100.
    Set {
        #[arg(value_parser = parse_percent)]
        percent: u8,
    },
    /// Raise volume by `step` percentage points (default 2).
    Up {
        #[arg(value_parser = parse_step)]
        step: Option<u8>,
    },
    /// Lower volume by `step` percentage points (default 2).
    Down {
        #[arg(value_parser = parse_step)]
        step: Option<u8>,
    },
}

#[derive(Debug, Subcommand)]
enum ProfileCommand {
    /// List Profiles.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Activate a Profile by name or id.
    Use { target: String },
}

#[derive(Debug, Subcommand)]
enum AppCommand {
    /// List configured apps.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Set an app's level from 0 to 200.
    Volume {
        app: String,
        #[arg(value_parser = parse_app_percent)]
        percent: u8,
    },
    /// Mute, unmute or toggle an app.
    Mute { app: String, action: StateArg },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum StateArg {
    On,
    Off,
    Toggle,
}

fn parse_percent(value: &str) -> Result<u8, String> {
    let percent: u8 = value
        .parse()
        .map_err(|_| "expected a whole number from 0 to 100".to_string())?;
    if percent > 100 {
        return Err("expected a whole number from 0 to 100".to_string());
    }
    Ok(percent)
}

fn parse_app_percent(value: &str) -> Result<u8, String> {
    let percent: u8 = value
        .parse()
        .map_err(|_| "expected a whole number from 0 to 200".to_string())?;
    if percent > 200 {
        return Err("expected a whole number from 0 to 200".to_string());
    }
    Ok(percent)
}

fn parse_step(value: &str) -> Result<u8, String> {
    let step: u8 = value
        .parse()
        .map_err(|_| "expected a whole number from 1 to 100".to_string())?;
    if step == 0 || step > 100 {
        return Err("expected a whole number from 1 to 100".to_string());
    }
    Ok(step)
}

/// Drop GUI-only arguments the OS passes at launch, such as macOS `-psn_`.
pub fn filter_platform_args(args: Vec<OsString>) -> Vec<OsString> {
    let mut args = args.into_iter();
    let Some(program) = args.next() else {
        return Vec::new();
    };
    let mut filtered = vec![program];
    for arg in args {
        if arg.to_string_lossy().starts_with("-psn_") {
            continue;
        }
        filtered.push(arg);
    }
    filtered
}

/// True when this launch should start the desktop app rather than run a CLI
/// command. `--hidden` is the internal tray-only launch.
pub fn is_gui_invocation(args: &[OsString]) -> bool {
    args.len() <= 1 || (args.len() == 2 && args[1] == "--hidden")
}

pub fn wants_hidden(args: &[OsString]) -> bool {
    args.iter().skip(1).any(|arg| arg == "--hidden")
}

pub fn try_parse_from(args: Vec<OsString>) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(args)
}

/// Attach to the parent console on Windows release builds so CLI output shows
/// up in cmd and PowerShell while redirected output and pipes keep working.
pub fn attach_console() {
    #[cfg(windows)]
    windows_console::attach_parent_console();
}

#[cfg(windows)]
mod windows_console {
    use windows_sys::Win32::Foundation::{
        SetHandleInformation, GENERIC_WRITE, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE,
    };

    fn missing(handle: HANDLE) -> bool {
        handle.is_null() || handle == INVALID_HANDLE_VALUE
    }

    fn open_console_output() -> HANDLE {
        let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        // SAFETY: `name` is a NUL-terminated UTF-16 buffer that lives for the call. CreateFileW
        // documents null security attributes and a null template handle as valid with
        // OPEN_EXISTING. The result is returned as-is; callers check it with missing().
        unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        }
    }

    /// Keep our output out of the app we start. It would hold the caller's
    /// pipe open, so a script that captures the output waits until the app quits.
    pub fn keep_output_handles_private() {
        for id in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: `id` is one of the two standard-handle constants. GetStdHandle returns a
            // handle or NULL/INVALID, and only a valid one reaches SetHandleInformation. Clearing
            // HANDLE_FLAG_INHERIT changes only inheritance, not ownership.
            unsafe {
                let handle = GetStdHandle(id);
                if !missing(handle) {
                    SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
    }

    pub fn attach_parent_console() {
        // SAFETY: GetStdHandle takes a standard-handle constant and returns a handle that is only
        // tested (by missing), never closed here.
        let out_missing = unsafe { missing(GetStdHandle(STD_OUTPUT_HANDLE)) };
        // SAFETY: GetStdHandle takes a standard-handle constant and returns a handle that is only
        // tested (by missing), never closed here.
        let err_missing = unsafe { missing(GetStdHandle(STD_ERROR_HANDLE)) };
        if !out_missing && !err_missing {
            // Both handles are inherited: a pipe, a redirected file, or an
            // already attached console. Leave them untouched.
            return;
        }
        // SAFETY: AttachConsole takes a documented constant (ATTACH_PARENT_PROCESS) and no
        // pointers. On failure we return and leave the standard handles as they were.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
            return;
        }
        if out_missing {
            let handle = open_console_output();
            if !missing(handle) {
                // SAFETY: `handle` came from CreateFileW and passed the missing() check.
                // SetStdHandle stores it without taking ownership; the handle stays open for the
                // life of the process on purpose.
                unsafe {
                    SetStdHandle(STD_OUTPUT_HANDLE, handle);
                }
            }
        }
        if err_missing {
            let handle = open_console_output();
            if !missing(handle) {
                // SAFETY: `handle` came from CreateFileW and passed the missing() check.
                // SetStdHandle stores it without taking ownership; the handle stays open for the
                // life of the process on purpose.
                unsafe {
                    SetStdHandle(STD_ERROR_HANDLE, handle);
                }
            }
        }
    }
}

enum Request {
    Query(Query),
    Action(Action),
}

impl Request {
    fn send_at(&self, path: &Path) -> Result<Value, ClientError> {
        match self {
            Self::Query(query) => control_ipc::query_at(path, *query),
            Self::Action(action) => control_ipc::action_at(path, action.clone()),
        }
    }
}

impl Command {
    /// Map a parsed command to its action. Queries, tools and anything that is
    /// not an action are refused; shortcuts share this grammar with the CLI.
    fn into_action(self) -> Result<Action, String> {
        match self {
            Command::Output { command } => match command {
                OutputCommand::Set { target } => Ok(Action::OutputSet { target }),
                OutputCommand::Next => Ok(Action::OutputNext),
                OutputCommand::Previous => Ok(Action::OutputPrevious),
                OutputCommand::List { .. } => Err("queries are not actions".to_string()),
            },
            Command::Volume { command } => match command {
                VolumeCommand::Set { percent } => Ok(Action::VolumeSet { percent }),
                VolumeCommand::Up { step } => Ok(Action::VolumeUp { step }),
                VolumeCommand::Down { step } => Ok(Action::VolumeDown { step }),
                VolumeCommand::Get { .. } => Err("queries are not actions".to_string()),
            },
            Command::Mute { action } => Ok(match action {
                StateArg::On => Action::MuteOn,
                StateArg::Off => Action::MuteOff,
                StateArg::Toggle => Action::MuteToggle,
            }),
            Command::Correction { action } => Ok(match action {
                StateArg::On => Action::CorrectionOn,
                StateArg::Off => Action::CorrectionOff,
                StateArg::Toggle => Action::CorrectionToggle,
            }),
            Command::Profile { command } => match command {
                ProfileCommand::Use { target } => Ok(Action::ProfileUse { target }),
                ProfileCommand::List { .. } => Err("queries are not actions".to_string()),
            },
            Command::App { command } => match command {
                AppCommand::Volume { app, percent } => Ok(Action::AppVolume { app, percent }),
                AppCommand::Mute { app, action } => Ok(match action {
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
        }
    }
}

impl Cli {
    pub fn run(self) -> i32 {
        match self.command {
            Command::Status { json } => emit_query(Query::Status, json, false, plain_status),
            Command::Output { command } => match command {
                OutputCommand::List { json } => {
                    emit_query(Query::OutputList, json, true, plain_output_list)
                }
                command => run_cli_action(
                    Command::Output { command }
                        .into_action()
                        .expect("action command"),
                ),
            },
            Command::Volume { command } => match command {
                VolumeCommand::Get { json } => volume_get(json),
                command => run_cli_action(
                    Command::Volume { command }
                        .into_action()
                        .expect("action command"),
                ),
            },
            Command::Mute { action } => run_cli_action(
                Command::Mute { action }
                    .into_action()
                    .expect("action command"),
            ),
            Command::Correction { action } => run_cli_action(
                Command::Correction { action }
                    .into_action()
                    .expect("action command"),
            ),
            Command::Profile { command } => match command {
                ProfileCommand::List { json } => {
                    emit_query(Query::ProfileList, json, true, plain_profile_list)
                }
                command => run_cli_action(
                    Command::Profile { command }
                        .into_action()
                        .expect("action command"),
                ),
            },
            Command::App { command } => match command {
                AppCommand::List { json } => emit_query(Query::AppList, json, true, plain_app_list),
                command => run_cli_action(
                    Command::App { command }
                        .into_action()
                        .expect("action command"),
                ),
            },
            Command::Open => run_cli_action(Command::Open.into_action().expect("action command")),
            Command::Quit => run_cli_action(Command::Quit.into_action().expect("action command")),
            Command::Tools { command } => match command.run() {
                Ok(()) => 0,
                Err(error) => fail(format!("{error:#}")),
            },
        }
    }
}

fn run_cli_action(action: Action) -> i32 {
    match action {
        Action::AppQuit => emit_action(action, false, |_| Ok(Vec::new())),
        Action::WindowShow => emit_action(action, true, |_| Ok(Vec::new())),
        action => {
            let plain_action = action.clone();
            emit_action(action, true, move |value| {
                plain_action_change(&plain_action, value)
            })
        }
    }
}

fn plain_action_change(action: &Action, value: &Value) -> Result<Vec<String>, String> {
    match action {
        Action::OutputSet { .. } | Action::OutputNext | Action::OutputPrevious => {
            plain_output_change(value)
        }
        Action::VolumeSet { .. } | Action::VolumeUp { .. } | Action::VolumeDown { .. } => {
            plain_volume_change(value)
        }
        Action::MuteOn | Action::MuteOff | Action::MuteToggle => plain_mute_change(value),
        Action::CorrectionOn | Action::CorrectionOff | Action::CorrectionToggle => {
            plain_correction_change(value)
        }
        Action::ProfileUse { .. } => plain_profile_change(value),
        Action::AppVolume { app, .. } => plain_app_change(value, app, true),
        Action::AppMuteOn { app } | Action::AppMuteOff { app } | Action::AppMuteToggle { app } => {
            plain_app_change(value, app, false)
        }
        Action::WindowShow | Action::AppQuit => Ok(Vec::new()),
    }
}

fn endpoint_path() -> Result<PathBuf, String> {
    control_ipc::default_socket_path()
        .ok_or_else(|| "the Neutrafi control endpoint is unavailable on this platform".to_string())
}

fn send_with_start(
    request: Request,
    path: PathBuf,
    allow_start: bool,
    timeout: Duration,
    launcher: &dyn Fn() -> Result<(), String>,
) -> Result<Value, String> {
    match request.send_at(&path) {
        Ok(value) => Ok(value),
        Err(ClientError::Unavailable(_)) => {
            if !allow_start {
                return Err("Neutrafi is not running.".to_string());
            }
            launcher()?;
            let deadline = Instant::now() + timeout;
            loop {
                match request.send_at(&path) {
                    Ok(value) => return Ok(value),
                    Err(ClientError::Unavailable(error)) => {
                        if Instant::now() >= deadline {
                            return Err(format!(
                                "Neutrafi did not start within {} seconds (control socket `{}` is not ready: {error})",
                                timeout.as_secs(),
                                path.display()
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(error) => return Err(error.to_string()),
                }
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

fn fail(message: impl AsRef<str>) -> i32 {
    eprintln!("error: {}", message.as_ref());
    1
}

fn print_lines(lines: Vec<String>) -> i32 {
    for line in lines {
        println!("{line}");
    }
    0
}

fn print_json(value: &Value) -> i32 {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(error) => fail(format!("could not encode JSON: {error}")),
    }
}

fn emit_query(
    query: Query,
    json: bool,
    allow_start: bool,
    plain: impl FnOnce(&Value) -> Result<Vec<String>, String>,
) -> i32 {
    let path = match endpoint_path() {
        Ok(path) => path,
        Err(message) => return fail(message),
    };
    match send_with_start(
        Request::Query(query),
        path,
        allow_start,
        START_TIMEOUT,
        &launch_hidden,
    ) {
        Ok(value) => {
            if json {
                print_json(&value)
            } else {
                match plain(&value) {
                    Ok(lines) => print_lines(lines),
                    Err(message) => fail(message),
                }
            }
        }
        Err(message) => fail(message),
    }
}

fn emit_action(
    action: Action,
    allow_start: bool,
    plain: impl FnOnce(&Value) -> Result<Vec<String>, String>,
) -> i32 {
    let path = match endpoint_path() {
        Ok(path) => path,
        Err(message) => return fail(message),
    };
    match send_with_start(
        Request::Action(action),
        path,
        allow_start,
        START_TIMEOUT,
        &launch_hidden,
    ) {
        Ok(value) => match plain(&value) {
            Ok(lines) => print_lines(lines),
            Err(message) => fail(message),
        },
        Err(message) => fail(message),
    }
}

fn value_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn named_line(label: &str, value: Option<&Value>, none: &str) -> String {
    match value.and_then(Value::as_object) {
        Some(object) => {
            let name = object
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let id = object.get("id").and_then(Value::as_str).unwrap_or("");
            format!("{label}: {name} ({id})")
        }
        None => format!("{label}: {none}"),
    }
}

fn volume_line(value: &Value) -> String {
    let level = value.get("level").and_then(Value::as_f64).unwrap_or(0.0);
    let percent = (level.clamp(0.0, 1.0) * 100.0).round() as i64;
    let path = value_str(value, "path").unwrap_or("unknown");
    let muted = value.get("muted").and_then(Value::as_bool).unwrap_or(false);
    let suffix = if muted { " - muted" } else { "" };
    format!("Volume: {percent}% ({path}){suffix}")
}

fn plain_status(value: &Value) -> Result<Vec<String>, String> {
    let version = value_str(value, "version").unwrap_or("unknown");
    let volume = value.get("volume").map(volume_line).unwrap_or_default();
    let mute = if value.get("mute").and_then(Value::as_bool).unwrap_or(false) {
        "on"
    } else {
        "off"
    };
    let engine_object = value.get("engine").and_then(Value::as_object);
    let engine_running = engine_object
        .and_then(|engine| engine.get("running"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let correction = value
        .get("correction")
        .and_then(Value::as_object)
        .map(|correction| {
            let enabled = correction
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let bypassed = correction
                .get("bypassed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !enabled {
                return "off".to_string();
            }
            if !engine_running {
                return "Not running".to_string();
            }
            let mut text = "on".to_string();
            if bypassed {
                text.push_str(" (bypassed)");
            }
            text
        })
        .unwrap_or_else(|| "off".to_string());
    let engine = engine_object
        .map(|engine| {
            let rate = engine
                .get("sampleRate")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let frames = engine
                .get("bufferFrames")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let message = engine.get("message").and_then(Value::as_str).unwrap_or("");
            let latency_ms = engine
                .get("latencyMs")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let latency = if latency_ms > 0.0 {
                format!(" - {latency_ms:.1} ms latency")
            } else {
                String::new()
            };
            format!(
                "{} - {rate:.0} Hz, {frames} frames{latency} - {message}",
                if engine_running { "running" } else { "stopped" }
            )
        })
        .unwrap_or_else(|| "unknown".to_string());
    Ok(vec![
        format!("Neutrafi {version}"),
        named_line("Output", value.get("output"), "none"),
        volume,
        format!("Mute: {mute}"),
        format!("Correction: {correction}"),
        named_line("Active profile", value.get("activeProfile"), "none"),
        format!("Engine: {engine}"),
    ])
}

fn volume_get(json: bool) -> i32 {
    let path = match endpoint_path() {
        Ok(path) => path,
        Err(message) => return fail(message),
    };
    match send_with_start(
        Request::Query(Query::Status),
        path,
        true,
        START_TIMEOUT,
        &launch_hidden,
    ) {
        Ok(value) => {
            if json {
                let mut object = value
                    .get("volume")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                object.insert(
                    "muted".to_string(),
                    value.get("mute").cloned().unwrap_or(Value::Bool(false)),
                );
                print_json(&Value::Object(object))
            } else {
                let mut volume = value.get("volume").cloned().unwrap_or(Value::Null);
                if let Some(object) = volume.as_object_mut() {
                    object.insert(
                        "muted".to_string(),
                        value.get("mute").cloned().unwrap_or(Value::Bool(false)),
                    );
                }
                print_lines(vec![volume_line(&volume)])
            }
        }
        Err(message) => fail(message),
    }
}

fn plain_output_list(value: &Value) -> Result<Vec<String>, String> {
    let outputs = value
        .get("outputs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if outputs.is_empty() {
        return Ok(vec!["No connected outputs.".to_string()]);
    }
    Ok(outputs
        .iter()
        .map(|output| {
            let active = output
                .get("active")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let name = value_str(output, "name").unwrap_or("unknown");
            let id = value_str(output, "id").unwrap_or("");
            format!("{} {name} ({id})", if active { "*" } else { " " })
        })
        .collect())
}

fn plain_output_change(value: &Value) -> Result<Vec<String>, String> {
    Ok(vec![named_line("Output", value.get("output"), "none")])
}

fn plain_volume_change(value: &Value) -> Result<Vec<String>, String> {
    Ok(vec![volume_line(value)])
}

fn plain_mute_change(value: &Value) -> Result<Vec<String>, String> {
    let muted = value.get("muted").and_then(Value::as_bool).unwrap_or(false);
    Ok(vec![format!("Mute: {}", if muted { "on" } else { "off" })])
}

fn plain_correction_change(value: &Value) -> Result<Vec<String>, String> {
    let enabled = value
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let bypassed = value
        .get("bypassed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let running = value
        .get("running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !enabled {
        return Ok(vec!["Correction: off".to_string()]);
    }
    if !running {
        return Ok(vec!["Correction: Not running".to_string()]);
    }
    let mut text = "Correction: on".to_string();
    if bypassed {
        text.push_str(" (bypassed)");
    }
    Ok(vec![text])
}

fn plain_profile_list(value: &Value) -> Result<Vec<String>, String> {
    let profiles = value
        .get("profiles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if profiles.is_empty() {
        return Ok(vec!["No profiles.".to_string()]);
    }
    let active = value_str(value, "activeId");
    Ok(profiles
        .iter()
        .map(|profile| {
            let id = value_str(profile, "id").unwrap_or("");
            let name = value_str(profile, "name").unwrap_or("unknown");
            let kind = value_str(profile, "kind").unwrap_or("");
            let meta = value_str(profile, "meta").unwrap_or("");
            let marker = if active == Some(id) { "*" } else { " " };
            format!("{marker} {name} ({id}) - {kind}, {meta}")
        })
        .collect())
}

fn plain_profile_change(value: &Value) -> Result<Vec<String>, String> {
    Ok(vec![named_line(
        "Active profile",
        value.get("profile"),
        "none",
    )])
}

fn plain_app_list(value: &Value) -> Result<Vec<String>, String> {
    let apps = value
        .get("apps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut lines = Vec::new();
    if apps.is_empty() {
        lines.push("No apps configured.".to_string());
    }
    for app in apps {
        let id = value_str(&app, "id").unwrap_or("");
        let name = value_str(&app, "name").unwrap_or("unknown");
        let level = app.get("level").and_then(Value::as_u64).unwrap_or(0);
        let muted = app.get("muted").and_then(Value::as_bool).unwrap_or(false);
        let status = value_str(&app, "status").unwrap_or("");
        lines.push(format!(
            "{name} ({id}): {level}%{} [{status}]",
            if muted { " muted" } else { "" }
        ));
    }
    if !value
        .get("perAppVolume")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        if let Some(detail) = value_str(value, "detail") {
            lines.push(format!("Per-app volume: unavailable - {detail}"));
        }
    }
    Ok(lines)
}

fn plain_app_change(
    value: &Value,
    target: &str,
    volume_command: bool,
) -> Result<Vec<String>, String> {
    let Some(app) = value.get("app").and_then(Value::as_object) else {
        return Ok(vec![if volume_command {
            format!("{target}: volume set.")
        } else {
            format!("{target}: mute changed.")
        }]);
    };
    let name = app.get("name").and_then(Value::as_str).unwrap_or(target);
    let id = app.get("id").and_then(Value::as_str).unwrap_or("");
    if volume_command {
        let level = app.get("level").and_then(Value::as_u64).unwrap_or(0);
        Ok(vec![format!("{name} ({id}): volume {level}%")])
    } else {
        let muted = app.get("muted").and_then(Value::as_bool).unwrap_or(false);
        Ok(vec![format!(
            "{name} ({id}): mute {}",
            if muted { "on" } else { "off" }
        )])
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn bundle_path(executable: &Path) -> Option<PathBuf> {
    executable
        .ancestors()
        .find(|ancestor| {
            ancestor
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        })
        .map(Path::to_path_buf)
}

/// Start the desktop app hidden in the tray and detached from this terminal.
pub fn launch_hidden() -> Result<(), String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("could not find the Neutrafi executable: {error}"))?;
    #[cfg(target_os = "macos")]
    {
        if let Some(bundle) = bundle_path(&executable) {
            let status = ProcessCommand::new("/usr/bin/open")
                .arg("-g")
                .arg(&bundle)
                .arg("--args")
                .arg("--hidden")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|error| format!("could not start Neutrafi with open: {error}"))?;
            if !status.success() {
                return Err(format!(
                    "`/usr/bin/open` failed to start `{}` ({status})",
                    bundle.display()
                ));
            }
            return Ok(());
        }
        ProcessCommand::new(&executable)
            .arg("--hidden")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("could not start Neutrafi: {error}"))?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let mut command = ProcessCommand::new(&executable);
        command
            .arg("--hidden")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: `pre_exec` runs the closure in the forked child before `exec`,
        // where only async-signal-safe calls are allowed. `setsid` is
        // async-signal-safe, and the closure does not allocate on either path:
        // `last_os_error` only reads errno. It captures nothing, so it borrows
        // no parent state that could be invalid in the child.
        unsafe {
            command.pre_exec(|| {
                if setsid() == -1 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
        command
            .spawn()
            .map_err(|error| format!("could not start Neutrafi: {error}"))?;
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        windows_console::keep_output_handles_private();
        ProcessCommand::new(&executable)
            .arg("--hidden")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map_err(|error| format!("could not start Neutrafi: {error}"))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        ProcessCommand::new(&executable)
            .arg("--hidden")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("could not start Neutrafi: {error}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        try_parse_from(args.iter().map(OsString::from).collect())
    }

    #[test]
    fn parses_every_cli_command() {
        assert!(matches!(
            parse(&["neutrafi", "status", "--json"]).unwrap().command,
            Command::Status { json: true }
        ));
        assert!(matches!(
            parse(&["neutrafi", "output", "next"]).unwrap().command,
            Command::Output {
                command: OutputCommand::Next
            }
        ));
        assert!(matches!(
            parse(&["neutrafi", "output", "previous"]).unwrap().command,
            Command::Output {
                command: OutputCommand::Previous
            }
        ));
        assert!(matches!(
            parse(&["neutrafi", "output", "set", "Desk DAC"]).unwrap().command,
            Command::Output {
                command: OutputCommand::Set { ref target }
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
                command: VolumeCommand::Set { percent: 42 }
            }
        ));
        assert!(matches!(
            parse(&["neutrafi", "volume", "up"]).unwrap().command,
            Command::Volume {
                command: VolumeCommand::Up { step: None }
            }
        ));
        assert!(matches!(
            parse(&["neutrafi", "volume", "down", "5"]).unwrap().command,
            Command::Volume {
                command: VolumeCommand::Down { step: Some(5) }
            }
        ));
        assert!(matches!(
            parse(&["neutrafi", "mute", "on"]).unwrap().command,
            Command::Mute {
                action: StateArg::On
            }
        ));
        assert!(matches!(
            parse(&["neutrafi", "correction", "toggle"])
                .unwrap()
                .command,
            Command::Correction {
                action: StateArg::Toggle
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
    fn parses_shortcut_action_commands_with_quotes_and_refuses_the_rest() {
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
    fn wrong_usage_is_a_clap_error_with_exit_code_two() {
        for args in [
            vec!["neutrafi", "volume", "set", "101"],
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
    fn platform_arguments_are_filtered_and_gui_launches_detected() {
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
    fn bundle_path_finds_the_enclosing_app() {
        assert_eq!(
            bundle_path(Path::new(
                "/Applications/Neutrafi.app/Contents/MacOS/neutrafi"
            )),
            Some(PathBuf::from("/Applications/Neutrafi.app"))
        );
        assert_eq!(bundle_path(Path::new("/tmp/target/debug/neutrafi")), None);
    }

    #[test]
    fn plain_status_uses_not_running_when_the_engine_is_stopped() {
        let stopped = serde_json::json!({
            "version": "0.1.0",
            "correction": { "enabled": true, "bypassed": false },
            "engine": { "running": false, "sampleRate": 0.0, "bufferFrames": 0, "message": "stopped" }
        });
        let lines = plain_status(&stopped).expect("plain status");
        assert!(
            lines.iter().any(|line| line == "Correction: Not running"),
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
    fn correction_change_reports_switch_and_path_separately() {
        let off = serde_json::json!({ "enabled": false, "bypassed": false, "running": false });
        assert_eq!(
            plain_correction_change(&off).unwrap(),
            vec!["Correction: off"]
        );
        let idle = serde_json::json!({ "enabled": true, "bypassed": false, "running": false });
        assert_eq!(
            plain_correction_change(&idle).unwrap(),
            vec!["Correction: Not running"]
        );
        let on = serde_json::json!({ "enabled": true, "bypassed": false, "running": true });
        assert_eq!(
            plain_correction_change(&on).unwrap(),
            vec!["Correction: on"]
        );
    }

    #[test]
    fn status_without_a_running_app_fails_without_starting_it() {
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
        assert_eq!(error, "Neutrafi is not running.");
        assert!(!launched.load(Ordering::SeqCst));
    }

    #[test]
    fn start_timeout_is_clear_and_calls_the_launcher_once() {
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
        assert!(error.contains("did not start within"), "{error}");
        assert_eq!(launches.load(Ordering::SeqCst), 1);
    }
}
