use super::{
    parse_key, shortcut_id, AppHandle, BTreeMap, Desired, Manager, ShortcutRuntime, NO_PORTAL,
};
use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
use ashpd::desktop::{CreateSessionOptions, Session};
use futures_util::StreamExt;

pub(super) async fn run(
    app: AppHandle,
    runtime: ShortcutRuntime,
    mut receiver: futures_channel::mpsc::UnboundedReceiver<BTreeMap<String, Desired>>,
) {
    let portal = match GlobalShortcuts::new().await {
        Ok(portal) => portal,
        Err(error) => {
            tracing::warn!("global shortcuts portal unavailable: {error}");
            runtime.mark_unsupported(&app, NO_PORTAL);
            return;
        }
    };
    spawn_listeners(app.clone(), runtime.clone());
    let mut session: Option<Session<GlobalShortcuts>> = None;
    let mut bound: BTreeMap<String, String> = BTreeMap::new();
    let mut registered = false;

    while let Some(desired) = receiver.next().await {
        let wanted: BTreeMap<String, String> = desired
            .into_iter()
            .map(|(key, shortcut)| (key, shortcut.command))
            .collect();
        if wanted == bound {
            continue;
        }
        // The portal binds once per session, so a change needs a new one.
        if let Some(old) = session.take() {
            if let Err(error) = old.close().await {
                tracing::warn!("could not close the shortcuts portal session: {error}");
            }
        }
        if wanted.is_empty() {
            bound = wanted;
            continue;
        }
        if !registered {
            registered = true;
            if let Err(error) = register(&app).await {
                tracing::warn!("shortcuts portal app registration failed: {error}");
            }
        }
        let current = match portal.create_session(CreateSessionOptions::default()).await {
            Ok(current) => session.insert(current),
            Err(error) => {
                tracing::warn!("could not create a shortcuts portal session: {error}");
                runtime.mark_unsupported(&app, NO_PORTAL);
                return;
            }
        };
        match bind(&portal, current, &wanted).await {
            Ok(mut reported) => {
                for key in wanted.keys() {
                    runtime.set_row_binding(&app, key, reported.remove(key));
                }
                bound = wanted;
            }
            Err(error) => {
                for key in wanted.keys() {
                    runtime.set_row_error(&app, key, Some(error.clone()));
                }
                // The session is closed and nothing is bound, so the same set must be bound again.
                bound = BTreeMap::new();
            }
        }
    }
}

/// The text a user sees when the desktop refuses or fails a bind. The raw
/// error is logged here.
pub(super) fn bind_error_text(error: ashpd::Error) -> String {
    tracing::warn!("global shortcuts bind failed: {error}");
    match error {
        ashpd::Error::Response(_) => {
            "The desktop did not allow the shortcut. Change it to try again.".into()
        }
        _ => "The desktop shortcut service failed. Try again.".into(),
    }
}

/// Tell the portal which app this is. It only knows ids that have a desktop
/// file, and a build without a package has none: add a hidden one then.
pub(super) async fn register(app: &AppHandle) -> Result<(), String> {
    let id: ashpd::AppID = app
        .config()
        .identifier
        .parse()
        .map_err(|error| format!("{error}"))?;
    let Err(mut error) = ashpd::register_host_app(id.clone()).await else {
        return Ok(());
    };
    write_desktop_file(app).map_err(|error| error.to_string())?;
    // The portal notices the new file a moment later.
    for _ in 0..10 {
        let _ = tauri::async_runtime::spawn_blocking(|| {
            std::thread::sleep(std::time::Duration::from_millis(200));
        })
        .await;
        match ashpd::register_host_app(id.clone()).await {
            Ok(()) => return Ok(()),
            Err(next) => error = next,
        }
    }
    Err(error.to_string())
}

pub(super) fn write_desktop_file(app: &AppHandle) -> std::io::Result<()> {
    let folder = app
        .path()
        .data_dir()
        .map_err(std::io::Error::other)?
        .join("applications");
    let program = std::env::var_os("APPIMAGE")
        .map(Into::into)
        .map_or_else(std::env::current_exe, Ok)?;
    std::fs::create_dir_all(&folder)?;
    std::fs::write(
        folder.join(format!("{}.desktop", app.config().identifier)),
        desktop_file(&program.to_string_lossy()),
    )
}

pub(super) fn desktop_file(program: &str) -> String {
    let mut exec = String::new();
    for character in program.chars() {
        match character {
            '"' | '`' | '$' | '\\' => exec.extend(['\\', '\\', character]),
            '%' => exec.push_str("%%"),
            _ => exec.push(character),
        }
    }
    format!("[Desktop Entry]\nType=Application\nName=Neutrafi\nExec=\"{exec}\"\nNoDisplay=true\n")
}

/// Bind every shortcut and return the trigger text the desktop gave each key.
pub(crate) async fn bind(
    portal: &GlobalShortcuts,
    session: &Session<GlobalShortcuts>,
    items: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut ids = BTreeMap::new();
    let mut shortcuts = Vec::new();
    for (key, command) in items {
        let id = shortcut_id(key);
        ids.insert(id.clone(), key.clone());
        let trigger = parse_key(key)
            .map(|combo| combo.portal_trigger())
            .unwrap_or_default();
        shortcuts.push(
            NewShortcut::new(id, format!("Neutrafi: {command}"))
                .preferred_trigger(Some(trigger.as_str())),
        );
    }
    let request = portal
        .bind_shortcuts(session, &shortcuts, None, BindShortcutsOptions::default())
        .await
        .map_err(bind_error_text)?;
    let response = request.response().map_err(bind_error_text)?;
    Ok(response
        .shortcuts()
        .iter()
        .filter_map(|shortcut| {
            let key = ids.get(shortcut.id())?.clone();
            Some((key, shortcut.trigger_description().to_string()))
        })
        .collect())
}

pub(super) fn spawn_listeners(app: AppHandle, runtime: ShortcutRuntime) {
    let activated_app = app.clone();
    let activated_runtime = runtime.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(portal) = GlobalShortcuts::new().await else {
            return;
        };
        let Ok(mut stream) = portal.receive_activated().await else {
            return;
        };
        while let Some(event) = stream.next().await {
            activated_runtime.portal_activated(&activated_app, event.shortcut_id());
        }
    });
    tauri::async_runtime::spawn(async move {
        let Ok(portal) = GlobalShortcuts::new().await else {
            return;
        };
        let Ok(mut stream) = portal.receive_shortcuts_changed().await else {
            return;
        };
        while let Some(event) = stream.next().await {
            for shortcut in event.shortcuts() {
                if let Some(key) = runtime.portal_key_for_id(shortcut.id()) {
                    let trigger = shortcut.trigger_description().to_string();
                    runtime.set_row_binding(&app, &key, Some(trigger));
                }
            }
        }
    });
}
