//! Windows transport shared by the plugin and desktop IPC implementations.
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    LocalFree, ERROR_BROKEN_PIPE, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, GENERIC_READ,
    GENERIC_WRITE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES,
    TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, READ_CONTROL,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PeekNamedPipe, SetNamedPipeHandleState, PIPE_NOWAIT,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    if !path.to_string_lossy().starts_with(r"\\.\pipe\") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "named pipe must be local",
        ));
    }
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pipe name contains NUL",
        ));
    }
    wide.push(0);
    Ok(wide)
}

pub fn default_path() -> io::Result<PathBuf> {
    default_path_for("plugin-ipc")
}

pub fn default_path_for(kind: &str) -> io::Result<PathBuf> {
    let mut username = [0u16; 257];
    let mut len = username.len() as u32;
    // SAFETY: `username` is 257 UTF-16 units and `len` is set to that size, which GetUserNameW
    // requires as lpnSize. On success `len` counts the NUL, so `username[..len - 1]` is in bounds.
    if unsafe { GetUserNameW(username.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut hash = 0xcbf29ce484222325u64;
    for unit in &username[..len.saturating_sub(1) as usize] {
        for byte in unit.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    Ok(PathBuf::from(format!(
        r"\\.\pipe\neutrafi-{kind}-{hash:016x}"
    )))
}

struct SecurityDescriptor(*mut core::ffi::c_void);
impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: `self.0` is the LocalAlloc'd descriptor returned by
        // ConvertStringSecurityDescriptorToSecurityDescriptorW. It is freed exactly once, here, and
        // the struct is never used afterwards.
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn token_user(process: windows_sys::Win32::Foundation::HANDLE) -> io::Result<Vec<usize>> {
    // SAFETY: `process` is a process handle the caller provides, valid for the call.
    // OpenProcessToken writes a token handle that is wrapped in OwnedHandle only on success.
    // GetTokenInformation's size query takes a null buffer, as documented. `storage` is
    // usize-aligned and sized from that query, so the second call's TOKEN_USER and SID data fit.
    // The Vec owns that memory.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut bytes = 0;
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut bytes);
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0usize; (bytes as usize).div_ceil(std::mem::size_of::<usize>())];
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            storage.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(storage)
    }
}

fn user_security() -> io::Result<SecurityDescriptor> {
    // SAFETY: GetCurrentProcess is a pseudo-handle. `storage` (from token_user) starts with a
    // TOKEN_USER, which is usize-aligned, and owns the SID that `user.User.Sid` points to, so both
    // stay valid for the function. The SID string is LocalAlloc'd and NUL-terminated; it is read up
    // to that NUL, copied into a String, and freed with LocalFree once. The SDDL buffer is
    // NUL-terminated and alive for the call.
    unsafe {
        let storage = token_user(GetCurrentProcess())?;
        let user = &*(storage.as_ptr().cast::<TOKEN_USER>());
        let mut sid = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0;
        while *sid.add(len) != 0 {
            len += 1;
        }
        let sid_string = String::from_utf16_lossy(std::slice::from_raw_parts(sid, len));
        LocalFree(sid.cast());
        // Name the user as owner, so the pipe's owner is the user SID even when this process
        // runs elevated and its default owner is the Administrators group. connect() checks it.
        let sddl: Vec<u16> = format!("O:{sid_string}D:P(A;;GA;;;{sid_string})")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut descriptor = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(SecurityDescriptor(descriptor))
    }
}

pub fn listen(path: &Path, first: bool) -> io::Result<File> {
    let name = wide(path)?;
    let descriptor = user_security()?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    // SAFETY: `name` is a NUL-terminated pipe name checked by `wide`, and `attributes` points to a
    // SECURITY_ATTRIBUTES whose descriptor is alive (`descriptor` lives until this function
    // returns). CreateNamedPipeW copies the descriptor during the call. Handle checks follow below.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX
                | if first {
                    FILE_FLAG_FIRST_PIPE_INSTANCE
                } else {
                    0
                },
            PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            65536,
            65536,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `handle` is not INVALID_HANDLE_VALUE (checked above), so it is a valid handle that
    // nothing else owns. File takes ownership and closes it once.
    Ok(unsafe { File::from_raw_handle(handle) })
}

pub fn accept(file: &File) -> io::Result<bool> {
    // SAFETY: `file.as_raw_handle()` is a live pipe handle, and the file outlives the call. The
    // pipe is in PIPE_NOWAIT mode, so ConnectNamedPipe returns at once; a null OVERLAPPED is valid
    // for a non-overlapped handle.
    if unsafe { ConnectNamedPipe(file.as_raw_handle(), null_mut()) } != 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error().map(|v| v as u32) {
        Some(ERROR_PIPE_CONNECTED) => Ok(true),
        Some(ERROR_PIPE_LISTENING) => Ok(false),
        _ => Err(error),
    }
}

pub fn connect(path: &Path) -> io::Result<PipeStream> {
    let name = wide(path)?;
    // SAFETY: `name` is a NUL-terminated pipe name that lives for the call. The null security
    // attributes and null template handle are documented as allowed for OPEN_EXISTING. The result
    // is checked against INVALID_HANDLE_VALUE below.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE | READ_CONTROL,
            0,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was checked against INVALID_HANDLE_VALUE above, so it is valid and owned
    // only here. File closes it once.
    let file = unsafe { File::from_raw_handle(handle) };
    // A different local user could pre-create the pipe before the desktop starts. Check the pipe
    // object's owner rather than the server's pid: a pid can be reused after the server exits, so
    // it cannot name the server.
    if !pipe_owned_by_current_user(file.as_raw_handle())? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "pipe belongs to another user",
        ));
    }
    let mode = PIPE_NOWAIT;
    // SAFETY: `file` is a live pipe handle. `mode` is a u32 that lives for the call. The null
    // collection-count and timeout pointers are documented as optional. The mode sets only
    // PIPE_NOWAIT, so the read mode stays byte.
    if unsafe { SetNamedPipeHandleState(file.as_raw_handle(), &mode, null(), null()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(PipeStream::new(file))
}

/// Whether the pipe object's owner is this user. listen() names the user SID as owner. Another
/// account cannot name this user as owner without the restore privilege, so its pipe is refused.
fn pipe_owned_by_current_user(pipe: windows_sys::Win32::Foundation::HANDLE) -> io::Result<bool> {
    // SAFETY: `pipe` is a live handle from the caller and has READ_CONTROL, which GetSecurityInfo
    // needs. It writes an owner SID pointer into `owner`, which points into the descriptor it
    // allocates, and the descriptor into `descriptor`. `descriptor` is wrapped in
    // SecurityDescriptor before the status is checked, so it is freed exactly once on every path.
    // The token buffer lives until the end of the block, so the SID EqualSid compares stays valid.
    unsafe {
        let mut owner = null_mut();
        let mut descriptor = null_mut();
        let status = GetSecurityInfo(
            pipe,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        let _descriptor = SecurityDescriptor(descriptor);
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let user = token_user(GetCurrentProcess())?;
        let user = &*(user.as_ptr().cast::<TOKEN_USER>());
        Ok(EqualSid(owner, user.User.Sid) != 0)
    }
}

/// A nonblocking reader that retains partial lines across polls.
pub struct PipeStream {
    file: File,
    pending: Vec<u8>,
    ready: usize,
}
impl PipeStream {
    pub fn new(file: File) -> Self {
        Self {
            file,
            pending: Vec::new(),
            ready: 0,
        }
    }
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self::new(self.file.try_clone()?))
    }
}
impl Read for PipeStream {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        if self.ready == 0 {
            self.ready = self
                .pending
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(0, |i| i + 1);
        }
        if self.ready == 0 {
            let mut available = 0;
            // SAFETY: `self.file` is live. PeekNamedPipe with a null buffer and size 0 only reports
            // the available byte count, as documented. `available` is a live out-parameter.
            // ERROR_BROKEN_PIPE means the peer closed, and it is reported as EOF.
            if unsafe {
                PeekNamedPipe(
                    self.file.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                )
            } == 0
            {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                    return Ok(0);
                }
                return Err(error);
            }
            if available > 0 {
                let count = (available as usize).min(8193 - self.pending.len());
                let old = self.pending.len();
                self.pending.resize(old + count, 0);
                let read = self.file.read(&mut self.pending[old..])?;
                self.pending.truncate(old + read);
            }
            self.ready = self
                .pending
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(0, |i| i + 1);
            if self.ready == 0 && self.pending.len() == 8193 {
                self.ready = 8193;
            }
            if self.ready == 0 {
                std::thread::sleep(Duration::from_millis(25));
                return Err(io::Error::from(io::ErrorKind::WouldBlock));
            }
        }
        let count = output.len().min(self.ready);
        output[..count].copy_from_slice(&self.pending[..count]);
        self.pending.drain(..count);
        self.ready -= count;
        Ok(count)
    }
}
impl Write for PipeStream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.file.write(data)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;

    static NEXT_PIPE: AtomicUsize = AtomicUsize::new(0);

    fn unique_pipe(tag: &str) -> PathBuf {
        PathBuf::from(format!(
            r"\\.\pipe\neutrafi-plugin-{tag}-{}-{}",
            std::process::id(),
            NEXT_PIPE.fetch_add(1, Ordering::Relaxed)
        ))
    }

    /// The pipe is nonblocking on both ends, so poll until a full line arrives.
    /// The same `line` buffer is reused so partial bytes survive `WouldBlock`.
    fn read_line_polled(reader: &mut impl BufRead) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut line = String::new();
        loop {
            match reader.read_line(&mut line) {
                Ok(read) => {
                    assert!(read > 0, "pipe closed before a line arrived");
                    return line;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "timed out waiting for a line");
                }
                Err(error) => panic!("unexpected pipe error: {error}"),
            }
        }
    }

    #[test]
    fn server_and_client_round_trip_over_the_pipe() {
        let path = unique_pipe("roundtrip");
        let listener = listen(&path, true).expect("listen");
        let mut client = connect(&path).expect("connect");
        assert!(accept(&listener).expect("accept"));
        let mut server = BufReader::new(PipeStream::new(listener));

        client
            .write_all(b"{\"type\":\"hello\",\"version\":1}\n")
            .expect("client request");
        assert_eq!(
            read_line_polled(&mut server),
            "{\"type\":\"hello\",\"version\":1}\n"
        );

        server
            .get_mut()
            .write_all(b"{\"type\":\"hello\",\"protocol\":\"neutrafi.plugin-ipc\"}\n")
            .expect("server reply");
        let mut client = BufReader::new(client);
        assert_eq!(
            read_line_polled(&mut client),
            "{\"type\":\"hello\",\"protocol\":\"neutrafi.plugin-ipc\"}\n"
        );
    }

    #[test]
    fn next_instance_accepts_a_second_client_after_the_first() {
        let path = unique_pipe("second-client");
        let first = listen(&path, true).expect("listen");
        let mut first_client = connect(&path).expect("first connect");
        assert!(accept(&first).expect("first accept"));
        // The desktop server creates the next instance before serving a client.
        let next = listen(&path, false).expect("next instance");
        first_client.write_all(b"status\n").expect("first write");
        let mut first_server = BufReader::new(PipeStream::new(first));
        assert_eq!(read_line_polled(&mut first_server), "status\n");

        let mut second_client = connect(&path).expect("second connect");
        assert!(accept(&next).expect("second accept"));
        let mut second_server = BufReader::new(PipeStream::new(next));
        second_client
            .write_all(b"subscribe\n")
            .expect("second write");
        assert_eq!(read_line_polled(&mut second_server), "subscribe\n");
    }

    #[test]
    fn connect_fails_when_no_server_is_listening() {
        let path = unique_pipe("absent");
        assert!(connect(&path).is_err());
    }

    #[test]
    fn pipe_keeps_fragments_and_rejects_a_second_first_instance() {
        let path = PathBuf::from(format!(
            r"\\.\pipe\neutrafi-plugin-test-{}-{}",
            std::process::id(),
            // SAFETY: GetCurrentThreadId takes no arguments and cannot fail.
            unsafe { GetCurrentThreadId() }
        ));
        let listener = listen(&path, true).expect("listen");
        assert!(listen(&path, true).is_err());
        let mut client = connect(&path).expect("connect");
        assert!(accept(&listener).expect("accept"));
        let mut reader = BufReader::new(PipeStream::new(listener));
        client.write_all(b"{\"type\":").expect("fragment");
        let mut line = String::new();
        assert_eq!(
            reader.read_line(&mut line).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        client
            .write_all(b"\"hello\"}\nsecond\n")
            .expect("complete lines");
        reader.read_line(&mut line).expect("first line");
        assert_eq!(line, "{\"type\":\"hello\"}\n");
        line.clear();
        reader.read_line(&mut line).expect("second line");
        assert_eq!(line, "second\n");
    }

    #[test]
    fn descriptor_has_only_the_current_user() {
        use windows_sys::Win32::Security::{
            AclSizeInformation, EqualSid, GetAce, GetAclInformation, GetSecurityDescriptorDacl,
            ACCESS_ALLOWED_ACE, ACL_SIZE_INFORMATION,
        };
        // SAFETY: test only. `descriptor` owns the security descriptor, and every pointer below
        // (the DACL, the ACL, the ACE) points into it, so they stay valid until the end of this
        // block. `token` is wrapped in OwnedHandle only after OpenProcessToken succeeds. `storage`
        // owns the TOKEN_USER and its SID. The SID inside an ACCESS_ALLOWED_ACE starts at SidStart.
        unsafe {
            let descriptor = user_security().expect("security descriptor");
            let mut present = 0;
            let mut defaulted = 0;
            let mut acl = null_mut();
            assert_ne!(
                GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted),
                0
            );
            assert_ne!(present, 0);
            assert!(!acl.is_null());
            let mut info = ACL_SIZE_INFORMATION::default();
            assert_ne!(
                GetAclInformation(
                    acl,
                    (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
                    std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                    AclSizeInformation
                ),
                0
            );
            assert_eq!(info.AceCount, 1);
            let mut ace = null_mut();
            assert_ne!(GetAce(acl, 0, &mut ace), 0);
            let ace = ace.cast::<ACCESS_ALLOWED_ACE>().as_ref().expect("ace");
            assert_eq!(ace.Header.AceType, 0); // ACCESS_ALLOWED_ACE_TYPE
            assert_eq!(ace.Mask, windows_sys::Win32::Foundation::GENERIC_ALL);
            let mut token = null_mut();
            assert_ne!(
                OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token),
                0
            );
            let token = OwnedHandle::from_raw_handle(token);
            let mut bytes = 0;
            GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut bytes);
            let mut storage = vec![0usize; (bytes as usize).div_ceil(std::mem::size_of::<usize>())];
            assert_ne!(
                GetTokenInformation(
                    token.as_raw_handle(),
                    TokenUser,
                    storage.as_mut_ptr().cast(),
                    bytes,
                    &mut bytes
                ),
                0
            );
            let user = &*(storage.as_ptr().cast::<TOKEN_USER>());
            assert_ne!(
                EqualSid(
                    (&ace.SidStart as *const u32).cast_mut().cast(),
                    user.User.Sid
                ),
                0
            );
        }
    }

    #[test]
    fn rejects_nonlocal_pipe_paths() {
        assert!(wide(Path::new(r"\\server\pipe\remote")).is_err());
        assert!(wide(Path::new(r"C:\temp\socket")).is_err());
        assert!(wide(&default_path().expect("username")).is_ok());
    }
}
