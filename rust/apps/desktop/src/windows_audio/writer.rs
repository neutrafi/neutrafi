//! The one worker thread that writes settings files, one for each output. A
//! change only names the output; the thread asks for its newest settings and
//! writes them: at most one write per output in 30 ms, unchanged content is not
//! written again, and a failed write leaves an error state and is retried.

use super::store::{settings_bytes, write_atomic};
use nf_live::LiveParams;
use std::collections::BTreeMap;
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
/// What an output, given by its id, plays at the moment of the call.
pub type Sound = Arc<dyn Fn(&str) -> LiveParams + Send + Sync>;

/// One output that has the effect, and where its settings go.
pub struct Target {
    pub output: String,
    pub path: PathBuf,
    pub sound: Sound,
    /// Bytes the session already wrote itself.
    pub written: Option<Vec<u8>>,
    pub status: Arc<Mutex<WriterStatus>>,
    pub notify: Notify,
}

pub enum Command {
    Start(Target),
    /// This output, or every one with `None`, plays something else now.
    Changed(Option<String>),
    Stop(String),
}

struct Entry {
    target: Target,
    changed: bool,
    /// The next write waits until then.
    not_before: Instant,
}

/// Starts the writer loop on its own thread. Tests keep the join handle;
/// production stores the sender in a process-wide `OnceLock`.
pub fn spawn_writer() -> (Sender<Command>, JoinHandle<()>) {
    let (sender, receiver) = mpsc::channel::<Command>();
    let handle = thread::Builder::new()
        .name("neutrafi-windows-writer".to_string())
        .spawn(move || {
            let mut entries = BTreeMap::new();
            loop {
                let due = entries.values().filter_map(Entry::due).min();
                let command = match due {
                    None => receiver
                        .recv()
                        .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
                    Some(due) => {
                        receiver.recv_timeout(due.saturating_duration_since(Instant::now()))
                    }
                };
                match command {
                    Ok(command) => apply(&mut entries, command),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let now = Instant::now();
                        for entry in entries.values_mut() {
                            if entry.due().is_some_and(|due| due <= now) {
                                write_due(entry, now);
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("spawn the settings writer");
    (sender, handle)
}

fn apply(entries: &mut BTreeMap<String, Entry>, command: Command) {
    match command {
        Command::Start(target) => {
            let entry = Entry {
                target,
                // A change after the session's own write found no entry here.
                changed: true,
                not_before: Instant::now(),
            };
            entries.insert(entry.target.output.clone(), entry);
        }
        Command::Changed(output) => {
            for (id, entry) in entries.iter_mut() {
                entry.changed |= output.as_ref().is_none_or(|output| output == id);
            }
        }
        Command::Stop(output) => {
            if let Some(entry) = entries.remove(&output) {
                set_error(&entry.target, None);
            }
        }
    }
}

impl Entry {
    /// When this output needs its next write, if it needs one.
    fn due(&self) -> Option<Instant> {
        self.changed.then_some(self.not_before)
    }
}

fn write_due(entry: &mut Entry, now: Instant) {
    let target = &mut entry.target;
    let failed = target
        .status
        .lock()
        .is_ok_and(|status| status.error.is_some());
    let written = settings_bytes(&(target.sound)(&target.output)).and_then(|bytes| {
        if failed || target.written.as_ref() != Some(&bytes) {
            write_atomic(&target.path, &bytes)?;
            target.written = Some(bytes);
        }
        Ok(())
    });
    entry.changed = written.is_err();
    entry.not_before = now
        + if entry.changed {
            RETRY_EVERY
        } else {
            WRITE_EVERY
        };
    set_error(&entry.target, written.err());
}

fn set_error(target: &Target, error: Option<String>) {
    let changed = match target.status.lock() {
        Ok(mut slot) => {
            let changed = slot.error != error;
            slot.error = error;
            changed
        }
        Err(_) => false,
    };
    if changed {
        (target.notify)();
    }
}

static GLOBAL: OnceLock<Sender<Command>> = OnceLock::new();

/// Starts to keep the settings file of one output up to date.
pub fn start(target: Target) {
    let _ = GLOBAL
        .get_or_init(|| spawn_writer().0)
        .send(Command::Start(target));
}

/// The sound of `output`, or of every output with `None`, changed. Called while
/// the correction lock is held, so it only sends on a channel. The writer waits
/// for that lock, so it never sees half of a change.
pub fn changed(output: Option<&str>) {
    if let Some(writer) = GLOBAL.get() {
        let _ = writer.send(Command::Changed(output.map(str::to_string)));
    }
}

/// Stops writing for `output`; its lock is being released.
pub fn stop(output: &str) {
    if let Some(writer) = GLOBAL.get() {
        let _ = writer.send(Command::Stop(output.to_string()));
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

    /// What the writer is given for one output, whose preamp is `preamp`.
    fn target(path: &std::path::Path, preamp: &Arc<Mutex<f32>>, notify: Notify) -> Target {
        let preamp = Arc::clone(preamp);
        Target {
            output: "out".to_string(),
            path: path.to_path_buf(),
            sound: Arc::new(move |_| params(*preamp.lock().unwrap())),
            written: None,
            status: Arc::default(),
            notify,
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
            target: Vec::new(),
            eq: nf_eq::GlobalEq {
                enabled: true,
                preamp_db: preamp,
                ..Default::default()
            },
            compare_offset_db: 0.0,
            check: None,
            limiter_ceiling_dbfs: nf_live::DEFAULT_LIMITER_CEILING_DBFS,
            route: nf_live::Route::default(),
        }
    }

    /// Long enough for a computer that also builds or runs other tests.
    fn wait_until(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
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
        let path = dir.join("live.json");
        let preamp = Arc::new(Mutex::new(-1.0));
        let bytes = settings_bytes(&params(-1.0)).expect("bytes");
        write(&path, &bytes).expect("initial write");
        let (tx, handle) = spawn_writer();
        let notified = Arc::new(Mutex::new(0_u32));
        let notify_count = Arc::clone(&notified);
        let notify: Notify = Arc::new(move || {
            if let Ok(mut count) = notify_count.lock() {
                *count += 1;
            }
        });
        let modified = || {
            fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .expect("mtime")
        };
        let first = modified();
        tx.send(Command::Start(Target {
            written: Some(bytes),
            ..target(&path, &preamp, notify)
        }))
        .expect("start");
        thread::sleep(Duration::from_millis(60));
        assert_eq!(modified(), first, "unchanged content is not written");
        assert_eq!(*notified.lock().unwrap(), 0);

        // A burst of changes settles on the last value within the throttle.
        for step in 0..20 {
            *preamp.lock().unwrap() = -(step as f32) - 1.0;
            tx.send(Command::Changed(Some("out".to_string())))
                .expect("changed");
        }
        let wanted = settings_bytes(&params(-20.0)).expect("wanted");
        assert!(wait_until(|| {
            fs::read(&path).ok().as_deref() == Some(wanted.as_slice())
        }));

        // The same value again, and a change of another output: no new write.
        thread::sleep(Duration::from_millis(60));
        let last = modified();
        tx.send(Command::Changed(None)).expect("changed");
        thread::sleep(Duration::from_millis(60));
        assert_eq!(modified(), last);
        *preamp.lock().unwrap() = -3.0;
        tx.send(Command::Changed(Some("another".to_string())))
            .expect("changed");
        thread::sleep(Duration::from_millis(60));
        assert_eq!(modified(), last);
        tx.send(Command::Stop("out".to_string())).expect("stop");
        drop(tx);
        handle.join().expect("join");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn writes_are_spaced_by_thirty_milliseconds() {
        let dir = temp("spacing");
        let path = dir.join("live.json");
        let preamp = Arc::new(Mutex::new(-1.0));
        let (tx, handle) = spawn_writer();
        tx.send(Command::Start(target(&path, &preamp, Arc::new(|| {}))))
            .expect("start");
        let mut stamps = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut previous = None;
        while stamps.len() < 4 && Instant::now() < deadline {
            *preamp.lock().unwrap() = -(stamps.len() as f32 + 2.0);
            tx.send(Command::Changed(None)).expect("changed");
            if let Ok(meta) = fs::metadata(&path) {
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
        drop(tx);
        handle.join().expect("join");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_write_shows_an_error_and_is_retried() {
        let dir = temp("retry");
        let path = dir.join("live.json");
        // A folder in place of the settings file makes the replacement fail.
        fs::create_dir(&path).expect("blocking folder");
        let (tx, handle) = spawn_writer();
        let notifications = Arc::new(Mutex::new(0_u32));
        let notify_count = Arc::clone(&notifications);
        let notify: Notify = Arc::new(move || {
            if let Ok(mut count) = notify_count.lock() {
                *count += 1;
            }
        });
        let blocked = target(&path, &Arc::new(Mutex::new(-3.0)), notify);
        let status = Arc::clone(&blocked.status);
        tx.send(Command::Start(blocked)).expect("start");
        assert!(wait_until(|| status.lock().unwrap().error.is_some()));
        // Another output is written all the same.
        let other = dir.join("other.json");
        let preamp = Arc::new(Mutex::new(-4.0));
        tx.send(Command::Start(Target {
            output: "other".to_string(),
            ..target(&other, &preamp, Arc::new(|| {}))
        }))
        .expect("start");
        assert!(wait_until(|| other.is_file()));
        // Retrying the same failing write does not notify on every retry.
        thread::sleep(Duration::from_millis(250));
        assert_eq!(*notifications.lock().unwrap(), 1);
        assert!(status.lock().unwrap().error.is_some());
        fs::remove_dir(&path).expect("remove blocker");
        assert!(wait_until(|| {
            status.lock().unwrap().error.is_none() && path.is_file()
        }));
        let expected = settings_bytes(&params(-3.0)).expect("bytes");
        assert_eq!(fs::read(&path).expect("read"), expected);
        drop(tx);
        handle.join().expect("join");
        let _ = fs::remove_dir_all(dir);
    }
}
