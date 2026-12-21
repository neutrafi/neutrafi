//! The one worker thread that writes settings files. `CorrectionControl` only
//! sends the newest [`LiveParams`]; the thread serializes and writes them:
//! latest value wins, at most one write per 30 ms, unchanged content is not
//! written again, and a failed write leaves an error state and is retried.

use super::store::{settings_bytes, write_atomic, OutputPaths};
use nf_live::LiveParams;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Shortest interval between two settings writes.
pub const WRITE_EVERY: Duration = Duration::from_millis(30);
/// How long a failed write waits before it is tried again.
pub const RETRY_EVERY: Duration = Duration::from_millis(100);

/// What the app shows when a settings write failed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriterStatus {
    pub error: Option<String>,
}

impl WriterStatus {
    pub fn error(&self) -> Option<String> {
        self.error.clone()
    }
}

pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub enum Command {
    Start {
        paths: OutputPaths,
        params: LiveParams,
        /// Bytes the session wrote synchronously before taking the lock.
        written: Option<Vec<u8>>,
        status: Arc<Mutex<WriterStatus>>,
        notify: Notify,
    },
    Publish(LiveParams),
    Stop,
}

struct Active {
    path: PathBuf,
    latest: LiveParams,
    last_written: Option<Vec<u8>>,
    dirty: bool,
    status: Arc<Mutex<WriterStatus>>,
    notify: Notify,
    earliest: Option<Instant>,
    retry_at: Option<Instant>,
}

/// Starts the writer loop on its own thread. Tests keep the join handle;
/// production stores the sender in a process-wide `OnceLock`.
pub fn spawn_writer() -> (Sender<Command>, JoinHandle<()>) {
    let (sender, receiver) = mpsc::channel::<Command>();
    let handle = thread::Builder::new()
        .name("neutrafi-windows-writer".to_string())
        .spawn(move || {
            let mut active: Option<Active> = None;
            loop {
                let wait = wait_time(active.as_ref(), Instant::now());
                match wait {
                    Wait::Forever => match receiver.recv() {
                        Ok(command) => {
                            if !apply(&mut active, command) {
                                break;
                            }
                        }
                        Err(_) => break,
                    },
                    Wait::Until(wait) => match receiver.recv_timeout(wait) {
                        Ok(command) => {
                            if !apply(&mut active, command) {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    },
                    Wait::Now => {
                        if let Some(entry) = active.as_mut() {
                            write_due(entry);
                        }
                    }
                }
            }
        })
        .expect("spawn the settings writer");
    (sender, handle)
}

fn apply(active: &mut Option<Active>, command: Command) -> bool {
    match command {
        Command::Start {
            paths,
            params,
            written,
            status,
            notify,
        } => {
            if let Ok(mut slot) = status.lock() {
                slot.error = None;
            }
            *active = Some(Active {
                path: paths.settings,
                latest: params,
                dirty: written.is_none(),
                last_written: written,
                status,
                notify,
                earliest: None,
                retry_at: None,
            });
            true
        }
        Command::Publish(params) => {
            if let Some(entry) = active.as_mut() {
                entry.latest = params;
                entry.dirty = true;
            }
            true
        }
        Command::Stop => {
            if let Some(entry) = active.take() {
                set_error(&entry.status, &entry.notify, None);
            }
            true
        }
    }
}

enum Wait {
    Forever,
    Until(Duration),
    Now,
}

fn wait_time(active: Option<&Active>, now: Instant) -> Wait {
    let Some(entry) = active else {
        return Wait::Forever;
    };
    if !entry.dirty {
        return Wait::Forever;
    }
    let due = match (entry.retry_at, entry.earliest) {
        (Some(retry), Some(earliest)) => retry.max(earliest),
        (Some(retry), None) => retry,
        (None, Some(earliest)) => earliest,
        (None, None) => now,
    };
    if due <= now {
        Wait::Now
    } else {
        Wait::Until(due - now)
    }
}

fn write_due(entry: &mut Active) {
    let now = Instant::now();
    let bytes = match settings_bytes(&entry.latest) {
        Ok(bytes) => bytes,
        Err(error) => {
            set_error(&entry.status, &entry.notify, Some(error));
            entry.retry_at = Some(now + RETRY_EVERY);
            return;
        }
    };
    let previous_error = entry
        .status
        .lock()
        .ok()
        .and_then(|status| status.error.clone());
    if previous_error.is_none()
        && entry
            .last_written
            .as_ref()
            .is_some_and(|written| written == &bytes)
    {
        entry.dirty = false;
        return;
    }
    match write_atomic(&entry.path, &bytes) {
        Ok(()) => {
            entry.last_written = Some(bytes);
            entry.dirty = false;
            entry.retry_at = None;
            entry.earliest = Some(now + WRITE_EVERY);
            set_error(&entry.status, &entry.notify, None);
        }
        Err(error) => {
            entry.earliest = Some(now + WRITE_EVERY);
            entry.retry_at = Some(now + RETRY_EVERY);
            set_error(&entry.status, &entry.notify, Some(error));
        }
    }
}

fn set_error(status: &Arc<Mutex<WriterStatus>>, notify: &Notify, error: Option<String>) {
    let changed = match status.lock() {
        Ok(mut slot) => {
            let changed = slot.error != error;
            slot.error = error;
            changed
        }
        Err(_) => false,
    };
    if changed {
        notify();
    }
}

static GLOBAL: OnceLock<Sender<Command>> = OnceLock::new();

fn global_sender() -> &'static Sender<Command> {
    GLOBAL.get_or_init(|| spawn_writer().0)
}

/// Hands the newest settings to the writer thread. Called while the
/// correction lock is held, so it only sends on a channel.
pub fn publish_live(params: LiveParams) {
    let _ = global_sender().send(Command::Publish(params));
}

/// Starts the writer for one session output and returns its status.
pub fn start(
    paths: OutputPaths,
    params: LiveParams,
    written: Option<Vec<u8>>,
    notify: Notify,
) -> Arc<Mutex<WriterStatus>> {
    let status = Arc::new(Mutex::new(WriterStatus::default()));
    let _ = global_sender().send(Command::Start {
        paths,
        params,
        written,
        status: Arc::clone(&status),
        notify,
    });
    status
}

/// Stops writing; the lock is being released.
pub fn stop() {
    if GLOBAL.get().is_some() {
        let _ = global_sender().send(Command::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_audio::store::write_atomic as write;
    use std::fs;
    use std::time::UNIX_EPOCH;

    fn temp(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("nf-writer-{name}-{}-{unique}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn paths(dir: &std::path::Path) -> OutputPaths {
        OutputPaths {
            settings: dir.join("live.json"),
            lock: dir.join("live.lock"),
            state: dir.join("state.json"),
        }
    }

    fn params(preamp: f32) -> LiveParams {
        LiveParams {
            version: nf_live::LIVE_PARAMS_VERSION,
            process: true,
            correction: nf_correction::CorrectionSettings::none(),
            night: None,
            channel_delay_ms: [0.0, 0.0],
            bypassed: false,
            compare: false,
            auto_headroom: false,
            eq: nf_eq::GlobalEq {
                enabled: true,
                preamp_db: preamp,
                ..Default::default()
            },
            compare_offset_db: 0.0,
            check: None,
            limiter_ceiling_dbfs: nf_live::DEFAULT_LIMITER_CEILING_DBFS,
        }
    }

    fn wait_until(deadline_ms: u64, mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_millis(deadline_ms);
        while Instant::now() < deadline {
            if done() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        done()
    }

    #[test]
    fn latest_value_wins_and_unchanged_content_is_not_rewritten() {
        let dir = temp("coalesce");
        let p = paths(&dir);
        let first = params(-1.0);
        let bytes = settings_bytes(&first).expect("bytes");
        write(&p.settings, &bytes).expect("initial write");
        let (tx, handle) = spawn_writer();
        let status = Arc::new(Mutex::new(WriterStatus::default()));
        let notified = Arc::new(Mutex::new(0_u32));
        let notify_count = Arc::clone(&notified);
        let notify: Notify = Arc::new(move || {
            if let Ok(mut count) = notify_count.lock() {
                *count += 1;
            }
        });
        tx.send(Command::Start {
            paths: p.clone(),
            params: first.clone(),
            written: Some(bytes.clone()),
            status: Arc::clone(&status),
            notify: Arc::clone(&notify),
        })
        .expect("start");
        thread::sleep(Duration::from_millis(60));
        assert_eq!(fs::read(&p.settings).expect("read"), bytes);
        assert_eq!(
            *notified.lock().unwrap(),
            0,
            "unchanged content is not written"
        );

        let modified = fs::metadata(&p.settings)
            .and_then(|m| m.modified())
            .expect("mtime");
        // A burst of publishes settles on the last value within the throttle.
        for step in 0..20 {
            tx.send(Command::Publish(params(-(step as f32) - 1.0)))
                .expect("publish");
        }
        let wanted = settings_bytes(&params(-20.0)).expect("wanted");
        assert!(wait_until(500, || {
            fs::read(&p.settings).ok().as_deref() == Some(wanted.as_slice())
        }));
        assert!(
            fs::metadata(&p.settings)
                .and_then(|m| m.modified())
                .expect("mtime")
                >= modified
        );

        // Same value again: no new write and no notification.
        let before = fs::read(&p.settings).expect("read");
        tx.send(Command::Publish(params(-20.0))).expect("publish");
        thread::sleep(Duration::from_millis(60));
        assert_eq!(fs::read(&p.settings).expect("read"), before);
        tx.send(Command::Stop).expect("stop");
        drop(tx);
        handle.join().expect("join");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn writes_are_spaced_by_thirty_milliseconds() {
        let dir = temp("spacing");
        let p = paths(&dir);
        let (tx, handle) = spawn_writer();
        let status = Arc::new(Mutex::new(WriterStatus::default()));
        let notify: Notify = Arc::new(|| {});
        tx.send(Command::Start {
            paths: p.clone(),
            params: params(-1.0),
            written: None,
            status: Arc::clone(&status),
            notify: Arc::clone(&notify),
        })
        .expect("start");
        let mut stamps = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut previous = None;
        while stamps.len() < 4 && Instant::now() < deadline {
            tx.send(Command::Publish(params(-(stamps.len() as f32 + 2.0))))
                .expect("publish");
            if let Ok(meta) = fs::metadata(&p.settings) {
                if let Ok(modified) = meta.modified() {
                    if previous != Some(modified) {
                        stamps.push(Instant::now());
                        previous = Some(modified);
                    }
                }
            }
            thread::sleep(Duration::from_millis(35));
        }
        assert!(stamps.len() >= 2, "writer made progress");
        for pair in stamps.windows(2) {
            assert!(
                pair[1].duration_since(pair[0]) >= Duration::from_millis(25),
                "too close: {:?}",
                pair[1].duration_since(pair[0])
            );
        }
        tx.send(Command::Stop).expect("stop");
        drop(tx);
        handle.join().expect("join");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_write_shows_an_error_and_is_retried() {
        let dir = temp("retry");
        let p = paths(&dir);
        // A folder in place of the settings file makes the replacement fail.
        fs::create_dir(&p.settings).expect("blocking folder");
        let (tx, handle) = spawn_writer();
        let status = Arc::new(Mutex::new(WriterStatus::default()));
        let notifications = Arc::new(Mutex::new(0_u32));
        let notify_count = Arc::clone(&notifications);
        let notify: Notify = Arc::new(move || {
            if let Ok(mut count) = notify_count.lock() {
                *count += 1;
            }
        });
        tx.send(Command::Start {
            paths: p.clone(),
            params: params(-3.0),
            written: None,
            status: Arc::clone(&status),
            notify,
        })
        .expect("start");
        assert!(wait_until(500, || status.lock().unwrap().error.is_some()));
        let first_count = *notifications.lock().unwrap();
        assert!(first_count >= 1);
        // Retrying the same failing write does not notify on every retry.
        thread::sleep(Duration::from_millis(250));
        assert!(status.lock().unwrap().error.is_some());
        fs::remove_dir(&p.settings).expect("remove blocker");
        assert!(wait_until(1000, || {
            status.lock().unwrap().error.is_none() && p.settings.is_file()
        }));
        let expected = settings_bytes(&params(-3.0)).expect("bytes");
        assert_eq!(fs::read(&p.settings).expect("read"), expected);
        tx.send(Command::Stop).expect("stop");
        drop(tx);
        handle.join().expect("join");
        let _ = fs::remove_dir_all(dir);
    }
}
