//! Errors the web UI catches (a render failure, an uncaught exception or an
//! unhandled rejection), written to the log at error level. The UI sends them
//! through `log_ui_error`. Reports are capped in size and rate, so a loop in
//! the UI cannot fill the log.

use serde::Deserialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// At most 20 reports a minute. Reports past it are counted, not logged.
pub const MAX_PER_WINDOW: u32 = 20;
const WINDOW: Duration = Duration::from_secs(60);
/// Caps: 1 KB of message, 2 KB of stack and 1 KB of component stack,
/// so one report stays under 4 KB.
const MAX_MESSAGE_BYTES: usize = 1024;
const MAX_STACK_BYTES: usize = 2048;
const MAX_SOURCE_BYTES: usize = 1024;
const MAX_KIND_BYTES: usize = 32;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiErrorReport {
    pub kind: String,
    pub message: String,
    #[serde(default)]
    pub stack: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Default)]
struct Window {
    started: Option<Instant>,
    admitted: u32,
    dropped: u32,
}

static WINDOW_STATE: Mutex<Window> = Mutex::new(Window {
    started: None,
    admitted: 0,
    dropped: 0,
});

/// `Some(n)` admits the report, where `n` counts reports refused in the window
/// that just ended. `None` refuses it.
fn admit(window: &mut Window, now: Instant) -> Option<u32> {
    let mut earlier_dropped = 0;
    if window
        .started
        .is_none_or(|started| now.duration_since(started) >= WINDOW)
    {
        earlier_dropped = window.dropped;
        *window = Window {
            started: Some(now),
            admitted: 0,
            dropped: 0,
        };
    }
    if window.admitted < MAX_PER_WINDOW {
        window.admitted += 1;
        Some(earlier_dropped)
    } else {
        window.dropped += 1;
        None
    }
}

/// The longest prefix of `text` that is at most `limit` bytes and ends on a character boundary.
fn cap(text: &str, limit: usize) -> &str {
    let mut end = text.len().min(limit);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[tauri::command]
pub fn log_ui_error(report: UiErrorReport) {
    let admitted = match WINDOW_STATE.lock() {
        Ok(mut window) => admit(&mut window, Instant::now()),
        Err(_) => None,
    };
    let Some(earlier_dropped) = admitted else {
        return;
    };
    if earlier_dropped > 0 {
        tracing::warn!(
            dropped = earlier_dropped,
            "UI error reports were refused over the limit"
        );
    }
    // One line per event: the log writer redacts line by line.
    let stack = report
        .stack
        .as_deref()
        .map(|stack| cap(stack, MAX_STACK_BYTES).replace('\n', " | "))
        .unwrap_or_default();
    let source = report
        .source
        .as_deref()
        .map(|source| cap(source, MAX_SOURCE_BYTES).replace('\n', " | "))
        .unwrap_or_default();
    tracing::error!(
        target: "neutrafi::ui",
        kind = cap(&report.kind, MAX_KIND_BYTES).replace(['\n', '\r'], " "),
        source = %source,
        stack = %stack,
        "UI error: {}",
        cap(&report.message, MAX_MESSAGE_BYTES).replace(['\n', '\r'], " | ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_admitted_up_to_the_limit_and_counted_after_it() {
        let mut window = Window::default();
        let start = Instant::now();
        for _ in 0..MAX_PER_WINDOW {
            assert_eq!(admit(&mut window, start), Some(0));
        }
        assert_eq!(admit(&mut window, start), None);
        assert_eq!(admit(&mut window, start), None);
        // A new window admits again and reports how many were refused.
        let later = start + WINDOW;
        assert_eq!(admit(&mut window, later), Some(2));
        assert_eq!(admit(&mut window, later), Some(0));
    }

    #[test]
    fn caps_cut_on_a_character_boundary() {
        assert_eq!(cap("hello", 10), "hello");
        assert_eq!(cap("hello", 3), "hel");
        // `é` is two bytes; cutting at byte 2 would split it.
        assert_eq!(cap("aé", 2), "a");
        assert_eq!(cap("aé", 3), "aé");
    }

    #[test]
    fn reports_deserialise_from_the_camel_case_payload() {
        let report: UiErrorReport = serde_json::from_str(
            r#"{"kind":"boundary","message":"boom","stack":"at x","source":"in Home"}"#,
        )
        .expect("valid payload");
        assert_eq!(report.kind, "boundary");
        assert_eq!(report.source.as_deref(), Some("in Home"));
        let minimal: UiErrorReport =
            serde_json::from_str(r#"{"kind":"error","message":"m"}"#).expect("optional fields");
        assert!(minimal.stack.is_none());
    }
}
