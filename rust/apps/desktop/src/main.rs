#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use neutrafi_desktop::capture_store;
mod app_icons;
mod check_commands;
mod cli;
mod config;
mod control_actions;
mod control_ipc;
mod correction_commands;
mod crash;
mod device_commands;
mod diagnostics_commands;
mod dropout_counters;
mod eq_library_commands;
mod glass;
mod host_commands;
mod issue_link;
mod launch_at_login;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod live_chain;
mod local_ipc;
mod logging;
mod measure_commands;
mod media_keys;
mod name_match;
mod osd;
mod output_fallback;
mod plugin_ipc;
mod profile_store;
mod redact;
mod remote_commands;
mod report_bundle;
mod room_commands;
mod shortcuts;
#[cfg(target_os = "windows")]
mod snap_picker;
#[cfg(test)]
mod test_alloc;
mod tray;
mod ui_errors;
mod volume_control;
mod window_chrome;
#[cfg(target_os = "windows")]
mod window_edge;
mod wired_tracking;

use correction_commands::CorrectionControl;
use nf_apo::{export, parse};
use nf_eq::{response_frequencies, EqEngine, GlobalEq, ParametricBand, GRAPHIC_BAND_COUNT};
use nf_headphone::ImportError;
use nf_profile::{HeadphoneCorrection, Profile};
use nf_target::{TargetParams, TargetShape};
use profile_store::{ProfileList, ProfileStore, StoreError};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(target_os = "macos")]
use nf_audio_macos::{MacAudioSession, StereoProcessor};

const SAMPLE_RATE: u32 = 48_000;
const RESPONSE_POINTS: usize = 192;

pub(crate) struct AppState {
    settings: Mutex<GlobalEq>,
    /// Shared with the remote backend and the plugin IPC endpoint so phone,
    /// DAW and desktop UI Correction commands drive the same live stage.
    pub(crate) correction: Arc<Mutex<CorrectionControl>>,
    /// Live survey IRs kept on the desktop side; only handles cross IPC.
    pub(crate) captures: Arc<capture_store::CaptureStore>,
    #[cfg(target_os = "macos")]
    live: Mutex<Option<MacAudioSession>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            settings: Mutex::new(GlobalEq::default()),
            correction: Arc::new(Mutex::new(CorrectionControl::default())),
            captures: Arc::new(capture_store::CaptureStore::new()),
            #[cfg(target_os = "macos")]
            live: Mutex::new(None),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResponsePoint {
    hz: f32,
    db: f32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UiState {
    settings: GlobalEq,
    suggested_preamp_db: f32,
    sample_rate: u32,
    response: Vec<ResponsePoint>,
    stage_count: usize,
    band_count: usize,
    graphic_band_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioStatus {
    running: bool,
    sample_rate: f64,
    buffer_frames: u32,
    latency_samples: usize,
    latency_ms: f32,
    message: String,
    /// A callback panicked: audio passes through uncorrected until restart.
    correction_faulted: bool,
}

/// Shown on a card when its correction hit an internal error. The Correction
/// card in the UI carries the same sentence.
#[cfg(target_os = "macos")]
pub(crate) const CORRECTION_FAULT_NOTICE: &str = "Correction stopped after an internal error. Audio is playing uncorrected. Restart correction to try again.";

/// Structured command error. The UI shows `message` and, for import failures,
/// the offending `line` next to the file picker.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandError {
    code: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
}

impl CommandError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            line: None,
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }
}

impl From<StoreError> for CommandError {
    fn from(error: StoreError) -> Self {
        let code = match &error {
            StoreError::InvalidId(_) => "profile.invalid_id",
            StoreError::NotFound(_) => "profile.not_found",
            StoreError::Profile(_) => "profile.invalid",
            StoreError::Io(_) => "io",
            StoreError::Json(_) => "profile.active_pointer",
            StoreError::Exists(_) => "profile.exists",
            StoreError::Import(_) => "profile.import.invalid",
        };
        Self::new(code, error.to_string())
    }
}

impl From<ImportError> for CommandError {
    fn from(error: ImportError) -> Self {
        match error {
            ImportError::Line { line, message } => Self {
                code: "headphone.import.line".to_string(),
                message,
                line: Some(line),
            },
            ImportError::Apo(nf_apo::ApoError::Line { line, message }) => Self {
                code: "headphone.import.line".to_string(),
                message,
                line: Some(line),
            },
            ImportError::Apo(other) => Self::new("headphone.import", other.to_string()),
            ImportError::Profile(other) => Self::new("profile.invalid", other.to_string()),
            ImportError::Message(message) => Self::new("headphone.import", message),
            ImportError::Io(other) => Self::new("io", other.to_string()),
            ImportError::Utf8(other) => Self::new("headphone.import.encoding", other.to_string()),
        }
    }
}

/// Run blocking filesystem/parsing work off the async runtime.
async fn offload<T, E, F>(task: F) -> Result<T, CommandError>
where
    T: Send + 'static,
    E: Send + 'static + Into<CommandError>,
    F: FnOnce() -> Result<T, E> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| CommandError::internal(format!("worker failed: {error}")))?
        .map_err(Into::into)
}

fn engine(settings: &GlobalEq) -> Result<EqEngine, CommandError> {
    EqEngine::new(SAMPLE_RATE, 2, settings.clone())
        .map_err(|error| CommandError::new("eq.invalid", error.to_string()))
}

fn ui_state(settings: GlobalEq) -> Result<UiState, CommandError> {
    let suggested_preamp_db = settings.suggested_preamp_db();
    let engine = engine(&settings)?;
    let frequencies = response_frequencies(20.0, 20_000.0, RESPONSE_POINTS);
    let response = frequencies
        .iter()
        .map(|hz| ResponsePoint {
            hz: *hz,
            db: engine.response_db(*hz),
        })
        .collect();
    Ok(UiState {
        stage_count: engine.stage_count(),
        band_count: settings.parametric.bands.len(),
        graphic_band_count: GRAPHIC_BAND_COUNT,
        suggested_preamp_db,
        sample_rate: SAMPLE_RATE,
        settings,
        response,
    })
}

fn current_settings(state: &State<'_, AppState>) -> Result<GlobalEq, CommandError> {
    state
        .settings
        .lock()
        .map_err(|_| CommandError::internal("EQ state lock poisoned"))
        .map(|settings| settings.clone())
}

fn replace_settings(
    state: &State<'_, AppState>,
    settings: GlobalEq,
) -> Result<UiState, CommandError> {
    settings
        .validate()
        .map_err(|error| CommandError::new("eq.invalid", error.to_string()))?;
    let mut guard = state
        .settings
        .lock()
        .map_err(|_| CommandError::internal("EQ state lock poisoned"))?;
    *guard = settings.clone();
    drop(guard);
    if let Ok(mut control) = state.correction.lock() {
        control.set_tone(settings.clone());
    }
    ui_state(settings)
}

#[tauri::command]
fn get_state(state: State<'_, AppState>) -> Result<UiState, CommandError> {
    ui_state(current_settings(&state)?)
}

#[tauri::command]
fn set_settings(settings: GlobalEq, state: State<'_, AppState>) -> Result<UiState, CommandError> {
    replace_settings(&state, settings)
}

#[tauri::command]
fn apply_apo(text: String, state: State<'_, AppState>) -> Result<UiState, CommandError> {
    let parsed =
        parse(&text).map_err(|error| CommandError::new("eq.import.invalid", error.to_string()))?;
    replace_settings(&state, parsed)
}

#[tauri::command]
fn export_apo(state: State<'_, AppState>) -> Result<String, CommandError> {
    Ok(export(&current_settings(&state)?))
}

#[tauri::command]
fn reset(state: State<'_, AppState>) -> Result<UiState, CommandError> {
    replace_settings(&state, GlobalEq::default())
}

#[tauri::command]
fn preview_response(
    frequencies: Vec<f32>,
    state: State<'_, AppState>,
) -> Result<Vec<f32>, CommandError> {
    let settings = current_settings(&state)?;
    let engine = engine(&settings)?;
    Ok(frequencies
        .into_iter()
        .map(|hz| engine.response_db(hz))
        .collect())
}

#[tauri::command]
fn make_band(
    type_name: String,
    frequency_hz: Option<f32>,
    gain_db: Option<f32>,
    q: Option<f32>,
) -> Result<ParametricBand, CommandError> {
    let kind = match type_name.to_ascii_lowercase().as_str() {
        "peaking" | "pk" => nf_eq::FilterKind::Peaking,
        "lowshelf" | "ls" => nf_eq::FilterKind::LowShelf,
        "highshelf" | "hs" => nf_eq::FilterKind::HighShelf,
        "lowpass" | "lp" => nf_eq::FilterKind::LowPass,
        "highpass" | "hp" => nf_eq::FilterKind::HighPass,
        "notch" | "no" => nf_eq::FilterKind::Notch,
        "bandpass" | "bp" => nf_eq::FilterKind::BandPass,
        "allpass" | "ap" => nf_eq::FilterKind::AllPass,
        other => {
            return Err(CommandError::new(
                "eq.band.invalid",
                format!("unknown filter type {other}"),
            ))
        }
    };
    let mut band = ParametricBand {
        kind,
        ..ParametricBand::default()
    };
    if let Some(frequency) = frequency_hz {
        band.frequency_hz = frequency;
    }
    if let Some(gain) = gain_db {
        band.gain_db = gain;
    }
    if let Some(q) = q {
        band.q = q;
    }
    Ok(band)
}

#[cfg(target_os = "macos")]
struct LiveEqProcessor(live_chain::LiveChain);

#[cfg(target_os = "macos")]
impl LiveEqProcessor {
    /// The tone comes from the runtime, which the control side built from its
    /// current tone at the session rate.
    fn new(runtime: correction_commands::CorrectionRuntime) -> Self {
        Self(live_chain::LiveChain::new(runtime))
    }
}

#[cfg(target_os = "macos")]
impl StereoProcessor for LiveEqProcessor {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.0.prepare(sample_rate, max_frames);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.0.process(input, output, frames);
    }
}

/// True while the live system-audio tap runs. Software volume reaches the output only then.
fn live_tap_running(state: &AppState) -> bool {
    #[cfg(target_os = "macos")]
    {
        state
            .live
            .lock()
            .ok()
            .and_then(|live| live.as_ref().map(|session| session.is_running()))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state;
        false
    }
}

#[cfg(target_os = "macos")]
fn mac_audio_status(state: &AppState) -> Result<AudioStatus, CommandError> {
    let correction_latency_samples = state
        .correction
        .lock()
        .map(|control| control.latency_samples())
        .unwrap_or(0);
    let live = state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))?;
    match live.as_ref() {
        Some(session) => {
            let info = session.info();
            let latency_samples =
                live_chain::chain_latency_samples(info.sample_rate, correction_latency_samples);
            let latency_ms = if info.sample_rate > 0.0 {
                latency_samples as f32 / info.sample_rate as f32 * 1_000.0
            } else {
                0.0
            };
            Ok(AudioStatus {
                running: session.is_running(),
                sample_rate: info.sample_rate,
                buffer_frames: info.buffer_frames,
                latency_samples,
                latency_ms,
                message: if nf_audio_macos::app_taps_degraded() {
                    "System audio is routed through Neutrafi. Per-app levels are off: the app taps could not start."
                } else {
                    "System audio is routed through Neutrafi."
                }
                .to_string(),
                correction_faulted: session.faulted(),
            })
        }
        None => Ok(AudioStatus {
            running: false,
            sample_rate: 0.0,
            buffer_frames: 0,
            latency_samples: 0,
            latency_ms: 0.0,
            message: "Preview only — start system audio to apply EQ to playback.".to_string(),
            correction_faulted: false,
        }),
    }
}

#[tauri::command]
async fn start_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    #[cfg(target_os = "macos")]
    {
        if state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?
            .is_some()
        {
            return mac_audio_status(state.inner());
        }
        let settings = current_settings(&state)?;
        if let Ok(mut control) = state.correction.lock() {
            control.set_tone(settings);
        }
        let probe = tauri::async_runtime::spawn_blocking(MacAudioSession::probe)
            .await
            .map_err(|error| CommandError::internal(format!("audio worker failed: {error}")))?
            .map_err(|error| CommandError::new("audio.start", format!("{error}")))?;
        let sample_rate = probe.sample_rate.round() as u32;
        let runtime = {
            let mut control = state
                .correction
                .lock()
                .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
            control
                .prepare_session(sample_rate)
                .map_err(|message| CommandError::new("audio.start", message))?
        };
        // Tell the chain which controls the output owns before audio flows.
        let sync_app = app.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            crate::volume_control::emit_current(&sync_app, None)
        })
        .await;
        let started = tauri::async_runtime::spawn_blocking(move || {
            MacAudioSession::start(Box::new(LiveEqProcessor::new(runtime)))
        })
        .await
        .map_err(|error| CommandError::internal(format!("audio worker failed: {error}")))?;
        let session = match started {
            Ok(session) => session,
            Err(error) => {
                if let Ok(mut control) = state.correction.lock() {
                    control.clear_session();
                }
                return Err(CommandError::new("audio.start", format!("{error}")));
            }
        };
        // Core Audio may have settled on a rate other than the probe's; have
        // the control side rebuild bank, tone and headroom at the live rate.
        if let Ok(mut control) = state.correction.lock() {
            control.refresh_after_start();
        }
        *state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))? = Some(session);
        tray::audio_changed(&app);
        mac_audio_status(state.inner())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            "Live system audio is implemented for macOS in this slice.",
        ))
    }
}

#[tauri::command]
fn stop_audio(app: AppHandle, state: State<'_, AppState>) -> Result<AudioStatus, CommandError> {
    #[cfg(target_os = "macos")]
    {
        if let Some(session) = state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?
            .take()
        {
            session.stop();
            tray::audio_changed(&app);
        }
        if let Ok(mut control) = state.correction.lock() {
            control.clear_session();
        }
        mac_audio_status(state.inner())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            "Live system audio is implemented for macOS in this slice.",
        ))
    }
}

#[tauri::command]
async fn restart_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    #[cfg(target_os = "macos")]
    {
        if let Some(session) = state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?
            .take()
        {
            session.stop();
        }
        if let Ok(mut control) = state.correction.lock() {
            control.clear_session();
        }
        start_audio(app, state).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            "Live system audio is implemented for macOS in this slice.",
        ))
    }
}

fn audio_status_for(state: &AppState) -> Result<AudioStatus, CommandError> {
    #[cfg(target_os = "macos")]
    {
        mac_audio_status(state)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state;
        Ok(AudioStatus {
            running: false,
            sample_rate: 0.0,
            buffer_frames: 0,
            latency_samples: 0,
            latency_ms: 0.0,
            message: "Live system audio is implemented for macOS in this slice.".to_string(),
            correction_faulted: false,
        })
    }
}

#[tauri::command]
fn audio_status(state: State<'_, AppState>) -> Result<AudioStatus, CommandError> {
    audio_status_for(state.inner())
}

#[tauri::command]
async fn profile_list(store: State<'_, ProfileStore>) -> Result<ProfileList, CommandError> {
    let store = store.inner().clone();
    offload(move || store.list()).await
}

#[tauri::command]
async fn profile_get(id: String, store: State<'_, ProfileStore>) -> Result<Profile, CommandError> {
    let store = store.inner().clone();
    offload(move || store.get(&id)).await
}

#[tauri::command]
async fn profile_save(
    app: AppHandle,
    profile: Profile,
    store: State<'_, ProfileStore>,
) -> Result<Profile, CommandError> {
    let store = store.inner().clone();
    let saved = offload(move || store.save(&profile)).await;
    tray::refresh(&app);
    saved
}

#[tauri::command]
async fn profile_delete(
    app: AppHandle,
    id: String,
    store: State<'_, ProfileStore>,
) -> Result<ProfileList, CommandError> {
    let store = store.inner().clone();
    let list = offload(move || {
        store.delete(&id)?;
        store.list()
    })
    .await;
    tray::refresh(&app);
    list
}

pub(crate) async fn activate_profile(
    app: &AppHandle,
    store: ProfileStore,
    id: String,
) -> Result<Profile, CommandError> {
    let profile = offload(move || store.activate(&id)).await?;
    crate::correction_commands::apply_profile_document(app, &profile)?;
    let _ = app.emit(tray::PROFILE_EVENT, ());
    tray::refresh(app);
    Ok(profile)
}

#[tauri::command]
async fn profile_activate(
    id: String,
    store: State<'_, ProfileStore>,
    app: AppHandle,
) -> Result<Profile, CommandError> {
    activate_profile(&app, store.inner().clone(), id).await
}

/// Write a stored profile to the file the user chose in the Save panel.
#[tauri::command]
async fn profile_export(
    id: String,
    path: String,
    store: State<'_, ProfileStore>,
) -> Result<(), CommandError> {
    let store = store.inner().clone();
    offload(move || store.export(&id, std::path::Path::new(&path))).await
}

/// Read and validate the profile file the user chose. Writes nothing: the UI
/// picks a free id and saves it with `profile_create`.
#[tauri::command]
async fn profile_import(path: String) -> Result<Profile, CommandError> {
    offload(move || profile_store::read_import(std::path::Path::new(&path))).await
}

/// Save a new profile. Never replaces an existing one.
#[tauri::command]
async fn profile_create(
    app: AppHandle,
    profile: Profile,
    store: State<'_, ProfileStore>,
) -> Result<Profile, CommandError> {
    let store = store.inner().clone();
    let created = offload(move || store.create(&profile)).await;
    tray::refresh(&app);
    created
}

/// Sample the authored Preference target through `nf-target`. The UI sends the
/// slider params plus the displayed frequencies; this command owns no target
/// math of its own.
#[tauri::command]
fn target_sample(
    params: TargetParams,
    points: Vec<f64>,
    shape: Option<TargetShape>,
) -> Result<Vec<f64>, CommandError> {
    params
        .validate()
        .map_err(|error| CommandError::new("target.invalid", error.to_string()))?;
    let shape = shape.unwrap_or_default();
    shape
        .validate()
        .map_err(|error| CommandError::new("target.invalid", error.to_string()))?;
    Ok(nf_target::sample_with_shape(&params, &shape, &points))
}

#[tauri::command]
async fn headphone_import(path: String, name: String) -> Result<HeadphoneCorrection, CommandError> {
    offload(move || nf_headphone::import_file(&path, &name)).await
}

/// Import correction text from a browser file picker. The UI falls back to this
/// command because the desktop shell does not bundle the Tauri dialog plugin.
#[tauri::command]
fn headphone_import_text(text: String, name: String) -> Result<HeadphoneCorrection, CommandError> {
    let sha256 = nf_headphone::sha256_hex(text.as_bytes());
    nf_headphone::import_text(&text, &name, "imported file", &sha256).map_err(CommandError::from)
}

#[tauri::command]
fn capture_restore_survey(
    state: State<'_, AppState>,
    survey_id: String,
) -> Result<capture_store::RestoreResult, CommandError> {
    // A draft with a saved phone link also gets the phone's recordings.
    state
        .captures
        .restore_draft(&survey_id)
        .map_err(|e| CommandError::new(e.code(), e.to_string()))
}

#[tauri::command]
fn capture_storage_usage(state: State<'_, AppState>) -> Result<u64, CommandError> {
    state
        .captures
        .storage_usage()
        .map_err(|e| CommandError::new("io", e.to_string()))
}

#[tauri::command]
fn capture_storage_clear(state: State<'_, AppState>) -> Result<(), CommandError> {
    state
        .captures
        .clear_all()
        .map_err(|e| CommandError::new("io", e.to_string()))
}

fn main() {
    let args = cli::filter_platform_args(std::env::args_os().collect());
    if cli::is_gui_invocation(&args) {
        // Only the app writes the log file; CLI commands report to the terminal.
        logging::start();
        run_gui(cli::wants_hidden(&args));
        logging::shutdown();
        return;
    }
    cli::attach_console();
    match cli::try_parse_from(args) {
        Ok(cli) => std::process::exit(cli.run()),
        Err(error) => {
            let code = error.exit_code();
            let _ = error.print();
            std::process::exit(code);
        }
    }
}

fn run_gui(hidden: bool) {
    if hidden {
        if control_ipc::probe_running() {
            return;
        }
    } else if control_ipc::try_show_running() {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--hidden")
                .build(),
        )
        .setup(move |app| {
            let config = config::install(app.handle());
            app.manage(config);
            dropout_counters::start();
            if let Some(main) = app.get_webview_window("main") {
                glass::apply(&main, glass::Glass::Main);
            }
            // Before the hidden window is shown for the first time: the [window]
            // preferences decide decorations on Windows and Linux and the button layout.
            window_chrome::install(app.handle());
            let data_dir = app.path().app_data_dir()?;
            let captures = capture_store::CaptureStore::with_root(&data_dir);
            if let Err(error) = captures.retain_recent(std::time::SystemTime::now()) {
                tracing::warn!("Could not clean up old survey recordings: {error}");
            }
            match captures.import_legacy_phone_irs() {
                Ok(report) => {
                    if !report.imported.is_empty() {
                        tracing::info!(
                            "Imported {} earlier phone recording(s).",
                            report.imported.len()
                        );
                    }
                    for failure in &report.failures {
                        tracing::warn!(
                            "Skipped earlier phone recording {}/{}: {}",
                            failure.survey_id,
                            failure.point_id,
                            failure.reason
                        );
                    }
                }
                Err(error) => tracing::warn!("Could not import earlier phone recordings: {error}"),
            }
            launch_at_login::install(app.handle());
            app.manage(AppState {
                captures: Arc::new(captures),
                ..Default::default()
            });
            device_commands::restore_software_volume(app.handle(), &app.state::<AppState>());
            let root = app.path().app_data_dir()?.join("profiles");
            let store = ProfileStore::new(root);
            store.ensure_seeded()?;
            app.manage(store.clone());
            remote_commands::start_on_launch(app.handle());
            app.manage(wired_tracking::WiredTracking::default());
            app.manage(eq_library_commands::EqLibraryStore::new(
                app.path().app_data_dir()?.join("eq-library"),
            ));

            let control_handler =
                Arc::new(control_actions::DesktopControl::new(app.handle().clone()));
            match control_ipc::ControlIpcServer::start(
                app.path().app_data_dir()?.as_path(),
                control_handler,
            ) {
                Ok(server) => {
                    app.manage(server);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
                    // Another copy claimed the control endpoint in a
                    // simultaneous start. Ask it to show its window (unless
                    // this was a hidden tray start) and leave.
                    let handle = app.handle().clone();
                    std::thread::spawn(move || {
                        if !hidden {
                            let _ =
                                control_ipc::show_running_wait(std::time::Duration::from_secs(10));
                        }
                        handle.exit(0);
                    });
                    return Ok(());
                }
                Err(error) => {
                    tracing::error!("Neutrafi control IPC endpoint is unavailable: {error}");
                }
            }

            // Local-only plugin control endpoint. A failure (for example a
            // platform without a Unix socket) must not stop the audio app; the
            // plugin keeps its instruction-only fallback in that case.
            let correction = {
                let state = app.state::<AppState>();
                Arc::clone(&state.correction)
            };
            let app_handle = app.handle().clone();
            let event_correction = Arc::clone(&correction);
            // Emit the same `CorrectionSnapshot` payload as the UI and phone
            // paths so every `correction://changed` listener sees one shape.
            let core = Arc::new(plugin_ipc::IpcCore::new(correction, store).with_event_sink(
                Arc::new(move |_status| {
                    let snapshot = match event_correction.lock() {
                        Ok(control) => control.snapshot(),
                        Err(poisoned) => poisoned.into_inner().snapshot(),
                    };
                    correction_commands::emit_correction(&app_handle, &snapshot);
                }),
            ));
            match plugin_ipc::PluginIpcServer::start(app.path().app_data_dir()?.as_path(), core) {
                Ok(server) => {
                    app.manage(server);
                }
                Err(error) => {
                    tracing::error!("Neutrafi plugin IPC endpoint is unavailable: {error}");
                }
            }
            // A missing tray (for example Linux without an AppIndicator host)
            // must not stop the app; the main window still works.
            if let Err(error) = tray::install(app) {
                tracing::warn!("Neutrafi tray icon is unavailable: {error}");
            }
            if let Err(error) = osd::install(app) {
                tracing::warn!("Neutrafi volume display is unavailable: {error}");
            }
            media_keys::install(app);
            shortcuts::install(app);
            check_commands::watch_output(app.handle());
            if !hidden {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            tray::on_window_event(window, event);
            check_commands::on_window_event(window, event);
            shortcuts::on_window_event(window, event);
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            window_chrome::window_chrome_state,
            #[cfg(target_os = "windows")]
            snap_picker::snap_picker_set_rect,
            app_icons::app_icon,
            set_settings,
            apply_apo,
            export_apo,
            reset,
            preview_response,
            make_band,
            start_audio,
            stop_audio,
            restart_audio,
            audio_status,
            profile_list,
            profile_get,
            profile_save,
            profile_delete,
            profile_activate,
            profile_export,
            profile_import,
            profile_create,
            target_sample,
            headphone_import,
            headphone_import_text,
            correction_commands::get_correction,
            correction_commands::set_correction,
            correction_commands::correction_set_bypass,
            correction_commands::correction_set_compare_offset,
            correction_commands::correction_compare_offset_db,
            correction_commands::correction_apply_profile,
            check_commands::check_get,
            check_commands::check_set,
            check_commands::check_clear,
            measure_commands::measure_list_inputs,
            measure_commands::measure_permission_status,
            measure_commands::measure_request_permission,
            measure_commands::measure_default_output,
            measure_commands::measure_level_check,
            measure_commands::measure_start,
            measure_commands::measure_cancel,
            room_commands::room_import_ir,
            room_commands::room_simulate,
            room_commands::room_design,
            room_commands::room_save_profile,
            room_commands::room_redesign,
            room_commands::room_apply_target,
            room_commands::room_mic_import,
            room_commands::room_phone_transfer,
            room_commands::room_target_catalog,
            room_commands::room_target_curve,
            room_commands::room_target_parse_curve,
            room_commands::room_target_export_curve,
            room_commands::room_analyze_captures,
            room_commands::room_release_survey,
            room_commands::room_export_camilla,
            room_commands::room_export_wav,
            capture_restore_survey,
            capture_storage_usage,
            capture_storage_clear,
            remote_commands::remote_enable,
            remote_commands::remote_disable,
            remote_commands::remote_status,
            remote_commands::remote_pairing_start,
            remote_commands::remote_survey_start,
            remote_commands::remote_survey_resume,
            remote_commands::remote_survey_stop,
            remote_commands::remote_survey_status,
            remote_commands::remote_survey_capture,
            remote_commands::remote_survey_capture_cancel,
            remote_commands::remote_devices_list,
            remote_commands::remote_devices_revoke,
            remote_commands::room_tracking_start,
            remote_commands::room_tracking_hold,
            remote_commands::room_phone_level_check,
            remote_commands::room_tracking_stop,
            wired_tracking::room_tracking_start_wired,
            remote_commands::remote_view_publish,
            remote_commands::remote_view_clear,
            host_commands::host_app_info,
            host_commands::host_permissions,
            host_commands::host_open_system_settings,
            host_commands::host_open_url,
            host_commands::host_plugin_status,
            diagnostics_commands::diagnostics_devices,
            diagnostics_commands::diagnostics_play_sweep,
            diagnostics_commands::diagnostics_stop_audio,
            diagnostics_commands::diagnostics_loopback,
            diagnostics_commands::diagnostics_correction,
            diagnostics_commands::diagnostics_app_exclusion,
            diagnostics_commands::diagnostics_survey_roundtrip,
            diagnostics_commands::diagnostics_phone_link,
            diagnostics_commands::diagnostics_report_path,
            diagnostics_commands::diagnostics_export_report,
            diagnostics_commands::diagnostics_report_link,
            diagnostics_commands::diagnostics_pending_crash,
            dropout_counters::diagnostics_dropouts,
            device_commands::outputs_state,
            device_commands::outputs_select_device,
            device_commands::outputs_set_default_profile,
            device_commands::outputs_set_follow_system,
            device_commands::outputs_set_fallback,
            device_commands::outputs_set_priority,
            device_commands::outputs_set_return_when_reappears,
            device_commands::outputs_change_sample_rate,
            device_commands::outputs_set_active_route,
            device_commands::outputs_save_route,
            device_commands::outputs_delete_route,
            device_commands::outputs_set_ab_pair,
            device_commands::outputs_switch_ab,
            device_commands::outputs_set_group_destination_muted,
            device_commands::outputs_set_group_destination_trim,
            device_commands::outputs_set_group_playing,
            device_commands::outputs_create_group,
            device_commands::outputs_delete_group,
            device_commands::outputs_set_device_volume,
            device_commands::software_volume_get,
            device_commands::software_volume_set,
            device_commands::outputs_set_device_mute,
            volume_control::volume_get,
            volume_control::volume_step,
            volume_control::volume_toggle_mute,
            media_keys::media_keys_status,
            media_keys::media_keys_set_enabled,
            shortcuts::shortcuts_state,
            shortcuts::shortcuts_pause,
            launch_at_login::launch_at_login_status,
            launch_at_login::launch_at_login_set,
            config::config_get,
            config::config_set_section,
            config::config_open,
            device_commands::devices_watch_start,
            device_commands::apps_state,
            device_commands::apps_set_level,
            device_commands::apps_set_muted,
            device_commands::apps_set_ducking,
            device_commands::apps_set_duck_level,
            device_commands::apps_add,
            device_commands::apps_pin,
            device_commands::apps_unpin,
            device_commands::apps_hide,
            device_commands::apps_unhide,
            device_commands::apps_remove,
            device_commands::apps_add_exclusion,
            device_commands::apps_remove_exclusion,
            device_commands::apps_sync_exclusions,
            device_commands::apps_activity,
            tray::tray_popover_hide,
            tray::tray_open_main,
            tray::tray_apply_profile,
            eq_library_commands::eq_library_list,
            eq_library_commands::eq_library_save,
            eq_library_commands::eq_library_rename,
            eq_library_commands::eq_library_delete,
            eq_library_commands::eq_import_preview,
            eq_library_commands::eq_export,
            eq_library_commands::eq_export_file,
            ui_errors::log_ui_error
        ])
        .build(tauri::generate_context!())
        .expect("error while building Neutrafi")
        .run(|app, event| {
            // `run` exits the process without returning, so flush the log here.
            if matches!(event, tauri::RunEvent::Exit) {
                logging::shutdown();
            }
            tray::on_run_event(app, event);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_errors_serialize_as_code_and_message_only() {
        let error = make_band("nope".to_string(), None, None, None).unwrap_err();
        let value = serde_json::to_value(&error).expect("serialize");
        assert_eq!(
            value,
            serde_json::json!({"code": "eq.band.invalid", "message": "unknown filter type nope"})
        );
    }

    #[test]
    fn default_ui_state_has_flat_response_and_ten_bands() {
        let state = ui_state(GlobalEq::default()).expect("ui state");
        assert_eq!(state.graphic_band_count, 10);
        assert_eq!(state.sample_rate, 48_000);
        assert!(state.response.iter().all(|point| point.db.abs() < 0.001));
    }

    #[test]
    fn make_band_accepts_apo_type_names_and_clamps_nothing_invalid() {
        let band =
            make_band("lowShelf".to_string(), Some(80.0), Some(3.0), Some(0.707)).expect("band");
        assert_eq!(band.kind, nf_eq::FilterKind::LowShelf);
        assert!((band.frequency_hz - 80.0).abs() < 0.01);
        assert!(make_band("nope".to_string(), None, None, None).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn live_processor_applies_gain_in_place() {
        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: nf_eq::FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 6.0,
            q: 1.0,
            channel: nf_eq::Channel::Both,
        });
        let mut control = correction_commands::CorrectionControl::default();
        control.set_tone(eq);
        let headroom_db = control.snapshot().headroom_db;
        let runtime = control.prepare_session(48_000).expect("correction runtime");
        let mut processor = LiveEqProcessor::new(runtime);
        processor.prepare(48_000.0, 8192);
        let frames = 4_800;
        let mut input = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            let value =
                (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / 48_000.0).sin() * 0.1;
            input[frame * 2] = value;
            input[frame * 2 + 1] = value;
        }
        let mut output = vec![0.0_f32; frames * 2];
        processor.process(&input, &mut output, frames);
        let input_peak = input
            .iter()
            .fold(0.0_f32, |peak, value| peak.max(value.abs()));
        let output_peak = output
            .iter()
            .fold(0.0_f32, |peak, value| peak.max(value.abs()));
        // +6 dB peak, less the automatic whole-chain headroom for it.
        let expected = input_peak * 10.0_f32.powf((6.0 + headroom_db) / 20.0);
        assert!(
            (output_peak / expected - 1.0).abs() < 0.1,
            "input {input_peak} output {output_peak} expected {expected}"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn correction_bypass_leaves_the_user_eq_stage_running() {
        // User EQ: -12 dB at 1 kHz. Correction: +6 dB at 1 kHz with automatic
        // -6 dB headroom. Active correction therefore adds exactly 2x relative
        // to bypass, while the user EQ attenuates both paths equally.
        let mut user_eq = GlobalEq::default();
        user_eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: nf_eq::FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: -12.0,
            q: 1.0,
            channel: nf_eq::Channel::Both,
        });

        let mut control = correction_commands::CorrectionControl::default();
        control
            .set_settings(nf_correction::CorrectionSettings {
                enabled: true,
                source: nf_correction::CorrectionSource::Room,
                bands: vec![ParametricBand {
                    enabled: true,
                    kind: nf_eq::FilterKind::Peaking,
                    frequency_hz: 1_000.0,
                    gain_db: 6.0,
                    q: 1.0,
                    channel: nf_eq::Channel::Both,
                }],
                preamp_db: 0.0,
            })
            .expect("correction settings");
        control.set_tone(user_eq);
        let runtime = control.prepare_session(48_000).expect("runtime");
        let bypassed = control.bypassed_flag();
        let mut processor = LiveEqProcessor::new(runtime);
        processor.prepare(48_000.0, 8192);

        let frames = 4_800;
        let mut input = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            let value =
                (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / 48_000.0).sin() * 0.1;
            input[frame * 2] = value;
            input[frame * 2 + 1] = value;
        }
        // First pass settles the filters; the second is measured.
        let mut warmup = vec![0.0_f32; frames * 2];
        processor.process(&input, &mut warmup, frames);
        let mut active = vec![0.0_f32; frames * 2];
        processor.process(&input, &mut active, frames);
        let active_peak = active
            .iter()
            .fold(0.0_f32, |peak, value| peak.max(value.abs()));

        bypassed.store(true, std::sync::atomic::Ordering::Release);
        // Let the 10 ms bypass ramp finish before measuring the dry path.
        processor.process(&input, &mut warmup, frames);
        let mut dry = vec![0.0_f32; frames * 2];
        processor.process(&input, &mut dry, frames);
        let dry_peak = dry
            .iter()
            .fold(0.0_f32, |peak, value| peak.max(value.abs()));

        let ratio = active_peak / dry_peak;
        assert!(
            (ratio - 2.0).abs() < 0.2,
            "active {active_peak}, bypassed {dry_peak}, ratio {ratio}"
        );
    }
}
