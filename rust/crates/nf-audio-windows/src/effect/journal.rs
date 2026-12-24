//! Undo journal for setup. Each change is recorded before it is made; a failure
//! replays the journal in reverse, so the machine returns to its state before setup.

use super::restore::{restore_output, undo_create_fx, write_exact};
use crate::error::Result;
use crate::host::{Files, Host};
use crate::value::RegValue;
use std::path::{Path, PathBuf};

/// One reversible change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undo {
    /// A file setup created.
    RemoveFile(PathBuf),
    /// A file setup replaced, with its text before.
    WriteFile { path: PathBuf, text: String },
    /// An output's FxProperties that setup created, with the owner and DACL of the key around it.
    CreatedFx { key: String, output_sddl: String },
    /// A registration key as it was: `None` when absent.
    Registry {
        key: String,
        before: Option<Vec<RegValue>>,
    },
    /// An output's FxProperties as it was before setup changed it.
    Output {
        key: String,
        values: Vec<RegValue>,
        sddl: String,
    },
    /// Audio services stopped by setup.
    StartServices,
}

/// Appends timestamped lines to `setup.log`.
pub struct Log {
    path: PathBuf,
}

impl Log {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    /// Appends a line prefixed with the Unix time in seconds. Does nothing while the
    /// log folder is absent, which is the case for `remove` on a machine never set up.
    pub fn line<H: Files>(&self, host: &mut H, message: &str) -> Result<()> {
        let Some(folder) = self.path.parent() else {
            return Ok(());
        };
        if !host.exists(folder)? {
            return Ok(());
        }
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        host.append_line(&self.path, &format!("{seconds} {message}"))
    }
}

#[derive(Debug, Default)]
pub struct Journal {
    undo: Vec<Undo>,
    step: String,
}

impl Journal {
    /// Names the step now running, for the error message if it fails.
    pub fn step(&mut self, label: &str) {
        self.step = label.to_string();
    }

    pub fn current_step(&self) -> &str {
        &self.step
    }

    pub fn push(&mut self, undo: Undo) {
        self.undo.push(undo);
    }

    /// Setup succeeded: nothing to undo any more.
    pub fn commit(&mut self) {
        self.undo.clear();
    }

    /// Undoes every recorded change, newest first. Keeps going after an error and
    /// returns each error as text, so the message names everything left undone.
    pub fn rollback<H: Host>(&mut self, host: &mut H, log: &Log) -> Vec<String> {
        let mut errors = Vec::new();
        while let Some(undo) = self.undo.pop() {
            if let Err(error) = undo_one(host, &undo) {
                let message = format!("{undo:?}: {error}");
                let _ = log.line(host, &format!("rollback failed: {message}"));
                errors.push(message);
            }
        }
        if errors.is_empty() {
            let _ = log.line(
                host,
                "rollback done: the machine is back to its state before setup",
            );
        }
        errors
    }
}

fn undo_one<H: Host>(host: &mut H, undo: &Undo) -> Result<()> {
    match undo {
        Undo::RemoveFile(path) => host.remove_file(path),
        Undo::WriteFile { path, text } => host.write_text(path, text),
        Undo::CreatedFx { key, output_sddl } => undo_create_fx(host, key, output_sddl),
        Undo::Registry { key, before: None } => host.delete_key_tree(key),
        Undo::Registry {
            key,
            before: Some(values),
        } => write_exact(host, key, values),
        Undo::Output { key, values, sddl } => restore_output(host, key, values, sddl),
        Undo::StartServices => host.start_services(),
    }
}
