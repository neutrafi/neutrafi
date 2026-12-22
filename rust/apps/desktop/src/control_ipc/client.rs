use super::{
    default_socket_path, io, local_ipc, Action, BufReader, ClientMessage, Duration, Instant, Path,
    Query, ReadLine, ServerMessage, Value, Write, CLIENT_TIMEOUT, MAX_REPLY_BYTES, PROTOCOL_NAME,
    PROTOCOL_VERSION,
};

#[derive(Debug)]
pub enum ClientError {
    Unavailable(io::Error),
    Io(io::Error),
    Protocol(String),
    Remote { code: String, message: String },
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Protocol(message) => write!(formatter, "{message}"),
            Self::Remote { code, message } => write!(formatter, "{message} ({code})"),
        }
    }
}

impl std::error::Error for ClientError {}

/// Query the desktop at an explicit endpoint.
pub fn query_at(path: &Path, query: Query) -> Result<Value, ClientError> {
    exchange_at(
        path,
        ClientMessage::Query {
            id: "1".to_string(),
            query,
        },
    )
}

/// Run an action at an explicit endpoint.
pub fn action_at(path: &Path, action: Action) -> Result<Value, ClientError> {
    exchange_at(
        path,
        ClientMessage::Action {
            id: "1".to_string(),
            action,
        },
    )
}

pub(super) fn exchange_at(path: &Path, message: ClientMessage) -> Result<Value, ClientError> {
    let expected_id = match &message {
        ClientMessage::Query { id, .. } | ClientMessage::Action { id, .. } => id.clone(),
        ClientMessage::Hello { .. } => String::new(),
    };
    let stream = local_ipc::connect(path).map_err(ClientError::Unavailable)?;
    stream
        .set_read_timeout(Some(CLIENT_TIMEOUT))
        .map_err(ClientError::Io)?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(ClientError::Io)?;
    let mut writer = stream.try_clone().map_err(ClientError::Io)?;
    let mut reader = BufReader::new(stream);

    write_message(
        &mut writer,
        &ClientMessage::Hello {
            version: PROTOCOL_VERSION,
        },
    )?;
    let hello_deadline = Instant::now() + CLIENT_TIMEOUT;
    match read_reply(&mut reader, hello_deadline)? {
        ServerMessage::Hello { version, protocol } => {
            if version != PROTOCOL_VERSION {
                return Err(ClientError::Protocol(format!(
                    "desktop speaks control IPC v{version}; this client speaks v{PROTOCOL_VERSION}"
                )));
            }
            if protocol != PROTOCOL_NAME {
                return Err(ClientError::Protocol(format!(
                    "unexpected control protocol `{protocol}`"
                )));
            }
        }
        ServerMessage::Error { code, message, .. } => {
            return Err(ClientError::Remote { code, message });
        }
        other => {
            return Err(ClientError::Protocol(format!(
                "unexpected hello response: {other:?}"
            )));
        }
    }

    write_message(&mut writer, &message)?;
    let reply_deadline = Instant::now() + CLIENT_TIMEOUT;
    match read_reply(&mut reader, reply_deadline)? {
        ServerMessage::Result { id, ok, data } => {
            if id != expected_id {
                return Err(ClientError::Protocol(format!(
                    "reply id `{id}` does not match request id `{expected_id}`"
                )));
            }
            if !ok {
                return Err(ClientError::Protocol(
                    "desktop returned an unsuccessful result".to_string(),
                ));
            }
            Ok(data)
        }
        ServerMessage::Error { id, code, message } => {
            if let Some(id) = id {
                if id != expected_id {
                    return Err(ClientError::Protocol(format!(
                        "error id `{id}` does not match request id `{expected_id}`"
                    )));
                }
            }
            Err(ClientError::Remote { code, message })
        }
        other => Err(ClientError::Protocol(format!(
            "unexpected reply: {other:?}"
        ))),
    }
}

pub(super) fn write_message(
    writer: &mut impl Write,
    message: &ClientMessage,
) -> Result<(), ClientError> {
    let text =
        serde_json::to_string(message).map_err(|error| ClientError::Protocol(error.to_string()))?;
    writer
        .write_all(text.as_bytes())
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush())
        .map_err(ClientError::Io)
}

pub(super) fn read_reply(
    reader: &mut BufReader<local_ipc::Connection>,
    deadline: Instant,
) -> Result<ServerMessage, ClientError> {
    let mut partial = Vec::new();
    loop {
        match local_ipc::read_message_line(reader, &mut partial, MAX_REPLY_BYTES) {
            Ok(ReadLine::Line(line)) => {
                return serde_json::from_str(&line)
                    .map_err(|error| ClientError::Protocol(error.to_string()));
            }
            Ok(ReadLine::Eof) => {
                return Err(ClientError::Protocol(
                    "desktop closed the control endpoint before replying".to_string(),
                ));
            }
            Ok(ReadLine::TooLarge(read)) => {
                return Err(ClientError::Protocol(format!(
                    "desktop reply is {read} bytes, above {MAX_REPLY_BYTES}"
                )));
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if Instant::now() >= deadline {
                    return Err(ClientError::Io(error));
                }
            }
            Err(error) => return Err(ClientError::Io(error)),
        }
    }
}

/// Ask a running copy to show its window now. Returns `false` when nothing is
/// listening; any live endpoint counts as already running.
pub fn try_show_running() -> bool {
    let Some(path) = default_socket_path() else {
        return false;
    };
    match action_at(&path, Action::WindowShow) {
        Ok(_) => true,
        Err(ClientError::Unavailable(_)) => false,
        Err(_) => true,
    }
}

/// Wait for a running copy to answer and ask it to show its window. Used by
/// the startup race loser after another copy claimed the endpoint.
pub fn show_running_wait(timeout: Duration) -> bool {
    let Some(path) = default_socket_path() else {
        return false;
    };
    let deadline = Instant::now() + timeout;
    loop {
        match action_at(&path, Action::WindowShow) {
            Ok(_) => return true,
            Err(ClientError::Unavailable(_)) => {
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return true,
        }
    }
}

/// Claim the start of the app for this copy, for as long as the result lives.
/// `None` when another copy came first: `running` found it, or it still starts
/// after ten seconds.
///
/// The control endpoint opens late in the start. A second copy that finds it
/// closed would take the first one's hold on the sound for one a crash left
/// behind, and undo it.
#[cfg(target_os = "linux")]
pub fn claim_start(running: impl Fn() -> bool) -> io::Result<Option<std::fs::File>> {
    let path = default_socket_path().ok_or(io::ErrorKind::NotFound)?;
    claim_start_at(&path, running, Duration::from_secs(10))
}

#[cfg(any(target_os = "linux", all(test, unix)))]
pub(super) fn claim_start_at(
    path: &Path,
    running: impl Fn() -> bool,
    wait: Duration,
) -> io::Result<Option<std::fs::File>> {
    let deadline = Instant::now() + wait;
    loop {
        match local_ipc::lock_beside(path, "start") {
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {}
            claim => return claim.map(Some),
        }
        if running() || Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether another copy answers the control endpoint.
pub fn probe_running() -> bool {
    let Some(path) = default_socket_path() else {
        return false;
    };
    local_ipc::connect(&path).is_ok()
}
