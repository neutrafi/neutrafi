use super::{
    execute_action, mpsc, registered_hotkey, runtime, Action, AppHandle, Arc, BTreeMap, Desired,
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKey, HotKeyState, ThreadId,
};

pub(super) struct HotKeyManager {
    pub(super) manager: GlobalHotKeyManager,
    pub(super) main_thread: ThreadId,
}

// SAFETY: the compiler cannot prove `GlobalHotKeyManager` is Send and Sync on
// every platform, so this impl asserts it. The assumption holds because every
// access to `manager` goes through `manager_call`, which runs the closure on
// `main_thread`, the thread that created the manager. `Arc<HotKeyManager>` may
// be dropped on any thread. On the Linux X11 backend `Drop` only sends a
// message to the manager's own thread, so that is sound here. This comment does
// not cover macOS, where `Drop` calls OS hotkey APIs: that path would need the
// main thread too.
unsafe impl Send for HotKeyManager {}

// SAFETY: `Sync` lets `&HotKeyManager` cross threads, but no `&GlobalHotKeyManager`
// is ever shared: `manager_call` takes it only on `main_thread`. The same
// `Drop` caveat as the `Send` impl above applies.
unsafe impl Sync for HotKeyManager {}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct HotKeyDiff {
    pub(super) add: Vec<String>,
    pub(super) remove: Vec<String>,
}

pub(super) fn hotkey_diff(
    registered: &BTreeMap<String, Action>,
    desired: &BTreeMap<String, Desired>,
) -> HotKeyDiff {
    let mut diff = HotKeyDiff::default();
    for (key, action) in registered {
        if desired.get(key).and_then(|desired| desired.action.as_ref()) != Some(action) {
            diff.remove.push(key.clone());
        }
    }
    for (key, desired) in desired {
        let Some(action) = desired.action.as_ref() else {
            continue;
        };
        if registered.get(key) != Some(action) {
            diff.add.push(key.clone());
        }
    }
    diff
}

pub(super) fn friendly_register_error(error: &global_hotkey::Error) -> String {
    let text = error.to_string();
    if text.to_ascii_lowercase().contains("already registered") {
        "Another app already uses this combination.".to_string()
    } else {
        text
    }
}

pub(super) fn register_hotkey(
    app: &AppHandle,
    manager: &Arc<HotKeyManager>,
    hotkey: HotKey,
) -> Result<u32, String> {
    manager_call(app, manager, move |manager| {
        manager
            .register(hotkey)
            .map(|()| hotkey.id())
            .map_err(|error| friendly_register_error(&error))
    })?
}

pub(super) fn unregister_hotkey(
    app: &AppHandle,
    manager: &Arc<HotKeyManager>,
    key: &str,
) -> Result<(), String> {
    let hotkey = registered_hotkey(key)?;
    manager_call(app, manager, move |manager| {
        manager
            .unregister(hotkey)
            .map_err(|error| error.to_string())
    })?
}

pub(super) fn manager_call<T: Send + 'static>(
    app: &AppHandle,
    manager: &Arc<HotKeyManager>,
    task: impl FnOnce(&GlobalHotKeyManager) -> T + Send + 'static,
) -> Result<T, String> {
    if std::thread::current().id() == manager.main_thread {
        return Ok(task(&manager.manager));
    }
    let (sender, receiver) = mpsc::channel();
    let manager = Arc::clone(manager);
    app.run_on_main_thread(move || {
        let _ = sender.send(task(&manager.manager));
    })
    .map_err(|error| error.to_string())?;
    receiver.recv().map_err(|error| error.to_string())
}

pub(crate) fn dispatch(app: &AppHandle, key: &str, action: Action) {
    let Some(runtime) = runtime(app) else {
        return;
    };
    if runtime.paused() || runtime.action_for(key).as_ref() != Some(&action) {
        return;
    }
    let app = app.clone();
    let key = key.to_string();
    let runtime = runtime.clone();
    std::thread::Builder::new()
        .name("neutrafi-shortcut".into())
        .spawn(move || {
            let result = tauri::async_runtime::block_on(execute_action(&app, action));
            match result {
                Ok(_) => runtime.set_row_error(&app, &key, None),
                Err(error) => {
                    tracing::warn!("shortcut `{}` failed: {}", key, error.message);
                    crate::osd::notify_error(&app, &error.message);
                    runtime.set_row_error(&app, &key, Some(error.message));
                }
            }
        })
        .ok();
}

pub(super) fn on_hotkey_event(app: &AppHandle, event: GlobalHotKeyEvent) {
    if event.state() != HotKeyState::Pressed {
        return;
    }
    let Some(runtime) = runtime(app) else {
        return;
    };
    let Some((key, action)) = runtime.action_for_event(event.id()) else {
        return;
    };
    dispatch(app, &key, action);
}
