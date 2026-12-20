use std::path::PathBuf;
use thiserror::Error;

/// Every failure the effect setup, removal and status can report.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EffectError {
    #[error("the Windows effect does not exist on this system")]
    NotWindows,
    #[error("run this from an administrator prompt (Run as administrator)")]
    NotElevated,
    #[error("`{id}` is not a render output: expected `{{0.0.0.00000000}}.{{GUID}}`")]
    InvalidOutputId { id: String },
    #[error("no active or unplugged output has the ID `{id}`")]
    UnknownOutput { id: String },
    #[error("the effect DLL is missing at {}: build it before setup", path.display())]
    MissingDll { path: PathBuf },
    #[error("registry {op} failed on HKLM\\{key}: {message}")]
    Registry {
        op: &'static str,
        key: String,
        message: String,
    },
    #[error("file {op} failed on {}: {message}", path.display())]
    File {
        op: &'static str,
        path: PathBuf,
        message: String,
    },
    #[error("audio service {op} failed: {message}")]
    Service { op: &'static str, message: String },
    #[error("security descriptor cannot be changed safely: {0}")]
    Sddl(String),
    #[error("backup {} is unreadable: {message}", path.display())]
    Backup { path: PathBuf, message: String },
    /// Setup stopped at `step`. `rollback_errors` lists what could not be undone.
    #[error("setup failed at `{step}`: {cause}")]
    Failed {
        step: String,
        cause: String,
        rollback_errors: Vec<String>,
    },
}

pub type Result<T> = std::result::Result<T, EffectError>;
