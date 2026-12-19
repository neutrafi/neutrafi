//! Rolling log files for the desktop app.
//!
//! One file per day (`neutrafi.log.YYYY-MM-DD`) goes to the log folder. At
//! start-up, files older than seven days are removed, and the newest files are
//! kept while their total stays within 10 MB. Every line passes through
//! [`redact_log_line`] before it reaches a file or, in debug builds, stderr.
//! Logs never hold PCM, tokens, pairing codes or full IP addresses; that is a
//! rule for every `tracing` call site, which the redaction only backs up.

use crate::config::{self, LogLevel};
use crate::redact::{redact_log_line, Redactor};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tracing::{level_filters::LevelFilter, Metadata};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::{
    filter::filter_fn, fmt, layer::SubscriberExt, util::SubscriberInitExt, Layer,
};

/// File name prefix of the daily log files: `neutrafi.log.2026-12-18`.
pub const LOG_FILE_PREFIX: &str = "neutrafi.log";
/// Name prefix of crash reports written by the panic hook.
pub const CRASH_FILE_PREFIX: &str = "crash-";
/// File name prefix of phone logs sent over Remote: `phone.log.2026-12-19`.
pub const PHONE_LOG_PREFIX: &str = "phone.log";
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MAX_TOTAL_BYTES: u64 = 10 * 1024 * 1024;
const LEVEL_ENV: &str = "NEUTRAFI_LOG";

/// Keeps the non-blocking writer flushing until [`shutdown`] runs.
static GUARD: Mutex<Option<WorkerGuard>> = Mutex::new(None);

/// `$XDG_STATE_HOME/neutrafi/logs`, else `~/.local/state/neutrafi/logs`, on
/// Linux; `~/Library/Logs/Neutrafi` on macOS; `%LOCALAPPDATA%\Neutrafi\logs` on
/// Windows. The same environment rules as the config folder in `config.rs`.
pub fn log_dir_from(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let home = env("HOME").filter(|value| !value.is_empty());
        home.map_or_else(
            || PathBuf::from("Library/Logs/Neutrafi"),
            |home| PathBuf::from(home).join("Library/Logs/Neutrafi"),
        )
    }
    #[cfg(windows)]
    {
        if let Some(local) = env("LOCALAPPDATA").filter(|value| !value.is_empty()) {
            return PathBuf::from(local).join("Neutrafi").join("logs");
        }
        let home = env("USERPROFILE")
            .or_else(|| env("HOME"))
            .unwrap_or_default();
        PathBuf::from(home).join("AppData/Local/Neutrafi/logs")
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        if let Some(state) = env("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            return state.join("neutrafi/logs");
        }
        let home = env("HOME").filter(|value| !value.is_empty());
        home.map_or_else(
            || PathBuf::from(".local/state/neutrafi/logs"),
            |home| PathBuf::from(home).join(".local/state/neutrafi/logs"),
        )
    }
}

/// The log folder this process writes to, for the report bundle and crash offer.
pub fn current_log_dir() -> PathBuf {
    log_dir_from(&|key| std::env::var(key).ok())
}

/// Map `NEUTRAFI_LOG` values (`error` to `trace`, `off`) to a filter.
pub fn parse_level(value: &str) -> Option<LevelFilter> {
    match value.trim().to_ascii_lowercase().as_str() {
        "off" => Some(LevelFilter::OFF),
        "error" => Some(LevelFilter::ERROR),
        "warn" => Some(LevelFilter::WARN),
        "info" => Some(LevelFilter::INFO),
        "debug" => Some(LevelFilter::DEBUG),
        "trace" => Some(LevelFilter::TRACE),
        _ => None,
    }
}

/// The environment override wins over `config.toml`; invalid values are ignored.
pub fn resolve_level(env_value: Option<&str>, configured: LogLevel) -> LevelFilter {
    env_value.and_then(parse_level).unwrap_or(match configured {
        LogLevel::Info => LevelFilter::INFO,
        LogLevel::Debug => LevelFilter::DEBUG,
    })
}

/// Remove log and crash files older than seven days, then the oldest ones
/// until the rest fit in 10 MB. Other files in the folder are not touched.
pub fn prune(dir: &Path, now: SystemTime) -> io::Result<usize> {
    prune_with(dir, now, MAX_AGE, MAX_TOTAL_BYTES)
}

/// True for the files Neutrafi writes into the log folder: app logs, phone logs
/// and crash reports. Pruning and the report bundle take exactly these.
pub fn is_log_folder_file(name: &str) -> bool {
    name.starts_with(LOG_FILE_PREFIX)
        || name.starts_with(PHONE_LOG_PREFIX)
        || (name.starts_with(CRASH_FILE_PREFIX) && name.ends_with(".txt"))
}

fn prune_with(dir: &Path, now: SystemTime, max_age: Duration, max_total: u64) -> io::Result<usize> {
    let mut removed = 0;
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = is_log_folder_file(&name);
        let Ok(meta) = entry.metadata() else { continue };
        if !ours || !meta.is_file() {
            continue;
        }
        let modified = meta.modified().unwrap_or(now);
        if now.duration_since(modified).unwrap_or_default() > max_age {
            removed += usize::from(fs::remove_file(entry.path()).is_ok());
        } else {
            kept.push((modified, meta.len(), entry.path()));
        }
    }
    // Newest first. Once one file does not fit, every older file goes too.
    kept.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    let mut total: u64 = 0;
    let mut full = false;
    for (_, len, path) in kept {
        if !full && total.saturating_add(len) <= max_total {
            total += len;
        } else {
            full = true;
            removed += usize::from(fs::remove_file(path).is_ok());
        }
    }
    Ok(removed)
}

/// Save a phone log next to the app log as `phone.log.<UTC day>`, redacting
/// every line again. Each send holds the phone's whole recent log, so the
/// newest send of the day replaces the earlier copy instead of repeating it.
pub fn write_phone_log(
    dir: &Path,
    text: &str,
    redactor: &Redactor,
    now: SystemTime,
) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let mut body = String::with_capacity(text.len());
    for line in text.lines() {
        body.push_str(&redact_log_line(redactor, line));
        body.push('\n');
    }
    let path = dir.join(format!("{PHONE_LOG_PREFIX}.{}", utc_day(now)));
    fs::write(&path, body)?;
    Ok(path)
}

/// `YYYY-MM-DD` in UTC, the same day `tracing-appender` uses for `neutrafi.log`.
pub fn utc_day(now: SystemTime) -> String {
    let secs = now
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    crate::diagnostics_commands::iso_utc(secs)[..10].to_string()
}

/// Writes whole lines to `inner`, redacting each line before it leaves.
pub(crate) struct RedactingWriter<W: Write> {
    inner: W,
    redactor: Arc<Redactor>,
    pending: Vec<u8>,
}

impl<W: Write> RedactingWriter<W> {
    pub(crate) fn new(inner: W, redactor: Arc<Redactor>) -> Self {
        Self {
            inner,
            redactor,
            pending: Vec::new(),
        }
    }

    fn emit(&mut self, line: &[u8]) -> io::Result<()> {
        let text = String::from_utf8_lossy(line);
        let redacted = redact_log_line(&self.redactor, &text);
        self.inner.write_all(redacted.as_bytes())
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // The formatter may split one event across writes, so wait for newlines.
        self.pending.extend_from_slice(buf);
        while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            self.emit(&line)?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            self.emit(&rest)?;
        }
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

/// Neutrafi and its crates log at `level`; other crates only warn and above.
fn module_filter(level: LevelFilter) -> impl Fn(&Metadata<'_>) -> bool + Clone + 'static {
    move |meta| {
        let target = meta.target();
        let own = target.starts_with("neutrafi") || target.starts_with("nf_");
        let limit = if own { level } else { LevelFilter::WARN };
        *meta.level() <= limit
    }
}

/// Install the global subscriber: the daily file, plus stderr in debug builds
/// or when the file cannot be opened. Returns the file error, if any.
fn install(dir: &Path, level: LevelFilter, redactor: Redactor) -> Option<io::Error> {
    let redactor = Arc::new(redactor);
    let mut open_error = None;
    let file_layer = match open_appender(dir) {
        Ok((writer, guard)) => {
            if let Ok(mut slot) = GUARD.lock() {
                *slot = Some(guard);
            }
            let redactor = redactor.clone();
            Some(
                fmt::layer()
                    .with_ansi(false)
                    .with_writer(move || RedactingWriter::new(writer.clone(), redactor.clone()))
                    .with_filter(filter_fn(module_filter(level))),
            )
        }
        Err(error) => {
            open_error = Some(error);
            None
        }
    };
    let console = (cfg!(debug_assertions) || file_layer.is_none()).then(|| {
        let redactor = redactor.clone();
        fmt::layer()
            .with_writer(move || RedactingWriter::new(io::stderr(), redactor.clone()))
            .with_filter(filter_fn(module_filter(level)))
    });
    // A second install in one process keeps the first subscriber.
    let _ = tracing_subscriber::registry()
        .with(file_layer)
        .with(console)
        .try_init();
    open_error
}

fn open_appender(
    dir: &Path,
) -> io::Result<(tracing_appender::non_blocking::NonBlocking, WorkerGuard)> {
    fs::create_dir_all(dir)?;
    let _ = prune(dir, SystemTime::now());
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(LOG_FILE_PREFIX)
        .max_log_files(7)
        .build(dir)
        .map_err(io::Error::other)?;
    Ok(tracing_appender::non_blocking(appender))
}

/// Start logging for this process. Call once, first thing in `main`.
pub fn start() {
    let env = |key: &str| std::env::var(key).ok();
    let dir = log_dir_from(&env);
    let (diagnostics, config_problem) = match config::startup_diagnostics(&config::config_path()) {
        Ok(settings) => (settings, None),
        Err(problem) => (config::DiagnosticsConfig::default(), Some(problem)),
    };
    let level = resolve_level(env(LEVEL_ENV).as_deref(), diagnostics.log_level);
    let open_error = install(&dir, level, Redactor::from_environment());
    crate::crash::install(dir.clone());
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        level = %level,
        log_dir = %dir.display(),
        "Neutrafi started"
    );
    if let Some(error) = open_error {
        tracing::warn!(%error, "log files are off; logging to stderr only");
    }
    if let Some(problem) = config_problem {
        // The parser's message spans lines; keep one event on one log line.
        let problem = problem.replace('\n', " | ");
        tracing::warn!(%problem, "config.toml [diagnostics] ignored; using the default log level");
    }
}

/// Flush and stop the file writer. Call before the process exits.
pub fn shutdown() {
    if let Ok(mut slot) = GUARD.lock() {
        slot.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("neutrafi-logging-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test dir");
        dir
    }

    fn write_aged(dir: &Path, name: &str, bytes: usize, modified: SystemTime) {
        let path = dir.join(name);
        fs::write(&path, vec![b'x'; bytes]).expect("write file");
        fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(modified))
            .expect("set mtime");
    }

    #[test]
    fn prune_removes_old_files_and_keeps_newest_within_size() {
        let dir = temp_dir("prune");
        let now = SystemTime::now();
        let hour = Duration::from_secs(3600);
        write_aged(&dir, "neutrafi.log.2026-01-01", 10, now - 8 * 24 * hour);
        write_aged(&dir, "neutrafi.log.2026-01-02", 600, now - 3 * hour);
        write_aged(&dir, "neutrafi.log.2026-01-03", 600, now - 2 * hour);
        write_aged(&dir, "crash-1.txt", 100, now - 4 * hour);
        write_aged(&dir, "notes.txt", 10_000, now - 8 * 24 * hour);

        let removed = prune_with(&dir, now, 7 * 24 * hour, 1000).expect("prune");

        // The 8-day-old file goes by age; the 600-byte file that no longer fits
        // goes by size, and the older crash report goes with it.
        assert_eq!(removed, 3);
        assert!(dir.join("neutrafi.log.2026-01-03").exists());
        assert!(!dir.join("neutrafi.log.2026-01-02").exists());
        assert!(!dir.join("crash-1.txt").exists());
        assert!(!dir.join("neutrafi.log.2026-01-01").exists());
        assert!(dir.join("notes.txt").exists(), "other files are untouched");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_retention_is_seven_days_and_ten_megabytes() {
        assert_eq!(MAX_AGE, Duration::from_secs(604_800));
        assert_eq!(MAX_TOTAL_BYTES, 10_485_760);
    }

    #[test]
    fn redacting_writer_holds_partial_lines_until_newline() {
        let redactor = Arc::new(Redactor::new(Some("/home/sam"), Some("sam")));
        let mut sink: Vec<u8> = Vec::new();
        {
            let mut writer = RedactingWriter::new(&mut sink, redactor);
            writer.write_all(b"opened /home/sa").expect("write");
            writer
                .write_all(b"m/x.toml for sam\nsecond token=")
                .expect("write");
            writer.write_all(b"abc\n").expect("write");
        }
        assert_eq!(
            String::from_utf8(sink).expect("utf8"),
            "opened ~/x.toml for <user>\nsecond token=<redacted>\n"
        );
    }

    #[test]
    #[cfg(not(any(target_os = "macos", windows)))]
    fn log_folder_follows_platform_rules() {
        let state = |key: &str| (key == "XDG_STATE_HOME").then(|| "/state".to_string());
        assert_eq!(log_dir_from(&state), PathBuf::from("/state/neutrafi/logs"));
        let home = |key: &str| (key == "HOME").then(|| "/home/sam".to_string());
        assert_eq!(
            log_dir_from(&home),
            PathBuf::from("/home/sam/.local/state/neutrafi/logs")
        );
        let relative = |key: &str| (key == "XDG_STATE_HOME").then(|| "rel".to_string());
        assert_eq!(
            log_dir_from(&relative),
            PathBuf::from(".local/state/neutrafi/logs")
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn log_folder_follows_platform_rules() {
        let home = |key: &str| (key == "HOME").then(|| "/Users/sam".to_string());
        assert_eq!(
            log_dir_from(&home),
            PathBuf::from("/Users/sam/Library/Logs/Neutrafi")
        );
    }

    #[test]
    #[cfg(windows)]
    fn log_folder_follows_platform_rules() {
        let local = |key: &str| (key == "LOCALAPPDATA").then(|| r"C:\L".to_string());
        assert_eq!(
            log_dir_from(&local),
            PathBuf::from(r"C:\L").join("Neutrafi").join("logs")
        );
    }

    #[test]
    fn level_override_beats_config_and_bad_values_fall_back() {
        assert_eq!(resolve_level(None, LogLevel::Info), LevelFilter::INFO);
        assert_eq!(resolve_level(None, LogLevel::Debug), LevelFilter::DEBUG);
        assert_eq!(
            resolve_level(Some("trace"), LogLevel::Info),
            LevelFilter::TRACE
        );
        assert_eq!(
            resolve_level(Some("nonsense"), LogLevel::Debug),
            LevelFilter::DEBUG
        );
    }

    fn day(days: u64) -> SystemTime {
        std::time::UNIX_EPOCH + Duration::from_secs(days * 86_400 + 3_600)
    }

    #[test]
    fn utc_day_follows_the_calendar_across_leap_days() {
        assert_eq!(utc_day(std::time::UNIX_EPOCH), "1970-01-01");
        assert_eq!(utc_day(day(10_957)), "2000-01-01");
        assert_eq!(utc_day(day(11_016)), "2000-02-29");
        assert_eq!(utc_day(day(11_017)), "2000-03-01");
    }

    #[test]
    fn phone_log_is_named_by_day_and_redacted_line_by_line() {
        let dir = temp_dir("phone-log");
        let redactor = Redactor::new(Some("/home/alex"), Some("alex"));
        let text = "2026-12-19T10:00:00.000Z info connect 192.168.1.5 from /home/alex/x\n\
                    2026-12-19T10:00:01.000Z info token=abc123 kept\n";
        let path = write_phone_log(&dir, text, &redactor, day(11_017)).expect("write");
        assert_eq!(path, dir.join("phone.log.2000-03-01"));
        let saved = fs::read_to_string(&path).expect("read");
        assert_eq!(
            saved,
            "2026-12-19T10:00:00.000Z info connect <ip> from ~/x\n\
             2026-12-19T10:00:01.000Z info token=<redacted> kept\n"
        );
        // A newer send of the same day replaces the copy rather than repeating it.
        write_phone_log(
            &dir,
            "2026-12-19T10:00:02.000Z info later\n",
            &redactor,
            day(11_017),
        )
        .expect("rewrite");
        assert_eq!(
            fs::read_to_string(&path).expect("read"),
            "2026-12-19T10:00:02.000Z info later\n"
        );
    }

    #[test]
    fn phone_logs_follow_the_app_log_retention() {
        let dir = temp_dir("phone-log-prune");
        let now = SystemTime::now();
        let old = now - Duration::from_secs(8 * 24 * 3600);
        write_aged(&dir, "phone.log.2000-01-01", 10, old);
        write_aged(&dir, "phone.log.2000-01-02", 10, now);
        assert_eq!(prune(&dir, now).expect("prune"), 1);
        assert!(!dir.join("phone.log.2000-01-01").exists());
        assert!(dir.join("phone.log.2000-01-02").exists());
    }
}
