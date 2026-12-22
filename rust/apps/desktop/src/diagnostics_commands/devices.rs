//! Device and volume round-trip checks for the diagnostics screen.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Status values the report understands. Anything else becomes `notRun`.
pub const STATUSES: [&str; 4] = ["pass", "fail", "skipped", "notRun"];

/// One check result as the page shows it. `details` is the raw, sanitised
/// payload that the report carries.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckInput {
    pub id: String,
    pub title: String,
    pub status: String,
    pub summary: String,
    #[serde(default)]
    pub answer: Option<String>,
    #[serde(default)]
    pub details: Value,
}

// ---------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeRow {
    pub level_percent: f32,
    pub writable: bool,
    pub path: String,
}

/// One device as the page lists it. `uid` is needed to address the device in
/// later checks; the report strips it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRow {
    pub uid: String,
    pub name: String,
    pub kind: String,
    pub transport: String,
    pub input_channels: u32,
    pub output_channels: u32,
    pub nominal_sample_rate: f64,
    pub available_sample_rates: Vec<f64>,
    pub is_default: bool,
    pub alive: bool,
    pub volume: Option<VolumeRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeProbe {
    pub status: String,
    pub detail: String,
    pub original_percent: Option<f32>,
    pub probe_percent: Option<f32>,
    pub restored_percent: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicesCheck {
    pub status: String,
    pub summary: String,
    pub devices: Vec<DeviceRow>,
    pub volume_test: Option<VolumeProbe>,
}

pub(crate) fn device_rows(devices: &[AudioDevice]) -> Vec<DeviceRow> {
    devices
        .iter()
        .map(|device| {
            let is_default = match device.kind {
                DeviceKind::Output => device.is_default_output,
                DeviceKind::Input => device.is_default_input,
            };
            DeviceRow {
                uid: device.uid.clone(),
                name: device.name.clone(),
                kind: match device.kind {
                    DeviceKind::Output => "output".to_string(),
                    DeviceKind::Input => "input".to_string(),
                },
                transport: device_commands::transport_label(device.transport).to_string(),
                input_channels: device.input_channels,
                output_channels: device.output_channels,
                nominal_sample_rate: device.nominal_sample_rate,
                available_sample_rates: device.available_sample_rates.clone(),
                is_default,
                alive: device.alive,
                volume: device.volume.as_ref().map(|volume| VolumeRow {
                    level_percent: round_percent(volume.level),
                    writable: volume.writable,
                    path: volume.path.clone(),
                }),
            }
        })
        .collect()
}

fn round_percent(level: f32) -> f32 {
    (level * 100.0 * 10.0).round() / 10.0
}

/// The level the write test moves to: `step` toward the middle of the range,
/// so it never clips at either end.
pub(crate) fn probe_level(level: f32, step: f32) -> f32 {
    if level > 0.5 {
        level - step
    } else {
        level + step
    }
}

/// Move the output volume a little, read it back, then restore the original.
/// An output with coarse steps rounds one point back to where it was, so ask
/// for more until the level moves.
/// The restore runs even when the write or read-back fails.
pub(crate) fn volume_round_trip(backend: &dyn DeviceBackend, uid: &str) -> VolumeProbe {
    let skipped = |detail: &str| VolumeProbe {
        status: "skipped".to_string(),
        detail: detail.to_string(),
        original_percent: None,
        probe_percent: None,
        restored_percent: None,
    };
    let original = match backend.get_volume(uid) {
        Ok(Some(volume)) if volume.writable => volume,
        Ok(Some(_)) => return skipped("This output reports its volume as read-only."),
        Ok(None) => return skipped("This output exposes no volume control."),
        Err(error) => return skipped(&format!("Volume could not be read: {error}")),
    };
    let mut read_back = None;
    let mut moved = 0.0;
    for step in VOLUME_STEPS {
        let target = probe_level(original.level, step);
        let written = backend.set_volume(uid, target).is_ok();
        read_back = backend.get_volume(uid).ok().flatten().map(|v| v.level);
        // Points moved the way the test asked for.
        moved = read_back.filter(|_| written).map_or(0.0, |level| {
            (level - original.level) / (target - original.level) * step
        });
        if !written || moved.abs() > VOLUME_TOLERANCE {
            break;
        }
    }
    let restore_ok = backend.set_volume(uid, original.level).is_ok();
    let restored = backend.get_volume(uid).ok().flatten().map(|v| v.level);

    let wrote = moved > VOLUME_TOLERANCE && moved <= VOLUME_STEPS[2] + VOLUME_TOLERANCE;
    let restored_ok = restore_ok
        && restored.is_some_and(|level| (level - original.level).abs() <= VOLUME_TOLERANCE);
    let detail = match (wrote, restored_ok) {
        (true, true) => match (moved * 100.0).round() {
            points if points <= 1.0 => "Stepped the volume by one point and restored it.".to_string(),
            points => format!("Stepped the volume by {points:.0} points and restored it."),
        },
        (false, true) => "The output did not follow a small volume change. Volume was restored.".to_string(),
        (_, false) => format!(
            "Volume could not be restored automatically. Set the output volume back to {:.0}% in System Settings.",
            round_percent(original.level)
        ),
    };
    VolumeProbe {
        status: if wrote && restored_ok { "pass" } else { "fail" }.to_string(),
        detail,
        original_percent: Some(round_percent(original.level)),
        probe_percent: read_back.map(round_percent),
        restored_percent: restored.map(round_percent),
    }
}

pub(crate) fn devices_verdict(
    rows: Vec<DeviceRow>,
    volume_test: Option<VolumeProbe>,
) -> DevicesCheck {
    let outputs = rows.iter().filter(|row| row.kind == "output").count();
    let inputs = rows.iter().filter(|row| row.kind == "input").count();
    let volume_failed = volume_test
        .as_ref()
        .is_some_and(|probe| probe.status == "fail");
    let (status, mut summary) = if outputs == 0 {
        ("fail", "No output device was found.".to_string())
    } else if volume_failed {
        (
            "fail",
            format!("{outputs} output and {inputs} input devices."),
        )
    } else {
        (
            "pass",
            format!("{outputs} output and {inputs} input devices."),
        )
    };
    if let Some(probe) = &volume_test {
        summary.push(' ');
        summary.push_str(&probe.detail);
    }
    DevicesCheck {
        status: status.to_string(),
        summary,
        devices: rows,
        volume_test,
    }
}

#[tauri::command]
pub async fn diagnostics_devices(write_test: bool) -> Result<DevicesCheck, CommandError> {
    tauri::async_runtime::spawn_blocking(move || -> Result<DevicesCheck, CommandError> {
        let backend = device_commands::service().backend();
        let devices = backend.list_devices()?;
        let rows = device_rows(&devices);
        let volume_test = if write_test {
            devices
                .iter()
                .find(|device| device.kind == DeviceKind::Output && device.is_default_output)
                .map(|device| volume_round_trip(backend, &device.uid))
        } else {
            None
        };
        Ok(devices_verdict(rows, volume_test))
    })
    .await
    .map_err(|error| CommandError::internal(format!("device check failed: {error}")))?
}

// ---------------------------------------------------------------------------
// Sweep playback
// ---------------------------------------------------------------------------
