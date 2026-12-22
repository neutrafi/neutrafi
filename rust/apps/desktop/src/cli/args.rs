use super::{Action, Cli, OsString, Parser, Subcommand, ValueEnum};
use clap::{CommandFactory, FromArgMatches};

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
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Switch output by name or id.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Set {
        target: String,
        #[arg(long)]
        json: bool,
    },
    /// Switch to the next connected output, wrapping around.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Next {
        #[arg(long)]
        json: bool,
    },
    /// Switch to the previous connected output, wrapping around.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Previous {
        #[arg(long)]
        json: bool,
    },
    /// Switch between the two outputs of the compare pair.
    ///
    /// Choose the pair in Outputs, under Routes & Compare.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    SwitchPair {
        #[arg(long)]
        json: bool,
    },
}

impl OutputCommand {
    pub(super) fn json(&self) -> bool {
        match self {
            Self::List { json }
            | Self::Set { json, .. }
            | Self::Next { json }
            | Self::Previous { json }
            | Self::SwitchPair { json } => *json,
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum VolumeCommand {
    /// Print the active output's volume and mute state.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Get {
        #[arg(long)]
        json: bool,
    },
    /// Set volume from 0 to 100.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Set {
        #[arg(value_parser = parse_percent)]
        percent: u8,
        #[arg(long)]
        json: bool,
    },
    /// Raise volume by `step` percentage points (default 2).
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Up {
        #[arg(value_parser = parse_step)]
        step: Option<u8>,
        #[arg(long)]
        json: bool,
    },
    /// Lower volume by `step` percentage points (default 2).
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Down {
        #[arg(value_parser = parse_step)]
        step: Option<u8>,
        #[arg(long)]
        json: bool,
    },
}

impl VolumeCommand {
    pub(super) fn json(&self) -> bool {
        match self {
            Self::Get { json }
            | Self::Set { json, .. }
            | Self::Up { json, .. }
            | Self::Down { json, .. } => *json,
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum ProfileCommand {
    /// List Profiles.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Activate a Profile by name or id.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Use {
        target: String,
        #[arg(long)]
        json: bool,
    },
}

impl ProfileCommand {
    pub(super) fn json(&self) -> bool {
        match self {
            Self::List { json } | Self::Use { json, .. } => *json,
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum AppCommand {
    /// List configured apps.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Set an app's level from 0 to 200.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Volume {
        app: String,
        #[arg(value_parser = parse_app_percent)]
        percent: u8,
        #[arg(long)]
        json: bool,
    },
    /// Mute, unmute or toggle an app.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Mute {
        app: String,
        action: StateArg,
        #[arg(long)]
        json: bool,
    },
}

impl AppCommand {
    pub(super) fn json(&self) -> bool {
        match self {
            Self::List { json } | Self::Volume { json, .. } | Self::Mute { json, .. } => *json,
        }
    }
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

/// The help texts say "tray"; a Mac has a menu bar.
fn name_the_menu_bar(command: clap::Command) -> clap::Command {
    let long = command
        .get_long_about()
        .map(|text| text.to_string().replace("in the tray", "in the menu bar"));
    let command = match long {
        Some(text) => command.long_about(text),
        None => command,
    };
    command.mut_subcommands(name_the_menu_bar)
}

pub fn try_parse_from(args: Vec<OsString>) -> Result<Cli, clap::Error> {
    let mut command = Cli::command();
    if cfg!(target_os = "macos") {
        command = name_the_menu_bar(command);
    }
    Cli::from_arg_matches(&command.try_get_matches_from(args)?)
}
