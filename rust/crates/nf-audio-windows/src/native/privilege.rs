//! Process privileges and elevation. Taking ownership and writing protected keys need
//! the backup, restore, ownership and security privileges, held by an elevated admin.

use crate::error::{EffectError, Result};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_NOT_ALL_ASSIGNED, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, TokenElevation,
    LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ACCESS_MASK, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_ELEVATION, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// An open process token, closed when dropped.
struct Token(HANDLE);

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful OpenProcessToken and is closed only here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn process_token(access: TOKEN_ACCESS_MASK) -> Result<Token> {
    let mut handle = HANDLE(std::ptr::null_mut());
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing. `handle` is a valid
    // out pointer for the call.
    unsafe { OpenProcessToken(GetCurrentProcess(), access, &raw mut handle) }.map_err(|error| {
        EffectError::Service {
            op: "open process token",
            message: error.to_string(),
        }
    })?;
    Ok(Token(handle))
}

/// Enables each named privilege on this process. A privilege the account does not hold is an error.
pub fn enable(names: &[PCWSTR]) -> Result<()> {
    let token = process_token(TOKEN_ACCESS_MASK(TOKEN_ADJUST_PRIVILEGES.0 | TOKEN_QUERY.0))?;
    for name in names {
        let mut luid = LUID::default();
        // SAFETY: `name` is a static NUL-terminated string; `luid` is a valid out pointer.
        unsafe { LookupPrivilegeValueW(PCWSTR::null(), *name, &raw mut luid) }.map_err(
            |error| EffectError::Service {
                op: "look up privilege",
                message: error.to_string(),
            },
        )?;
        let state = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        // SAFETY: `token` is open with ADJUST_PRIVILEGES and `state` is a live one-entry structure.
        unsafe { AdjustTokenPrivileges(token.0, false, Some(&raw const state), 0, None, None) }
            .map_err(|error| EffectError::Service {
                op: "enable privilege",
                message: error.to_string(),
            })?;
        // AdjustTokenPrivileges reports success even for a privilege the account lacks; the last error says so.
        // SAFETY: GetLastError reads the calling thread's last-error value, with no side effects.
        if unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED {
            return Err(EffectError::Service {
                op: "enable privilege",
                message: "this account does not hold the privilege; use an administrator account"
                    .to_string(),
            });
        }
    }
    Ok(())
}

/// True when this process runs elevated (Run as administrator, or an elevated installer).
pub fn is_elevated() -> bool {
    let Ok(token) = process_token(TOKEN_QUERY) else {
        return false;
    };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    let size = u32::try_from(std::mem::size_of::<TOKEN_ELEVATION>()).unwrap_or(0);
    // SAFETY: `elevation` is a live TOKEN_ELEVATION of `size` bytes, the buffer the class expects.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size,
            &raw mut returned,
        )
    };
    ok.is_ok() && elevation.TokenIsElevated != 0
}
