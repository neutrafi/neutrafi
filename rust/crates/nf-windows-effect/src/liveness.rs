//! Whether the app runs. The app holds `live\{key}.lock` open for writing with
//! no write sharing for as long as it runs. This DLL tries to open the same
//! file for writing: a sharing violation means the app holds it. The open is
//! closed at once and nothing is written.

use crate::fsx::{is_plain_file, open_write_existing};
use std::io;
use std::path::PathBuf;

/// `ERROR_SHARING_VIOLATION`: another handle holds the file without the sharing this open needs.
pub const SHARING_VIOLATION: i32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockState {
    /// No lock file: the app is not running.
    Missing,
    /// The app holds the file: the app is running.
    Held,
    /// This open succeeded, so nobody holds the file: the app has gone.
    Free,
    /// Something else went wrong, such as a link or a denied open. Treated as not running.
    Unknown,
}

impl LockState {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Missing => "lock file missing",
            Self::Held => "lock file held",
            Self::Free => "lock file free",
            Self::Unknown => "lock file state unknown",
        }
    }
}

/// Source of the lock state. Tests supply their own.
pub trait LockProbe: Send {
    fn probe(&self) -> LockState;
}

/// The app is running exactly when its lock is held.
pub fn app_running(state: LockState) -> bool {
    state == LockState::Held
}

/// Turns the outcome of the write open into a lock state.
pub fn classify_open(open: io::Result<()>) -> LockState {
    match open {
        Ok(()) => LockState::Free,
        Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => LockState::Held,
        Err(error) if error.kind() == io::ErrorKind::NotFound => LockState::Missing,
        Err(_) => LockState::Unknown,
    }
}

/// The real lock file of one output.
#[derive(Debug, Clone)]
pub struct FileLock {
    path: PathBuf,
}

impl FileLock {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl LockProbe for FileLock {
    fn probe(&self) -> LockState {
        let meta = match std::fs::symlink_metadata(&self.path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return LockState::Missing,
            Err(_) => return LockState::Unknown,
        };
        if !is_plain_file(&meta) {
            return LockState::Unknown;
        }
        classify_open(open_write_existing(&self.path).map(drop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_successful_open_means_the_app_is_gone() {
        assert_eq!(classify_open(Ok(())), LockState::Free);
        assert!(!app_running(LockState::Free));
    }

    #[test]
    fn a_sharing_violation_means_the_app_is_running() {
        let error = io::Error::from_raw_os_error(SHARING_VIOLATION);
        assert_eq!(classify_open(Err(error)), LockState::Held);
        assert!(app_running(LockState::Held));
    }

    #[test]
    fn a_missing_file_means_not_running() {
        let error = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(classify_open(Err(error)), LockState::Missing);
        assert!(!app_running(LockState::Missing));
    }

    #[test]
    fn any_other_failure_is_not_running() {
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(classify_open(Err(denied)), LockState::Unknown);
        assert!(!app_running(LockState::Unknown));
    }

    #[test]
    fn the_file_probe_reads_a_missing_lock_as_missing() {
        let dir = std::env::temp_dir().join(format!("nf-liveness-{}", std::process::id()));
        let probe = FileLock::new(dir.join("absent.lock"));
        assert_eq!(probe.probe(), LockState::Missing);
    }
}
