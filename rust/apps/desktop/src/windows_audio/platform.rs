//! What the Windows session needs from the machine, behind one small trait
//! so its state machine and file handling are tested on Linux too.

use super::model::{OutputInfo, SetupState};
use super::store::{read_state_file, write_atomic};
use nf_audio_windows::state::EffectState;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a busy lock file is retried before reporting another app.
pub const LOCK_RETRY: Duration = Duration::from_secs(1);
/// Pause between lock attempts.
pub const LOCK_POLL: Duration = Duration::from_millis(50);

/// A held lock file handle. Dropping it releases the lock.
pub trait HeldLock: Send {}

/// One attempt to take the lock file.
pub enum LockAttempt {
    Acquired(Box<dyn HeldLock>),
    /// Another handle holds it without write sharing; the DLL's 250 ms probe
    /// opens it, so a momentary collision is retried.
    Busy,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    /// The lock stayed busy for the whole retry window.
    AnotherRuns,
    Failed(String),
}

impl LockError {
    pub fn message(&self) -> String {
        match self {
            Self::AnotherRuns => "Another Neutrafi is already running for this output.".to_string(),
            Self::Failed(message) => message.clone(),
        }
    }
}

/// The machine the session runs on.
pub trait Platform: Send + Sync {
    fn data_dir(&self) -> Result<PathBuf, String>;
    fn default_output(&self) -> Result<Option<OutputInfo>, String>;
    fn setup_state(&self, output: &OutputInfo) -> Result<SetupState, String>;
    /// The ids of all outputs that have the effect. Windows also names one with an
    /// empty jack, so it is ready before something is plugged in.
    fn set_up_outputs(&self) -> Result<Vec<String>, String>;
    fn try_lock(&self, path: &Path) -> LockAttempt;
    fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        write_atomic(path, bytes)
    }
    fn read_state(&self, path: &Path) -> Result<Option<EffectState>, String> {
        read_state_file(path)
    }
    /// Whether an app plays on this output now.
    fn audio_activity(&self, output_id: &str) -> bool;
    /// Whether the user turned this output's audio enhancements off.
    fn enhancements_off(&self, output_id: &str) -> bool;
}

/// Takes the lock file, retrying sharing collisions for `retry` and pausing
/// `poll` between attempts.
pub fn acquire_lock_for(
    platform: &dyn Platform,
    path: &Path,
    retry: Duration,
    poll: Duration,
) -> Result<Box<dyn HeldLock>, LockError> {
    let start = Instant::now();
    loop {
        match platform.try_lock(path) {
            LockAttempt::Acquired(lock) => return Ok(lock),
            LockAttempt::Failed(message) => return Err(LockError::Failed(message)),
            LockAttempt::Busy => {
                let elapsed = start.elapsed();
                if elapsed >= retry {
                    return Err(LockError::AnotherRuns);
                }
                let wait = poll.min(retry - elapsed);
                std::thread::sleep(wait);
            }
        }
    }
}

/// Production lock acquisition with the one-second retry.
pub fn acquire_lock(platform: &dyn Platform, path: &Path) -> Result<Box<dyn HeldLock>, LockError> {
    acquire_lock_for(platform, path, LOCK_RETRY, LOCK_POLL)
}

/// An owned handle to the platform for this build.
pub fn system_arc() -> std::sync::Arc<dyn Platform> {
    #[cfg(windows)]
    {
        std::sync::Arc::new(super::platform_windows::WindowsPlatform)
    }
    #[cfg(not(windows))]
    {
        std::sync::Arc::new(StubPlatform)
    }
}

/// The platform for this build.
pub fn system() -> &'static dyn Platform {
    #[cfg(windows)]
    {
        &super::platform_windows::PLATFORM
    }
    #[cfg(not(windows))]
    {
        &StubPlatform
    }
}

/// Used only where Windows is not present; every call fails cleanly.
#[cfg(not(windows))]
struct StubPlatform;

#[cfg(not(windows))]
impl Platform for StubPlatform {
    fn data_dir(&self) -> Result<PathBuf, String> {
        Err("Windows audio is not available on this platform.".to_string())
    }
    fn default_output(&self) -> Result<Option<OutputInfo>, String> {
        Ok(None)
    }
    fn setup_state(&self, _output: &OutputInfo) -> Result<SetupState, String> {
        Ok(SetupState::NoOutput)
    }
    fn set_up_outputs(&self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    fn try_lock(&self, _path: &Path) -> LockAttempt {
        LockAttempt::Failed("Windows audio is not available on this platform.".to_string())
    }
    fn audio_activity(&self, _output_id: &str) -> bool {
        false
    }
    fn enhancements_off(&self, _output_id: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct FakePlatform {
        attempts: AtomicU32,
        busy_for: u32,
        fail: bool,
        release_count: Arc<AtomicU32>,
    }

    use std::sync::Arc;

    impl Platform for FakePlatform {
        fn data_dir(&self) -> Result<PathBuf, String> {
            Ok(std::env::temp_dir())
        }
        fn default_output(&self) -> Result<Option<OutputInfo>, String> {
            Ok(None)
        }
        fn setup_state(&self, _output: &OutputInfo) -> Result<SetupState, String> {
            Ok(SetupState::NoOutput)
        }
        fn set_up_outputs(&self) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
        fn try_lock(&self, _path: &Path) -> LockAttempt {
            let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return LockAttempt::Failed("access denied".to_string());
            }
            if attempt < self.busy_for {
                LockAttempt::Busy
            } else {
                LockAttempt::Acquired(Box::new(RecordingLock(Arc::clone(&self.release_count))))
            }
        }
        fn audio_activity(&self, _output_id: &str) -> bool {
            false
        }
        fn enhancements_off(&self, _output_id: &str) -> bool {
            false
        }
    }

    struct RecordingLock(Arc<AtomicU32>);
    impl HeldLock for RecordingLock {}
    impl Drop for RecordingLock {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_busy_lock_is_retried_until_the_probe_releases_it() {
        let platform = FakePlatform {
            attempts: AtomicU32::new(0),
            busy_for: 2,
            fail: false,
            release_count: Arc::new(AtomicU32::new(0)),
        };
        let lock = acquire_lock_for(
            &platform,
            Path::new("x.lock"),
            Duration::from_millis(200),
            Duration::from_millis(5),
        )
        .expect("lock");
        assert_eq!(platform.attempts.load(Ordering::SeqCst), 3);
        drop(lock);
        assert_eq!(platform.release_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_lock_busy_past_the_window_reports_another_app() {
        let platform = FakePlatform {
            attempts: AtomicU32::new(0),
            busy_for: 1_000,
            fail: false,
            release_count: Arc::new(AtomicU32::new(0)),
        };
        let error = acquire_lock_for(
            &platform,
            Path::new("x.lock"),
            Duration::from_millis(30),
            Duration::from_millis(5),
        )
        .err()
        .expect("refused");
        assert_eq!(error, LockError::AnotherRuns);
        assert_eq!(
            error.message(),
            "Another Neutrafi is already running for this output."
        );
        assert!(platform.attempts.load(Ordering::SeqCst) >= 2);
    }

    #[test]
    fn other_lock_failures_are_reported_at_once() {
        let platform = FakePlatform {
            attempts: AtomicU32::new(0),
            busy_for: 0,
            fail: true,
            release_count: Arc::new(AtomicU32::new(0)),
        };
        let error = acquire_lock_for(
            &platform,
            Path::new("x.lock"),
            Duration::from_millis(200),
            Duration::from_millis(5),
        )
        .err()
        .expect("failed");
        assert_eq!(error, LockError::Failed("access denied".to_string()));
        assert_eq!(platform.attempts.load(Ordering::SeqCst), 1);
    }
}
