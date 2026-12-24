//! Background client loop and message I/O.
#![allow(clippy::wildcard_imports)]

use super::*;

#[cfg(unix)]
use std::net::Shutdown;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(unix)]
use std::sync::MutexGuard;

/// Ends the client thread, also while it waits for the desktop to write.
#[derive(Default)]
pub(super) struct StopSignal {
    stopped: AtomicBool,
    /// The open connection. Windows needs none: it polls its pipe every 25 ms.
    #[cfg(unix)]
    connection: Mutex<Option<UnixStream>>,
}

impl StopSignal {
    pub(super) fn is_set(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub(super) fn set(&self) {
        self.stopped.store(true, Ordering::Release);
        #[cfg(unix)]
        if let Some(connection) = &*self.connection() {
            // Only the read side: a write that is under way must not raise
            // SIGPIPE in the host.
            let _ = connection.shutdown(Shutdown::Read);
        }
    }

    #[cfg(unix)]
    fn connection(&self) -> MutexGuard<'_, Option<UnixStream>> {
        self.connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub(super) fn set_snapshot(shared: &Arc<Mutex<IpcSnapshot>>, next: IpcSnapshot) {
    let mut snapshot = match shared.lock() {
        Ok(snapshot) => snapshot,
        Err(poisoned) => poisoned.into_inner(),
    };
    *snapshot = next;
}

pub(super) fn set_connected(shared: &Arc<Mutex<IpcSnapshot>>, status: Option<IpcStatus>) {
    let mut snapshot = match shared.lock() {
        Ok(snapshot) => snapshot,
        Err(poisoned) => poisoned.into_inner(),
    };
    snapshot.connected = true;
    snapshot.last_error = None;
    if status.is_some() {
        snapshot.status = status;
    }
}

pub(super) fn set_disconnected(shared: &Arc<Mutex<IpcSnapshot>>, error: Option<String>) {
    let mut snapshot = match shared.lock() {
        Ok(snapshot) => snapshot,
        Err(poisoned) => poisoned.into_inner(),
    };
    snapshot.connected = false;
    snapshot.status = None;
    snapshot.last_error = error;
    snapshot.disable_error = None;
}

pub(super) fn client_loop(
    path: PathBuf,
    shared: Arc<Mutex<IpcSnapshot>>,
    commands: Receiver<ClientCommand>,
    stop: Arc<StopSignal>,
) {
    let mut backoff = MIN_BACKOFF;
    loop {
        if stop.is_set() {
            break;
        }

        match connect_and_run(&path, &shared, &commands, &stop) {
            Ok(()) => {
                backoff = MIN_BACKOFF;
                // The desktop closed the connection (for example it quit):
                // drop its status now so the editor falls back to the file
                // heuristic instead of trusting it during the reconnect wait.
                set_disconnected(&shared, None);
            }
            Err(error) => {
                set_disconnected(&shared, Some(error.to_string()));
            }
        }

        if stop.is_set() {
            break;
        }

        // Wait before reconnecting, but stay responsive to the stop command
        // and to a Disable click made while reconnecting.
        let deadline = Instant::now() + backoff;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait = remaining.min(Duration::from_millis(100));
            match commands.recv_timeout(wait) {
                Ok(ClientCommand::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(ClientCommand::DisableSystemwide) => {
                    if let Ok(mut snapshot) = shared.lock() {
                        snapshot.last_error =
                            Some("the desktop endpoint is not connected".to_string());
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

#[cfg(unix)]
pub(super) fn connect_and_run(
    path: &PathBuf,
    shared: &Arc<Mutex<IpcSnapshot>>,
    commands: &Receiver<ClientCommand>,
    stop: &StopSignal,
) -> io::Result<()> {
    let stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
    let writer = stream.try_clone()?;
    *stop.connection() = Some(stream.try_clone()?);
    // A stop from before that line found no connection to end.
    let result = if stop.is_set() {
        Ok(())
    } else {
        run_stream(stream, writer, shared, commands, &stop.stopped)
    };
    // The desktop sees the end of the connection only without this copy.
    *stop.connection() = None;
    result
}

#[cfg(windows)]
pub(super) fn connect_and_run(
    path: &std::path::Path,
    shared: &Arc<Mutex<IpcSnapshot>>,
    commands: &Receiver<ClientCommand>,
    stop: &StopSignal,
) -> io::Result<()> {
    let stream = windows_transport::connect(path)?;
    let writer = stream.try_clone()?;
    run_stream(stream, writer, shared, commands, &stop.stopped)
}

#[cfg(any(unix, windows))]
pub(super) fn run_stream(
    stream: impl Read,
    mut writer: impl Write,
    shared: &Arc<Mutex<IpcSnapshot>>,
    commands: &Receiver<ClientCommand>,
    stop: &AtomicBool,
) -> io::Result<()> {
    write_message(
        &mut writer,
        &ClientMessage::Hello {
            version: PROTOCOL_VERSION,
        },
    )?;

    let mut reader = BufReader::new(stream);
    let mut partial = Vec::new();
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let line = loop {
        match read_line(&mut reader, &mut partial, MAX_MESSAGE_BYTES) {
            Ok(Some(line)) => break line,
            Ok(None) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "no hello response",
                ))
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) && Instant::now() < deadline
                    && !stop.load(Ordering::Acquire) =>
            {
                continue
            }
            Err(error) => return Err(error),
        }
    };
    let message: ServerMessage = serde_json::from_str(&line)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    match message {
        ServerMessage::Hello { version, protocol } => {
            if version != PROTOCOL_VERSION {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "desktop speaks plugin IPC v{version}, this plugin speaks v{PROTOCOL_VERSION}"
                    ),
                ));
            }
            if protocol != "neutrafi.plugin-ipc" {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unexpected desktop protocol `{protocol}`"),
                ));
            }
        }
        ServerMessage::Error { code, message } => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("desktop rejected hello ({code}): {message}"),
            ));
        }
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unexpected hello response: {other:?}"),
            ));
        }
    }

    set_connected(shared, None);
    write_message(&mut writer, &ClientMessage::Status)?;
    write_message(&mut writer, &ClientMessage::Subscribe)?;
    writer.flush()?;

    let mut last_keepalive = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        while let Ok(command) = commands.try_recv() {
            match command {
                ClientCommand::Stop => return Ok(()),
                ClientCommand::DisableSystemwide => {
                    shared
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .disable_error = None;
                    write_message(&mut writer, &ClientMessage::DisableSystemwideCorrection)?;
                    writer.flush()?;
                }
            }
        }

        match read_line(&mut reader, &mut partial, MAX_MESSAGE_BYTES) {
            Ok(Some(line)) => {
                if let Ok(message) = serde_json::from_str::<ServerMessage>(&line) {
                    match message {
                        ServerMessage::Status { status } => {
                            let disable_error = shared
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .disable_error
                                .take()
                                .filter(|_| status.systemwide_correction_active);
                            set_snapshot(
                                shared,
                                IpcSnapshot {
                                    connected: true,
                                    status: Some(status),
                                    last_error: None,
                                    disable_error,
                                },
                            );
                        }
                        ServerMessage::DisableSystemwideCorrection { ok, status } => {
                            let refused = (!ok).then(|| {
                                "Neutrafi could not disable systemwide correction".to_string()
                            });
                            set_snapshot(
                                shared,
                                IpcSnapshot {
                                    connected: true,
                                    status: Some(status),
                                    last_error: refused.clone(),
                                    disable_error: refused,
                                },
                            );
                        }
                        ServerMessage::Error { code, message } => {
                            let mut snapshot = match shared.lock() {
                                Ok(snapshot) => snapshot,
                                Err(poisoned) => poisoned.into_inner(),
                            };
                            snapshot.last_error = Some(format!("{code}: {message}"));
                            if code == "disable_failed" {
                                snapshot.disable_error = Some(message);
                            }
                        }
                        ServerMessage::Hello { .. } => {}
                    }
                }
            }
            Ok(None) => return Ok(()),
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut =>
            {
                if last_keepalive.elapsed() >= KEEPALIVE {
                    write_message(&mut writer, &ClientMessage::Status)?;
                    writer.flush()?;
                    last_keepalive = Instant::now();
                }
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(not(any(unix, windows)))]
pub(super) fn connect_and_run(
    _path: &PathBuf,
    _shared: &Arc<Mutex<IpcSnapshot>>,
    _commands: &Receiver<ClientCommand>,
    _stop: &StopSignal,
) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the plugin IPC endpoint is not implemented on this platform",
    ))
}

pub(super) fn write_message(writer: &mut impl Write, message: &ClientMessage) -> io::Result<()> {
    let text = serde_json::to_string(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    writer.write_all(text.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Read one newline-terminated JSON line. Returns `Ok(None)` on EOF and lets
/// timeout errors surface so the caller can run its command loop. A timeout can
/// fall inside a line: `partial` keeps the bytes read so far for the next call.
pub(super) fn read_line(
    reader: &mut impl BufRead,
    partial: &mut Vec<u8>,
    max: usize,
) -> io::Result<Option<String>> {
    // Cap the allocation before reading: a local peer must not be able to make
    // the plugin allocate an unbounded line.
    let room = (max + 1).saturating_sub(partial.len());
    reader
        .by_ref()
        .take(room as u64)
        .read_until(b'\n', partial)?;
    let read = partial.len();
    if read == 0 {
        return Ok(None);
    }
    if read > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("plugin IPC message is {read} bytes, above the {max}-byte limit"),
        ));
    }
    let line = String::from_utf8(std::mem::take(partial))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Some(line.trim_end_matches(['\r', '\n']).to_string()))
}
