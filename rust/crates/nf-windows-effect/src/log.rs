//! The DLL's own log, `logs\effect.log`, capped at 1 MiB. A line names an event
//! or the kind of an error, and the file it concerns. It never holds file content.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// Where events go. The worker and the COM entry points share one.
pub trait EventLog: Send {
    fn event(&self, text: &str);
}

pub struct EffectLog {
    path: PathBuf,
    guard: Mutex<()>,
}

impl EffectLog {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            guard: Mutex::new(()),
        }
    }
}

impl EventLog for EffectLog {
    fn event(&self, text: &str) {
        let _guard = self
            .guard
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // A log line that cannot be written is dropped: logging must never stop audio.
        let _ = write_line(&self.path, text);
    }
}

fn write_line(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let line = format!("{millis} {text}\r\n");
    let size = fs::symlink_metadata(path).map_or(0, |meta| meta.len());
    let start_over = size + line.len() as u64 > MAX_LOG_BYTES;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(!start_over)
        .truncate(start_over)
        .open(path)?;
    file.write_all(line.as_bytes())
}
