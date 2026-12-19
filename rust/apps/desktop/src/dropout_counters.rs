//! Audio dropout counts since launch: the Settings › Diagnostics row, the
//! hardware-check report and a log line once a minute while a count moves.
//!
//! The counters live in `nf-audio-macos`, which only macOS builds. Linux and
//! Windows run no Neutrafi audio callbacks, so they report "not available"
//! and start no log thread.

use crate::diagnostics_commands::iso_utc;
use serde::Serialize;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How often the log thread checks the counts.
pub const LOG_INTERVAL: Duration = Duration::from_secs(60);

static LAUNCHED_SECS: OnceLock<u64> = OnceLock::new();

/// The three kinds of dropout, as the UI and the report show them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropoutCount {
    pub overloads: u64,
    pub underruns: u64,
    pub panics: u64,
}

/// Counts since launch. `counts` is `null` where the platform has no audio
/// callbacks to count.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropoutStatus {
    pub available: bool,
    pub launched_at: String,
    pub counts: Option<DropoutCount>,
}

fn launched_secs() -> u64 {
    *LAUNCHED_SECS.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0)
    })
}

#[cfg(target_os = "macos")]
fn read() -> Option<DropoutCount> {
    let counts = nf_audio_macos::dropout_snapshot();
    Some(DropoutCount {
        overloads: counts.overloads,
        underruns: counts.underruns,
        panics: counts.panics,
    })
}

#[cfg(not(target_os = "macos"))]
fn read() -> Option<DropoutCount> {
    None
}

/// The counts now, with the launch time.
pub fn status() -> DropoutStatus {
    let counts = read();
    DropoutStatus {
        available: counts.is_some(),
        launched_at: iso_utc(launched_secs()),
        counts,
    }
}

#[tauri::command]
pub fn diagnostics_dropouts() -> DropoutStatus {
    status()
}

/// Record the launch time and, on macOS, start the once-a-minute log line. The
/// thread only reads atomics and formats a line every 60 seconds.
pub fn start() {
    launched_secs();
    if !cfg!(target_os = "macos") {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("neutrafi-dropout-log".to_string())
        .spawn(|| {
            let mut last = DropoutCount::default();
            loop {
                std::thread::sleep(LOG_INTERVAL);
                let Some(now) = read() else { return };
                if now != last {
                    tracing::info!(
                        "Audio dropouts since launch: {} overloads, {} underruns, {} panics.",
                        now.overloads,
                        now.underruns,
                        now.panics
                    );
                    last = now;
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!("Could not start the audio dropout log: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_status_has_null_counts() {
        let status = DropoutStatus {
            available: false,
            launched_at: "2026-12-19T00:00:00Z".to_string(),
            counts: None,
        };
        let value = serde_json::to_value(status).expect("serialize");
        assert_eq!(value["available"], false);
        assert!(value["counts"].is_null());
        assert_eq!(value["launchedAt"], "2026-12-19T00:00:00Z");
    }

    #[test]
    fn counts_serialize_in_camel_case() {
        let counts = DropoutCount {
            overloads: 1,
            underruns: 2,
            panics: 3,
        };
        let value = serde_json::to_value(counts).expect("serialize");
        assert_eq!(value["overloads"], 1);
        assert_eq!(value["underruns"], 2);
        assert_eq!(value["panics"], 3);
    }
}
