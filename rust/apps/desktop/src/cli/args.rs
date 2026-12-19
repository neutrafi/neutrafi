use super::{Action, Cli, OsString, Parser, Subcommand, ValueEnum};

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

#[derive(Debug, Subcommand)]
pub(crate) enum OutputCommand {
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
pub(crate) enum VolumeCommand {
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
pub(crate) enum ProfileCommand {
    /// List Profiles.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Activate a Profile by name or id.
    Use { target: String },
}

#[derive(Debug, Subcommand)]
pub(crate) enum AppCommand {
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
pub(crate) enum StateArg {
    On,
    Off,
    Toggle,
}

pub(super) fn parse_percent(value: &str) -> Result<u8, String> {
    let percent: u8 = value
        .parse()
        .map_err(|_| "expected a whole number from 0 to 100".to_string())?;
    if percent > 100 {
        return Err("expected a whole number from 0 to 100".to_string());
    }
    Ok(percent)
}

pub(super) fn parse_app_percent(value: &str) -> Result<u8, String> {
    let percent: u8 = value
        .parse()
        .map_err(|_| "expected a whole number from 0 to 200".to_string())?;
    if percent > 200 {
        return Err("expected a whole number from 0 to 200".to_string());
    }
    Ok(percent)
}

pub(super) fn parse_step(value: &str) -> Result<u8, String> {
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
