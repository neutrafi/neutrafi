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

mod args;
pub use args::*;

mod run;
pub use run::*;

mod effect;
use effect::EffectCommand;

#[cfg(target_os = "linux")]
extern "C" {
    fn setsid() -> i32;
}

mod launch;
pub use launch::*;

#[cfg(windows)]
mod windows_console;

mod plain;
use plain::{
    plain_action_change, plain_app_list, plain_output_list, plain_profile_list, plain_status,
    volume_line,
};

#[cfg(test)]
mod tests;
