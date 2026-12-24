use super::CliError;
use clap::Subcommand;

/// The Windows effect: the part of Neutrafi that Windows loads into its audio service.
#[derive(Debug, Subcommand)]
pub(crate) enum EffectCommand {
    /// Set up the Windows effect on every output, or on one with `--output`.
    ///
    /// Windows only. Needs an administrator prompt. Backs up each output's
    /// settings first; a second run keeps that backup.
    Setup {
        /// Endpoint ID of one output, as `effect status` prints it.
        #[arg(long)]
        output: Option<String>,
    },
    /// Restore every output and remove the Windows effect.
    ///
    /// Windows only. Needs an administrator prompt.
    Remove,
    /// Show which outputs have the Windows effect and what the maker set.
    ///
    /// Windows only. Does not need an administrator prompt.
    Status {
        #[arg(long)]
        json: bool,
    },
}

impl EffectCommand {
    pub(super) fn json(&self) -> bool {
        matches!(self, Self::Status { json: true })
    }

    pub(super) fn run(self) -> Result<(), CliError> {
        run_platform(self)
    }
}

#[cfg(not(windows))]
fn run_platform(_command: EffectCommand) -> Result<(), CliError> {
    let message = nf_audio_windows::EffectError::NotWindows.to_string();
    Err(CliError::new("unsupported", message))
}

#[cfg(windows)]
fn run_platform(command: EffectCommand) -> Result<(), CliError> {
    use nf_audio_windows::native::{paths, WindowsHost};
    use nf_audio_windows::{remove, render_text, setup, status};

    let failed = |message: String| CliError::new("effect_failed", message);
    let install_dir = match std::env::current_exe() {
        Ok(exe) => exe
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default(),
        Err(error) => {
            return Err(failed(format!(
                "Could not find the Neutrafi program folder: {error}"
            )));
        }
    };
    let paths = paths(&install_dir, env!("CARGO_PKG_VERSION"));
    let log = paths.log_file().display().to_string();
    let mut host = WindowsHost;
    match command {
        EffectCommand::Setup { output } => {
            let report = setup(&mut host, &paths, output.as_deref())
                .map_err(|error| failed(failure_text(&error, &log)))?;
            let names: Vec<String> = report
                .outputs
                .iter()
                .map(|output| output.name.clone())
                .collect();
            if names.is_empty() {
                nf_cli::say!("Windows effect set up. No render outputs were found.");
            } else {
                nf_cli::say!(
                    "Windows effect set up on {}: {}.",
                    names.len(),
                    names.join(", ")
                );
            }
            for warning in &report.warnings {
                eprintln!("Warning: {warning}");
            }
            nf_cli::say!("Log: {log}");
        }
        EffectCommand::Remove => {
            let report =
                remove(&mut host, &paths).map_err(|error| failed(failure_text(&error, &log)))?;
            nf_cli::say!(
                "Windows effect removed. Restored {} output(s); {} had no settings to restore.",
                report.restored.len(),
                report.skipped.len()
            );
            for warning in &report.warnings {
                eprintln!("Warning: {warning}");
            }
        }
        EffectCommand::Status { json } => {
            let report = status(&host, &paths).map_err(|error| failed(error.to_string()))?;
            if json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|error| failed(format!("Could not format the status: {error}")))?;
                nf_cli::say!("{text}");
            } else {
                nf_cli::say!("{}", render_text(&report).trim_end());
            }
        }
    }
    Ok(())
}

/// The message for a failed command. A failed setup says whether it put the machine back.
#[cfg(windows)]
fn failure_text(error: &nf_audio_windows::EffectError, log: &str) -> String {
    use nf_audio_windows::EffectError;
    match error {
        EffectError::Failed {
            step,
            cause,
            rollback_errors,
        } if rollback_errors.is_empty() => format!(
            "Windows effect setup failed at `{step}`: {cause}\n\
             Everything it had changed was put back. Log: {log}"
        ),
        EffectError::Failed {
            step,
            cause,
            rollback_errors,
        } => format!(
            "Windows effect setup failed at `{step}`: {cause}\n\
             Some changes could not be put back: {}. Log: {log}",
            rollback_errors.join("; ")
        ),
        other => format!("{other}. Log: {log}"),
    }
}
