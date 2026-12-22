//! Owner and access of the effect's folders. Every call works on a handle to the
//! folder itself, so a link another user puts at the path is never followed.

use super::files::file_error;
use super::privilege;
use super::security::Descriptor;
use crate::error::Result;
use crate::host::FolderKind;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows::core::BOOL;
use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{GetSecurityInfo, SetSecurityInfo, SE_FILE_OBJECT};
use windows::Win32::Security::{
    GetSecurityDescriptorDacl, GetSecurityDescriptorOwner, IsWellKnownSid,
    WinBuiltinAdministratorsSid, WinLocalSystemSid, ACL, DACL_SECURITY_INFORMATION,
    OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SE_BACKUP_NAME, SE_RESTORE_NAME, SE_TAKE_OWNERSHIP_NAME,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

/// Opens what is at `path`, a link itself and not its target.
fn open(path: &Path, access: u32) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(access | FILE_READ_ATTRIBUTES.0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)
}

fn is_plain_folder(file: &File) -> std::io::Result<bool> {
    let meta = file.metadata()?;
    Ok(meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0)
}

pub fn kind(path: &Path) -> Result<FolderKind> {
    let failed = |error| file_error("check folder", path, error);
    let file = match open(path, READ_CONTROL.0) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(FolderKind::Missing),
        Err(error) => return Err(failed(error)),
    };
    if !is_plain_folder(&file).map_err(failed)? {
        return Ok(FolderKind::Link);
    }
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the handle is open with READ_CONTROL. `owner` points into `descriptor`, which the
    // call allocates and which is freed below, after the owner was compared.
    let trusted = unsafe {
        let read = GetSecurityInfo(
            HANDLE(file.as_raw_handle()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&raw mut owner),
            None,
            None,
            None,
            Some(&raw mut descriptor),
        );
        let trusted = read.ok().map(|()| {
            IsWellKnownSid(owner, WinBuiltinAdministratorsSid).as_bool()
                || IsWellKnownSid(owner, WinLocalSystemSid).as_bool()
        });
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        trusted
    };
    match trusted {
        Ok(true) => Ok(FolderKind::Trusted),
        Ok(false) => Ok(FolderKind::Foreign),
        Err(error) => Err(file_error("check folder", path, error)),
    }
}

/// Sets the owner and the whole DACL. Windows passes the new access on to what is inside.
pub fn protect(path: &Path, sddl: &str) -> Result<()> {
    let failed = |error| file_error("protect folder", path, error);
    // Another account's folder can deny administrators; these privileges open it all the same.
    privilege::enable(&[SE_TAKE_OWNERSHIP_NAME, SE_RESTORE_NAME, SE_BACKUP_NAME])?;
    let file = open(path, READ_CONTROL.0 | WRITE_DAC.0 | WRITE_OWNER.0).map_err(failed)?;
    if !is_plain_folder(&file).map_err(failed)? {
        return Err(file_error("protect folder", path, "it is a link or a file"));
    }
    let descriptor = Descriptor::from_sddl(sddl, &path.display().to_string())?;
    let mut owner = PSID::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let (mut present, mut defaulted) = (BOOL::default(), BOOL::default());
    // SAFETY: `descriptor` is live until the end of this function, and `owner` and `dacl` point
    // into it. The handle is open with WRITE_OWNER and WRITE_DAC.
    unsafe {
        GetSecurityDescriptorOwner(descriptor.raw(), &raw mut owner, &raw mut defaulted)
            .and_then(|()| {
                GetSecurityDescriptorDacl(
                    descriptor.raw(),
                    &raw mut present,
                    &raw mut dacl,
                    &raw mut defaulted,
                )
            })
            .and_then(|()| {
                SetSecurityInfo(
                    HANDLE(file.as_raw_handle()),
                    SE_FILE_OBJECT,
                    OBJECT_SECURITY_INFORMATION(
                        OWNER_SECURITY_INFORMATION.0
                            | DACL_SECURITY_INFORMATION.0
                            | PROTECTED_DACL_SECURITY_INFORMATION.0,
                    ),
                    Some(owner),
                    None,
                    Some(dacl.cast_const()),
                    None,
                )
                .ok()
            })
    }
    .map_err(|error| file_error("protect folder", path, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Works on a temporary folder only.
    #[test]
    fn a_protected_folder_is_trusted_and_a_link_is_refused() {
        if !privilege::is_elevated() {
            println!("skipped: needs an elevated prompt");
            return;
        }
        let dir = std::env::temp_dir().join(format!("nf-folder-{}", std::process::id()));
        assert_eq!(kind(&dir), Ok(FolderKind::Missing));
        fs::create_dir_all(dir.join("target")).expect("folder");
        protect(
            &dir,
            "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x120089;;;BU)",
        )
        .expect("protect");
        assert_eq!(kind(&dir), Ok(FolderKind::Trusted));

        let link = dir.join("link");
        if std::os::windows::fs::symlink_dir(dir.join("target"), &link).is_ok() {
            assert_eq!(kind(&link), Ok(FolderKind::Link));
            protect(&link, "O:BAD:P(A;OICI;FA;;;BU)").expect_err("a link is refused");
        }
        fs::write(dir.join("file"), "x").expect("file");
        assert_eq!(kind(&dir.join("file")), Ok(FolderKind::Link));
        fs::remove_dir_all(&dir).expect("remove");
    }
}
