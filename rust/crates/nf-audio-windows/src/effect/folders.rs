//! The effect's folders in ProgramData and who may use them. Setup runs as an
//! administrator in a place where every local user can create folders, so it
//! never works through a folder or link that somebody else put there.

use crate::error::Result;
use crate::host::{Files, FolderKind};
use crate::ids::EffectPaths;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Owner Administrators; SYSTEM and Administrators have full control. Every list starts with it.
macro_rules! access {
    ($($ace:literal),*) => {
        concat!("O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)", $($ace),*)
    };
}

/// `ProgramData\Neutrafi`: Users only look inside, so they cannot swap a folder in it.
const ROOT_ACCESS: &str = access!("(A;;0x1200a9;;;BU)");
/// The data folder: the audio service (LOCAL SERVICE) looks inside.
const DATA_ACCESS: &str = access!("(A;;0x1200a9;;;LS)");
/// `live`: the app, run by any user, writes per-output settings and holds its lock.
const LIVE_ACCESS: &str = access!("(A;OICI;0x1301bf;;;LS)", "(A;OICI;0x1301bf;;;BU)");
/// `state` and `logs`: the audio service writes, Users read.
const REPORT_ACCESS: &str = access!("(A;OICI;0x1301bf;;;LS)", "(A;OICI;0x120089;;;BU)");
/// `backup`: `effect status` reads it as an ordinary user; only setup writes, because
/// the removal writes these values to the registry as an administrator.
const BACKUP_ACCESS: &str = access!("(A;OICI;0x120089;;;BU)");

/// Creates the folders and sets their access, parents first. A folder that setup did not
/// make is moved aside, and named in the returned warnings.
pub fn prepare<H: Files>(host: &mut H, paths: &EffectPaths) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    if let Some(root) = paths.data_dir.parent() {
        // Holds nothing but the data folder, so another account's folder is taken over.
        if host.folder_kind(root)? == FolderKind::Link {
            warnings.push(move_aside(host, root)?);
        }
        create(host, root, ROOT_ACCESS)?;
    }
    for (folder, access) in [
        (paths.data_dir.clone(), DATA_ACCESS),
        (paths.live_dir(), LIVE_ACCESS),
        (paths.state_dir(), REPORT_ACCESS),
        (paths.logs_dir(), REPORT_ACCESS),
        (paths.backup_dir(), BACKUP_ACCESS),
    ] {
        if !is_safe(host, &folder)? {
            warnings.push(move_aside(host, &folder)?);
        }
        create(host, &folder, access)?;
    }
    Ok(warnings)
}

/// Whether what is at `folder` can hold only what an administrator or a service put there.
pub fn is_safe<H: Files>(host: &H, folder: &Path) -> Result<bool> {
    Ok(matches!(
        host.folder_kind(folder)?,
        FolderKind::Missing | FolderKind::Trusted
    ))
}

/// What is at the data folder, judged together with the folder around it, whose owner decides
/// where the path leads, and the folders in it that the removal reads and writes. `Trusted`
/// also means that it is there: one that is missing now can be a link a moment later.
pub fn data_kind<H: Files>(host: &H, paths: &EffectPaths) -> Result<FolderKind> {
    for (folder, may_be_missing) in [
        (paths.root_dir().to_path_buf(), false),
        (paths.data_dir.clone(), false),
        (paths.logs_dir(), true),
        (paths.backup_dir(), true),
    ] {
        let kind = host.folder_kind(&folder)?;
        if kind != FolderKind::Trusted && !(may_be_missing && kind == FolderKind::Missing) {
            return Ok(kind);
        }
    }
    Ok(FolderKind::Trusted)
}

fn create<H: Files>(host: &mut H, folder: &Path, access: &str) -> Result<()> {
    host.create_dir_all(folder)?;
    host.protect_folder(folder, access)
}

fn move_aside<H: Files>(host: &mut H, folder: &Path) -> Result<String> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let mut name = folder.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".untrusted-{seconds}"));
    let aside: PathBuf = folder.with_file_name(name);
    host.rename(folder, &aside)?;
    Ok(format!(
        "{} was not made by an administrator; it is now {}",
        folder.display(),
        aside.display()
    ))
}
