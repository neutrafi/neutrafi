//! The IPC client handle.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Background client for the desktop endpoint.
///
/// Dropping the client stops the thread. Prefer [`IpcClient::snapshot`] over
/// blocking calls on the GUI thread.
pub struct IpcClient {
    pub(super) shared: Arc<Mutex<IpcSnapshot>>,
    pub(super) commands: Option<Sender<ClientCommand>>,
    pub(super) stop: Arc<StopSignal>,
    pub(super) handle: Option<JoinHandle<()>>,
}

impl IpcClient {
    /// Spawn a client pointed at the default desktop socket path (or the
    /// `NEUTRAFI_PLUGIN_IPC` override). Returns a disabled client on
    /// platforms without a local endpoint and when no path can be resolved.
    pub fn spawn() -> Self {
        Self::spawn_at(default_socket_path())
    }

    /// Connect to the desktop, unless this client does so already.
    pub fn start(&mut self) {
        if self.handle.is_none() {
            *self = Self::spawn();
        }
    }

    /// Spawn a client for an explicit socket path. `None` disables IPC, which
    /// keeps tests and unsupported platforms offline without retry threads.
    pub fn spawn_at(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            return Self::disabled();
        };
        let shared = Arc::new(Mutex::new(IpcSnapshot {
            connected: false,
            status: None,
            last_error: None,
            disable_error: None,
        }));
        let stop = Arc::new(StopSignal::default());
        let (commands, receiver) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        let thread_stop = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("nf-plugin-ipc".to_string())
            .spawn(move || client_loop(path, thread_shared, receiver, thread_stop))
            .ok();
        if handle.is_none() {
            if let Ok(mut snapshot) = shared.lock() {
                snapshot.last_error = Some("could not start the IPC thread".to_string());
            }
        }
        Self {
            shared,
            commands: Some(commands),
            stop,
            handle,
        }
    }

    /// A static connected client with a pre-seeded snapshot, for editor tests
    /// that need to exercise the IPC-preferred status without a socket.
    #[cfg(test)]
    pub(crate) fn for_test(snapshot: IpcSnapshot) -> Self {
        Self {
            shared: Arc::new(Mutex::new(snapshot)),
            commands: None,
            stop: Arc::default(),
            handle: None,
        }
    }

    /// A client that never connects and spawns no thread. Used when the
    /// platform has no endpoint and by editor unit tests.
    pub fn disabled() -> Self {
        Self {
            shared: Arc::new(Mutex::new(IpcSnapshot::default())),
            commands: None,
            stop: Arc::default(),
            handle: None,
        }
    }

    /// Latest connection and desktop status. Cheap: one short mutex lock.
    pub fn snapshot(&self) -> IpcSnapshot {
        match self.shared.lock() {
            Ok(snapshot) => snapshot.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// Whether the handshake completed and the socket is still open.
    pub fn is_connected(&self) -> bool {
        self.snapshot().connected
    }

    /// Ask the desktop to turn its main switch off. Returns
    /// `false` when the endpoint is not connected or the worker thread has
    /// stopped, so the editor can keep the instruction-only fallback.
    pub fn request_disable_systemwide(&self) -> bool {
        if !self.is_connected() {
            return false;
        }
        self.commands
            .as_ref()
            .is_some_and(|commands| commands.send(ClientCommand::DisableSystemwide).is_ok())
    }
}

impl Drop for IpcClient {
    fn drop(&mut self) {
        self.stop.set();
        if let Some(commands) = &self.commands {
            let _ = commands.send(ClientCommand::Stop);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
