//! The outside world the Linux format writes need: running commands, the
//! WirePlumber config folder and the restart. Tests replace all of it.

use super::format_config::Layout;
use crate::types::DeviceError;
use std::ffi::OsStr;
use std::fmt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

/// Runs a program and returns its standard output. A non-zero exit is an error.
pub(super) trait CommandRunner: fmt::Debug + Send + Sync {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, DeviceError>;
}

#[derive(Debug)]
pub(super) struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, DeviceError> {
        let output = Command::new(program)
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    DeviceError::platform_unsupported(format!("`{program}` was not found."))
                } else {
                    DeviceError::Io(format!("could not run `{program}`: {error}"))
                }
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DeviceError::Io(format!(
                "`{program} {}` failed: {}",
                args.join(" "),
                stderr.trim()
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

/// Everything the format writes depend on outside this crate.
#[derive(Clone, Debug)]
pub(super) struct FormatEnv {
    pub(super) runner: Arc<dyn CommandRunner>,
    /// `$XDG_CONFIG_HOME`, or `$HOME/.config`. `None` when neither is set.
    pub(super) config_home: Option<PathBuf>,
    /// Pause between read-backs after a restart.
    pub(super) settle: Duration,
    /// Read-backs before a restart is reported as not taking effect.
    pub(super) attempts: u32,
}

impl Default for FormatEnv {
    fn default() -> Self {
        Self {
            runner: Arc::new(SystemRunner),
            config_home: config_home_from_env(),
            settle: Duration::from_millis(250),
            attempts: 20,
        }
    }
}

/// The XDG rule: an absolute `XDG_CONFIG_HOME`, else `$HOME/.config`.
fn config_home_from_env() -> Option<PathBuf> {
    config_home(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

fn config_home(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let xdg = xdg.map(PathBuf::from).filter(|path| path.is_absolute());
    xdg.or_else(|| home.map(|home| PathBuf::from(home).join(".config")))
}

/// The major.minor version in `wireplumber --version` output, such as
/// `Compiled with libwireplumber 0.5.21`.
pub(super) fn parse_version(output: &str) -> Option<(u32, u32)> {
    output.split_whitespace().find_map(|token| {
        let mut parts = token.split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?.parse::<u32>().ok()?;
        Some((major, minor))
    })
}

/// The config format of the installed WirePlumber.
pub(super) fn layout(runner: &dyn CommandRunner) -> Result<Layout, DeviceError> {
    let unknown = || {
        DeviceError::Unsupported(
            "Neutrafi could not read the WirePlumber version, so it cannot write the sound server's settings.".to_string(),
        )
    };
    let output = runner
        .run("wireplumber", &["--version"])
        .map_err(|_| unknown())?;
    match parse_version(&output) {
        Some((0, 4)) => Ok(Layout::Lua04),
        Some((0, minor)) if minor >= 5 => Ok(Layout::Conf05),
        Some((0, minor)) => Err(DeviceError::Unsupported(format!(
            "WirePlumber 0.{minor} is too old for Neutrafi. Use WirePlumber 0.4 or 0.5."
        ))),
        Some((major, minor)) => Err(DeviceError::Unsupported(format!(
            "Neutrafi does not support WirePlumber {major}.{minor} yet. It writes WirePlumber 0.4 and 0.5 settings."
        ))),
        None => Err(unknown()),
    }
}

/// The user's WirePlumber service, the one [`restart`] restarts.
const SERVICE: &str = "wireplumber.service";

/// Fails with a plain reason when this session has no WirePlumber service.
/// Checked before any file is written, so a change is never left unapplied.
pub(super) fn ensure_restartable(runner: &dyn CommandRunner) -> Result<(), DeviceError> {
    let load_state = runner.run(
        "systemctl",
        &["--user", "show", "-p", "LoadState", "--value", SERVICE],
    )?;
    if load_state.trim() == "loaded" {
        return Ok(());
    }
    Err(DeviceError::Unsupported(format!(
        "This session has no user service `{SERVICE}`, so Neutrafi cannot restart the sound server. Nothing was changed."
    )))
}

/// Restarts WirePlumber so it reads the file. All sound stops for a moment.
pub(super) fn restart(runner: &dyn CommandRunner) -> Result<(), DeviceError> {
    runner
        .run("systemctl", &["--user", "restart", SERVICE])
        .map(|_| ())
}

#[cfg(test)]
#[path = "tests/format_env.rs"]
mod tests;
