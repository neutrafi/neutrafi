//! The outside world the Linux format writes need: running commands, the
//! WirePlumber config folder and the restart. Tests replace all of it.

use super::format_config::Layout;
use crate::types::DeviceError;
use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

/// How long a program may take. A sound server that hangs accepts the connection
/// and never answers, and the app must not wait for it for ever.
pub(super) const ANSWER_LIMIT: Duration = Duration::from_secs(5);

/// Runs a program to its end and returns what it wrote. A program that takes
/// longer than `limit` is ended, and that is an error.
pub(super) fn output_within(command: &mut Command, limit: Duration) -> io::Result<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Both pipes are read while the program runs: `pw-dump` writes more than a
    // pipe holds. They end when the program does.
    let stdout = read_all(child.stdout.take());
    let stderr = read_all(child.stderr.take());
    let written = stdout.recv_timeout(limit);
    let Ok(stdout) = written else {
        let _ = child.kill();
        let _ = child.wait();
        let seconds = limit.as_secs();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("no answer in {seconds} s"),
        ));
    };
    Ok(Output {
        status: child.wait()?,
        stdout: stdout?,
        stderr: stderr.recv().unwrap_or_else(|_| Ok(Vec::new()))?,
    })
}

fn read_all(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<io::Result<Vec<u8>>> {
    let (done, bytes) = mpsc::channel();
    thread::spawn(move || {
        let mut read = Vec::new();
        let result = pipe.map_or(Ok(0), |mut pipe| pipe.read_to_end(&mut read));
        let _ = done.send(result.map(|_| read));
    });
    bytes
}

/// Runs a program and returns its standard output. A non-zero exit is an error.
pub(super) trait CommandRunner: fmt::Debug + Send + Sync {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, DeviceError>;
}

#[derive(Debug)]
pub(super) struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, DeviceError> {
        let mut command = Command::new(program);
        command.args(args).env("LC_ALL", "C");
        let output = output_within(&mut command, ANSWER_LIMIT).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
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
