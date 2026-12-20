//! UTF-16 helpers and the mapping from Windows errors to `EffectError`.

use crate::error::EffectError;
use windows::Win32::Foundation::WIN32_ERROR;

/// A NUL-terminated UTF-16 copy of `text`, for Win32 string arguments.
pub fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn registry_error(op: &'static str, key: &str, message: impl std::fmt::Display) -> EffectError {
    EffectError::Registry {
        op,
        key: key.to_string(),
        message: message.to_string(),
    }
}

/// Maps a registry status to a result. Success is `ERROR_SUCCESS` (zero).
pub fn check_registry(
    status: WIN32_ERROR,
    op: &'static str,
    key: &str,
) -> crate::error::Result<()> {
    status.ok().map_err(|error| registry_error(op, key, error))
}
