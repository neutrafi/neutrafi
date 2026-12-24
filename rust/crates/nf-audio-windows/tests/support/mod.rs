//! Shared fixtures: a fake machine with the effect's DLL and two outputs.

#![allow(dead_code)]

use nf_audio_windows::fake::FakeHost;
use nf_audio_windows::host::DeviceState;
use nf_audio_windows::ids::{self, index, DEFAULT_PROCESSING_MODE, EFFECT_SET};
use nf_audio_windows::value::{RegData, RegValue};
use nf_audio_windows::EffectPaths;
use std::path::Path;

pub const REALTEK_ID: &str = "{0.0.0.00000000}.{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}";
pub const USB_ID: &str = "{0.0.0.00000000}.{11111111-2222-3333-4444-555555555555}";
/// An output that Windows gave no FxProperties key.
pub const NEW_ID: &str = "{0.0.0.00000000}.{99999999-8888-7777-6666-555555555555}";
pub const CAPTURE_ID: &str = "{0.0.1.00000000}.{66666666-7777-8888-9999-000000000000}";
pub const INSTALL_DIR: &str = r"C:\Program Files\Neutrafi";
pub const PROGRAM_DATA: &str = r"C:\ProgramData";
pub const VERSION: &str = "0.1.0";

pub fn paths() -> EffectPaths {
    EffectPaths::new(Path::new(INSTALL_DIR), Path::new(PROGRAM_DATA), VERSION)
}

/// The Realtek output from the lab: composite lists, offload and mode keys.
pub fn realtek_values() -> Vec<RegValue> {
    vec![
        RegValue::dword("{0f8412d3-dc5c-4db3-b174-dc47a859435c},0", 1),
        RegValue {
            name: "{9c119480-ddc2-4954-a150-5bd240d454ad},7".into(),
            data: RegData::Binary(vec![0x0b, 0, 0, 0]),
        },
        RegValue::string(
            format!("{EFFECT_SET},0"),
            "{00000000-0000-0000-0000-000000000000}",
        ),
        RegValue::multi(
            ids::effect_value(index::COMPOSITE_STREAM),
            &["{905069CC-CF0D-4EAD-B7D7-FBC5A9E38BD5}"],
        ),
        RegValue::multi(
            ids::effect_value(index::COMPOSITE_MODE),
            &[
                "{90609662-991C-4873-BA68-8FF2D57B230B}",
                "{2A6CD79F-47E8-4ABC-822B-3D301078976A}",
            ],
        ),
        RegValue::multi(
            ids::effect_value(index::COMPOSITE_ENDPOINT),
            &[
                "{8F3540DF-18B0-4943-B916-D4A79801587D}",
                "{0BDC9AB6-78ED-11DC-8314-0800200C9A66}",
            ],
        ),
        RegValue::multi(
            ids::effect_value(index::OFFLOAD_FIRST),
            &["{90B02B1F-018F-47E5-B581-27DDE5EABBCC}"],
        ),
        RegValue::multi(
            ids::mode_value(index::SINGLE_STREAM),
            &[DEFAULT_PROCESSING_MODE],
        ),
        RegValue::multi(
            ids::mode_value(index::SINGLE_ENDPOINT),
            &[DEFAULT_PROCESSING_MODE],
        ),
    ]
}

/// A machine with the installed DLL, an older copy, the Realtek output (values),
/// a USB output with an empty FxProperties key, and a capture device that must be ignored.
pub fn machine() -> FakeHost {
    let paths = paths();
    let mut host = FakeHost::new();
    host.add_dir(Path::new(INSTALL_DIR));
    host.add_dir(&paths.effect_dir());
    host.put_file(&paths.dll_source(), "dll-0.1.0");
    host.put_file(&paths.effect_dir().join("NeutrafiEffect-0.0.9.dll"), "old");
    host.add_output(
        REALTEK_ID,
        "Speakers",
        DeviceState::Active,
        Some(realtek_values()),
    );
    host.add_output(USB_ID, "USB DAC", DeviceState::Unplugged, Some(Vec::new()));
    host.add_output(
        CAPTURE_ID,
        "Microphone",
        DeviceState::Active,
        Some(Vec::new()),
    );
    host
}
