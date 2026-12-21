//! Audio dropout counts since launch: the Settings › Diagnostics row, the
//! hardware-check report and a log line once a minute while a count moves.
//!
//! The counters live in the platform's audio crate: `nf-audio-macos` or
//! `nf-audio-linux`. Windows runs no Neutrafi audio callbacks in this process,
//! so it reports "not available" and starts no log thread.

use crate::diagnostics_commands::iso_utc;
use serde::Serialize;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How often the log thread checks the counts.
pub const LOG_INTERVAL: Duration = Duration::from_secs(60);

static LAUNCHED_SECS: OnceLock<u64> = OnceLock::new();

/// The three kinds of dropout, as the UI and the report show them. `overloads`
/// is `null` on Linux, where the sound server does not report them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropoutCount {
    pub overloads: Option<u64>,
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

impl std::fmt::Display for DropoutCount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(overloads) = self.overloads {
            write!(f, "{overloads} overloads, ")?;
        }
        write!(f, "{} underruns, {} panics", self.underruns, self.panics)
    }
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
        overloads: Some(counts.overloads),
        underruns: counts.underruns,
        panics: counts.panics,
    })
}

#[cfg(target_os = "linux")]
fn read() -> Option<DropoutCount> {
    let counts = nf_audio_linux::dropout_snapshot();
    Some(DropoutCount {
        overloads: None,
        underruns: counts.underruns,
        panics: counts.panics,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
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

/// Record the launch time and, where there are counts, start the once-a-minute
/// log line. The thread only reads atomics and formats a line every 60 seconds.
pub fn start() {
    launched_secs();
    if read().is_none() {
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
                    tracing::info!("Audio dropouts since launch: {now}.");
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
            overloads: Some(1),
            underruns: 2,
            panics: 3,
        };
        let value = serde_json::to_value(counts).expect("serialize");
        assert_eq!(value["overloads"], 1);
        assert_eq!(value["underruns"], 2);
        assert_eq!(value["panics"], 3);
    }

    #[test]
    fn overloads_nobody_counts_are_left_out() {
        let counts = DropoutCount {
            overloads: None,
            underruns: 2,
            panics: 0,
        };
        assert_eq!(counts.to_string(), "2 underruns, 0 panics");
        let value = serde_json::to_value(counts).expect("serialize");
        assert!(value["overloads"].is_null());
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_platform_with_an_engine_reports_counts() {
        let status = status();
        assert!(status.available);
        let counts = status.counts.expect("counts");
        assert_eq!(counts.overloads.is_some(), cfg!(target_os = "macos"));
    }
}
