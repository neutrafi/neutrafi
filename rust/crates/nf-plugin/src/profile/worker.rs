//! Background profile worker and its command channel.
#![allow(clippy::wildcard_imports)]

use super::*;

pub(super) enum WorkerCommand {
    Load(WorkerRequest),
    /// Read and validate one correction file on the worker thread.
    LoadFile(PathBuf),
    /// Rebuild from `PluginParams` on the worker thread.
    Reload,
    Shutdown,
}

/// Cloneable control handle the editor uses to ask the profile worker for an
/// immediate reload.
///
/// The handle is created with the plugin instance, before the worker starts,
/// so an editor opened by the host can queue the first refresh even if the host
/// queries the editor before `initialize()`.
#[derive(Clone)]
pub struct ProfileUpdateHandle {
    pub(super) command_tx: Sender<WorkerCommand>,
}

impl ProfileUpdateHandle {
    /// Send a complete load request. Returns `false` when the worker has
    /// stopped (for example during plugin teardown).
    pub fn update(&self, request: WorkerRequest) -> bool {
        self.command_tx.send(WorkerCommand::Load(request)).is_ok()
    }

    /// Ask the worker to rebuild its request from the current plugin
    /// parameters on its own thread. This is the editor's path for profile and
    /// target changes; no request JSON is built on the GUI thread.
    pub fn reload(&self) -> bool {
        self.command_tx.send(WorkerCommand::Reload).is_ok()
    }

    /// Ask the worker to read and validate a correction file picked in the
    /// editor. File I/O and parsing stay off the GUI and audio threads.
    pub fn load_file(&self, path: PathBuf) -> bool {
        self.command_tx.send(WorkerCommand::LoadFile(path)).is_ok()
    }
}

/// Receiver half of the profile-worker command channel.
pub struct ProfileCommandReceiver {
    pub(super) command_rx: Receiver<WorkerCommand>,
}

/// Create the command channel shared by the plugin, editor and worker.
pub fn profile_worker_channel() -> (ProfileUpdateHandle, ProfileCommandReceiver) {
    let (command_tx, command_rx) = mpsc::channel();
    (
        ProfileUpdateHandle { command_tx },
        ProfileCommandReceiver { command_rx },
    )
}

/// Background thread that loads profiles and publishes compiled banks.
///
/// The thread owns the triple buffer's producer. The plugin's control thread
/// only sends requests and reads [`ProfileStatus`]; the audio thread only reads
/// the consumer side. The editor receives a snapshot built by this thread, so
/// it never compiles filters or reads profile files itself.
pub struct ProfileWorker {
    pub(super) control: ProfileUpdateHandle,
    pub(super) status: Arc<Mutex<ProfileStatus>>,
    pub(super) handle: Option<JoinHandle<()>>,
}

impl ProfileWorker {
    /// Start the worker and immediately load the initial request.
    pub fn start(
        request: WorkerRequest,
        producer: Producer<BankSet>,
        control: ProfileUpdateHandle,
        commands: ProfileCommandReceiver,
        snapshot: Arc<Mutex<EditorSnapshot>>,
        params: Arc<PluginParams>,
        reload: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let status = Arc::new(Mutex::new(ProfileStatus::initial(
            request.selection.clone(),
        )));
        let thread_status = Arc::clone(&status);
        let command_rx = commands.command_rx;

        let handle = thread::Builder::new()
            .name("nf-plugin-profile".to_string())
            .spawn(move || {
                worker_loop(
                    request,
                    producer,
                    &command_rx,
                    &thread_status,
                    &snapshot,
                    &params,
                    &reload,
                )
            })
            .ok();

        if handle.is_none() {
            // Spawning can only fail under severe resource exhaustion. Leave
            // the flat bank in place and report the failure through status.
            if let Ok(mut status) = status.lock() {
                status.state = ProfileRuntimeState::Error;
                status.detail =
                    "Could not start the profile loader thread; staying flat".to_string();
            }
        }

        Self {
            control,
            status,
            handle,
        }
    }

    /// Update the worker with a new selection or sample rate.
    ///
    /// Returns `false` when the worker thread is no longer running.
    pub fn update(&self, request: WorkerRequest) -> bool {
        self.control.update(request)
    }

    /// Shared status handle for the plugin.
    pub fn status(&self) -> Arc<Mutex<ProfileStatus>> {
        Arc::clone(&self.status)
    }

    /// Stop the worker and wait for the background thread. Control thread only.
    pub fn stop(&mut self) {
        let _ = self.control.command_tx.send(WorkerCommand::Shutdown);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ProfileWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(super) fn worker_loop(
    initial: WorkerRequest,
    mut producer: Producer<BankSet>,
    command_rx: &Receiver<WorkerCommand>,
    status: &Arc<Mutex<ProfileStatus>>,
    snapshot: &Arc<Mutex<EditorSnapshot>>,
    params: &Arc<PluginParams>,
    reload: &Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::atomic::Ordering;

    let mut runtime = ProfileRuntime::new(initial.selection.clone());
    let initial_sample_rate = initial.sample_rate;
    process_request(
        &mut runtime,
        initial.clone(),
        &mut producer,
        status,
        snapshot,
    );
    let mut current_request = Some(initial);

    let rebuild = |runtime: &mut ProfileRuntime,
                   current_request: &mut Option<WorkerRequest>,
                   producer: &mut Producer<BankSet>| {
        let Some(current) = current_request.as_ref() else {
            return;
        };
        let request = WorkerRequest {
            sample_rate: current.sample_rate,
            selection: params.profile_selection(),
            fallback_correction_json: params.correction_json_string(),
            profiles_dir: current.profiles_dir.clone(),
            target: params.target_settings(),
        };
        runtime.set_selection(request.selection.clone());
        process_request(runtime, request.clone(), producer, status, snapshot);
        *current_request = Some(request);
    };

    loop {
        match command_rx.recv_timeout(PROFILE_POLL_INTERVAL) {
            Ok(WorkerCommand::Load(request)) => {
                runtime.clear_file_error();
                runtime.set_selection(request.selection.clone());
                process_request(
                    &mut runtime,
                    request.clone(),
                    &mut producer,
                    status,
                    snapshot,
                );
                current_request = Some(request);
                reload.store(false, Ordering::Release);
            }
            Ok(WorkerCommand::LoadFile(path)) => {
                let sample_rate = current_request
                    .as_ref()
                    .map(|request| request.sample_rate)
                    .unwrap_or(initial_sample_rate);
                match read_correction_file(&path, sample_rate) {
                    Ok(json) => {
                        let file_name = path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string());
                        params.set_loaded_correction(&json, &file_name);
                        runtime.clear_file_error();
                        rebuild(&mut runtime, &mut current_request, &mut producer);
                        reload.store(false, Ordering::Release);
                    }
                    Err(error) => {
                        let file_name = path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string());
                        runtime.report_file_error(format!(
                            "Could not load correction file \"{file_name}\": {error}; keeping the last good correction"
                        ));
                        let current_status = runtime.status();
                        if let Ok(mut slot) = status.lock() {
                            *slot = current_status.clone();
                        }
                        if let Ok(mut slot) = snapshot.lock() {
                            slot.revision = current_status.revision;
                            slot.status = current_status;
                        }
                    }
                }
            }
            Ok(WorkerCommand::Reload) => {
                runtime.clear_file_error();
                rebuild(&mut runtime, &mut current_request, &mut producer);
                reload.store(false, Ordering::Release);
            }
            Ok(WorkerCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if reload.swap(false, Ordering::AcqRel) {
                    rebuild(&mut runtime, &mut current_request, &mut producer);
                    continue;
                }
                // Only the desktop-backed modes need polling. Stored-correction
                // mode is driven exclusively by state loads and never polls, so
                // it cannot reset filter state while idle.
                if let Some(request) = &current_request {
                    if request.selection.mode != ProfileMode::StoredCorrection {
                        process_request(
                            &mut runtime,
                            request.clone(),
                            &mut producer,
                            status,
                            snapshot,
                        );
                    }
                }
            }
        }
    }
}

pub(super) fn process_request(
    runtime: &mut ProfileRuntime,
    request: WorkerRequest,
    producer: &mut Producer<BankSet>,
    status: &Arc<Mutex<ProfileStatus>>,
    snapshot: &Arc<Mutex<EditorSnapshot>>,
) {
    let profiles_dir = request.profiles_dir.clone().or_else(desktop_profiles_dir);
    let profiles = profiles_dir
        .as_deref()
        .map(list_profiles)
        .unwrap_or_default();
    let load_dir = match request.selection.mode {
        ProfileMode::StoredCorrection => None,
        ProfileMode::FollowActiveDesktop | ProfileMode::Fixed => profiles_dir.as_deref(),
    };

    if let Some(banks) = runtime.refresh_with_target(
        request.sample_rate,
        &request.fallback_correction_json,
        load_dir,
        request.target,
    ) {
        let _recycled = producer.write(banks);
    }

    if let Ok(mut slot) = status.lock() {
        *slot = runtime.status();
    }
    if let Ok(mut slot) = snapshot.lock() {
        *slot = runtime.editor_snapshot(request.sample_rate, profiles, request.target);
    }
}
