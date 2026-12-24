use super::{
    build_menu, clip, device_commands, menu_entries, saved_targets, tray_image, AppHandle,
    AppState, Choice, Deserialize, Manager, Mute, Mutex, Ordering, ProfileStore, Tray, TrayState,
    MENU_BAR_DARK,
};

/// The parts of `outputs_state` the tray reads. Deserialized from the same
/// JSON the Outputs page receives, so the tray needs no second device model.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutputsView {
    pub(super) devices: Vec<DeviceView>,
    pub(super) routes: Vec<RouteView>,
    pub(super) groups: Vec<GroupView>,
    pub(super) active_output_id: Option<String>,
    pub(super) active_route_id: Option<String>,
    pub(super) compare_pair: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DeviceView {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) connected: bool,
}

#[derive(Deserialize)]
pub(super) struct RouteView {
    pub(super) id: String,
    pub(super) name: String,
}

#[derive(Deserialize)]
pub(super) struct GroupView {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) playing: bool,
}

pub(super) async fn gather(app: &AppHandle) -> TrayState {
    let mut state = TrayState {
        processing_supported: crate::host_commands::live_correction_supported(),
        ..TrayState::default()
    };

    let store = app.state::<ProfileStore>().inner().clone();
    if let Ok(Ok(list)) = tauri::async_runtime::spawn_blocking(move || store.list()).await {
        state.profiles = list
            .profiles
            .into_iter()
            .map(|profile| Choice {
                id: profile.id,
                name: profile.name,
            })
            .collect();
        state.active_profile = list.active_id;
    }
    if let Some((targets, active)) = saved_targets(app, state.active_profile.clone()).await {
        state.targets = targets;
        state.active_target = active;
    }

    {
        let app_state = app.state::<AppState>();
        state.processing = crate::live_tap_running(&app_state);
        if let Ok(audio) = crate::audio_status_for(&app_state) {
            state.faulted = audio.correction_faulted;
            state.live = if cfg!(target_os = "windows") {
                match audio.effect_state.as_deref() {
                    Some(code) => code == "live",
                    None => false,
                }
            } else {
                state.processing
            };
            if matches!(
                audio.effect_state.as_deref(),
                Some("not_set_up" | "not_installed")
            ) {
                if let Some(id) = audio.setup_output_id.clone() {
                    let name = audio
                        .setup_output_name
                        .clone()
                        .unwrap_or_else(|| "this output".to_string());
                    state.effect_setup_message = Some(audio.message.clone());
                    state.effect_setup_output = Some(Choice { id, name });
                }
            }
        }
        if let Ok(control) = app_state.correction.lock() {
            let sound = control.snapshot();
            state.enabled = sound.settings.enabled;
            state.bypassed = sound.bypassed;
            let aside = crate::bit_perfect::stepped_aside();
            state.switch_status = sound.status(state.live, state.faulted, aside);
        }
        state.clipping = clip::clipped();
    }
    {
        let app = app.clone();
        if let Ok(change) = tauri::async_runtime::spawn_blocking(move || {
            crate::volume_control::current_in(&app.state::<AppState>())
        })
        .await
        {
            state.mute = mute_of(&change);
        }
    }
    let keys = crate::media_keys::media_keys_status();
    state.volume_keys = (keys.platform != "linux").then_some(keys.enabled);
    state.volume_keys_blocked = keys.platform == "macos" && keys.enabled && !keys.trusted;

    if let Some(outputs) = read_outputs(app).await {
        apply_outputs(&mut state, outputs);
    }
    state
}

/// The Mute item: on only when something can apply a mute.
fn mute_of(change: &crate::volume_control::VolumeChange) -> Mute {
    if change.mutable {
        Mute::Available {
            muted: change.muted,
        }
    } else {
        Mute::Unavailable
    }
}

pub(super) async fn read_outputs(app: &AppHandle) -> Option<OutputsView> {
    let outputs = device_commands::outputs_state(app.clone()).await.ok()?;
    serde_json::to_value(outputs)
        .and_then(serde_json::from_value)
        .ok()
}

pub(super) fn apply_outputs(state: &mut TrayState, view: OutputsView) {
    state.outputs_known = true;
    state.outputs = view
        .devices
        .iter()
        .filter(|device| device.kind == "output" && device.connected)
        .map(|device| Choice {
            id: device.id.clone(),
            name: device.name.clone(),
        })
        .collect();
    state.active_output = view.active_output_id.clone();
    // While a group plays, no device is the output in use, so each can be picked.
    if let Some(group) = view.groups.into_iter().find(|group| group.playing) {
        state.active_output = Some(group.id.clone());
        state.outputs.insert(
            0,
            Choice {
                id: group.id,
                name: group.name,
            },
        );
    }
    // Same choice as `outputs_switch_pair`: from the first route go to the
    // second, from anything else go to the first.
    if let [first, second] = view.compare_pair.as_slice() {
        let target = if view.active_route_id.as_ref() == Some(first) {
            second
        } else {
            first
        };
        state.compare_target = view
            .routes
            .iter()
            .find(|route| &route.id == target)
            .map(|route| route.name.clone());
    }
}

/// Bring the icon and the menu to `state`. Call it on the main thread only, as
/// `refresh` does.
pub(super) fn apply(app: &AppHandle, tray: &Tray, state: TrayState) -> tauri::Result<()> {
    // The icon also changes with the menu bar alone, so it is checked first.
    let key = (
        state.status().glyph(),
        MENU_BAR_DARK.load(Ordering::Relaxed),
    );
    show_new(&tray.shown, key, |key| {
        match tray_image(tray.app_icon.as_ref(), key.0, key.1) {
            Some(image) => tray.icon.set_icon(Some(image)),
            None => Ok(()),
        }
    })?;
    show_new(&tray.last, state, |state| {
        let menu = build_menu(app, &menu_entries(state))?;
        tray.icon.set_menu(Some(menu))?;
        tray.icon.set_tooltip(Some(state.tooltip()))
    })
}

/// Run `show` unless `shown` holds `wanted` already, and keep `wanted` after it.
/// The lock is free meanwhile: Tauri's menu and icon calls wait for the main
/// thread, and a menu click takes the lock there.
fn show_new<T: PartialEq>(
    shown: &Mutex<Option<T>>,
    wanted: T,
    show: impl FnOnce(&T) -> tauri::Result<()>,
) -> tauri::Result<()> {
    if shown.lock().unwrap_or_else(|p| p.into_inner()).as_ref() == Some(&wanted) {
        return Ok(());
    }
    show(&wanted)?;
    *shown.lock().unwrap_or_else(|p| p.into_inner()) = Some(wanted);
    Ok(())
}

#[cfg(test)]
mod tests;
