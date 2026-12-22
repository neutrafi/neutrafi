//! Build the per-app state the apps screen shows, and push app changes to the live engine.

#[allow(clippy::wildcard_imports)]
use super::*;

fn sort_app_rows(rows: &mut [UiAppLevel]) {
    rows.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| {
                left.identifier
                    .to_lowercase()
                    .cmp(&right.identifier.to_lowercase())
            })
    });
    for (index, row) in rows.iter_mut().enumerate() {
        row.color = app_color(index).to_string();
    }
}

fn app_initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|character| character.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".to_string())
}

pub(super) fn build_apps_state(
    service: &DeviceService,
    settings: &AppsSettings,
    apps_config: &crate::config::AppsConfig,
) -> Result<AppsState, CommandError> {
    let backend = service.backend();
    let mut capability = backend.process_capability();
    let processes: Vec<AudioProcess> = if capability.list_processes {
        match backend.list_audio_processes() {
            Ok(processes) => processes,
            Err(error) if error.is_unsupported() => {
                capability = ProcessAudioCapability::unsupported(error.to_string());
                Vec::new()
            }
            Err(error) => return Err(error.into()),
        }
    } else {
        Vec::new()
    };

    let mut running = Vec::new();
    let mut running_entries: BTreeMap<String, AudioProcess> = BTreeMap::new();
    let mut seen = HashSet::new();
    for process in processes
        .iter()
        .filter(|process| process.running_output && !process.bundle_id.is_empty())
    {
        let key = process.bundle_id.to_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        running_entries.insert(key, process.clone());
        let name = if process.name.is_empty() {
            process.bundle_id.clone()
        } else {
            process.name.clone()
        };
        running.push(UiRunningApp {
            initial: app_initial(&name),
            color: app_color(running.len()).to_string(),
            name,
            identifier: process.bundle_id.clone(),
        });
    }
    running.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.identifier.cmp(&right.identifier))
    });

    let exclusions: HashSet<String> = apps_config
        .excluded_apps
        .iter()
        .map(|entry| entry.identifier.to_lowercase())
        .collect();

    // Resolve the saved bundle IDs against the live process objects. This is
    // the same resolution the live tap uses, so the per-app status the UI
    // shows matches what the tap actually excludes.
    let exclusion_resolution = nf_devices::resolve_exclusions(
        &apps_config
            .excluded_apps
            .iter()
            .map(|entry| entry.identifier.clone())
            .collect::<Vec<_>>(),
        &processes,
    );
    let exclusions_supported = capability.exclusions;
    let taps_degraded =
        backend.app_mixer().is_none() && capability.per_app_volume && live_app_taps_degraded();
    let max_level = capability.max_level;

    let saved: BTreeMap<String, &StoredAppLevel> = settings
        .apps
        .iter()
        .map(|entry| (entry.identifier.to_lowercase(), entry))
        .collect();
    let pinned: BTreeMap<String, &crate::config::ExcludedApp> = apps_config
        .pinned_apps
        .iter()
        .map(|entry| (entry.identifier.to_lowercase(), entry))
        .collect();
    let hidden: BTreeMap<String, &crate::config::ExcludedApp> = apps_config
        .hidden_apps
        .iter()
        .map(|entry| (entry.identifier.to_lowercase(), entry))
        .collect();

    let make_row = |key: &str,
                    saved: Option<&StoredAppLevel>,
                    pinned_entry: Option<&crate::config::ExcludedApp>,
                    hidden_entry: Option<&crate::config::ExcludedApp>,
                    process: Option<&AudioProcess>,
                    pinned: bool|
     -> UiAppLevel {
        let name = [
            saved.map(|entry| entry.name.trim()),
            pinned_entry.map(|entry| entry.name.trim()),
            hidden_entry.map(|entry| entry.name.trim()),
            process.map(|process| process.name.trim()),
        ]
        .into_iter()
        .flatten()
        .find(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| name_from_identifier(key));
        let identifier = saved
            .map(|entry| entry.identifier.clone())
            .or_else(|| pinned_entry.map(|entry| entry.identifier.clone()))
            .or_else(|| hidden_entry.map(|entry| entry.identifier.clone()))
            .or_else(|| process.map(|process| process.bundle_id.clone()))
            .unwrap_or_else(|| key.to_string());
        let saved_level = saved.map(|entry| entry.level).unwrap_or(100).min(max_level);
        let saved_muted = saved.is_some_and(|entry| entry.muted);
        let (level, muted) = if backend.app_mixer().is_some() {
            match process {
                Some(process) => (
                    process.level.unwrap_or(saved_level).min(max_level),
                    process.muted.unwrap_or(saved_muted),
                ),
                None => (saved_level, saved_muted),
            }
        } else {
            (saved_level, saved_muted)
        };
        let excluded = exclusions_supported && exclusions.contains(&key.to_lowercase());
        let playing = process.is_some();
        UiAppLevel {
            id: identifier.clone(),
            name: name.clone(),
            identifier,
            initial: app_initial(&name),
            color: String::new(),
            level,
            muted,
            status: app_level_status(excluded, playing, taps_degraded).to_string(),
            activity: 0,
            playing,
            pinned,
            changed: saved.is_some(),
        }
    };

    let mut identifier_keys: BTreeMap<String, ()> = BTreeMap::new();
    for key in saved
        .keys()
        .chain(pinned.keys())
        .chain(running_entries.keys())
    {
        if !hidden.contains_key(key) {
            identifier_keys.insert(key.clone(), ());
        }
    }
    let mut apps: Vec<UiAppLevel> = identifier_keys
        .keys()
        .map(|key| {
            make_row(
                key,
                saved.get(key).copied(),
                pinned.get(key).copied(),
                None,
                running_entries.get(key),
                pinned.contains_key(key),
            )
        })
        .collect();
    sort_app_rows(&mut apps);

    let mut hidden_apps: Vec<UiAppLevel> = hidden
        .keys()
        .map(|key| {
            make_row(
                key,
                saved.get(key).copied(),
                None,
                hidden.get(key).copied(),
                running_entries.get(key),
                false,
            )
        })
        .collect();
    sort_app_rows(&mut hidden_apps);

    let capabilities = AppsCapabilities {
        per_app_volume: capability.per_app_volume,
        per_app_mute: capability.per_app_mute,
        list_processes: capability.list_processes,
        exclusions: exclusions_supported,
        // The live tap really omits the resolved process objects when the
        // platform supports it. Per-app status above says which saved apps are
        // currently matched; a saved app that is not running is excluded the
        // next time the watcher sees it.
        exclusions_applied: exclusions_supported,
        ducking: capability.ducking,
        activity_meter: activity_supported(),
        system_mixer: capability.system_mixer,
        max_level,
        detail: capability.detail.clone(),
    };

    Ok(AppsState {
        platform: service.platform().as_str(),
        permission: "granted",
        processing_enabled: true,
        // Linux keeps app levels and mute working while stepped aside: PipeWire
        // holds each stream's volume, so Neutrafi is not needed for them.
        stepped_aside: crate::bit_perfect::stepped_aside() && !cfg!(target_os = "linux"),
        ducking_enabled: apps_config.ducking,
        duck_level: u32::from(apps_config.duck_level.min(100)),
        apps,
        hidden_apps,
        exclusions: apps_config
            .excluded_apps
            .iter()
            .map(|entry| UiExclusion {
                id: entry.identifier.clone(),
                name: entry.name.clone(),
                identifier: entry.identifier.clone(),
                status: exclusion_resolution
                    .state(&entry.identifier, exclusions_supported)
                    .as_str()
                    .to_string(),
            })
            .collect(),
        running_apps: running,
        capabilities,
    })
}

/// Say why saved levels wait while nothing applies them. Without a system
/// mixer only the live engine does, and a group plays without app levels.
pub(super) fn show_waiting_levels(
    state: &mut AppsState,
    live: bool,
    group: bool,
    correction_on: bool,
) {
    if live || state.capabilities.system_mixer || !state.capabilities.per_app_volume {
        return;
    }
    if !group && !correction_on {
        // Turning Correction on starts the engine; the page says so.
        state.processing_enabled = false;
        return;
    }
    state.capabilities.per_app_volume = false;
    state.capabilities.per_app_mute = false;
    state.capabilities.detail = Some(
        if group {
            "App levels do not work while a group plays. Saved levels apply when it stops."
        } else {
            "Neutrafi is not processing audio. Saved levels apply when it starts."
        }
        .to_string(),
    );
}

/// `show_waiting_levels` for the running app. Blocking.
fn with_waiting_levels(app: &AppHandle, mut state: AppsState) -> AppsState {
    let shared = app.state::<AppState>();
    let correction_on = shared
        .correction
        .lock()
        .map_or(true, |control| control.is_enabled());
    show_waiting_levels(
        &mut state,
        crate::live_tap_running(&shared),
        running_group_id().is_some(),
        correction_on,
    );
    state
}

/// Row status for one saved app. A playing app whose tap the HAL rejected is
/// "no-tap": it still plays, through the main mix, without its level.
pub(super) fn app_level_status(excluded: bool, active: bool, taps_degraded: bool) -> &'static str {
    match (excluded, active) {
        (true, _) => "excluded",
        (false, true) if taps_degraded => "no-tap",
        (false, true) => "active",
        (false, false) => "waiting",
    }
}

fn live_app_taps_degraded() -> bool {
    #[cfg(target_os = "macos")]
    {
        nf_audio_macos::app_taps_degraded()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// The live engine's view of the saved levels and ducking settings. App
/// gains may boost up to 2.0; the duck gain is capped at unity by the engine.
#[cfg(target_os = "macos")]
pub(super) fn live_app_controls(
    settings: &AppsSettings,
    apps_config: &crate::config::AppsConfig,
) -> nf_audio_macos::AppControls {
    nf_audio_macos::AppControls {
        levels: settings
            .apps
            .iter()
            .map(|app| nf_audio_macos::AppLevel {
                bundle_id: app.identifier.clone(),
                gain: app.level.min(200) as f32 / 100.0,
                muted: app.muted,
            })
            .collect(),
        ducking: apps_config.ducking,
        duck_level: apps_config.duck_level.min(100) as f32 / 100.0,
        talk_apps: apps_config.talk_apps.clone(),
    }
}

/// Hand exclusions, per-app levels and ducking to the live engine. Exclusion
/// wins over a level: the engine never taps an excluded app.
pub(super) fn sync_live_apps(settings: &AppsSettings, apps_config: &crate::config::AppsConfig) {
    #[cfg(target_os = "macos")]
    {
        nf_audio_macos::set_excluded_bundles(
            apps_config
                .excluded_apps
                .iter()
                .map(|entry| entry.identifier.clone()),
        );
        nf_audio_macos::set_app_controls(live_app_controls(settings, apps_config));
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (settings, apps_config);
    }
}

pub(crate) fn emit_apps_changed(app: &AppHandle) {
    let _ = app.emit(APPS_EVENT, ());
}

/// Apply the config's App preferences to the live engine after an outside edit.
pub(crate) fn apply_apps_config(app: &AppHandle, apps_config: &crate::config::AppsConfig) {
    let Ok(path) = apps_settings_path(app) else {
        return;
    };
    let _guard = settings_guard();
    let settings = AppsSettings::load(&path).unwrap_or_default();
    sync_live_apps(&settings, apps_config);
    emit_apps_changed(app);
}

/// Return a removed app to unity in the system mixer. One that is not playing
/// has no mixer session to reset: the system remembers its level, and the list
/// shows that level when the app plays again.
fn reset_removed_system_mixer_levels(
    service: &DeviceService,
    original: &AppsSettings,
    settings: &AppsSettings,
) {
    let Some(mixer) = service.backend().app_mixer() else {
        return;
    };
    for removed in &original.apps {
        if settings
            .apps
            .iter()
            .any(|entry| entry.identifier.eq_ignore_ascii_case(&removed.identifier))
        {
            continue;
        }
        let _ = mixer.set_app_level(&removed.identifier, 100);
        let _ = mixer.set_app_mute(&removed.identifier, false);
    }
}

pub(super) fn apply_app_change<F>(
    path: &Path,
    service: &DeviceService,
    apps_config: &crate::config::AppsConfig,
    change: F,
) -> Result<(AppsState, bool), CommandError>
where
    F: FnOnce(
        &DeviceService,
        &mut AppsSettings,
        &crate::config::AppsConfig,
    ) -> Result<(), CommandError>,
{
    let original = AppsSettings::load(path)?;
    let mut settings = original.clone();
    change(service, &mut settings, apps_config)?;
    let changed = settings != original;
    if changed {
        if service.backend().app_mixer().is_none() {
            sync_live_apps(&settings, apps_config);
        } else {
            reset_removed_system_mixer_levels(service, &original, &settings);
        }
        let state = build_apps_state(service, &settings, apps_config)?;
        settings.save(path)?;
        return Ok((state, true));
    }
    Ok((build_apps_state(service, &settings, apps_config)?, false))
}

pub(super) async fn app_command<F>(app: AppHandle, change: F) -> Result<AppsState, CommandError>
where
    F: FnOnce(
            &DeviceService,
            &mut AppsSettings,
            &crate::config::AppsConfig,
        ) -> Result<(), CommandError>
        + Send
        + 'static,
{
    let path = apps_settings_path(&app)?;
    let config = crate::config::manager(&app);
    let worker = app.clone();
    let (state, changed) = tauri::async_runtime::spawn_blocking(move || {
        let guard = settings_guard();
        let apps_config = config.config().apps;
        let (state, changed) = apply_app_change(&path, service(), &apps_config, change)?;
        drop(guard);
        Ok::<_, CommandError>((with_waiting_levels(&worker, state), changed))
    })
    .await
    .map_err(|error| CommandError::internal(format!("apps worker failed: {error}")))??;
    if changed {
        emit_apps_changed(&app);
    }
    Ok(state)
}

pub(crate) async fn apps_state_for(app: AppHandle) -> Result<AppsState, CommandError> {
    app_command(app, |_, _, _| Ok(())).await
}

pub(super) async fn apps_config_command<F>(
    app: AppHandle,
    change: F,
) -> Result<AppsState, CommandError>
where
    F: FnOnce(
            &DeviceService,
            &mut AppsSettings,
            &mut crate::config::AppsConfig,
        ) -> Result<(), CommandError>
        + Send
        + 'static,
{
    let path = apps_settings_path(&app)?;
    let manager = crate::config::manager(&app);
    let worker = app.clone();
    let (state, snapshot) = tauri::async_runtime::spawn_blocking(move || {
        let guard = settings_guard();
        let mut settings = AppsSettings::load(&path)?;
        let mut apps_config = manager.config().apps;
        change(service(), &mut settings, &mut apps_config)?;
        let snapshot = manager.set_section("apps", &apps_config)?;
        if service().backend().app_mixer().is_none() {
            sync_live_apps(&settings, &snapshot.config.apps);
        }
        let state = build_apps_state(service(), &settings, &snapshot.config.apps)?;
        drop(guard);
        Ok::<_, CommandError>((with_waiting_levels(&worker, state), snapshot))
    })
    .await
    .map_err(|error| CommandError::internal(format!("apps worker failed: {error}")))??;
    crate::config::publish_apps(&app, &snapshot);
    Ok(state)
}
