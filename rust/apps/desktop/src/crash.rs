//! Panic reports. A panic is logged at error level, and a crash file goes into
//! the log folder. Both pass through the log redaction rules. Nothing is
//! uploaded, and the hook never panics itself.

use crate::diagnostics_commands::iso_utc;
use crate::logging::CRASH_FILE_PREFIX;
use crate::redact::{redact_log_line, Redactor};
use std::any::Any;
use std::backtrace::Backtrace;
use std::fs;
use std::io;
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

/// What a crash file records. Everything here is redacted when rendered.
pub struct CrashReport {
    pub unix_secs: u64,
    pub version: &'static str,
    pub system: String,
    pub thread: String,
    pub message: String,
    pub location: String,
    pub backtrace: String,
}

/// The crash file text, with paths, names, addresses and secrets redacted.
pub fn render(report: &CrashReport, redactor: &Redactor) -> String {
    let text = format!(
        "Neutrafi crash report\n\
         Time: {time}\n\
         Version: {version}\n\
         System: {system}\n\
         Thread: {thread}\n\
         Location: {location}\n\
         Message: {message}\n\n\
         Backtrace:\n{backtrace}\n",
        time = iso_utc(report.unix_secs),
        version = report.version,
        system = report.system,
        thread = report.thread,
        location = report.location,
        message = report.message,
        backtrace = report.backtrace,
    );
    redact_log_line(redactor, &text)
}

/// Write `crash-<UTC time>.txt` into `dir`, adding `-2`, `-3` … if the name is taken.
pub fn write_file(dir: &Path, unix_secs: u64, text: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let stamp = iso_utc(unix_secs).replace(':', "-");
    let mut path = dir.join(format!("{CRASH_FILE_PREFIX}{stamp}.txt"));
    let mut number = 2;
    while path.exists() && number < 100 {
        path = dir.join(format!("{CRASH_FILE_PREFIX}{stamp}-{number}.txt"));
        number += 1;
    }
    fs::write(&path, text)?;
    Ok(path)
}

/// Whether the panicking thread is inside a macOS or Linux audio callback.
/// Other targets have no such callbacks.
#[cfg(target_os = "macos")]
fn on_audio_thread() -> bool {
    nf_audio_macos::in_audio_callback()
}

#[cfg(target_os = "linux")]
fn on_audio_thread() -> bool {
    nf_audio_linux::in_audio_callback()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn on_audio_thread() -> bool {
    false
}

/// Chain the existing hook, then log and write the crash file for each panic.
/// On an audio callback thread, only the cheap capture runs there; the rest
/// runs on a background thread, so the realtime thread is not stalled.
pub fn install(dir: PathBuf) {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if on_audio_thread() {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                let _ = spawn_report(&dir, capture(info));
            }));
            return;
        }
        previous(info);
        let _ = panic::catch_unwind(AssertUnwindSafe(|| finish(&dir, capture(info))));
    }));
}

/// What a panic records, captured on the panicking thread. The backtrace is
/// unresolved here; symbolizing it is the slow step.
struct PanicFacts {
    unix_secs: u64,
    thread: String,
    message: String,
    location: String,
    backtrace: Backtrace,
}

fn capture(info: &PanicHookInfo<'_>) -> PanicFacts {
    let message = payload_text(info.payload());
    let location = info.location().map_or_else(
        || "unknown".to_string(),
        |place| format!("{}:{}:{}", place.file(), place.line(), place.column()),
    );
    let thread = std::thread::current()
        .name()
        .unwrap_or("unnamed")
        .to_string();
    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    PanicFacts {
        unix_secs,
        thread,
        message,
        location,
        // Forced, so a crash always has frames. Windows release builds have no
        // names for them, because names are in a file that does not ship there.
        backtrace: Backtrace::force_capture(),
    }
}

/// Hand the facts to a new `crash-report` thread that renders, logs and
/// writes them. A failed spawn drops the report: the hook must not panic.
fn spawn_report(dir: &Path, facts: PanicFacts) -> io::Result<JoinHandle<()>> {
    let dir = dir.to_path_buf();
    thread::Builder::new()
        .name("crash-report".to_string())
        .spawn(move || finish(&dir, facts))
}

/// Symbolize, redact, log and write one crash report.
fn finish(dir: &Path, facts: PanicFacts) {
    let report = CrashReport {
        unix_secs: facts.unix_secs,
        version: env!("CARGO_PKG_VERSION"),
        system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        thread: facts.thread,
        message: facts.message,
        location: facts.location,
        backtrace: facts.backtrace.to_string(),
    };
    let redactor = Redactor::from_environment();
    let text = render(&report, &redactor);
    tracing::error!(
        location = %redact_log_line(&redactor, &report.location),
        "panic on thread {}: {}",
        report.thread,
        redact_log_line(&redactor, &report.message)
    );
    match write_file(dir, report.unix_secs, &text) {
        Ok(path) => tracing::error!(path = %path.display(), "crash report written"),
        Err(error) => tracing::error!(%error, "crash report could not be written"),
    }
}

fn payload_text(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "non-text panic payload".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("neutrafi-crash-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn report(unix_secs: u64) -> CrashReport {
        CrashReport {
            unix_secs,
            version: "0.1.0",
            system: "linux x86_64".to_string(),
            thread: "main".to_string(),
            message: "failed reading /home/sam/x.toml, token=s3cr3t from 10.0.0.9".to_string(),
            location: "src/x.rs:1:2".to_string(),
            backtrace: "   0: app::run at /home/sam/src/x.rs:1".to_string(),
        }
    }

    #[test]
    fn crash_text_keeps_the_facts_and_drops_personal_and_secret_values() {
        let redactor = Redactor::new(Some("/home/sam"), Some("sam"));
        let text = render(&report(1_800_000_000), &redactor);
        assert!(text.contains("Version: 0.1.0"));
        assert!(text.contains("Location: src/x.rs:1:2"));
        assert!(text.contains("Message: failed reading ~/x.toml, token=<redacted> from <ip>"));
        assert!(text.contains("at ~/src/x.rs:1"));
        assert!(!text.contains("/home/sam"));
        assert!(!text.contains("s3cr3t"));
        assert!(!text.contains("10.0.0.9"));
    }

    #[test]
    fn crash_file_is_named_by_utc_time_and_never_overwrites() {
        let dir = temp_dir("write");
        let redactor = Redactor::new(Some("/home/sam"), None);
        let text = render(&report(1_800_000_000), &redactor);
        let first = write_file(&dir, 1_800_000_000, &text).expect("first write");
        let second = write_file(&dir, 1_800_000_000, &text).expect("second write");
        let stamp = iso_utc(1_800_000_000).replace(':', "-");
        assert_eq!(
            first.file_name().and_then(|name| name.to_str()),
            Some(format!("crash-{stamp}.txt").as_str())
        );
        assert_ne!(first, second);
        let saved = fs::read_to_string(&second).expect("read back");
        assert!(saved.starts_with("Neutrafi crash report\n"));
        assert!(!saved.contains("/home/sam"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_thread_panics_are_written_by_a_crash_report_thread() {
        let dir = temp_dir("deferred");
        let facts = PanicFacts {
            unix_secs: 1_800_000_000,
            thread: "audio-io".to_string(),
            message: "failed reading /home/sam/x.toml, token=s3cr3t from 10.0.0.9".to_string(),
            location: "src/x.rs:1:2".to_string(),
            backtrace: Backtrace::disabled(),
        };
        let handle = spawn_report(&dir, facts).expect("spawn");
        assert_eq!(handle.thread().name(), Some("crash-report"));
        handle.join().expect("report thread");
        let stamp = iso_utc(1_800_000_000).replace(':', "-");
        let saved = fs::read_to_string(dir.join(format!("crash-{stamp}.txt"))).expect("crash file");
        assert!(saved.contains("Thread: audio-io"));
        assert!(saved.contains("Message: failed reading"));
        assert!(!saved.contains("s3cr3t"));
        assert!(!saved.contains("10.0.0.9"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Fails with `--release` when that profile strips the symbols.
    #[test]
    #[cfg_attr(windows, ignore = "release builds have no names on Windows")]
    fn a_crash_file_names_the_functions_that_ran() {
        let dir = temp_dir("names");
        let facts = PanicFacts {
            unix_secs: 1_800_000_000,
            thread: "main".to_string(),
            message: "boom".to_string(),
            location: "src/x.rs:1:2".to_string(),
            backtrace: Backtrace::force_capture(),
        };
        finish(&dir, facts);
        let stamp = iso_utc(1_800_000_000).replace(':', "-");
        let saved = fs::read_to_string(dir.join(format!("crash-{stamp}.txt"))).expect("crash file");
        assert!(
            saved.contains("a_crash_file_names_the_functions_that_ran"),
            "{saved}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn payloads_are_read_as_text_or_described() {
        let owned = String::from("boom");
        assert_eq!(payload_text(&"static"), "static");
        assert_eq!(payload_text(&owned), "boom");
        assert_eq!(payload_text(&42_u32), "non-text panic payload");
    }
}
