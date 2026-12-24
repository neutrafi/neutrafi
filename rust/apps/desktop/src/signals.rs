//! Linux: a logout, a shutdown, `kill` or Ctrl+C ends an app with a signal. It
//! quits Neutrafi as Quit does, so the default output goes back to the user's.

use std::task::Poll;
use std::time::Duration;
use tokio::signal::unix::{signal, SignalKind};

extern "C" {
    #[link_name = "signal"]
    fn set_action(signal: i32, action: usize) -> usize;
}
const DEFAULT_ACTION: usize = 0;

/// systemd sends SIGTERM and SIGHUP together at a logout, and a closed terminal
/// can send more than one. Signals this soon after the first belong to it.
const TOGETHER: Duration = Duration::from_secs(2);

/// Call `quit` at the first of these signals, on a thread of its own. After
/// `TOGETHER` they have their default action again, so one more signal then ends
/// a quit that hangs.
pub(crate) fn on_first(quit: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?;
    let mut signals = Vec::new();
    let entered = runtime.enter();
    for kind in [
        SignalKind::hangup(),
        SignalKind::interrupt(),
        SignalKind::terminate(),
    ] {
        if !ignored(&status, kind.as_raw_value()) {
            signals.push((kind, signal(kind)?));
        }
    }
    drop(entered);
    std::thread::Builder::new()
        .name("neutrafi-signals".into())
        .spawn(move || {
            runtime.block_on(std::future::poll_fn(|cx| {
                let mut each = signals.iter_mut();
                if each.any(|(_, signal)| signal.poll_recv(cx).is_ready()) {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            }));
            quit();
            std::thread::sleep(TOGETHER);
            for (kind, _) in &signals {
                // SAFETY: only sets the default action of a valid signal. Tokio never does.
                unsafe { set_action(kind.as_raw_value(), DEFAULT_ACTION) };
            }
        })?;
    Ok(())
}

/// Whether the process was started to ignore `signal`, as `nohup` does for SIGHUP.
/// `status` is the text of `/proc/self/status`.
fn ignored(status: &str, signal: i32) -> bool {
    status
        .lines()
        .find_map(|line| line.strip_prefix("SigIgn:"))
        .and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok())
        .is_some_and(|mask| mask & (1 << (signal - 1)) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    const CHILD: &str = "NEUTRAFI_SIGNAL_TEST_CHILD";

    /// A signal goes to a whole process, so the test runs itself again as one.
    #[test]
    fn the_first_signal_quits_and_only_a_later_one_ends_a_quit_that_hangs() {
        if std::env::var_os(CHILD).is_some() {
            on_first(|| println!("\nquit")).expect("signals");
            println!("\nready");
            std::thread::sleep(Duration::from_secs(20));
            return;
        }
        let test =
            "signals::tests::the_first_signal_quits_and_only_a_later_one_ends_a_quit_that_hangs";
        for first in ["HUP", "INT", "TERM"] {
            // `env` keeps its process ID. A test run in the background can ignore signals.
            let mut child = Command::new("env")
                .arg("--default-signal=HUP,INT,TERM")
                .arg(std::env::current_exe().expect("test program"))
                .args(["--exact", test, "--nocapture"])
                .env(CHILD, "1")
                .stdout(Stdio::piped())
                .spawn()
                .expect("child");
            let output = BufReader::new(child.stdout.take().expect("stdout"));
            let mut lines = output.lines().map_while(Result::ok);
            let id = child.id();
            let send = |signal: &str| {
                let kill = format!("kill -s {signal} {id}");
                let sent = Command::new("sh").args(["-c", &kill]).status();
                assert!(sent.expect("kill").success());
            };
            assert!(lines.any(|line| line == "ready"));
            send(first);
            assert!(lines.any(|line| line == "quit"), "SIG{first} did not quit");
            let quit = Instant::now();
            let ended = loop {
                send("HUP");
                std::thread::sleep(Duration::from_millis(50));
                if let Some(ended) = child.try_wait().expect("state of the child") {
                    break ended;
                }
            };
            let hangup = SignalKind::hangup().as_raw_value();
            assert_eq!(ended.signal(), Some(hangup), "after SIG{first}");
            assert!(quit.elapsed() > TOGETHER / 2, "SIGHUP cut the quit short");
        }
    }

    #[test]
    fn a_signal_the_process_was_started_to_ignore_is_left_alone() {
        let output = Command::new("env")
            .args(["--default-signal=TERM", "--ignore-signal=HUP"])
            .args(["cat", "/proc/self/status"])
            .output()
            .expect("cat");
        let status = String::from_utf8_lossy(&output.stdout);
        let hangup = SignalKind::hangup().as_raw_value();
        let terminate = SignalKind::terminate().as_raw_value();
        assert!(ignored(&status, hangup), "{status}");
        assert!(!ignored(&status, terminate), "{status}");
    }
}
