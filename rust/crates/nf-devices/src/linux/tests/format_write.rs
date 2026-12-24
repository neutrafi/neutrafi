//! The Linux format writes against a fake command runner and a temp config
//! folder. No real config is written, no service restarted, no audio touched.

use super::super::fake_pactl::FakePactl;
use super::super::format_config::{self, Layout, Rule};
use super::super::format_env::{CommandRunner, FormatEnv};
use super::super::format_write::rate_reason;
use super::super::LinuxBackend;
use crate::service::DeviceBackend;
use crate::types::DeviceError;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const DUMP: &str = include_str!("pw_dump_sinks.json");
/// The uid: the base name. `ALSA_NODE` is what `pw-dump` shows before a restart.
const ALSA: &str = "alsa_output.pci-0000_00_1f.3.iec958-stereo";
const ALSA_NODE: &str = "alsa_output.pci-0000_00_1f.3.iec958-stereo.99";
const BLUETOOTH: &str = "bluez_output.00_00_00_00_00_00";
const RESTART: &str = "systemctl --user restart wireplumber.service";
const CONF: &str = "wireplumber/wireplumber.conf.d/90-neutrafi-format.conf";

/// Answers the commands the format code runs, and records each one.
#[derive(Debug)]
struct FakeRunner {
    version: String,
    service: String,
    dump: String,
    after_restart: Option<String>,
    restarted: AtomicBool,
    /// systemd refuses the restart, as after several quick ones.
    refuses_restart: AtomicBool,
    calls: Mutex<Vec<String>>,
}

impl FakeRunner {
    fn new(version: &str, service: &str) -> Arc<Self> {
        Self::with_dump(version, service, DUMP.to_string())
    }

    fn with_dump(version: &str, service: &str, dump: String) -> Arc<Self> {
        Arc::new(Self {
            version: version.to_string(),
            service: service.to_string(),
            dump,
            after_restart: None,
            restarted: AtomicBool::new(false),
            refuses_restart: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn with_dump_after_restart(
        version: &str,
        service: &str,
        dump: String,
        after_restart: String,
    ) -> Arc<Self> {
        Arc::new(Self {
            version: version.to_string(),
            service: service.to_string(),
            dump,
            after_restart: Some(after_restart),
            restarted: AtomicBool::new(false),
            refuses_restart: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl CommandRunner for FakeRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<String, DeviceError> {
        let line = format!("{program} {}", args.join(" "))
            .trim_end()
            .to_string();
        self.calls.lock().unwrap().push(line.clone());
        match line.as_str() {
            "wireplumber --version" => Ok(self.version.clone()),
            "systemctl --user show -p LoadState --value wireplumber.service" => {
                Ok(self.service.clone())
            }
            "systemctl --user restart wireplumber.service"
                if self.refuses_restart.load(Ordering::Acquire) =>
            {
                Err(DeviceError::Io("start request repeated".to_string()))
            }
            "systemctl --user restart wireplumber.service" => {
                self.restarted.store(true, Ordering::Release);
                Ok(String::new())
            }
            "pw-dump" => Ok(self
                .after_restart
                .as_ref()
                .filter(|_| self.restarted.load(Ordering::Acquire))
                .unwrap_or(&self.dump)
                .clone()),
            _ => Err(DeviceError::Io(format!("unexpected command `{line}`"))),
        }
    }
}

/// A temporary config home, removed when the test ends.
struct TempHome(PathBuf);

impl TempHome {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nf-format-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn backend(runner: &Arc<FakeRunner>, home: &TempHome) -> LinuxBackend {
    backend_with_pactl(runner, home, &FakePactl::new())
}

fn backend_with_pactl(
    runner: &Arc<FakeRunner>,
    home: &TempHome,
    pactl: &FakePactl,
) -> LinuxBackend {
    LinuxBackend {
        mixer_seen: OnceLock::new(),
        format: FormatEnv {
            runner: runner.clone(),
            config_home: Some(home.path().to_path_buf()),
            settle: Duration::ZERO,
            attempts: 1,
        },
        pactl: Arc::new(pactl.clone()),
    }
}

fn conf_path(home: &TempHome) -> PathBuf {
    home.path().join(CONF)
}

/// A `pw-dump` with one ALSA sink named `node` whose EnumFormat offers
/// `formats` in order and the rates in `rate`.
fn sink_dump_with(node: &str, formats: &[&str], rate: serde_json::Value) -> String {
    let mut format = serde_json::Map::new();
    for (index, name) in formats.iter().enumerate() {
        let key = if index == 0 {
            "default".to_string()
        } else {
            format!("alt{index}")
        };
        format.insert(key, (*name).into());
    }
    serde_json::json!([{
        "id": 0,
        "type": "PipeWire:Interface:Node",
        "info": {
            "props": {
                "audio.channels": 2,
                "factory.name": "api.alsa.pcm.sink",
                "media.class": "Audio/Sink",
                "node.name": node,
            },
            "params": {
                "EnumFormat": [{
                    "mediaType": "audio",
                    "mediaSubtype": "raw",
                    "channels": 2,
                    "format": format,
                    "rate": rate,
                }],
            },
        },
    }])
    .to_string()
}

/// A `pw-dump` with one ALSA sink named `node`, offering 44.1–96 kHz.
fn sink_dump(node: &str, formats: &[&str]) -> String {
    sink_dump_with(
        node,
        formats,
        serde_json::json!({"default": 48000, "min": 44100, "max": 96000}),
    )
}

#[test]
fn a_sink_offering_only_s24_32le_gets_that_name() {
    let home = TempHome::new("s2432");
    let runner = FakeRunner::with_dump("0.5.21", "loaded", sink_dump(ALSA, &["S24_32LE", "S16LE"]));
    backend(&runner, &home).set_bit_depth(ALSA, 24).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(text.contains("audio.format = \"S24_32LE\""), "{text}");
}

#[test]
fn a_sink_offering_only_s24le_gets_that_name() {
    let home = TempHome::new("s24");
    let runner = FakeRunner::with_dump("0.5.21", "loaded", sink_dump(ALSA, &["S24LE", "S16LE"]));
    backend(&runner, &home).set_bit_depth(ALSA, 24).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(text.contains("audio.format = \"S24LE\""), "{text}");
    assert!(!text.contains("S24_32LE"), "{text}");
}

#[test]
fn a_sink_offering_both_24_bit_names_gets_the_container_one() {
    let home = TempHome::new("both24");
    let runner = FakeRunner::with_dump("0.5.21", "loaded", sink_dump(ALSA, &["S24LE", "S24_32LE"]));
    backend(&runner, &home).set_bit_depth(ALSA, 24).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(text.contains("audio.format = \"S24_32LE\""), "{text}");
}

#[test]
fn a_24_bit_request_is_refused_when_the_sink_offers_no_24_bit_format() {
    let home = TempHome::new("no24");
    let runner = FakeRunner::with_dump("0.5.21", "loaded", sink_dump(ALSA, &["S32LE", "S16LE"]));
    let error = backend(&runner, &home).set_bit_depth(ALSA, 24).unwrap_err();
    assert!(matches!(error, DeviceError::Invalid(_)));
    assert!(
        error.to_string().contains("does not offer 24-bit"),
        "{error}"
    );
    assert!(!conf_path(&home).exists());
}

#[test]
fn only_a_non_alsa_sink_has_a_rate_reason() {
    let home = TempHome::new("reasons");
    let backend = backend(&FakeRunner::new("0.5.21", "loaded"), &home);
    let sinks = backend.pw_sinks().unwrap();
    assert_eq!(rate_reason(sinks.get(ALSA)), None);
    let reason = rate_reason(sinks.get(BLUETOOTH)).expect("a reason");
    assert!(reason.contains("not an ALSA device"), "{reason}");
    assert_eq!(rate_reason(None), None);
}

#[test]
fn the_format_is_read_from_pw_dump() {
    let home = TempHome::new("read");
    let format = backend(&FakeRunner::new("0.5.21", "loaded"), &home)
        .output_format(ALSA)
        .unwrap();
    assert_eq!(format.channels, 2);
    // Suspended when captured: no running bit depth is reported.
    assert_eq!(format.bit_depth, None);
    assert_eq!(format.available_bit_depths, [16, 32]);
    assert_eq!(format.buffer_frames, None);
    assert!(format.buffer_writable && format.bit_depth_writable);
    assert_eq!(format.read_only_reason, None);
}

#[test]
fn an_output_that_is_not_alsa_is_read_only_with_a_reason() {
    let home = TempHome::new("reason");
    let format = backend(&FakeRunner::new("0.5.21", "loaded"), &home)
        .output_format(BLUETOOTH)
        .unwrap();
    assert!(!format.buffer_writable && !format.bit_depth_writable);
    let reason = format.read_only_reason.expect("a reason");
    assert!(reason.contains("not an ALSA device"), "{reason}");
}

#[test]
fn an_unknown_output_is_not_found() {
    let home = TempHome::new("missing");
    let error = backend(&FakeRunner::new("0.5.21", "loaded"), &home)
        .output_format("no-such-sink")
        .unwrap_err();
    assert!(matches!(error, DeviceError::NotFound(_)));
}

#[test]
fn a_bit_depth_writes_one_rule_and_restarts_wireplumber() {
    let home = TempHome::new("write");
    let runner = FakeRunner::new("0.5.21", "loaded");
    backend(&runner, &home).set_bit_depth(ALSA, 32).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(text.contains("audio.format = \"S32LE\""), "{text}");
    assert!(runner.calls().iter().any(|call| call == RESTART));
}

#[test]
fn later_changes_keep_the_earlier_values_of_the_same_output() {
    let home = TempHome::new("keep");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let backend = backend(&runner, &home);
    backend.set_period(ALSA, 1024).unwrap();
    backend.set_period(BLUETOOTH, 0).unwrap_err();
    backend.set_bit_depth(ALSA, 16).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(text.contains("api.alsa.period-size = 1024"), "{text}");
    assert!(text.contains("audio.format = \"S16LE\""), "{text}");
    assert_eq!(text.matches("neutrafi-rule").count(), 1);
}

#[test]
fn default_removes_the_setting_and_then_the_file() {
    let home = TempHome::new("default");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let backend = backend(&runner, &home);
    backend.set_bit_depth(ALSA, 24).unwrap_err();
    backend.set_bit_depth(ALSA, 32).unwrap();
    assert!(conf_path(&home).exists());
    backend.set_bit_depth(ALSA, 0).unwrap();
    assert!(
        !conf_path(&home).exists(),
        "the file is removed when no rule is left"
    );
}

#[test]
fn default_keeps_the_other_settings_of_the_same_output() {
    let home = TempHome::new("partial");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let backend = backend(&runner, &home);
    backend.set_period(ALSA, 256).unwrap();
    backend.set_bit_depth(ALSA, 32).unwrap();
    backend.set_bit_depth(ALSA, 0).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(text.contains("api.alsa.period-size = 256"));
    assert!(!text.contains("audio.format"));
}

#[test]
fn a_restart_that_fails_leaves_the_settings_as_they_were() {
    let home = TempHome::new("restart-fails");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let backend = backend(&runner, &home);
    runner.refuses_restart.store(true, Ordering::Release);
    assert!(backend.set_depth(ALSA, 16).is_err());
    assert!(!conf_path(&home).exists(), "no file was there before");

    runner.refuses_restart.store(false, Ordering::Release);
    backend.set_depth(ALSA, 16).unwrap();
    let before = fs::read_to_string(conf_path(&home)).unwrap();
    runner.refuses_restart.store(true, Ordering::Release);
    assert!(backend.set_depth(ALSA, 32).is_err());
    assert_eq!(fs::read_to_string(conf_path(&home)).unwrap(), before);
}

#[test]
fn a_file_edited_by_hand_is_refused_and_left_alone() {
    let home = TempHome::new("hand");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let path = conf_path(&home);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "monitor.alsa.rules = []\n").unwrap();
    let error = backend(&runner, &home).set_period(ALSA, 512).unwrap_err();
    assert!(error.is_unsupported());
    assert!(error.to_string().contains("edited by hand"), "{error}");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "monitor.alsa.rules = []\n"
    );
    assert!(!runner.calls().iter().any(|call| call == RESTART));
}

#[test]
fn a_session_without_the_service_is_refused_before_any_write() {
    let home = TempHome::new("nosvc");
    let runner = FakeRunner::new("0.5.21", "not-found");
    let error = backend(&runner, &home).set_bit_depth(ALSA, 32).unwrap_err();
    assert!(error.is_unsupported());
    assert!(!conf_path(&home).exists());
}

#[test]
fn an_output_that_is_not_alsa_is_refused_without_a_write() {
    let home = TempHome::new("bt");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let backend = backend(&runner, &home);
    assert!(backend
        .set_bit_depth(BLUETOOTH, 24)
        .unwrap_err()
        .is_unsupported());
    assert!(backend
        .set_buffer_frames(BLUETOOTH, 256)
        .unwrap_err()
        .is_unsupported());
    assert!(!conf_path(&home).exists());
}

#[test]
fn a_depth_the_device_does_not_offer_is_refused_without_a_write() {
    let home = TempHome::new("offer");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let error = backend(&runner, &home).set_bit_depth(ALSA, 24).unwrap_err();
    assert!(matches!(error, DeviceError::Invalid(_)));
    assert!(!conf_path(&home).exists());
}

#[test]
fn a_rate_the_device_does_not_offer_is_refused_without_a_write() {
    let home = TempHome::new("rate");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let error = backend(&runner, &home)
        .set_sample_rate(ALSA, 12_345.0)
        .unwrap_err();
    assert!(matches!(error, DeviceError::Invalid(_)));
    assert!(!conf_path(&home).exists());
}

#[test]
fn wireplumber_04_writes_the_lua_fragment() {
    let home = TempHome::new("lua");
    let runner = FakeRunner::new("wireplumber 0.4.17", "loaded");
    backend(&runner, &home).set_period(ALSA, 1024).unwrap();
    let path = home
        .path()
        .join("wireplumber/main.lua.d/51-neutrafi-format.lua");
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains("table.insert(alsa_monitor.rules"));
    assert!(text.contains("[\"api.alsa.period-size\"] = 1024"));
    assert!(runner.calls().iter().any(|call| call == RESTART));
}

#[test]
fn an_unknown_wireplumber_writes_nothing() {
    let home = TempHome::new("ver");
    let runner = FakeRunner::new("", "loaded");
    assert!(backend(&runner, &home)
        .set_period(ALSA, 1024)
        .unwrap_err()
        .is_unsupported());
    assert!(!home.path().join("wireplumber").exists());
}

#[test]
fn a_node_with_a_duplicate_suffix_is_found_by_its_base_name() {
    let home = TempHome::new("suffix");
    let runner = FakeRunner::with_dump(
        "0.5.21",
        "loaded",
        sink_dump(ALSA_NODE, &["S32LE", "S16LE"]),
    );
    backend(&runner, &home).set_bit_depth(ALSA, 32).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(
        text.contains(
            r#"node.name = "~^alsa_output\\.pci-0000_00_1f\\.3\\.iec958-stereo(\\.[0-9]+)?$""#
        ),
        "{text}"
    );
}

#[test]
fn the_first_rule_stores_what_the_node_offered() {
    let home = TempHome::new("stored");
    let runner = FakeRunner::with_dump("0.5.21", "loaded", sink_dump(ALSA, &["S24_32LE", "S16LE"]));
    backend(&runner, &home).set_bit_depth(ALSA, 32).unwrap_err();
    backend(&runner, &home).set_bit_depth(ALSA, 16).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(
        text.contains(r#""offered_rates":[44100,48000,88200,96000]"#),
        "{text}"
    );
    assert!(
        text.contains(r#""offered_formats":["S16LE","S24_32LE"]"#),
        "{text}"
    );
}

#[test]
fn the_stored_lists_stay_available_while_the_rule_forces_the_node() {
    let home = TempHome::new("kept");
    let open = FakeRunner::with_dump("0.5.21", "loaded", sink_dump(ALSA, &["S24_32LE", "S16LE"]));
    backend(&open, &home).set_bit_depth(ALSA, 16).unwrap();
    // With the rule in place the node offers only what the rule forces.
    let forced = FakeRunner::with_dump(
        "0.5.21",
        "loaded",
        sink_dump_with(ALSA, &["S16LE"], serde_json::json!({"default": 44100})),
    );
    let backend = backend(&forced, &home);
    let sink = &backend.pw_sinks().unwrap()[ALSA];
    assert_eq!(sink.rates, [44_100.0, 48_000.0, 88_200.0, 96_000.0]);
    assert_eq!(sink.bit_depths, [16, 24]);
    backend.set_bit_depth(ALSA, 24).unwrap();
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(text.contains("audio.format = \"S24_32LE\""), "{text}");
    let refused = backend.set_sample_rate(ALSA, 12_345.0).unwrap_err();
    assert!(matches!(refused, DeviceError::Invalid(_)), "{refused}");
}

#[test]
fn an_old_rule_without_stored_lists_offers_what_the_node_offers() {
    let home = TempHome::new("old");
    let path = conf_path(&home);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let old = format_config::render(
        Layout::Conf05,
        &[Rule {
            node: ALSA.to_string(),
            rate: Some(44_100),
            format: None,
            period: None,
            offered_rates: None,
            offered_formats: None,
        }],
    );
    fs::write(&path, old).unwrap();
    let forced = FakeRunner::with_dump(
        "0.5.21",
        "loaded",
        sink_dump_with(ALSA, &["S16LE"], serde_json::json!({"default": 44100})),
    );
    let error = backend(&forced, &home).set_bit_depth(ALSA, 24).unwrap_err();
    assert!(
        error.to_string().contains("does not offer 24-bit"),
        "{error}"
    );
}

fn pactl_sink(name: &str) -> String {
    serde_json::json!([{
        "index": 56,
        "name": name,
        "description": "Built-in Audio",
        "sample_specification": "s32le 2ch 48000Hz",
        "channel_map": "front-left,front-right",
        "mute": false,
        "volume": {"front-left": {"value": 32768}, "front-right": {"value": 32768}},
        "flags": ["HW_VOLUME_CTRL"],
        "properties": {"device.bus": "pci"},
    }])
    .to_string()
}

#[test]
fn a_valid_rate_is_written_read_back_and_zero_removes_it() {
    let home = TempHome::new("vrate");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let pactl = FakePactl::new();
    pactl.ok("-f json list sinks", pactl_sink(ALSA));
    pactl.ok("get-default-sink", format!("{ALSA}\n"));
    let backend = backend_with_pactl(&runner, &home, &pactl);

    let device = backend.set_sample_rate(ALSA, 48_000.0).unwrap();
    assert_eq!(device.uid, ALSA);
    let text = fs::read_to_string(conf_path(&home)).unwrap();
    assert!(text.contains("audio.rate = 48000"), "{text}");
    assert!(runner.calls().iter().any(|call| call == RESTART));

    let settled = backend.set_sample_rate(ALSA, 0.0).unwrap();
    assert_eq!(settled.uid, ALSA);
    assert!(
        !conf_path(&home).exists(),
        "the file is removed once no rule value is left"
    );
}

#[test]
fn non_finite_or_tiny_sample_rates_are_refused_before_a_write() {
    let home = TempHome::new("badrate");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let backend = backend(&runner, &home);
    for rate in [f64::NAN, f64::INFINITY, 0.5, -4.0] {
        let error = backend.set_sample_rate(ALSA, rate).unwrap_err();
        assert!(
            matches!(error, DeviceError::Invalid(_)),
            "{rate}: {error:?}"
        );
    }
    assert!(!conf_path(&home).exists());
}

#[test]
fn unknown_or_missing_bit_depth_formats_are_refused() {
    let home = TempHome::new("bits");
    let runner = FakeRunner::with_dump("0.5.21", "loaded", sink_dump(ALSA, &["S32LE", "S16LE"]));
    let error = backend(&runner, &home).set_bit_depth(ALSA, 8).unwrap_err();
    assert!(matches!(error, DeviceError::Invalid(_)), "{error:?}");

    let empty = FakeRunner::with_dump(
        "0.5.21",
        "loaded",
        sink_dump_with(ALSA, &[], serde_json::json!({"default": 48000})),
    );
    let error = backend(&empty, &home).set_bit_depth(ALSA, 16).unwrap_err();
    assert!(
        matches!(error, DeviceError::Unsupported(ref message) if message.contains("sample formats")),
        "{error:?}"
    );
    assert!(!conf_path(&home).exists());
}

#[test]
fn a_missing_config_folder_is_refused_before_any_write() {
    let home = TempHome::new("nohome");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let mut backend = backend(&runner, &home);
    backend.format.config_home = None;
    let error = backend.set_bit_depth(ALSA, 16).unwrap_err();
    assert!(error.is_unsupported());
    assert!(
        error.to_string().contains("cannot find your config folder"),
        "{error}"
    );
    assert!(!runner.calls().iter().any(|call| call == RESTART));
}

#[test]
fn settled_reads_retry_a_vanished_sink_then_report_not_found() {
    let home = TempHome::new("retry");
    let runner = FakeRunner::with_dump_after_restart(
        "0.5.21",
        "loaded",
        sink_dump(ALSA, &["S32LE", "S16LE"]),
        "[]".to_string(),
    );
    let mut backend = backend(&runner, &home);
    backend.format.attempts = 2;
    let error = backend.set_period(ALSA, 512).unwrap_err();
    assert!(matches!(error, DeviceError::NotFound(_)), "{error:?}");
    let dumps = runner
        .calls()
        .iter()
        .filter(|call| call.as_str() == "pw-dump")
        .count();
    assert_eq!(dumps, 3, "the write read once and the settle read twice");
}

#[test]
fn a_sink_without_reported_channels_reads_them_from_pactl() {
    let home = TempHome::new("channels");
    let dump = serde_json::json!([{
        "id": 0,
        "type": "PipeWire:Interface:Node",
        "info": {
            "props": {
                "factory.name": "api.alsa.pcm.sink",
                "media.class": "Audio/Sink",
                "node.name": ALSA,
            },
            "params": {
                "EnumFormat": [{
                    "mediaType": "audio",
                    "mediaSubtype": "raw",
                    "format": "S32LE",
                    "rate": 48000,
                }],
            },
        },
    }])
    .to_string();
    let runner = FakeRunner::with_dump("0.5.21", "loaded", dump);
    let pactl = FakePactl::new();
    pactl.ok("-f json list sinks", pactl_sink(ALSA));
    let format = backend_with_pactl(&runner, &home, &pactl)
        .output_format(ALSA)
        .unwrap();
    assert_eq!(format.channels, 2);
}

#[test]
fn unreadable_and_unwritable_config_files_are_reported() {
    let home = TempHome::new("ioerr");
    let runner = FakeRunner::new("0.5.21", "loaded");
    let path = conf_path(&home);
    fs::create_dir_all(&path).unwrap();
    let backend = self::backend(&runner, &home);
    let error = backend.set_period(ALSA, 512).unwrap_err();
    assert!(
        matches!(error, DeviceError::Io(ref message) if message.contains("90-neutrafi-format.conf")),
        "{error:?}"
    );
    fs::remove_dir_all(&path).unwrap();

    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let temp = path.with_file_name("90-neutrafi-format.conf.tmp");
    fs::create_dir_all(&temp).unwrap();
    let error = backend.set_period(ALSA, 512).unwrap_err();
    assert!(matches!(error, DeviceError::Io(_)), "{error:?}");
    fs::remove_dir_all(&temp).unwrap();
}
