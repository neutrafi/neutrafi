use super::{
    apply_diff, config_path, fs, io_error, log_problem, parse_config, parse_config_json, read_disk,
    resolve_target, watch_error, write_atomic, AppHandle, Arc, CommandError, ConfigProblem,
    ConfigSnapshot, DocumentMut, Duration, Emitter, Manager, Mutex, MutexGuard, OutputsConfig,
    Path, PathBuf, RecursiveMode, Serialize, State, UserConfig, Watcher, CONFIG_EVENT, TEMPLATE,
};

#[derive(Clone)]
pub struct ConfigManager {
    pub(super) inner: Arc<Mutex<Inner>>,
}

pub(crate) struct Inner {
    pub(super) path: PathBuf,
    pub(super) config: UserConfig,
    pub(super) error: Option<ConfigProblem>,
    pub(super) warnings: Vec<ConfigProblem>,
    pub(super) last_content: Option<String>,
}

impl Inner {
    /// The file to read and write. Asked each time: a link can point at another
    /// file while the app runs.
    pub(super) fn target(&self) -> PathBuf {
        resolve_target(&self.path)
    }

    pub(super) fn snapshot(&self) -> ConfigSnapshot {
        ConfigSnapshot {
            config: self.config.clone(),
            path: self.path.display().to_string(),
            error: self.error.clone(),
            warnings: self.warnings.clone(),
        }
    }
}

impl ConfigManager {
    pub(super) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    pub fn snapshot(&self) -> ConfigSnapshot {
        self.lock().snapshot()
    }
    pub fn config(&self) -> UserConfig {
        self.lock().config.clone()
    }
    pub fn open(path: PathBuf) -> Self {
        let mut inner = Inner {
            path,
            config: UserConfig::default(),
            error: None,
            warnings: Vec::new(),
            last_content: None,
        };
        match fs::read_to_string(inner.target()) {
            Ok(text) => {
                inner.last_content = Some(text.clone());
                match parse_config(&text) {
                    Ok((config, _, warnings)) => {
                        inner.config = config;
                        inner.warnings = warnings;
                    }
                    Err(error) => inner.error = Some(error),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let (config, _, warnings) = parse_config(TEMPLATE)
                    .unwrap_or_else(|_| (UserConfig::default(), DocumentMut::new(), Vec::new()));
                inner.config = config;
                inner.warnings = warnings;
                match write_atomic(&inner.target(), TEMPLATE) {
                    Ok(()) => inner.last_content = Some(TEMPLATE.to_string()),
                    Err(error) => inner.error = Some(io_error(&inner.path, "create", error)),
                }
            }
            Err(error) => inner.error = Some(io_error(&inner.path, "read", error)),
        }
        Self {
            inner: Arc::new(Mutex::new(inner)),
        }
    }
    pub(super) fn finish_save(
        inner: &mut Inner,
        document: DocumentMut,
        disk_text: Option<&str>,
    ) -> Result<ConfigSnapshot, ConfigProblem> {
        let text = document.to_string();
        if disk_text != Some(text.as_str()) {
            write_atomic(&inner.target(), &text)
                .map_err(|error| io_error(&inner.path, "save", error))?;
        }
        let (config, _, warnings) = parse_config(&text)?;
        inner.config = config;
        inner.error = None;
        inner.warnings = warnings;
        inner.last_content = Some(text);
        Ok(inner.snapshot())
    }
    pub fn set_section<T: Serialize>(
        &self,
        section: &str,
        value: &T,
    ) -> Result<ConfigSnapshot, ConfigProblem> {
        Self::save_in(&mut self.lock(), section, value)
    }

    /// Read, change and save the Outputs preferences in one step, so that two
    /// changes at the same time are both kept.
    pub fn change_outputs(
        &self,
        change: impl FnOnce(&mut OutputsConfig),
    ) -> Result<ConfigSnapshot, ConfigProblem> {
        let mut inner = self.lock();
        let mut outputs = inner.config.outputs.clone();
        change(&mut outputs);
        Self::save_in(&mut inner, "outputs", &outputs)
    }

    fn save_in<T: Serialize>(
        inner: &mut Inner,
        section: &str,
        value: &T,
    ) -> Result<ConfigSnapshot, ConfigProblem> {
        let patch = serde_json::to_value(value)
            .map_err(|error| ConfigProblem::new("config.invalid", error.to_string()))?;
        let (disk_text, mut document, disk_config) = read_disk(inner)?;
        let mut merged = serde_json::to_value(&disk_config)
            .map_err(|error| ConfigProblem::new("config.invalid", error.to_string()))?;
        let known = serde_json::to_value(&inner.config)
            .map_err(|error| ConfigProblem::new("config.invalid", error.to_string()))?;
        let Some(target_section) = merged
            .get_mut(section)
            .and_then(serde_json::Value::as_object_mut)
        else {
            return Err(ConfigProblem::at(
                "config.unknown_section",
                section,
                None,
                format!("Unknown config section `{section}`."),
            ));
        };
        let Some(patch) = patch.as_object() else {
            return Err(ConfigProblem::at(
                "config.invalid",
                section,
                None,
                format!("`{section}` must be a table of settings."),
            ));
        };
        // Callers send whole sections. A value they left as last loaded must not
        // undo a hand edit the watcher has not reported yet. Shortcuts replace
        // their whole map, because a missing key means the user removed it; a
        // key added by hand on disk and not loaded yet is kept.
        if section == "shortcuts" {
            let known_section = known[section].as_object().cloned().unwrap_or_default();
            target_section
                .retain(|key, _| patch.contains_key(key) || !known_section.contains_key(key));
            for (key, value) in patch {
                if known_section.get(key) == Some(value) {
                    continue;
                }
                target_section.insert(key.clone(), value.clone());
            }
        } else {
            for (key, value) in patch
                .iter()
                .filter(|(key, value)| known[section].get(key) != Some(value))
            {
                target_section.insert(key.clone(), value.clone());
            }
        }
        let target = parse_config_json(merged)?;
        apply_diff(&mut document, &disk_config, &target)?;
        Self::finish_save(inner, document, disk_text.as_deref())
    }
    pub(super) fn reload_external(&self) -> Option<ConfigSnapshot> {
        let mut inner = self.lock();
        let text = match fs::read_to_string(inner.target()) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let config = UserConfig::default();
                let changed =
                    inner.config != config || inner.error.is_some() || !inner.warnings.is_empty();
                inner.config = config;
                inner.error = None;
                inner.warnings = Vec::new();
                inner.last_content = None;
                return changed.then(|| inner.snapshot());
            }
            Err(error) => {
                let problem = io_error(&inner.path, "read", error);
                let changed = inner.error.as_ref() != Some(&problem);
                inner.error = Some(problem);
                return changed.then(|| inner.snapshot());
            }
        };
        // An in-place save truncates before it writes; an empty read is that save
        // in progress, so wait for the next file event instead of loading defaults.
        if text.is_empty() {
            return None;
        }
        if inner.last_content.as_deref() == Some(text.as_str()) {
            return None;
        }
        inner.last_content = Some(text.clone());
        match parse_config(&text) {
            Ok((config, _, warnings)) => {
                let changed =
                    inner.config != config || inner.error.is_some() || inner.warnings != warnings;
                inner.config = config;
                inner.error = None;
                inner.warnings = warnings;
                changed.then(|| inner.snapshot())
            }
            Err(problem) => {
                let changed = inner.error.as_ref() != Some(&problem);
                inner.error = Some(problem);
                changed.then(|| inner.snapshot())
            }
        }
    }
    pub fn watch(
        &self,
        on_change: impl Fn(ConfigSnapshot) + Send + Sync + 'static,
    ) -> Result<(), ConfigProblem> {
        let path = self.lock().path.clone();
        let manager = self.clone();
        let callback = Arc::new(on_change);
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                // On Linux each read of the file is an event too, and would cause the next read.
                if !event.is_ok_and(|event| event.kind.is_access()) {
                    let _ = sender.send(());
                }
            })
            .map_err(|error| watch_error(format!("Could not watch config folder: {error}")))?;
        let mut watched = Vec::new();
        watch_folders(&mut watcher, &mut watched, &path)?;
        std::thread::Builder::new()
            .name("neutrafi-config-watch".into())
            .spawn(move || {
                while receiver.recv().is_ok() {
                    std::thread::sleep(Duration::from_millis(120));
                    while receiver.try_recv().is_ok() {}
                    // The link can point into another folder now.
                    if let Err(error) = watch_folders(&mut watcher, &mut watched, &path) {
                        tracing::warn!("{}", error.message);
                    }
                    if let Some(snapshot) = manager.reload_external() {
                        callback(snapshot);
                    }
                }
            })
            .map_err(|error| watch_error(format!("Could not start config watcher: {error}")))?;
        Ok(())
    }
    pub(super) fn ensure_file(&self) -> Result<PathBuf, ConfigProblem> {
        let inner = self.lock();
        let exists = fs::symlink_metadata(&inner.path)
            .map(|meta| meta.is_file() || meta.file_type().is_symlink())
            .unwrap_or(false);
        if !exists {
            write_atomic(&inner.target(), TEMPLATE)
                .map_err(|error| io_error(&inner.path, "create", error))?;
        }
        Ok(inner.path.clone())
    }
}

/// Watch the folder of `path` and the folder of the file it links to, unless
/// `watched` has them.
fn watch_folders(
    watcher: &mut impl Watcher,
    watched: &mut Vec<PathBuf>,
    path: &Path,
) -> Result<(), ConfigProblem> {
    for file in [path.to_path_buf(), resolve_target(path)] {
        let folder = file
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if watched.iter().any(|known| known == folder) {
            continue;
        }
        watcher
            .watch(folder, RecursiveMode::NonRecursive)
            .map_err(|error| {
                watch_error(format!(
                    "Could not watch config folder {}: {error}",
                    folder.display()
                ))
            })?;
        watched.push(folder.to_path_buf());
    }
    Ok(())
}

pub fn manager(app: &AppHandle) -> ConfigManager {
    app.state::<ConfigManager>().inner().clone()
}

pub fn apply_live(app: &AppHandle, config: &UserConfig) {
    crate::media_keys::apply_config(app, &config.volume_keys);
    crate::device_commands::apply_apps_config(app, &config.apps);
    crate::shortcuts::apply_config(app, &config.shortcuts);
    crate::launch_at_login::apply_config(app, config.general.launch_at_login);
    crate::osd::set_enabled(config.hud.osd);
    crate::remote_commands::apply_config(app, config.remote.enabled);
    crate::window_chrome::apply(app, &config.window);
    crate::output_fallback::follow_system_changed(config.outputs.follow_system_output);
    crate::bit_perfect::sync(app);
}

pub fn publish_apps(app: &AppHandle, snapshot: &ConfigSnapshot) {
    if snapshot.error.is_none() {
        crate::device_commands::apply_apps_config(app, &snapshot.config.apps);
    }
    let _ = app.emit(CONFIG_EVENT, snapshot);
}

pub(super) fn publish_saved(app: &AppHandle, section: &str, snapshot: &ConfigSnapshot) {
    if snapshot.error.is_none() {
        match section {
            "volume_keys" => crate::media_keys::apply_config(app, &snapshot.config.volume_keys),
            "apps" => crate::device_commands::apply_apps_config(app, &snapshot.config.apps),
            "shortcuts" => crate::shortcuts::apply_config(app, &snapshot.config.shortcuts),
            "general" => {
                crate::launch_at_login::apply_config(app, snapshot.config.general.launch_at_login)
            }
            "hud" => crate::osd::set_enabled(snapshot.config.hud.osd),
            "window" => crate::window_chrome::apply(app, &snapshot.config.window),
            "outputs" => crate::bit_perfect::sync(app),
            _ => {}
        }
    }
    let _ = app.emit(CONFIG_EVENT, snapshot);
}

pub fn save_section<T: Serialize>(
    app: &AppHandle,
    section: &str,
    value: &T,
) -> Result<ConfigSnapshot, CommandError> {
    let snapshot = manager(app).set_section(section, value)?;
    publish_saved(app, section, &snapshot);
    Ok(snapshot)
}

/// As [`save_section`], for a change of the Outputs preferences.
pub fn change_outputs(
    app: &AppHandle,
    change: impl FnOnce(&mut OutputsConfig),
) -> Result<ConfigSnapshot, CommandError> {
    let snapshot = manager(app).change_outputs(change)?;
    publish_saved(app, "outputs", &snapshot);
    Ok(snapshot)
}

/// Install the manager at startup, create the file when missing and start the
/// folder watcher. A watcher failure is reported but never stops the app.
pub fn install(app: &AppHandle) -> ConfigManager {
    let manager = ConfigManager::open(config_path());
    let watch_app = app.clone();
    if let Err(error) = manager.watch(move |snapshot| {
        let _ = watch_app.emit(CONFIG_EVENT, &snapshot);
        match &snapshot.error {
            None => apply_live(&watch_app, &snapshot.config),
            Some(error) => log_problem(&snapshot.path, error),
        }
    }) {
        tracing::warn!("Neutrafi config watcher is unavailable: {}", error.message);
    }
    let snapshot = manager.snapshot();
    if let Some(error) = &snapshot.error {
        log_problem(&snapshot.path, error);
    }
    manager
}

#[tauri::command]
pub fn config_get(manager: State<'_, ConfigManager>) -> ConfigSnapshot {
    manager.snapshot()
}

#[tauri::command]
pub fn config_set_section(
    app: AppHandle,
    section: String,
    value: serde_json::Value,
) -> Result<ConfigSnapshot, CommandError> {
    save_section(&app, &section, &value)
}

#[tauri::command(async)]
pub fn config_open(manager: State<'_, ConfigManager>) -> Result<(), CommandError> {
    let path = manager.inner().ensure_file().map_err(CommandError::from)?;
    crate::host_commands::open_target(&path.display().to_string())
}
