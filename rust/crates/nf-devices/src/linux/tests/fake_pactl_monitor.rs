//! Monitor tests against the scripted fake `pactl`: event parsing, reconnect
//! backoff and rejection of a missing or unpiped subscriber.

use super::fake_pactl::{make_backend, FakePactl};
use crate::service::DeviceBackend;
use crate::types::DeviceError;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A temp script folder removed when the test ends.
struct ScriptDir(PathBuf);

impl ScriptDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nf-pactl-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, body).unwrap();
        path
    }
}

impl Drop for ScriptDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn next_event(
    receiver: &std::sync::mpsc::Receiver<crate::types::DeviceEvent>,
) -> crate::types::DeviceEvent {
    receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("a device event arrived")
}

#[test]
fn monitor_emits_events_and_reconnects_after_the_reader_exits() {
    let dir = ScriptDir::new("monitor");
    let script = dir.script(
        "subscribe.sh",
        "if [ \"$1\" = \"1\" ]; then\n\
           printf \"Event 'change' on sink #56\\n\"\n\
           if [ \"$2\" = \"stay\" ]; then exec sleep 5; fi\n\
           exit 0\n\
         fi\n\
         printf \"Event 'new' on sink #57\\n\"\n\
         exec sleep 5\n",
    );
    let pactl = FakePactl::new();
    pactl.monitor_script(&script, true);
    let monitor = make_backend(&pactl).monitor().expect("monitor starts");
    // The first script stays alive: sink change emits Devices then Volume.
    let first = next_event(&monitor.receiver);
    let mut events = vec![first];
    events.push(next_event(&monitor.receiver));
    assert!(events.contains(&crate::types::DeviceEvent::Devices));
    assert!(events.contains(&crate::types::DeviceEvent::Volume));
    drop(monitor);
    assert_eq!(pactl.subscribe_calls(), 1);

    let respawn = dir.script(
        "respawn.sh",
        "if [ \"$1\" = \"1\" ]; then\n\
           printf \"Event 'change' on sink #56\\n\"\n\
           exit 0\n\
         fi\n\
         printf \"Event 'new' on sink #57\\n\"\n\
         exec sleep 5\n",
    );
    let pactl = FakePactl::new();
    pactl.monitor_script(&respawn, false);
    let monitor = make_backend(&pactl).monitor().expect("monitor starts");
    let first = next_event(&monitor.receiver);
    assert_eq!(first, crate::types::DeviceEvent::Devices);
    let second = next_event(&monitor.receiver);
    assert_eq!(second, crate::types::DeviceEvent::Volume);
    // The reader waits out its backoff, respawns, and announces the reconnect.
    let reconnected = next_event(&monitor.receiver);
    assert_eq!(reconnected, crate::types::DeviceEvent::Devices);
    assert!(pactl.subscribe_calls() >= 2);
    drop(monitor);
}

fn monitor_error(pactl: &FakePactl) -> DeviceError {
    match make_backend(pactl).monitor() {
        Err(error) => error,
        Ok(_) => panic!("the monitor should not start"),
    }
}

#[test]
fn monitor_rejects_a_missing_or_unpiped_pactl() {
    let missing = FakePactl::new();
    missing.subscribe_fails(io::ErrorKind::NotFound);
    let error = monitor_error(&missing);
    assert!(error.is_unsupported(), "{error:?}");
    assert!(error.to_string().contains("pulseaudio-utils"), "{error}");

    let broken = FakePactl::new();
    broken.subscribe_fails(io::ErrorKind::Other);
    let error = monitor_error(&broken);
    assert!(
        matches!(error, DeviceError::Io(ref message) if message.contains("could not run `pactl`")),
        "{error:?}"
    );

    let no_pipe = FakePactl::new();
    no_pipe.subscribe_without_stdout();
    let error = monitor_error(&no_pipe);
    assert!(
        matches!(error, DeviceError::Io(ref message) if message.contains("could not start the `pactl subscribe` reader")),
        "{error:?}"
    );
}

#[test]
fn a_failed_respawn_backs_off_until_the_monitor_stops() {
    let dir = ScriptDir::new("respawnfail");
    let script = dir.script(
        "once.sh",
        "printf \"Event 'change' on sink #56\\n\"\n\
         exit 0\n",
    );
    let pactl = FakePactl::new();
    pactl.monitor_script(&script, false);
    let monitor = make_backend(&pactl).monitor().expect("monitor starts");
    let _ = next_event(&monitor.receiver);
    let _ = next_event(&monitor.receiver);
    // Let the child exit, the reader take its child and wait out the backoff.
    let deadline = Instant::now() + Duration::from_secs(5);
    while pactl.subscribe_calls() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        pactl.subscribe_calls(),
        2,
        "the reader respawned after its backoff"
    );
    let stopped = Instant::now();
    drop(monitor);
    assert!(
        stopped.elapsed() < Duration::from_secs(1),
        "stopping wakes the reader from its backoff"
    );
}
