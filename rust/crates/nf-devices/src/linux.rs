//! Linux backend: PipeWire or PulseAudio outputs through `pactl`.
//!
//! `pactl` talks to PulseAudio and to PipeWire's `pipewire-pulse` server, so
//! one command covers the mainstream desktops without linking a C audio
//! library. Every call runs with `LC_ALL=C` because `pactl` localises its
//! text output and older versions format JSON numbers with the locale.
//! Parsing is pure so the host tests cover it with fixture JSON.

use crate::service::{DeviceBackend, DeviceMonitor};
use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceKind, DeviceMute, DeviceVolume,
    Platform, ProcessAudioCapability, Transport,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc;

/// `PA_VOLUME_NORM`: 100 % on PulseAudio's raw volume scale.
const VOLUME_NORM: f64 = 65536.0;

const PER_APP_DETAIL: &str = "Per-app audio is not available on Linux in this build. Use your desktop's sound settings or pavucontrol for per-app volume.";

#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxBackend;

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
        let ordered: Vec<u32> = self
            .channel_map
            .split(',')
            .filter_map(|channel| self.volume.get(channel.trim()).map(|volume| volume.value))
            .collect();
        if ordered.len() == self.volume.len() {
            ordered
        } else {
            self.volume.values().map(|volume| volume.value).collect()
        }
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

fn parse_sinks(json: &str) -> Result<Vec<Sink>, DeviceError> {
    serde_json::from_str(json)
        .map_err(|error| DeviceError::Io(format!("could not read `pactl` sink list: {error}")))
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

/// New raw channel volumes whose loudest channel sits at `level`, keeping the
/// user's balance between channels.
fn scaled_volumes(current: &[u32], level: f32) -> Vec<u32> {
    let target = (f64::from(level.clamp(0.0, 1.0)) * VOLUME_NORM).round();
    let peak = current.iter().copied().max().unwrap_or(0);
    if peak == 0 {
        return vec![target as u32; current.len().max(1)];
    }
    current
        .iter()
        .map(|&value| (f64::from(value) * target / f64::from(peak)).round() as u32)
        .collect()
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
        DeviceError::Unsupported(
            "`pactl` was not found. Install `pulseaudio-utils` (Debian, Ubuntu, Fedora) or `libpulse` (Arch) so Neutrafi can control PipeWire or PulseAudio outputs.".to_string(),
        )
    } else {
        DeviceError::Io(format!("could not run `pactl`: {error}"))
    }
}

fn command_error(stderr: &str) -> DeviceError {
    if stderr.contains("option") {
        DeviceError::Unsupported(format!(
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
            .ok_or_else(|| DeviceError::NotSupported(format!("`{uid}` exposes no volume control")))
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
        Err(DeviceError::NotSupported(
            "PipeWire and PulseAudio choose the output sample rate; Neutrafi cannot set it on Linux."
                .to_string(),
        ))
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        Err(DeviceError::Unsupported(PER_APP_DETAIL.to_string()))
    }

    fn process_capability(&self) -> ProcessAudioCapability {
        ProcessAudioCapability::unsupported(PER_APP_DETAIL)
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        let mut child = pactl_command()
            .arg("subscribe")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(spawn_error)?;
        let stdout = child.stdout.take();
        let (sender, receiver) = mpsc::channel();
        // shortcut: the subscription ends if the sound server restarts; respawn
        // `pactl subscribe` when users report device lists that stop refreshing.
        let reader = stdout.map(|stdout| {
            std::thread::Builder::new()
                .name("nf-devices-pactl".to_string())
                .spawn(move || {
                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        if let Some(event) = parse_event(&line) {
                            if sender.send(event).is_err() {
                                break;
                            }
                        }
                    }
                })
        });
        if !matches!(reader, Some(Ok(_))) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(DeviceError::Io(
                "could not start the `pactl subscribe` reader".to_string(),
            ));
        }
        Ok(DeviceMonitor::new(receiver, move || {
            // Killing the child closes its stdout, which ends the reader thread.
            let _ = child.kill();
            let _ = child.wait();
        }))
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

    #[test]
    fn per_app_audio_is_reported_unsupported() {
        let backend = LinuxBackend;
        assert!(!backend.process_capability().list_processes);
        assert!(backend.list_audio_processes().unwrap_err().is_unsupported());
        assert!(backend
            .set_sample_rate("any", 48_000.0)
            .unwrap_err()
            .is_unsupported());
    }
}
