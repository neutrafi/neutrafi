//! Microphone privacy for desktop apps. Windows shows no microphone prompt to
//! desktop apps, so the consent switches are read instead: the machine and
//! user `microphone` keys, each with its `NonPackaged` subkey for desktop apps.

use nf_measure::PermissionStatus;

/// Maps the switch values to a status: a Deny in any switch denies the
/// microphone; a missing or other value allows it, as Windows does.
pub fn permission_from_switches(values: &[Option<&str>]) -> PermissionStatus {
    if values
        .iter()
        .flatten()
        .any(|value| value.eq_ignore_ascii_case("Deny"))
    {
        PermissionStatus::Denied
    } else {
        PermissionStatus::Authorized
    }
}

#[cfg(windows)]
pub use windows_switches::{permission_status, request_permission};

#[cfg(windows)]
mod windows_switches {
    use super::permission_from_switches;
    use nf_measure::PermissionStatus;
    use std::time::Duration;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::WIN32_ERROR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, REG_SZ, REG_VALUE_TYPE,
    };

    const CONSENT_KEY: &str =
        r"Software\Microsoft\Windows\CapabilityAccessManager\ConsentStore\microphone";
    const SWITCH_VALUE: &str = "Value";
    /// Room for "Allow" or "Deny" with its NUL; a longer value is not a switch.
    const SWITCH_BYTES: usize = 64;

    /// The microphone status now. A switch that cannot be read counts as
    /// allowed: if the microphone is really denied, opening it fails with an
    /// access error, which the measurement reports as a permission error.
    pub fn permission_status() -> PermissionStatus {
        let switches = [
            read_switch(HKEY_LOCAL_MACHINE, CONSENT_KEY),
            read_switch(HKEY_LOCAL_MACHINE, &format!("{CONSENT_KEY}\\NonPackaged")),
            read_switch(HKEY_CURRENT_USER, CONSENT_KEY),
            read_switch(HKEY_CURRENT_USER, &format!("{CONSENT_KEY}\\NonPackaged")),
        ];
        permission_from_switches(&switches.each_ref().map(|value| value.as_deref()))
    }

    /// Windows gives desktop apps no prompt, so this returns the current status
    /// at once and ignores the timeout.
    pub fn request_permission(_timeout: Duration) -> PermissionStatus {
        permission_status()
    }

    /// A registry key opened for reading, closed when dropped.
    struct OpenKey(HKEY);

    impl Drop for OpenKey {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful RegOpenKeyExW in `read_switch` and is
            // closed only here, once.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    /// The `Value` string under `key` below `root`, or `None` when it is absent or unreadable.
    fn read_switch(root: HKEY, key: &str) -> Option<String> {
        let path = to_wide(key);
        let mut handle = HKEY::default();
        // SAFETY: `path` is NUL-terminated and lives for the call; `handle` is a valid out pointer.
        let status =
            unsafe { RegOpenKeyExW(root, PCWSTR(path.as_ptr()), None, KEY_READ, &raw mut handle) };
        if status != WIN32_ERROR(0) {
            return None;
        }
        let key = OpenKey(handle);
        let name = to_wide(SWITCH_VALUE);
        let mut bytes = [0_u8; SWITCH_BYTES];
        let mut size = SWITCH_BYTES as u32;
        let mut kind = REG_VALUE_TYPE(0);
        // SAFETY: `name` is NUL-terminated; `bytes` is a buffer of `size` bytes that the call fills
        // and reports the length of; `kind` is a valid out pointer. `key` holds an open key.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&raw mut kind),
                Some(bytes.as_mut_ptr()),
                Some(&raw mut size),
            )
        };
        if status != WIN32_ERROR(0) || kind != REG_SZ {
            return None;
        }
        let units: Vec<u16> = bytes[..(size as usize).min(SWITCH_BYTES)]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|&unit| unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn to_wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
}
