//! Owner, group and DACL of a registry key, as SDDL. The lab's method: take
//! ownership for BUILTIN\Administrators, change the DACL, then put the original back.

use super::privilege;
use super::registry::open_existing;
use super::wide::{check_registry, registry_error, to_wide};
use crate::error::{EffectError, Result};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::LocalFree;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    SetSecurityDescriptorControl, DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION,
    OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SE_BACKUP_NAME,
    SE_DACL_AUTO_INHERIT_REQ, SE_RESTORE_NAME, SE_SECURITY_NAME, SE_TAKE_OWNERSHIP_NAME,
};
use windows::Win32::Storage::FileSystem::{READ_CONTROL, WRITE_DAC, WRITE_OWNER};
use windows::Win32::System::Registry::{
    RegGetKeySecurity, RegSetKeySecurity, KEY_READ, REG_SAM_FLAGS,
};

/// Owner BUILTIN\Administrators, with SYSTEM and Administrators full control. The lab's text.
const ADMIN_OWNER_SDDL: &str = "O:BAG:SYD:AI(A;CI;KA;;;BA)(A;CI;KA;;;SY)";
const ALL_PARTS: OBJECT_SECURITY_INFORMATION = OBJECT_SECURITY_INFORMATION(
    OWNER_SECURITY_INFORMATION.0 | GROUP_SECURITY_INFORMATION.0 | DACL_SECURITY_INFORMATION.0,
);
/// Access to read the owner and change it (`WRITE_OWNER`), plus `READ_CONTROL`.
const OWNER_ACCESS: REG_SAM_FLAGS = REG_SAM_FLAGS(WRITE_OWNER.0 | READ_CONTROL.0);
/// Access to change the owner and the DACL.
const DACL_ACCESS: REG_SAM_FLAGS = REG_SAM_FLAGS(WRITE_OWNER.0 | WRITE_DAC.0 | READ_CONTROL.0);
const READ_ACCESS: REG_SAM_FLAGS = KEY_READ;

/// Owner, group and DACL as SDDL.
pub fn read_sddl(key: &str) -> Result<String> {
    let handle = open_existing(key, READ_ACCESS, "security read")?;
    let mut needed = 0u32;
    // SAFETY: the handle is open. With no buffer the call only reports the size it needs.
    let probe = unsafe { RegGetKeySecurity(handle.raw(), ALL_PARTS, None, &raw mut needed) };
    if probe != ERROR_INSUFFICIENT_BUFFER || needed == 0 {
        return Err(registry_error(
            "security read",
            key,
            "could not size the security descriptor",
        ));
    }
    // Eight-byte words keep the buffer aligned for a security descriptor.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    let descriptor = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast());
    // SAFETY: `buffer` holds `needed` bytes and is aligned for a security descriptor; the call writes
    // at most `needed` bytes into it and updates `needed` to the length it wrote.
    let status =
        unsafe { RegGetKeySecurity(handle.raw(), ALL_PARTS, Some(descriptor), &raw mut needed) };
    check_registry(status, "security read", key)?;
    let mut text = PWSTR(std::ptr::null_mut());
    // SAFETY: `descriptor` points at the descriptor read above. The converted text is freed with
    // LocalFree below, once it has been copied out.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            ALL_PARTS,
            &raw mut text,
            None,
        )
    }
    .map_err(|error| registry_error("security read", key, error))?;
    // SAFETY: `text` is the NUL-terminated string the conversion allocated, read before it is freed.
    let sddl = unsafe { text.as_wide().to_vec() };
    // SAFETY: `text` came from the conversion above and is freed exactly once.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
    }
    String::from_utf16(&sddl)
        .map_err(|_| registry_error("security read", key, "the SDDL is not UTF-16"))
}

/// Makes BUILTIN\Administrators the owner of the key.
pub fn take_ownership(key: &str) -> Result<()> {
    privilege::enable(&[SE_TAKE_OWNERSHIP_NAME, SE_RESTORE_NAME, SE_BACKUP_NAME])?;
    let handle = open_existing(key, OWNER_ACCESS, "take ownership")?;
    let descriptor = Descriptor::from_sddl(ADMIN_OWNER_SDDL, key)?;
    // SAFETY: the handle is open for WRITE_OWNER and the descriptor is live until the Descriptor drops.
    let status =
        unsafe { RegSetKeySecurity(handle.raw(), OWNER_SECURITY_INFORMATION, descriptor.raw()) };
    check_registry(status, "take ownership", key)
}

/// Sets owner, group and DACL from SDDL. `auto_inherit` keeps the `AI` flag an inherited DACL had.
pub fn set_sddl(key: &str, sddl: &str, auto_inherit: bool) -> Result<()> {
    privilege::enable(&[
        SE_TAKE_OWNERSHIP_NAME,
        SE_RESTORE_NAME,
        SE_BACKUP_NAME,
        SE_SECURITY_NAME,
    ])?;
    let handle = open_existing(key, DACL_ACCESS, "security write")?;
    let descriptor = Descriptor::from_sddl(sddl, key)?;
    if auto_inherit {
        // SAFETY: the descriptor is live; the call changes only the DACL auto-inherit request bit.
        unsafe {
            SetSecurityDescriptorControl(
                descriptor.raw(),
                SE_DACL_AUTO_INHERIT_REQ,
                SE_DACL_AUTO_INHERIT_REQ,
            )
        }
        .map_err(|error| registry_error("security write", key, error))?;
    }
    // SAFETY: the handle is open for WRITE_OWNER and WRITE_DAC, and the descriptor is live.
    let status = unsafe { RegSetKeySecurity(handle.raw(), ALL_PARTS, descriptor.raw()) };
    check_registry(status, "security write", key)
}

/// A security descriptor made from SDDL, freed when dropped.
pub struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    /// `target` names what the descriptor is for, in an error.
    pub fn from_sddl(sddl: &str, target: &str) -> Result<Self> {
        let wide = to_wide(sddl);
        let mut descriptor = PSECURITY_DESCRIPTOR(std::ptr::null_mut());
        // SAFETY: `wide` is NUL-terminated and lives for the call. On success the conversion allocates
        // the descriptor, which this struct frees on drop.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .map_err(|error| EffectError::Sddl(format!("{target}: {error}")))?;
        Ok(Self(descriptor))
    }

    pub fn raw(&self) -> PSECURITY_DESCRIPTOR {
        self.0
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated by the SDDL conversion and is freed only here.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0 .0)));
        }
    }
}
