//! `pactl` JSON models and the volume and process arithmetic built on them.

use super::VOLUME_NORM;
use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceKind, DeviceMute, DeviceVolume, Transport,
};
use serde::Deserialize;
use std::collections::BTreeMap;

/// Keys in priority order for one app's identity.
pub(super) const APP_ID_KEYS: [&str; 4] = [
    "pipewire.access.portal.app_id",
    "application.id",
    "application.process.binary",
    "application.name",
];

/// One entry of `pactl -f json list sinks`. Unknown fields are ignored.
#[derive(Debug, Deserialize)]
pub(super) struct Sink {
    pub(super) name: String,
    #[serde(default)]
    pub(super) description: String,
    #[serde(default)]
    pub(super) sample_specification: String,
    #[serde(default)]
    pub(super) channel_map: String,
    #[serde(default)]
    pub(super) mute: bool,
    #[serde(default)]
    pub(super) volume: BTreeMap<String, ChannelVolume>,
    #[serde(default)]
    pub(super) flags: Vec<String>,
    #[serde(default)]
    pub(super) properties: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ChannelVolume {
    pub(super) value: u32,
}

impl Sink {
    /// Raw channel volumes in `channel_map` order, which is the order
    /// `pactl set-sink-volume` expects.
    pub(super) fn channel_volumes(&self) -> Vec<u32> {
        ordered_volumes(&self.channel_map, &self.volume)
    }

    pub(super) fn device_volume(&self) -> Option<DeviceVolume> {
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

    pub(super) fn device_mute(&self) -> DeviceMute {
        DeviceMute {
            muted: self.mute,
            writable: true,
        }
    }

    pub(super) fn transport(&self) -> Transport {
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

    pub(super) fn into_device(self, default: Option<&str>) -> AudioDevice {
        let (channels, rate) = parse_sample_spec(&self.sample_specification);
        AudioDevice {
            uid: super::pw_format::base_name(&self.name).to_string(),
            name: if self.description.is_empty() {
                super::pw_format::base_name(&self.name).to_string()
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
            sample_rate_reason: None,
            is_default_output: default
                .is_some_and(|uid| uid == super::pw_format::base_name(&self.name)),
            is_default_input: false,
            alive: true,
            volume: self.device_volume(),
            mute: Some(self.device_mute()),
        }
    }
}

pub(super) fn ordered_volumes(
    channel_map: &str,
    volume: &BTreeMap<String, ChannelVolume>,
) -> Vec<u32> {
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
pub(super) struct SinkInput {
    pub(super) index: u32,
    #[serde(default)]
    pub(super) corked: bool,
    #[serde(default)]
    pub(super) mute: bool,
    #[serde(default)]
    pub(super) channel_map: String,
    #[serde(default)]
    pub(super) volume: BTreeMap<String, ChannelVolume>,
    #[serde(default)]
    pub(super) properties: BTreeMap<String, serde_json::Value>,
}

impl SinkInput {
    pub(super) fn text(&self, key: &str) -> Option<&str> {
        self.properties
            .get(key)
            .and_then(|value| value.as_str())
            // Linux marks a running program whose file was updated.
            .map(|value| value.trim().trim_end_matches(" (deleted)"))
            .filter(|value| !value.is_empty())
    }

    pub(super) fn channel_volumes(&self) -> Vec<u32> {
        ordered_volumes(&self.channel_map, &self.volume)
    }

    pub(super) fn identifier(&self) -> Option<String> {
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

    pub(super) fn is_self(&self) -> bool {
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

    pub(super) fn name(&self, identifier: &str) -> String {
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

    pub(super) fn level_percent(&self) -> u32 {
        let peak = self.channel_volumes().into_iter().max().unwrap_or(0);
        (f64::from(peak) * 100.0 / VOLUME_NORM).round() as u32
    }

    pub(super) fn into_process(self) -> Option<AudioProcess> {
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

pub(super) fn parse_sinks(json: &str) -> Result<Vec<Sink>, DeviceError> {
    serde_json::from_str(json)
        .map_err(|error| DeviceError::Io(format!("could not read `pactl` sink list: {error}")))
}

pub(super) fn parse_sink_inputs(json: &str) -> Result<Vec<SinkInput>, DeviceError> {
    serde_json::from_str(json).map_err(|error| {
        DeviceError::Io(format!("could not read `pactl` sink input list: {error}"))
    })
}

/// `s32le 2ch 48000Hz` -> (2, 48000.0). Missing parts read as zero.
pub(super) fn parse_sample_spec(spec: &str) -> (u32, f64) {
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
pub(super) fn scaled_volumes_to(current: &[u32], target: f64) -> Vec<u32> {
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
pub(super) fn scaled_volumes(current: &[u32], level: f32) -> Vec<u32> {
    scaled_volumes_to(current, f64::from(level.clamp(0.0, 1.0)) * VOLUME_NORM)
}
