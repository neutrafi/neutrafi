//! A virtual input source for the measurement tests: `pw-loopback` takes what
//! plays into a sink and exposes it as an `Audio/Source` with its own name.
//! The child inherits this process's private PipeWire environment, and it is
//! killed on drop, so it never outlives the test's `Pipe`.

use super::client;
use super::pipe::wait_for;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// Waits until the fake sinks and the `default` metadata are up.
pub fn wait_for_sinks() {
    wait_for(Duration::from_secs(10), || {
        let snap = client::snapshot();
        snap.default_metadata
            && snap.id("fake-speakers").is_some()
            && snap.id("fake-headphones").is_some()
    })
    .expect("fake sinks and the default metadata are up");
}

pub struct Loopback {
    child: Child,
}

/// Starts a source named `source` that carries `sink`'s output. Returns `None`
/// (after saying why) when `pw-loopback` is missing, unless
/// `NF_PIPEWIRE_TESTS=require` makes that a failure.
pub fn start(source: &str, sink: &str) -> Option<Loopback> {
    let found = Command::new("pw-loopback")
        .arg("--help")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !found {
        if std::env::var("NF_PIPEWIRE_TESTS").as_deref() == Ok("require") {
            panic!("NF_PIPEWIRE_TESTS=require: pw-loopback is not installed");
        }
        eprintln!("skipping measurement test: pw-loopback is not installed");
        return None;
    }
    let child = Command::new("pw-loopback")
        .args(["-n", source, "-g", source, "-m", "[ FL FR ]"])
        .args(["-C", sink])
        .args(["-i", "stream.capture.sink=true"])
        .args([
            "-o",
            &format!("media.class=Audio/Source node.name={source}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn pw-loopback");
    Some(Loopback { child })
}

impl Loopback {
    /// Waits until the graph lists `name` as a node.
    pub fn await_node(&self, name: &str) {
        if wait_for(Duration::from_secs(10), || {
            client::snapshot().id(name).is_some()
        })
        .is_none()
        {
            panic!(
                "node {name} appears in the graph: {:?}",
                client::snapshot().nodes
            );
        }
    }

    /// Stops the source now, as a device that is unplugged would.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.kill();
    }
}
