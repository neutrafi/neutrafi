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

    pub(super) fn run(self) -> i32 {
        run_platform(self)
    }
}

#[cfg(not(windows))]
fn run_platform(_command: EffectCommand) -> i32 {
    eprintln!("{}", nf_audio_windows::EffectError::NotWindows);
    1
}

#[cfg(windows)]
fn run_platform(command: EffectCommand) -> i32 {
    use nf_audio_windows::native::{paths, WindowsHost};
    use nf_audio_windows::{remove, render_text, setup, status};

    let install_dir = match std::env::current_exe() {
        Ok(exe) => exe
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default(),
        Err(error) => {
            eprintln!("Could not find the Neutrafi program folder: {error}");
            return 1;
        }
    };
    let paths = paths(&install_dir, env!("CARGO_PKG_VERSION"));
    let mut host = WindowsHost;
    match command {
        EffectCommand::Setup { output } => match setup(&mut host, &paths, output.as_deref()) {
            Ok(report) => {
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
                nf_cli::say!("Log: {}", paths.log_file().display());
                0
            }
            Err(error) => {
                eprintln!(
                    "{}",
                    failure_text(&error, &paths.log_file().display().to_string())
                );
                1
            }
        },
        EffectCommand::Remove => match remove(&mut host, &paths) {
            Ok(report) => {
                nf_cli::say!(
                    "Windows effect removed. Restored {} output(s); {} had no settings to restore.",
                    report.restored.len(),
                    report.skipped.len()
                );
                for warning in &report.warnings {
                    eprintln!("Warning: {warning}");
                }
                0
            }
            Err(error) => {
                eprintln!(
                    "{}",
                    failure_text(&error, &paths.log_file().display().to_string())
                );
                1
            }
        },
        EffectCommand::Status { json } => match status(&host, &paths) {
            Ok(report) if json => match serde_json::to_string_pretty(&report) {
                Ok(text) => {
                    nf_cli::say!("{text}");
                    0
                }
                Err(error) => {
                    eprintln!("Could not format the status: {error}");
                    1
                }
            },
            Ok(report) => {
                nf_cli::say!("{}", render_text(&report).trim_end());
                0
            }
            Err(error) => {
                eprintln!("{error}");
                1
            }
        },
    }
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

#[cfg(all(test, not(windows)))]
mod tests {
    use super::EffectCommand;

    #[test]
    fn effect_commands_refuse_outside_windows() {
        assert_eq!(EffectCommand::Remove.run(), 1);
        assert_eq!(EffectCommand::Status { json: true }.run(), 1);
    }
}
