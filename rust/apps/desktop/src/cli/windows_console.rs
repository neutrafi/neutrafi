use windows_sys::Win32::Foundation::{
    SetHandleInformation, GENERIC_WRITE, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
    STD_OUTPUT_HANDLE,
};

pub(crate) fn missing(handle: HANDLE) -> bool {
    handle.is_null() || handle == INVALID_HANDLE_VALUE
}

pub(super) fn open_console_output() -> HANDLE {
    let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
    // SAFETY: `name` is a NUL-terminated UTF-16 buffer that lives for the call. CreateFileW
    // documents null security attributes and a null template handle as valid with
    // OPEN_EXISTING. The result is returned as-is; callers check it with missing().
    unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    }
}

/// Keep our output out of the app we start. It would hold the caller's
/// pipe open, so a script that captures the output waits until the app quits.
pub fn keep_output_handles_private() {
    for id in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: `id` is one of the two standard-handle constants. GetStdHandle returns a
        // handle or NULL/INVALID, and only a valid one reaches SetHandleInformation. Clearing
        // HANDLE_FLAG_INHERIT changes only inheritance, not ownership.
        unsafe {
            let handle = GetStdHandle(id);
            if !missing(handle) {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

pub fn attach_parent_console() {
    // SAFETY: GetStdHandle takes a standard-handle constant and returns a handle that is only
    // tested (by missing), never closed here.
    let out_missing = unsafe { missing(GetStdHandle(STD_OUTPUT_HANDLE)) };
    // SAFETY: GetStdHandle takes a standard-handle constant and returns a handle that is only
    // tested (by missing), never closed here.
    let err_missing = unsafe { missing(GetStdHandle(STD_ERROR_HANDLE)) };
    if !out_missing && !err_missing {
        // Both handles are inherited: a pipe, a redirected file, or an
        // already attached console. Leave them untouched.
        return;
    }
    // SAFETY: AttachConsole takes a documented constant (ATTACH_PARENT_PROCESS) and no
    // pointers. On failure we return and leave the standard handles as they were.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return;
    }
    if out_missing {
        let handle = open_console_output();
        if !missing(handle) {
            // SAFETY: `handle` came from CreateFileW and passed the missing() check.
            // SetStdHandle stores it without taking ownership; the handle stays open for the
            // life of the process on purpose.
            unsafe {
                SetStdHandle(STD_OUTPUT_HANDLE, handle);
            }
        }
    }
    if err_missing {
        let handle = open_console_output();
        if !missing(handle) {
            // SAFETY: `handle` came from CreateFileW and passed the missing() check.
            // SetStdHandle stores it without taking ownership; the handle stays open for the
            // life of the process on purpose.
            unsafe {
                SetStdHandle(STD_ERROR_HANDLE, handle);
            }
        }
    }
}
