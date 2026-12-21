//! The `pactl` backend against a scripted fake runner: every command line is
//! checked and no `pactl`, sound server or audio device is touched.

use super::format_env::{CommandRunner, FormatEnv};
use super::{LinuxBackend, PactlRunner};
use crate::service::DeviceBackend;
use crate::types::{DeviceError, Transport};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(super) const SINKS: &str = "-f json list sinks";
pub(super) const INPUTS: &str = "-f json list sink-inputs";
const DEFAULT: &str = "get-default-sink";

#[derive(Clone, Debug)]
pub(super) struct FakePactl {
    state: Arc<Mutex<State>>,
}

#[derive(Clone, Debug)]
enum SubscribeMode {
    Script { path: PathBuf, stay_first: bool },
    NoStdout,
    Fail(io::ErrorKind),
}

#[derive(Debug)]
struct State {
    calls: Vec<String>,
    replies: HashMap<String, VecDeque<Result<String, DeviceError>>>,
    subscribe_calls: usize,
    subscribe_mode: SubscribeMode,
}

impl FakePactl {
    pub(super) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                calls: Vec::new(),
                replies: HashMap::new(),
                subscribe_calls: 0,
                subscribe_mode: SubscribeMode::Fail(io::ErrorKind::NotFound),
            })),
        }
    }

    fn push(&self, key: &str, reply: Result<String, DeviceError>) {
        self.state
            .lock()
            .unwrap()
            .replies
            .entry(key.to_string())
            .or_default()
            .push_back(reply);
    }

    pub(super) fn ok(&self, key: &str, body: impl Into<String>) {
        self.push(key, Ok(body.into()));
    }

    pub(super) fn fail(&self, key: &str, error: DeviceError) {
        self.push(key, Err(error));
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }

    pub(super) fn count(&self, key: &str) -> usize {
        self.state
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|call| call.as_str() == key)
            .count()
    }

    pub(super) fn monitor_script(&self, path: &Path, stay_first: bool) {
        self.state.lock().unwrap().subscribe_mode = SubscribeMode::Script {
            path: path.to_path_buf(),
            stay_first,
        };
    }

    pub(super) fn subscribe_fails(&self, kind: io::ErrorKind) {
        self.state.lock().unwrap().subscribe_mode = SubscribeMode::Fail(kind);
    }

    pub(super) fn subscribe_without_stdout(&self) {
        self.state.lock().unwrap().subscribe_mode = SubscribeMode::NoStdout;
    }

    pub(super) fn subscribe_calls(&self) -> usize {
        self.state.lock().unwrap().subscribe_calls
    }
}

impl PactlRunner for FakePactl {
    fn run(&self, args: &[&str]) -> Result<String, DeviceError> {
        let key = args.join(" ");
        let mut state = self.state.lock().unwrap();
        state.calls.push(key.clone());
        let Some(replies) = state.replies.get_mut(&key) else {
            return Err(DeviceError::Io(format!("unexpected pactl {key}")));
        };
        // The last answer repeats, so a query called twice needs one reply.
        let reply = if replies.len() > 1 {
            replies.pop_front().unwrap()
        } else {
            replies.front().cloned().unwrap()
        };
        reply
    }

    fn subscribe(&self) -> io::Result<Child> {
        let (mode, call) = {
            let mut state = self.state.lock().unwrap();
            state.subscribe_calls += 1;
            (state.subscribe_mode.clone(), state.subscribe_calls)
        };
        match mode {
            SubscribeMode::Script { path, stay_first } => {
                let mut command = Command::new("sh");
                command
                    .arg(&path)
                    .arg(call.to_string())
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                if call == 1 && stay_first {
                    command.arg("stay");
                }
                command.spawn()
            }
            SubscribeMode::NoStdout => Command::new("sh")
                .args(["-c", "sleep 1"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn(),
            SubscribeMode::Fail(kind) => Err(io::Error::from(kind)),
        }
    }
}

#[derive(Debug)]
struct DumpRunner {
    dump: String,
}

impl CommandRunner for DumpRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, DeviceError> {
        if program == "pw-dump" && args.is_empty() {
            return Ok(self.dump.clone());
        }
        Err(DeviceError::Io(format!(
            "unexpected command `{program} {}`",
            args.join(" ")
        )))
    }
}

pub(super) fn make_backend(pactl: &FakePactl) -> LinuxBackend {
    LinuxBackend {
        pactl: Arc::new(pactl.clone()),
        format: FormatEnv {
            runner: Arc::new(DumpRunner {
                dump: String::new(),
            }),
            config_home: None,
            settle: Duration::ZERO,
            attempts: 1,
        },
        ..LinuxBackend::default()
    }
}

fn backend_with_dump(pactl: &FakePactl, dump: &str) -> LinuxBackend {
    LinuxBackend {
        format: FormatEnv {
            runner: Arc::new(DumpRunner {
                dump: dump.to_string(),
            }),
            config_home: None,
            settle: Duration::ZERO,
            attempts: 1,
        },
        ..make_backend(pactl)
    }
}

pub(super) fn sink(
    index: u32,
    name: &str,
    description: &str,
    mute: bool,
    volumes: Value,
    properties: Value,
) -> Value {
    json!({
        "index": index,
        "name": name,
        "description": description,
        "sample_specification": "s32le 2ch 48000Hz",
        "channel_map": "front-left,front-right",
        "mute": mute,
        "volume": volumes,
        "flags": ["HW_VOLUME_CTRL"],
        "properties": properties,
    })
}

pub(super) fn stereo(left: u32, right: u32) -> Value {
    json!({
        "front-left": {"value": left},
        "front-right": {"value": right},
    })
}

#[test]
fn list_devices_merges_pw_dump_rates_and_default_and_hides_neutrafi() {
    const ALSA: &str = "alsa_output.pci-0000_00_1f.3.iec958-stereo";
    const BLUETOOTH: &str = "bluez_output.00_00_00_00_00_00";
    let sinks = json!([
        sink(
            56,
            &format!("{ALSA}.99"),
            "Built-in Audio",
            false,
            stereo(32768, 16384),
            json!({"device.bus": "pci"}),
        ),
        sink(
            57,
            "neutrafi.3",
            "Neutrafi",
            false,
            stereo(65536, 65536),
            json!({"node.name": "neutrafi"}),
        ),
        sink(
            71,
            BLUETOOTH,
            "Headphones",
            true,
            stereo(32768, 32768),
            json!({"device.bus": "bluetooth"}),
        ),
    ]);
    let pactl = FakePactl::new();
    pactl.ok(SINKS, sinks.to_string());
    pactl.ok(DEFAULT, format!("{ALSA}.99\n"));
    let backend = backend_with_dump(&pactl, include_str!("pw_dump_sinks.json"));

    let devices = backend.list_devices().expect("devices");
    assert_eq!(devices.len(), 2, "Neutrafi's sink is not a device");
    let alsa = &devices[0];
    assert_eq!(alsa.uid, ALSA);
    assert_eq!(alsa.name, "Built-in Audio");
    assert!(alsa.is_default_output);
    assert_eq!(alsa.transport, Transport::Pci);
    assert_eq!(
        alsa.available_sample_rates,
        [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0]
    );
    assert_eq!(alsa.sample_rate_reason, None);
    let bluetooth = &devices[1];
    assert_eq!(bluetooth.uid, BLUETOOTH);
    assert!(!bluetooth.is_default_output);
    assert!(bluetooth.mute.as_ref().is_some_and(|mute| mute.muted));
    assert_eq!(bluetooth.available_sample_rates, [48_000.0]);
    assert!(bluetooth
        .sample_rate_reason
        .as_deref()
        .is_some_and(|reason| reason.contains("not an ALSA device")));
    assert_eq!(pactl.calls(), [SINKS, DEFAULT]);
}

#[test]
fn a_broken_pw_dump_leaves_the_device_list_without_rates() {
    let pactl = FakePactl::new();
    pactl.ok(
        SINKS,
        json!([sink(
            1,
            "dev-nodump",
            "DAC",
            false,
            stereo(65536, 65536),
            json!({"device.bus": "usb"}),
        )])
        .to_string(),
    );
    pactl.ok(DEFAULT, "dev-nodump\n");
    let devices = backend_with_dump(&pactl, "not json")
        .list_devices()
        .expect("devices still list");
    assert_eq!(devices.len(), 1);
    assert!(devices[0].available_sample_rates.is_empty());
    assert_eq!(devices[0].sample_rate_reason, None);
}

#[test]
fn default_output_handles_empty_values_errors_and_live_pins() {
    let empty = FakePactl::new();
    empty.ok(DEFAULT, "  \n");
    assert_eq!(make_backend(&empty).default_output_uid().unwrap(), None);
    assert_eq!(empty.calls(), [DEFAULT], "no sinks read for an empty name");

    let broken = FakePactl::new();
    broken.fail(DEFAULT, DeviceError::Io("no server".into()));
    let error = make_backend(&broken).default_output_uid().unwrap_err();
    assert!(error.to_string().contains("no server"), "{error}");

    let live = FakePactl::new();
    live.ok(DEFAULT, "neutrafi\n");
    live.ok(
        SINKS,
        json!([
            sink(
                56,
                "dev-live-target.99",
                "Desk DAC",
                false,
                stereo(65536, 65536),
                json!({}),
            ),
            sink(
                57,
                "neutrafi",
                "Neutrafi",
                false,
                stereo(65536, 65536),
                json!({"node.name": "neutrafi"}),
            ),
        ])
        .to_string(),
    );
    let inputs_with_sink = json!([{
        "index": 201,
        "sink": 56,
        "properties": {
            "node.name": "neutrafi-output",
            "application.name": "Neutrafi output",
        },
    }]);
    let inputs_with_target = json!([{
        "index": 201,
        "properties": {
            "node.name": "neutrafi-output",
            "target.object": "dev-live-target.99",
        },
    }]);
    live.ok(INPUTS, inputs_with_sink.to_string());
    live.ok(INPUTS, inputs_with_target.to_string());
    live.ok(INPUTS, "[]");
    assert_eq!(
        make_backend(&live).default_output_uid().unwrap(),
        Some("dev-live-target".to_string()),
        "the engine output's linked sink is the real default"
    );

    let none = FakePactl::new();
    none.ok(DEFAULT, "neutrafi");
    none.ok(
        SINKS,
        json!([sink(
            60,
            "dev-neutrafi-unlinked",
            "Desk DAC",
            false,
            stereo(65536, 65536),
            json!({}),
        )])
        .to_string(),
    );
    none.ok(INPUTS, "[]");
    assert_eq!(make_backend(&none).default_output_uid().unwrap(), None);
}
