use super::model::SinkInput;
use super::model::{
    parse_sample_spec, parse_sink_inputs, parse_sinks, scaled_volumes, scaled_volumes_to,
};
use super::LinuxBackend;
use super::*;
use crate::types::Transport;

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
        parse_events("Event 'new' on sink #57"),
        [Some(DeviceEvent::Devices), None]
    );
    assert_eq!(
        parse_events("Event 'remove' on sink #57"),
        [Some(DeviceEvent::Devices), None]
    );
    assert_eq!(
        parse_events("Event 'change' on sink #56"),
        [Some(DeviceEvent::Devices), Some(DeviceEvent::Volume)]
    );
    assert_eq!(
        parse_events("Event 'change' on server #4294967295"),
        [Some(DeviceEvent::DefaultOutput), None]
    );
    assert_eq!(
        parse_events("Event 'change' on sink-input #120"),
        [None, None]
    );
    assert_eq!(parse_events("Event 'new' on source #12"), [None, None]);
    assert_eq!(parse_events("Event 'change' on "), [None, None]);
    assert_eq!(parse_events("Event 'change on sink #1"), [None, None]);
    assert_eq!(parse_events("garbage"), [None, None]);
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
        assert!(capability.list_processes && capability.per_app_volume && capability.per_app_mute);
        assert_eq!(capability.max_level, 150);
    } else {
        assert!(!capability.list_processes);
        assert!(capability.detail.is_some());
    }
}
mod model_edges;
