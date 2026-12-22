//! Local-only socket transport shared by the plugin and control endpoints.
//!
//! Unix uses a domain socket with a `0600` mode in a `0700` folder and clean-up
//! of stale sockets. Windows uses a local named pipe restricted to the current
//! user SID. A process-lifetime lock file makes the Unix bind race-safe: only
//! one server can own a socket path.

use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[cfg(windows)]
#[path = "../../../crates/nf-plugin/src/ipc_windows.rs"]
// Shared with the plugin, which uses `default_path`; the desktop does not.
#[allow(dead_code)]
mod windows_transport;

/// Largest JSON line either endpoint accepts, including the newline.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024;

/// One accepted local connection. It behaves like a socket on both platforms.
#[cfg(unix)]
pub struct Connection {
    stream: std::os::unix::net::UnixStream,
}

#[cfg(unix)]
impl Connection {
    fn from_stream(stream: std::os::unix::net::UnixStream) -> Self {
        Self { stream }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self::from_stream(self.stream.try_clone()?))
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.stream.set_read_timeout(timeout)
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.stream.set_write_timeout(timeout)
    }
}

#[cfg(unix)]
impl Read for Connection {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.stream.read(output)
    }
}

#[cfg(unix)]
impl Write for Connection {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.stream.write(input)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(windows)]
pub struct Connection {
    stream: windows_transport::PipeStream,
}

#[cfg(windows)]
impl Connection {
    fn from_pipe(stream: windows_transport::PipeStream) -> Self {
        Self { stream }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self::from_pipe(self.stream.try_clone()?))
    }

    pub fn set_read_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }

    pub fn set_write_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(windows)]
impl Read for Connection {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.stream.read(output)
    }
}

#[cfg(windows)]
impl Write for Connection {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.stream.write(input)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// Connect to a local endpoint, without a timeout.
#[cfg(unix)]
pub fn connect(path: &std::path::Path) -> io::Result<Connection> {
    std::os::unix::net::UnixStream::connect(path).map(Connection::from_stream)
}

#[cfg(windows)]
pub fn connect(path: &std::path::Path) -> io::Result<Connection> {
    windows_transport::connect(path).map(Connection::from_pipe)
}

/// Default named-pipe path for a protocol kind on Windows.
#[cfg(windows)]
pub fn windows_default_pipe_path(kind: &str) -> io::Result<PathBuf> {
    windows_transport::default_path_for(kind)
}

/// What one capped line read produced.
pub enum ReadLine {
    Eof,
    Line(String),
    TooLarge(usize),
}

/// Read one newline-terminated line with a hard allocation limit. `partial`
/// keeps the start of a line when the read timeout ends inside it: pass the
/// same buffer to the next call.
pub fn read_message_line(
    reader: &mut impl BufRead,
    partial: &mut Vec<u8>,
    max: usize,
) -> io::Result<ReadLine> {
    let left = (max + 1).saturating_sub(partial.len());
    reader
        .by_ref()
        .take(left as u64)
        .read_until(b'\n', partial)?;
    let line = std::mem::take(partial);
    if line.is_empty() {
        return Ok(ReadLine::Eof);
    }
    if line.len() > max {
        return Ok(ReadLine::TooLarge(line.len()));
    }
    let line = String::from_utf8(line)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(ReadLine::Line(
        line.trim_end_matches(['\r', '\n']).to_string(),
    ))
}

/// Running local endpoint. Dropping it stops the accept loop and removes a
/// Unix socket. The handler runs on its own thread per connection.
pub struct LocalServer {
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(unix)]
    _lock: std::fs::File,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

type Handler = Arc<dyn Fn(Connection, Arc<AtomicBool>) + Send + Sync>;

/// Lock the file beside `path` that ends in `extension`. `AddrInUse` when
/// another process holds it; closing the file, or a crash, frees it.
#[cfg(unix)]
pub(crate) fn lock_beside(path: &std::path::Path, extension: &str) -> io::Result<std::fs::File> {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        // Only the current user may traverse the runtime directory. Never
        // tighten a shared system temp directory when an explicit test
        // endpoint points straight at it.
        if parent != std::env::temp_dir() {
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
        }
    }
    let lock_path = path.with_extension(extension);
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;
    let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("another Neutrafi instance serves `{}`", path.display()),
        )),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Serve a local endpoint at `path`. `thread_prefix` names the server and
/// client threads.
pub fn serve_at(
    path: PathBuf,
    thread_prefix: &'static str,
    handler: Handler,
) -> io::Result<LocalServer> {
    #[cfg(unix)]
    {
        use std::fs;
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        use std::os::unix::net::{UnixListener, UnixStream};

        let lock = lock_beside(&path, "lock")?;
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_socket() => {
                // A running instance still answers: keep its endpoint rather
                // than orphaning it.
                if UnixStream::connect(&path).is_ok() {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("another Neutrafi instance serves `{}`", path.display()),
                    ));
                }
                // A crashed process left the socket behind. Unlink before
                // binding so a crash does not require a manual clean-up.
                fs::remove_file(&path)?;
            }
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("refusing to replace non-socket path `{}`", path.display()),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }

        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_shutdown = Arc::clone(&shutdown);
        let thread_path = path.clone();
        let server_thread_name = format!("{thread_prefix}-server");
        let handle = thread::Builder::new()
            .name(server_thread_name)
            .spawn(move || {
                while !thread_shutdown.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _address)) => {
                            // macOS hands down the listener's non-blocking mode, which
                            // turns the read timeout into a busy loop and cuts long replies.
                            if stream.set_nonblocking(false).is_err() {
                                continue;
                            }
                            let client_handler = Arc::clone(&handler);
                            let client_shutdown = Arc::clone(&thread_shutdown);
                            let client_thread_name = format!("{thread_prefix}-client");
                            let _ =
                                thread::Builder::new()
                                    .name(client_thread_name)
                                    .spawn(move || {
                                        client_handler(
                                            Connection::from_stream(stream),
                                            client_shutdown,
                                        );
                                    });
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(100)),
                    }
                }
                // `Drop` also removes the file; doing it here keeps a test that
                // drops the server while a client thread unwinds deterministic.
                let _ = fs::remove_file(thread_path);
            })?;

        Ok(LocalServer {
            path,
            _lock: lock,
            shutdown,
            handle: Some(handle),
        })
    }
    #[cfg(windows)]
    {
        let first = windows_transport::listen(&path, true).map_err(|error| {
            // ERROR_ACCESS_DENIED / ERROR_PIPE_BUSY / ERROR_FILE_EXISTS mean a
            // first pipe instance already exists for this user.
            if matches!(error.raw_os_error(), Some(5) | Some(80) | Some(231)) {
                io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("another Neutrafi instance serves `{}`", path.display()),
                )
            } else {
                error
            }
        })?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_shutdown = Arc::clone(&shutdown);
        let server_thread_name = format!("{thread_prefix}-server");
        let handle = thread::Builder::new()
            .name(server_thread_name)
            .spawn(move || {
                let mut listener = first;
                while !thread_shutdown.load(Ordering::Acquire) {
                    match windows_transport::accept(&listener) {
                        Ok(true) => {
                            let Ok(next) = windows_transport::listen(&path, false) else {
                                break;
                            };
                            let stream = windows_transport::PipeStream::new(std::mem::replace(
                                &mut listener,
                                next,
                            ));
                            let client_handler = Arc::clone(&handler);
                            let client_shutdown = Arc::clone(&thread_shutdown);
                            let client_thread_name = format!("{thread_prefix}-client");
                            let _ =
                                thread::Builder::new()
                                    .name(client_thread_name)
                                    .spawn(move || {
                                        client_handler(
                                            Connection::from_pipe(stream),
                                            client_shutdown,
                                        );
                                    });
                        }
                        Ok(false) => thread::sleep(Duration::from_millis(25)),
                        Err(_) => match windows_transport::listen(&path, false) {
                            Ok(next) => listener = next,
                            Err(_) => break,
                        },
                    }
                }
            })?;
        Ok(LocalServer {
            shutdown,
            handle: Some(handle),
        })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path, thread_prefix, handler);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local IPC is unavailable",
        ))
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Barrier;

    fn temp_socket(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        // macOS TMPDIR is longer than a Unix socket path may be.
        let base = if cfg!(target_os = "macos") {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        };
        base.join(format!(
            "nf-local-ipc-{}-{unique}-{name}",
            std::process::id()
        ))
        .join("run")
        .join("test.sock")
    }

    fn noop_handler() -> Handler {
        Arc::new(|_stream, _shutdown| {})
    }

    #[test]
    fn socket_is_private_and_stale_sockets_are_replaced() {
        let path = temp_socket("permissions");
        let server = serve_at(path.clone(), "nf-local-test", noop_handler()).expect("server");
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "socket mode {mode:o}");
        let directory_mode = std::fs::metadata(path.parent().expect("parent"))
            .expect("directory metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(directory_mode, 0o700, "directory mode {directory_mode:o}");
        drop(server);

        drop(std::os::unix::net::UnixListener::bind(&path).expect("stale socket"));
        // A program that another test starts holds the lock and the socket until its exec.
        let mut tries = 0;
        let server = loop {
            match serve_at(path.clone(), "nf-local-test", noop_handler()) {
                Err(error) if error.kind() == io::ErrorKind::AddrInUse && tries < 100 => {
                    tries += 1;
                    thread::sleep(Duration::from_millis(10));
                }
                result => break result.expect("replace"),
            }
        };
        drop(server);
        if let Some(root) = path.parent().and_then(|run| run.parent()) {
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn concurrent_starts_have_exactly_one_winner() {
        let path = temp_socket("race");
        let barrier = Arc::new(Barrier::new(2));
        let mut threads = Vec::new();
        for _ in 0..2 {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            threads.push(thread::spawn(move || {
                barrier.wait();
                serve_at(path, "nf-local-test", noop_handler())
            }));
        }
        let results: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().expect("thread"))
            .collect();
        let winners = results.iter().filter(|result| result.is_ok()).count();
        let losers = results.iter().filter(|result| result.is_err()).count();
        assert_eq!(winners, 1, "exactly one server must win");
        assert_eq!(losers, 1, "the other server must refuse");
        let error = results
            .iter()
            .find_map(|result| result.as_ref().err())
            .expect("error");
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
        drop(results);
        if let Some(root) = path.parent().and_then(|run| run.parent()) {
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn capped_line_reader_rejects_oversized_lines() {
        let line = format!("{}\n", "x".repeat(MAX_MESSAGE_BYTES));
        let mut reader = std::io::BufReader::new(line.as_bytes());
        match read_message_line(&mut reader, &mut Vec::new(), MAX_MESSAGE_BYTES).expect("read") {
            ReadLine::TooLarge(read) => assert_eq!(read, MAX_MESSAGE_BYTES + 1),
            _ => panic!("expected too large"),
        }
    }
}
