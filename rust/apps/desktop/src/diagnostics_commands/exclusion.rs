//! Per-app exclusion check: candidate apps and the verdict.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCandidate {
    pub identifier: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppExclusionCheck {
    pub status: String,
    pub summary: String,
    pub supported: bool,
    pub identifier: Option<String>,
    pub running: bool,
    pub process_objects: usize,
    pub live_tap_running: bool,
    pub excluded_in_live_tap: bool,
    pub candidates: Vec<AppCandidate>,
}

/// Candidate apps are the processes that currently output audio, one per
/// bundle identifier.
pub(crate) fn exclusion_candidates(processes: &[AudioProcess]) -> Vec<AppCandidate> {
    let mut seen = std::collections::BTreeSet::new();
    let mut candidates = Vec::new();
    for process in processes
        .iter()
        .filter(|process| process.running_output && !process.bundle_id.trim().is_empty())
    {
        if seen.insert(process.bundle_id.trim().to_lowercase()) {
            candidates.push(AppCandidate {
                identifier: process.bundle_id.trim().to_string(),
                name: process.name.clone(),
            });
        }
    }
    candidates.sort_by_key(|candidate| candidate.name.to_lowercase());
    candidates
}

/// Whether one app is currently excluded from the live tap.
pub(crate) fn exclusion_verdict(
    identifier: Option<&str>,
    processes: &[AudioProcess],
    supported: bool,
    live_tap_running: bool,
    excluded_in_live_tap: bool,
) -> AppExclusionCheck {
    let candidates = exclusion_candidates(processes);
    let base = |status: &str, summary: String, running: bool, objects: usize| AppExclusionCheck {
        status: status.to_string(),
        summary,
        supported,
        identifier: identifier.map(str::to_string),
        running,
        process_objects: objects,
        live_tap_running,
        excluded_in_live_tap,
        candidates: candidates.clone(),
    };
    let Some(identifier) = identifier.map(str::trim).filter(|value| !value.is_empty()) else {
        return base("skipped", "Choose an app to check.".to_string(), false, 0);
    };
    if !supported {
        return base(
            "skipped",
            "Excluding an app from the live tap needs macOS 14.4 or newer.".to_string(),
            false,
            0,
        );
    }
    let resolution = nf_devices::resolve_exclusions(&[identifier.to_string()], processes);
    let running = resolution.applied.contains(&identifier.to_lowercase());
    let objects = resolution.objects.len();
    if !running {
        return base(
            "skipped",
            format!("{identifier} is not playing audio right now. Start audio in the app and check again."),
            false,
            0,
        );
    }
    if !live_tap_running {
        return base(
            "skipped",
            "Start system audio so the live tap runs, then check again.".to_string(),
            true,
            objects,
        );
    }
    if !excluded_in_live_tap {
        return base(
            "skipped",
            format!("{identifier} is not in the live exclusion list. Add it under Apps, then check again."),
            true,
            objects,
        );
    }
    if objects == 0 {
        return base(
            "fail",
            format!("{identifier} is excluded, but no process object matched it."),
            true,
            0,
        );
    }
    base(
        "pass",
        format!("{identifier} has {objects} process object(s) excluded from the live tap."),
        true,
        objects,
    )
}

#[tauri::command]
pub async fn diagnostics_app_exclusion(
    state: State<'_, AppState>,
    identifier: Option<String>,
) -> Result<AppExclusionCheck, CommandError> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let live_tap_running = state
        .live
        .lock()
        .map(|live| live.is_some())
        .unwrap_or(false);
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let live_tap_running = {
        let _ = &state;
        false
    };
    #[cfg(target_os = "macos")]
    let excluded_in_live_tap = identifier.as_ref().is_some_and(|id| {
        nf_audio_macos::excluded_bundles()
            .iter()
            .any(|bundle| bundle.eq_ignore_ascii_case(id.trim()))
    });
    #[cfg(not(target_os = "macos"))]
    let excluded_in_live_tap = false;
    tauri::async_runtime::spawn_blocking(move || -> Result<AppExclusionCheck, CommandError> {
        let backend = device_commands::service().backend();
        let capability = backend.process_capability();
        let processes = if capability.list_processes {
            backend.list_audio_processes().unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(exclusion_verdict(
            identifier.as_deref(),
            &processes,
            capability.exclusions,
            live_tap_running,
            excluded_in_live_tap,
        ))
    })
    .await
    .map_err(|error| CommandError::internal(format!("exclusion check failed: {error}")))?
}

// ---------------------------------------------------------------------------
// Survey persistence
// ---------------------------------------------------------------------------
