use super::{Action, Value};

pub(super) fn plain_action_change(action: &Action, value: &Value) -> Result<Vec<String>, String> {
    match action {
        Action::OutputSet { .. } | Action::OutputNext | Action::OutputPrevious => {
            plain_output_change(value)
        }
        Action::VolumeSet { .. } | Action::VolumeUp { .. } | Action::VolumeDown { .. } => {
            plain_volume_change(value)
        }
        Action::MuteOn | Action::MuteOff | Action::MuteToggle => plain_mute_change(value),
        Action::CorrectionOn | Action::CorrectionOff | Action::CorrectionToggle => {
            plain_correction_change(value)
        }
        Action::ProfileUse { .. } => plain_profile_change(value),
        Action::AppVolume { app, percent } => plain_app_change(value, app, Some(*percent)),
        Action::AppMuteOn { app } | Action::AppMuteOff { app } | Action::AppMuteToggle { app } => {
            plain_app_change(value, app, None)
        }
        Action::WindowShow | Action::AppQuit => Ok(Vec::new()),
    }
}

pub(super) fn value_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub(super) fn named_line(label: &str, value: Option<&Value>, none: &str) -> String {
    match value.and_then(Value::as_object) {
        Some(object) => {
            let name = object
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let id = object.get("id").and_then(Value::as_str).unwrap_or("");
            format!("{label}: {name} ({id})")
        }
        None => format!("{label}: {none}"),
    }
}

pub(super) fn volume_line(value: &Value) -> String {
    let level = value.get("level").and_then(Value::as_f64).unwrap_or(0.0);
    let percent = (level.clamp(0.0, 1.0) * 100.0).round() as i64;
    let path = value_str(value, "path").unwrap_or("unknown");
    let muted = value.get("muted").and_then(Value::as_bool).unwrap_or(false);
    let suffix = if muted { " - muted" } else { "" };
    format!("Volume: {percent}% ({path}){suffix}")
}

pub(super) fn plain_status(value: &Value) -> Result<Vec<String>, String> {
    let version = value_str(value, "version").unwrap_or("unknown");
    let volume = value.get("volume").map(volume_line).unwrap_or_default();
    let mute = if value.get("mute").and_then(Value::as_bool).unwrap_or(false) {
        "on"
    } else {
        "off"
    };
    let engine_object = value.get("engine").and_then(Value::as_object);
    let engine_running = engine_object
        .and_then(|engine| engine.get("running"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let correction = value
        .get("correction")
        .and_then(Value::as_object)
        .map(|correction| {
            let enabled = correction
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let bypassed = correction
                .get("bypassed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !enabled {
                return "off".to_string();
            }
            if !engine_running {
                return "not running".to_string();
            }
            let mut text = "on".to_string();
            if bypassed {
                text.push_str(" (bypassed)");
            }
            text
        })
        .unwrap_or_else(|| "off".to_string());
    let engine = engine_object
        .map(|engine| {
            let rate = engine
                .get("sampleRate")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let frames = engine
                .get("bufferFrames")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let message = engine.get("message").and_then(Value::as_str).unwrap_or("");
            let latency_ms = engine
                .get("latencyMs")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let latency = if latency_ms > 0.0 {
                format!(" - {latency_ms:.1} ms latency")
            } else {
                String::new()
            };
            format!(
                "{} - {rate:.0} Hz, {frames} frames{latency} - {message}",
                if engine_running { "running" } else { "stopped" }
            )
        })
        .unwrap_or_else(|| "unknown".to_string());
    Ok(vec![
        format!("Neutrafi {version}"),
        named_line("Output", value.get("output"), "none"),
        volume,
        format!("Mute: {mute}"),
        format!("Correction: {correction}"),
        named_line("Active profile", value.get("activeProfile"), "none"),
        format!("Engine: {engine}"),
    ])
}

pub(super) fn plain_output_list(value: &Value) -> Result<Vec<String>, String> {
    let outputs = value
        .get("outputs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if outputs.is_empty() {
        return Ok(vec!["No connected outputs.".to_string()]);
    }
    Ok(outputs
        .iter()
        .map(|output| {
            let active = output
                .get("active")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let name = value_str(output, "name").unwrap_or("unknown");
            let id = value_str(output, "id").unwrap_or("");
            format!("{} {name} ({id})", if active { "*" } else { " " })
        })
        .collect())
}

pub(super) fn plain_output_change(value: &Value) -> Result<Vec<String>, String> {
    Ok(vec![named_line("Output", value.get("output"), "none")])
}

pub(super) fn plain_volume_change(value: &Value) -> Result<Vec<String>, String> {
    Ok(vec![volume_line(value)])
}

pub(super) fn plain_mute_change(value: &Value) -> Result<Vec<String>, String> {
    let muted = value.get("muted").and_then(Value::as_bool).unwrap_or(false);
    Ok(vec![format!("Mute: {}", if muted { "on" } else { "off" })])
}

pub(super) fn plain_correction_change(value: &Value) -> Result<Vec<String>, String> {
    let enabled = value
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let bypassed = value
        .get("bypassed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let running = value
        .get("running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !enabled {
        return Ok(vec!["Correction: off".to_string()]);
    }
    if !running {
        return Ok(vec!["Correction: not running".to_string()]);
    }
    let mut text = "Correction: on".to_string();
    if bypassed {
        text.push_str(" (bypassed)");
    }
    Ok(vec![text])
}

pub(super) fn plain_profile_list(value: &Value) -> Result<Vec<String>, String> {
    let profiles = value
        .get("profiles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if profiles.is_empty() {
        return Ok(vec!["No profiles.".to_string()]);
    }
    let active = value_str(value, "activeId");
    Ok(profiles
        .iter()
        .map(|profile| {
            let id = value_str(profile, "id").unwrap_or("");
            let name = value_str(profile, "name").unwrap_or("unknown");
            let kind = value_str(profile, "kind").unwrap_or("");
            let meta = value_str(profile, "meta").unwrap_or("");
            let marker = if active == Some(id) { "*" } else { " " };
            format!("{marker} {name} ({id}) - {kind}, {meta}")
        })
        .collect())
}

pub(super) fn plain_profile_change(value: &Value) -> Result<Vec<String>, String> {
    Ok(vec![named_line(
        "Active profile",
        value.get("profile"),
        "none",
    )])
}

pub(super) fn plain_app_list(value: &Value) -> Result<Vec<String>, String> {
    let apps = value
        .get("apps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut lines = Vec::new();
    if apps.is_empty() {
        lines.push("No apps configured.".to_string());
    }
    for app in apps {
        let id = value_str(&app, "id").unwrap_or("");
        let name = value_str(&app, "name").unwrap_or("unknown");
        let level = app.get("level").and_then(Value::as_u64).unwrap_or(0);
        let muted = app.get("muted").and_then(Value::as_bool).unwrap_or(false);
        let status = value_str(&app, "status").unwrap_or("");
        lines.push(format!(
            "{name} ({id}): {level}%{} [{status}]",
            if muted { " muted" } else { "" }
        ));
    }
    if !value
        .get("perAppVolume")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        if let Some(detail) = value_str(value, "detail") {
            lines.push(format!("Per-app volume: unavailable - {detail}"));
        }
    }
    Ok(lines)
}

/// `requested` is the volume the person asked for, or `None` for a mute command.
pub(super) fn plain_app_change(
    value: &Value,
    target: &str,
    requested: Option<u8>,
) -> Result<Vec<String>, String> {
    let Some(app) = value.get("app").and_then(Value::as_object) else {
        return Ok(vec![match requested {
            Some(percent) => format!("{target}: volume {percent}%"),
            None => format!("{target}: mute changed."),
        }]);
    };
    let name = app.get("name").and_then(Value::as_str).unwrap_or(target);
    let id = app.get("id").and_then(Value::as_str).unwrap_or("");
    if requested.is_some() {
        let level = app.get("level").and_then(Value::as_u64).unwrap_or(0);
        Ok(vec![format!("{name} ({id}): volume {level}%")])
    } else {
        let muted = app.get("muted").and_then(Value::as_bool).unwrap_or(false);
        Ok(vec![format!(
            "{name} ({id}): mute {}",
            if muted { "on" } else { "off" }
        )])
    }
}
