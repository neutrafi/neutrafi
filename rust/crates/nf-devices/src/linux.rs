//! Linux backend: PipeWire or PulseAudio outputs through `pactl`.
//!
//! `pactl` talks to PulseAudio and to PipeWire's `pipewire-pulse` server, so
//! one command covers the mainstream desktops without linking a C audio
//! library. Every call runs with `LC_ALL=C` because `pactl` localises its
//! text output and older versions format JSON numbers with the locale.
//! Parsing is pure so the host tests cover it with fixture JSON.

use crate::service::{AppMixer, DeviceBackend, DeviceMonitor};
use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceKind, DeviceMute, DeviceVolume,
    Platform, ProcessAudioCapability, Transport,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

/// `PA_VOLUME_NORM`: 100 % on PulseAudio's raw volume scale.
const VOLUME_NORM: f64 = 65536.0;

const APP_MAX_PERCENT: u32 = 150;
const MIXER_DETAIL: &str = "Levels and mute use PipeWire's or PulseAudio's own volume mixer.";

/// Keys in priority order for one app's identity.
const APP_ID_KEYS: [&str; 4] = [
    "pipewire.access.portal.app_id",
    "application.id",
    "application.process.binary",
    "application.name",
];

#[derive(Clone, Debug, Default)]
pub struct LinuxBackend {
    mixer_seen: OnceLock<()>,
}

/// One entry of `pactl -f json list sinks`. Unknown fields are ignored.
#[derive(Debug, Deserialize)]
struct Sink {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    sample_specification: String,
    #[serde(default)]
    channel_map: String,
    #[serde(default)]
    mute: bool,
    #[serde(default)]
    volume: BTreeMap<String, ChannelVolume>,
    #[serde(default)]
    flags: Vec<String>,
    #[serde(default)]
    properties: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct ChannelVolume {
    value: u32,
}

impl Sink {
    /// Raw channel volumes in `channel_map` order, which is the order
    /// `pactl set-sink-volume` expects.
    fn channel_volumes(&self) -> Vec<u32> {
        ordered_volumes(&self.channel_map, &self.volume)
    }

    fn device_volume(&self) -> Option<DeviceVolume> {
        let peak = self.channel_volumes().into_iter().max()?;
        Some(DeviceVolume {
            level: (f64::from(peak) / VOLUME_NORM).clamp(0.0, 1.0) as f32,
            // PipeWire and PulseAudio always accept a sink volume; without a
            // hardware mixer they scale the stream in software.
            writable: true,
            path: if self.flags.iter().any(|flag| flag == "HW_VOLUME_CTRL") {
                "hardware"
            } else {
                "system"
            }
            .to_string(),
        })
    }

    fn device_mute(&self) -> DeviceMute {
        DeviceMute {
            muted: self.mute,
            writable: true,
        }
    }

    fn transport(&self) -> Transport {
        match self
            .properties
            .get("device.bus")
            .and_then(|bus| bus.as_str())
        {
            Some("usb") => Transport::Usb,
            Some("bluetooth") => Transport::Bluetooth,
            Some("pci") => Transport::Pci,
            _ => Transport::Unknown,
        }
    }

    fn into_device(self, default: Option<&str>) -> AudioDevice {
        let (channels, rate) = parse_sample_spec(&self.sample_specification);
        AudioDevice {
            uid: self.name.clone(),
            name: if self.description.is_empty() {
                self.name.clone()
            } else {
                self.description.clone()
            },
            kind: DeviceKind::Output,
            transport: self.transport(),
            // A sink always plays something; an unreadable spec still counts as an output.
            output_channels: channels.max(1),
            input_channels: 0,
            nominal_sample_rate: rate,
            available_sample_rates: Vec::new(),
            is_default_output: default == Some(self.name.as_str()),
            is_default_input: false,
            alive: true,
            volume: self.device_volume(),
            mute: Some(self.device_mute()),
        }
    }
}

fn ordered_volumes(channel_map: &str, volume: &BTreeMap<String, ChannelVolume>) -> Vec<u32> {
    let ordered: Vec<u32> = channel_map
        .split(',')
        .filter_map(|channel| volume.get(channel.trim()).map(|volume| volume.value))
        .collect();
    if ordered.len() == volume.len() {
        ordered
    } else {
        volume.values().map(|volume| volume.value).collect()
    }
}

/// One entry of `pactl -f json list sink-inputs`. Unknown fields are ignored.
#[derive(Debug, Deserialize)]
struct SinkInput {
    index: u32,
    #[serde(default)]
    corked: bool,
    #[serde(default)]
    mute: bool,
    #[serde(default)]
    channel_map: String,
    #[serde(default)]
    volume: BTreeMap<String, ChannelVolume>,
    #[serde(default)]
    properties: BTreeMap<String, serde_json::Value>,
}

impl SinkInput {
    fn text(&self, key: &str) -> Option<&str> {
        self.properties
            .get(key)
            .and_then(|value| value.as_str())
            // Linux marks a running program whose file was updated.
            .map(|value| value.trim().trim_end_matches(" (deleted)"))
            .filter(|value| !value.is_empty())
    }

    fn channel_volumes(&self) -> Vec<u32> {
        ordered_volumes(&self.channel_map, &self.volume)
    }

    fn identifier(&self) -> Option<String> {
        // Every Wine program runs in the same loader; Wine names the stream
        // after the program.
        if self
            .text("application.process.binary")
            .is_some_and(|binary| binary.starts_with("wine"))
        {
            if let Some(name) = self
                .text("application.name")
                .filter(|name| !name.starts_with("ALSA plug-in"))
            {
                return Some(name.to_string());
            }
        }
        APP_ID_KEYS
            .iter()
            .find_map(|key| self.text(key))
            .map(str::to_string)
    }

    fn is_self(&self) -> bool {
        if self
            .text("application.process.binary")
            .is_some_and(|binary| binary.eq_ignore_ascii_case("neutrafi"))
        {
            return true;
        }
        self.text("application.process.id")
            .and_then(|pid| pid.parse::<u32>().ok())
            .is_some_and(|pid| pid == std::process::id())
    }

    fn name(&self, identifier: &str) -> String {
        let app_name = self.text("application.name").unwrap_or("");
        let binary = self.text("application.process.binary").unwrap_or("");
        let generic = app_name.is_empty()
            || app_name.eq_ignore_ascii_case("chromium")
            || app_name.starts_with("ALSA plug-in");
        if generic && !binary.is_empty() {
            binary.to_string()
        } else if !app_name.is_empty() {
            app_name.to_string()
        } else if !binary.is_empty() {
            binary.to_string()
        } else {
            identifier.to_string()
        }
    }

    fn level_percent(&self) -> u32 {
        let peak = self.channel_volumes().into_iter().max().unwrap_or(0);
        (f64::from(peak) * 100.0 / VOLUME_NORM).round() as u32
    }

    fn into_process(self) -> Option<AudioProcess> {
        if self.is_self() {
            return None;
        }
        let identifier = self.identifier()?;
        let pid = self
            .text("application.process.id")
            .and_then(|pid| pid.parse::<i32>().ok())
            .unwrap_or(0);
        let name = self.name(&identifier);
        let level = self.level_percent();
        let mute = self.mute;
        let running_output = !self.corked;
        Some(AudioProcess {
            pid,
            bundle_id: identifier,
            name,
            running_output,
            running_input: false,
            object_id: 0,
            level: Some(level),
            muted: Some(mute),
        })
    }
}

fn parse_sinks(json: &str) -> Result<Vec<Sink>, DeviceError> {
    serde_json::from_str(json)
        .map_err(|error| DeviceError::Io(format!("could not read `pactl` sink list: {error}")))
}

fn parse_sink_inputs(json: &str) -> Result<Vec<SinkInput>, DeviceError> {
    serde_json::from_str(json).map_err(|error| {
        DeviceError::Io(format!("could not read `pactl` sink input list: {error}"))
    })
}

/// `s32le 2ch 48000Hz` -> (2, 48000.0). Missing parts read as zero.
fn parse_sample_spec(spec: &str) -> (u32, f64) {
    let mut channels = 0;
    let mut rate = 0.0;
    for token in spec.split_whitespace() {
        if let Some(value) = token.strip_suffix("ch") {
            channels = value.parse().unwrap_or(0);
        } else if let Some(value) = token.strip_suffix("Hz") {
            rate = value.parse().unwrap_or(0.0);
        }
    }
    (channels, rate)
}

/// New raw channel volumes whose loudest channel sits at `target`, keeping the
/// balance between channels.
fn scaled_volumes_to(current: &[u32], target: f64) -> Vec<u32> {
    let target = target.max(0.0).round() as u32;
    let peak = current.iter().copied().max().unwrap_or(0);
    if peak == 0 {
        return vec![target; current.len().max(1)];
    }
    current
        .iter()
        .map(|&value| (f64::from(value) * f64::from(target) / f64::from(peak)).round() as u32)
        .collect()
}

/// New raw channel volumes whose loudest channel sits at `level`, keeping the
/// user's balance between channels.
fn scaled_volumes(current: &[u32], level: f32) -> Vec<u32> {
    scaled_volumes_to(current, f64::from(level.clamp(0.0, 1.0)) * VOLUME_NORM)
}

/// One line of `pactl subscribe` (with `LC_ALL=C`), for example
/// `Event 'change' on sink #56`.
fn parse_event(line: &str) -> Option<DeviceEvent> {
    let rest = line.strip_prefix("Event '")?;
    let (kind, rest) = rest.split_once("' on ")?;
    let facility = rest.split_whitespace().next()?;
    match (facility, kind) {
        // `change` covers volume, mute and port changes made elsewhere.
        ("sink", "new" | "remove" | "change") => Some(DeviceEvent::Devices),
        // The server object changes when the default sink or source moves.
        ("server", "change") => Some(DeviceEvent::DefaultOutput),
        _ => None,
    }
}

fn spawn_error(error: io::Error) -> DeviceError {
    if error.kind() == io::ErrorKind::NotFound {
        DeviceError::platform_unsupported(
            "`pactl` was not found. Install `pulseaudio-utils` (Debian, Ubuntu, Fedora) or `libpulse` (Arch) so Neutrafi can control PipeWire or PulseAudio outputs.".to_string(),
        )
    } else {
        DeviceError::Io(format!("could not run `pactl`: {error}"))
    }
}

fn command_error(stderr: &str) -> DeviceError {
    if stderr.contains("option") {
        DeviceError::platform_unsupported(format!(
            "this `pactl` cannot print JSON ({stderr}). Neutrafi needs `pactl` from PulseAudio 16 or newer."
        ))
    } else if stderr.is_empty() {
        DeviceError::Io("`pactl` failed without a message".to_string())
    } else {
        DeviceError::Io(format!("`pactl`: {stderr}"))
    }
}

fn pactl_command() -> Command {
    let mut command = Command::new("pactl");
    command.env("LC_ALL", "C").stdin(Stdio::null());
    command
}

fn pactl(args: &[&str]) -> Result<String, DeviceError> {
    let output = pactl_command().args(args).output().map_err(spawn_error)?;
    if !output.status.success() {
        return Err(command_error(
            String::from_utf8_lossy(&output.stderr).trim(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn spawn_subscribe() -> io::Result<Child> {
    pactl_command()
        .arg("subscribe")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

fn lock_child(slot: &Mutex<Option<Child>>) -> std::sync::MutexGuard<'_, Option<Child>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn next_backoff(delay: Duration) -> Duration {
    (delay * 2).min(Duration::from_secs(30))
}

fn stop_requested(stop: &Arc<(Mutex<bool>, Condvar)>) -> bool {
    *stop
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn wait_for_stop(stop: &Arc<(Mutex<bool>, Condvar)>, delay: Duration) -> bool {
    let (flag, changed) = &**stop;
    let stopped = flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if *stopped {
        return true;
    }
    let (stopped, _) = changed
        .wait_timeout(stopped, delay)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *stopped
}

impl LinuxBackend {
    fn sinks(&self) -> Result<Vec<Sink>, DeviceError> {
        parse_sinks(&pactl(&["-f", "json", "list", "sinks"])?)
    }

    fn sink(&self, uid: &str) -> Result<Sink, DeviceError> {
        self.sinks()?
            .into_iter()
            .find(|sink| sink.name == uid)
            .ok_or_else(|| DeviceError::NotFound(uid.to_string()))
    }

    fn sink_inputs(&self) -> Result<Vec<SinkInput>, DeviceError> {
        parse_sink_inputs(&pactl(&["-f", "json", "list", "sink-inputs"])?)
    }

    fn app_inputs(&self, app: &str) -> Result<Vec<SinkInput>, DeviceError> {
        let inputs: Vec<SinkInput> = self
            .sink_inputs()?
            .into_iter()
            .filter(|input| {
                !input.is_self()
                    && input
                        .identifier()
                        .is_some_and(|identifier| identifier.eq_ignore_ascii_case(app))
            })
            .collect();
        if inputs.is_empty() {
            return Err(DeviceError::AppNotFound(app.to_string()));
        }
        Ok(inputs)
    }
}

impl DeviceBackend for LinuxBackend {
    fn platform(&self) -> Platform {
        Platform::current()
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        let sinks = self.sinks()?;
        let default = self.default_output_uid()?;
        Ok(sinks
            .into_iter()
            .map(|sink| sink.into_device(default.as_deref()))
            .collect())
    }

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        let name = pactl(&["get-default-sink"])?.trim().to_string();
        Ok((!name.is_empty()).then_some(name))
    }

    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
        let sink = self.sink(uid)?;
        pactl(&["set-default-sink", &sink.name]).map(|_| ())
    }

    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        Ok(self.sink(uid)?.device_volume())
    }

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError> {
        if !level.is_finite() {
            return Err(DeviceError::Invalid(format!(
                "volume {level} is not a number"
            )));
        }
        let sink = self.sink(uid)?;
        let values: Vec<String> = scaled_volumes(&sink.channel_volumes(), level)
            .iter()
            .map(u32::to_string)
            .collect();
        let mut args = vec!["set-sink-volume", sink.name.as_str()];
        args.extend(values.iter().map(String::as_str));
        pactl(&args)?;
        self.get_volume(uid)?
            .ok_or_else(|| DeviceError::Unsupported(format!("`{uid}` exposes no volume control")))
    }

    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        Ok(Some(self.sink(uid)?.device_mute()))
    }

    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError> {
        let sink = self.sink(uid)?;
        pactl(&["set-sink-mute", &sink.name, if muted { "1" } else { "0" }])?;
        Ok(self.sink(uid)?.device_mute())
    }

    fn set_sample_rate(&self, _uid: &str, _rate: f64) -> Result<AudioDevice, DeviceError> {
        Err(DeviceError::Unsupported(
            "PipeWire and PulseAudio choose the output sample rate; Neutrafi cannot set it on Linux."
                .to_string(),
        ))
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        Ok(self
            .sink_inputs()?
            .into_iter()
            .filter_map(SinkInput::into_process)
            .collect())
    }

    fn process_capability(&self) -> ProcessAudioCapability {
        // Only success is remembered: at login the sound server may start later.
        if self.mixer_seen.get().is_none() {
            match self.sink_inputs() {
                Ok(_) => _ = self.mixer_seen.set(()),
                Err(DeviceError::Unsupported(detail)) => {
                    return ProcessAudioCapability::unsupported(detail)
                }
                Err(error) => {
                    return ProcessAudioCapability::unsupported(format!(
                        "Per-app levels and mute need a running PipeWire or PulseAudio server ({error})."
                    ))
                }
            }
        }
        ProcessAudioCapability::system_mixer(APP_MAX_PERCENT, MIXER_DETAIL)
    }

    fn app_mixer(&self) -> Option<&dyn AppMixer> {
        self.process_capability()
            .system_mixer
            .then_some(self as &dyn AppMixer)
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        let mut first = spawn_subscribe().map_err(spawn_error)?;
        let Some(first_stdout) = first.stdout.take() else {
            let _ = first.kill();
            let _ = first.wait();
            return Err(DeviceError::Io(
                "could not start the `pactl subscribe` reader".to_string(),
            ));
        };
        let (sender, receiver) = mpsc::channel();
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(Some(first)));
        let thread_stop = Arc::clone(&stop);
        let thread_slot = Arc::clone(&child_slot);
        let reader = thread::Builder::new()
            .name("nf-devices-pactl".to_string())
            .spawn(move || {
                let mut lines = Some(BufReader::new(first_stdout));
                let mut delay = Duration::from_secs(1);
                let mut disconnected = false;
                loop {
                    if let Some(reader) = lines.take() {
                        for line in reader.lines().map_while(Result::ok) {
                            if let Some(event) = parse_event(&line) {
                                if sender.send(event).is_err() {
                                    disconnected = true;
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(mut child) = lock_child(&thread_slot).take() {
                        let _ = child.wait();
                    }
                    if disconnected || stop_requested(&thread_stop) {
                        break;
                    }
                    if wait_for_stop(&thread_stop, delay) {
                        break;
                    }
                    match spawn_subscribe() {
                        Ok(mut child) => {
                            let stdout = child.stdout.take();
                            let mut alive = stdout.is_some();
                            if alive {
                                // A running server keeps `pactl subscribe` alive; one that
                                // refuses the connection exits at once.
                                thread::sleep(Duration::from_millis(100));
                                alive = matches!(child.try_wait(), Ok(None));
                            }
                            // Check and store under the slot lock: a stop that lands
                            // after the check still finds this child and kills it.
                            let mut slot = lock_child(&thread_slot);
                            if alive && !stop_requested(&thread_stop) {
                                *slot = Some(child);
                                drop(slot);
                                lines = stdout.map(BufReader::new);
                                if sender.send(DeviceEvent::Devices).is_err() {
                                    break;
                                }
                                delay = Duration::from_secs(1);
                            } else {
                                drop(slot);
                                let _ = child.kill();
                                let _ = child.wait();
                                delay = next_backoff(delay);
                                // Check the stop flag before waiting again.
                                if stop_requested(&thread_stop) {
                                    break;
                                }
                            }
                        }
                        Err(_) => {
                            delay = next_backoff(delay);
                        }
                    }
                }
            })
            .map_err(|error| {
                DeviceError::Io(format!(
                    "could not start the `pactl subscribe` reader: {error}"
                ))
            })?;
        Ok(DeviceMonitor::new(receiver, move || {
            {
                let (flag, changed) = &*stop;
                *flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
                changed.notify_all();
            }
            if let Some(mut child) = lock_child(&child_slot).take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = reader.join();
        }))
    }
}

impl AppMixer for LinuxBackend {
    fn set_app_level(&self, app: &str, percent: u32) -> Result<(), DeviceError> {
        let inputs = self.app_inputs(app)?;
        let target = f64::from(percent.min(APP_MAX_PERCENT)) * VOLUME_NORM / 100.0;
        let mut succeeded = 0usize;
        let mut last_error = None;
        for input in inputs {
            let values: Vec<String> = scaled_volumes_to(&input.channel_volumes(), target)
                .iter()
                .map(u32::to_string)
                .collect();
            let mut args = vec!["set-sink-input-volume".to_string(), input.index.to_string()];
            args.extend(values);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            match pactl(&args) {
                Ok(_) => succeeded += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if succeeded > 0 {
            Ok(())
        } else {
            Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())))
        }
    }

    fn set_app_mute(&self, app: &str, muted: bool) -> Result<(), DeviceError> {
        let inputs = self.app_inputs(app)?;
        let value = if muted { "1" } else { "0" };
        let mut succeeded = 0usize;
        let mut last_error = None;
        for input in inputs {
            let index = input.index.to_string();
            match pactl(&["set-sink-input-mute", &index, value]) {
                Ok(_) => succeeded += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if succeeded > 0 {
            Ok(())
        } else {
            Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shape of `pactl -f json list sinks` from pipewire-pulse, trimmed to the
    /// fields the backend reads plus a few it must ignore.
    const SINKS: &str = r#"[
      {
        "index": 56,
        "state": "SUSPENDED",
        "name": "alsa_output.pci-0000_00_1f.3.analog-stereo",
        "description": "Built-in Audio Analog Stereo",
        "driver": "PipeWire",
        "sample_specification": "s32le 2ch 48000Hz",
        "channel_map": "front-left,front-right",
        "owner_module": 4294967295,
        "mute": false,
        "volume": {
          "front-left": {"value": 32768, "value_percent": "50%", "db": "-18.06 dB"},
          "front-right": {"value": 16384, "value_percent": "25%", "db": "-36.12 dB"}
        },
        "balance": -0.5,
        "base_volume": {"value": 65536, "value_percent": "100%", "db": "0.00 dB"},
        "monitor_source": "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor",
        "latency": {"actual": 0.0, "configured": 0.0},
        "flags": ["HARDWARE", "HW_MUTE_CTRL", "HW_VOLUME_CTRL", "DECIBEL_VOLUME", "LATENCY"],
        "properties": {"device.bus": "pci", "device.api": "alsa", "node.name": "alsa_output.pci-0000_00_1f.3.analog-stereo"},
        "ports": [{"name": "analog-output-speaker", "description": "Speakers", "type": "Speaker", "priority": 100, "availability": "available"}],
        "active_port": "analog-output-speaker",
        "formats": ["pcm"]
      },
      {
        "index": 71,
        "state": "RUNNING",
        "name": "alsa_output.usb-FiiO_K5_Pro-00.analog-stereo",
        "description": "FiiO K5 Pro",
        "driver": "PipeWire",
        "sample_specification": "s24le 2ch 96000Hz",
        "channel_map": "front-left,front-right",
        "mute": true,
        "volume": {
          "front-left": {"value": 98304, "value_percent": "150%", "db": "10.57 dB"},
          "front-right": {"value": 98304, "value_percent": "150%", "db": "10.57 dB"}
        },
        "flags": ["HARDWARE", "DECIBEL_VOLUME", "LATENCY"],
        "properties": {"device.bus": "usb"},
        "ports": [],
        "active_port": null,
        "formats": ["pcm"]
      },
      {
        "index": 80,
        "name": "bluez_output.00_11_22_33_44_55.1",
        "description": "",
        "sample_specification": "float32le 1ch 16000Hz",
        "channel_map": "mono",
        "mute": false,
        "volume": {"mono": {"value": 65536, "value_percent": "100%", "db": "0.00 dB"}},
        "flags": [],
        "properties": {"device.bus": "bluetooth"}
      }
    ]"#;

    fn devices() -> Vec<AudioDevice> {
        parse_sinks(SINKS)
            .expect("fixture parses")
            .into_iter()
            .map(|sink| sink.into_device(Some("alsa_output.usb-FiiO_K5_Pro-00.analog-stereo")))
            .collect()
    }

    #[test]
    fn sinks_map_to_output_devices() {
        let devices = devices();
        assert_eq!(devices.len(), 3);

        let internal = &devices[0];
        assert_eq!(internal.uid, "alsa_output.pci-0000_00_1f.3.analog-stereo");
        assert_eq!(internal.name, "Built-in Audio Analog Stereo");
        assert!(internal.is_output() && !internal.is_input());
        assert_eq!(internal.output_channels, 2);
        assert_eq!(internal.nominal_sample_rate, 48_000.0);
        assert_eq!(internal.transport, Transport::Pci);
        assert!(!internal.is_default_output);
        let volume = internal.volume.as_ref().expect("volume");
        assert_eq!(volume.level, 0.5, "the loudest channel sets the level");
        assert_eq!(volume.path, "hardware");
        assert!(volume.writable);
        assert_eq!(
            internal.mute,
            Some(DeviceMute {
                muted: false,
                writable: true
            })
        );

        let usb = &devices[1];
        assert!(usb.is_default_output);
        assert_eq!(usb.transport, Transport::Usb);
        assert_eq!(usb.nominal_sample_rate, 96_000.0);
        assert_eq!(usb.volume.as_ref().map(|volume| volume.level), Some(1.0));
        assert_eq!(
            usb.volume.as_ref().map(|volume| volume.path.as_str()),
            Some("system")
        );
        assert!(usb.mute.as_ref().is_some_and(|mute| mute.muted));

        let bluetooth = &devices[2];
        assert_eq!(
            bluetooth.name, bluetooth.uid,
            "empty description falls back to the name"
        );
        assert_eq!(bluetooth.output_channels, 1);
        assert_eq!(bluetooth.transport, Transport::Bluetooth);
    }

    #[test]
    fn malformed_json_is_an_error_not_an_empty_list() {
        assert!(parse_sinks("pactl: invalid option -- 'f'").is_err());
        assert!(parse_sinks("[]").expect("empty list").is_empty());
    }

    #[test]
    fn channel_volumes_follow_the_channel_map_order() {
        let sinks = parse_sinks(SINKS).expect("fixture parses");
        assert_eq!(sinks[0].channel_volumes(), vec![32768, 16384]);
        assert_eq!(sinks[2].channel_volumes(), vec![65536]);
    }

    #[test]
    fn sample_spec_reads_channels_and_rate() {
        assert_eq!(parse_sample_spec("s16le 2ch 44100Hz"), (2, 44_100.0));
        assert_eq!(parse_sample_spec("float32le 8ch 192000Hz"), (8, 192_000.0));
        assert_eq!(parse_sample_spec(""), (0, 0.0));
    }

    #[test]
    fn scaling_keeps_balance_and_handles_silence() {
        assert_eq!(scaled_volumes(&[32768, 16384], 1.0), vec![65536, 32768]);
        assert_eq!(scaled_volumes(&[32768, 16384], 0.25), vec![16384, 8192]);
        assert_eq!(scaled_volumes(&[0, 0], 0.5), vec![32768, 32768]);
        assert_eq!(scaled_volumes(&[], 0.5), vec![32768]);
        assert_eq!(
            scaled_volumes(&[65536], 7.0),
            vec![65536],
            "level is clamped"
        );
        assert_eq!(
            scaled_volumes_to(&[32768, 16384], 1.5 * VOLUME_NORM),
            vec![98304, 49152],
            "the app mixer goes above 100 % and keeps balance"
        );
    }

    #[test]
    fn restart_backoff_grows_from_one_to_thirty_seconds() {
        let mut delay = Duration::from_secs(1);
        let expected = [2, 4, 8, 16, 30, 30];
        for want in expected {
            delay = next_backoff(delay);
            assert_eq!(delay, Duration::from_secs(want));
        }
    }

    #[test]
    fn subscribe_lines_map_to_device_events() {
        assert_eq!(
            parse_event("Event 'new' on sink #57"),
            Some(DeviceEvent::Devices)
        );
        assert_eq!(
            parse_event("Event 'remove' on sink #57"),
            Some(DeviceEvent::Devices)
        );
        assert_eq!(
            parse_event("Event 'change' on sink #56"),
            Some(DeviceEvent::Devices)
        );
        assert_eq!(
            parse_event("Event 'change' on server #4294967295"),
            Some(DeviceEvent::DefaultOutput)
        );
        assert_eq!(parse_event("Event 'change' on sink-input #120"), None);
        assert_eq!(parse_event("Event 'new' on source #12"), None);
        assert_eq!(parse_event("garbage"), None);
    }

    #[test]
    fn missing_or_old_pactl_is_an_actionable_unsupported_error() {
        let missing = spawn_error(io::Error::from(io::ErrorKind::NotFound));
        assert!(missing.is_unsupported());
        assert!(missing.to_string().contains("pulseaudio-utils"));

        let old = command_error("pactl: invalid option -- 'f'");
        assert!(old.is_unsupported());
        assert!(old.to_string().contains("PulseAudio 16"));

        let down = command_error("Connection failure: Connection refused");
        assert!(!down.is_unsupported());
        assert!(down.to_string().contains("Connection refused"));
    }

    /// Shape of `pactl -f json list sink-inputs` from pipewire-pulse.
    const SINK_INPUTS: &str = r#"[
      {
        "index": 133,
        "corked": false,
        "mute": false,
        "channel_map": "front-left,front-right",
        "volume": {
          "front-left": {"value": 26214, "value_percent": "40%", "db": "-15.92 dB"},
          "front-right": {"value": 13107, "value_percent": "20%", "db": "-30.21 dB"}
        },
        "properties": {
          "pipewire.access.portal.app_id": "org.mozilla.firefox",
          "application.id": "org.mozilla.Firefox",
          "application.name": "Firefox",
          "application.process.binary": "firefox",
          "application.process.id": "111"
        }
      },
      {
        "index": 141,
        "corked": true,
        "mute": true,
        "channel_map": "front-left,front-right",
        "volume": {
          "front-left": {"value": 65536, "value_percent": "100%"},
          "front-right": {"value": 65536, "value_percent": "100%"}
        },
        "properties": {
          "application.name": "Chromium",
          "application.process.binary": "Discord",
          "application.process.id": "222"
        }
      },
      {
        "index": 147,
        "corked": false,
        "mute": false,
        "channel_map": "mono",
        "volume": {"mono": {"value": 98304, "value_percent": "150%"}},
        "properties": {
          "pipewire.access.portal.app_id": "com.spotify.Client",
          "application.name": "Spotify",
          "node.name": "spotify"
        }
      },
      {
        "index": 151,
        "corked": false,
        "mute": false,
        "channel_map": "mono",
        "volume": {"mono": {"value": 21845, "value_percent": "33%"}},
        "properties": {
          "application.id": "com.valvesoftware.Steam",
          "application.name": "Steam",
          "application.process.binary": "steam",
          "application.process.id": "333"
        }
      },
      {
        "index": 155,
        "corked": false,
        "mute": false,
        "channel_map": "front-left,front-right",
        "volume": {
          "front-left": {"value": 45000},
          "front-right": {"value": 45000}
        },
        "properties": {
          "application.name": "ALSA plug-in [wine64-preloader]",
          "application.process.binary": "wine64-preloader",
          "application.process.id": "444"
        }
      },
      {
        "index": 160,
        "corked": false,
        "mute": false,
        "channel_map": "front-left,front-right",
        "volume": {
          "front-left": {"value": 32768},
          "front-right": {"value": 32768}
        },
        "properties": {
          "application.name": "mpv",
          "application.process.binary": "mpv",
          "application.process.id": "555"
        }
      },
      {
        "index": 161,
        "corked": false,
        "mute": false,
        "channel_map": "mono",
        "volume": {"mono": {"value": 65536}},
        "properties": {"media.name": "no app"}
      },
      {
        "index": 162,
        "corked": false,
        "mute": false,
        "channel_map": "mono",
        "volume": {"mono": {"value": 65536}},
        "properties": {
          "application.name": "Neutrafi",
          "application.process.binary": "neutrafi",
          "application.process.id": "666"
        }
      }
    ]"#;

    #[test]
    fn sink_inputs_map_to_apps_with_real_world_identifiers() {
        let processes: Vec<AudioProcess> = parse_sink_inputs(SINK_INPUTS)
            .expect("fixture parses")
            .into_iter()
            .filter_map(SinkInput::into_process)
            .collect();
        let ids: Vec<&str> = processes
            .iter()
            .map(|process| process.bundle_id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec![
                "org.mozilla.firefox",
                "Discord",
                "com.spotify.Client",
                "com.valvesoftware.Steam",
                "wine64-preloader",
                "mpv"
            ]
        );
        let names: Vec<&str> = processes
            .iter()
            .map(|process| process.name.as_str())
            .collect();
        assert_eq!(
            names,
            vec![
                "Firefox",
                "Discord",
                "Spotify",
                "Steam",
                "wine64-preloader",
                "mpv"
            ]
        );

        let firefox = &processes[0];
        assert_eq!(firefox.pid, 111);
        assert!(firefox.running_output);
        assert_eq!(
            firefox.level,
            Some(40),
            "loudest channel on the PulseAudio scale"
        );
        assert_eq!(firefox.muted, Some(false));

        let discord = &processes[1];
        assert!(!discord.running_output, "corked stream");
        assert_eq!(discord.muted, Some(true));

        assert_eq!(processes[2].level, Some(150));
        assert_eq!(processes[2].pid, 0, "Flatpak stream reports no pid");
        assert_eq!(processes[3].level, Some(33), "rounded");
        assert_eq!(processes[4].level, Some(69), "rounded");
    }

    #[test]
    fn wine_programs_are_told_apart_by_their_stream_name() {
        let json = r#"[{"index":1,"properties":{"application.name":"Game.exe","application.process.binary":"wine64-preloader"}}]"#;
        let process = parse_sink_inputs(json)
            .expect("fixture parses")
            .remove(0)
            .into_process()
            .expect("an app");
        assert_eq!(process.bundle_id, "Game.exe");
        assert_eq!(process.name, "Game.exe");
    }

    #[test]
    fn own_pid_stream_is_skipped() {
        let json = format!(
            r#"[{{"index":1,"properties":{{"application.name":"pw-play","application.process.id":"{}"}}}}]"#,
            std::process::id()
        );
        let inputs = parse_sink_inputs(&json).expect("fixture parses");
        assert_eq!(inputs.len(), 1);
        assert!(inputs.into_iter().next().unwrap().into_process().is_none());
    }

    #[test]
    fn malfunctioning_or_old_pactl_is_not_reported_as_a_mixer() {
        let backend = LinuxBackend::default();
        let capability = backend.process_capability();
        if capability.system_mixer {
            assert!(
                capability.list_processes && capability.per_app_volume && capability.per_app_mute
            );
            assert_eq!(capability.max_level, 150);
        } else {
            assert!(!capability.list_processes);
            assert!(capability.detail.is_some());
        }
        assert!(backend
            .set_sample_rate("any", 48_000.0)
            .unwrap_err()
            .is_unsupported());
    }
}
