//! Files and folders of the effect. Folder ACLs are set with `icacls.exe`, as the lab did.

use crate::atomic::write_atomic;
use crate::error::{EffectError, Result};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Keeps `icacls.exe` from opening a console window when the installer runs the setup.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn file_error(op: &'static str, path: &Path, error: impl std::fmt::Display) -> EffectError {
    EffectError::File {
        op,
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}

pub fn exists(path: &Path) -> Result<bool> {
    path.try_exists()
        .map_err(|error| file_error("check", path, error))
}

/// Text of a file. Bytes that are not UTF-8 become replacement characters, so damaged
/// content fails where it is parsed and not as a file that cannot be read.
pub fn read_text(path: &Path) -> Result<String> {
    read_bytes(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

pub fn write_text(path: &Path, text: &str) -> Result<()> {
    write_atomic(path, text.as_bytes()).map_err(|error| file_error("write", path, error))
}

pub fn append_line(path: &Path, line: &str) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| file_error("append", path, error))?;
    writeln!(file, "{line}").map_err(|error| file_error("append", path, error))
}

pub fn create_dir_all(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|error| file_error("create folder", path, error))
}

fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| file_error("read", path, error))
}

pub fn same_content(one: &Path, other: &Path) -> Result<bool> {
    Ok(read_bytes(one)? == read_bytes(other)?)
}

pub fn copy(from: &Path, to: &Path) -> Result<()> {
    write_atomic(to, &read_bytes(from)?).map_err(|error| file_error("copy", to, error))
}

/// Names of the files directly in `dir`. An absent folder has none.
pub fn list_files(dir: &Path) -> Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(file_error("list", dir, error)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| file_error("list", dir, error))?;
        let is_file = entry
            .file_type()
            .map_err(|error| file_error("list", dir, error))?
            .is_file();
        if is_file {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(names)
}

/// Deletes a file. One that is already gone is not an error.
pub fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(file_error("delete", path, error)),
    }
}

/// Deletes a folder and everything in it. One that is already gone is not an error.
pub fn remove_dir_all(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(file_error("delete folder", path, error)),
    }
}

/// Runs `icacls` on the folder: optionally drops inherited ACEs, then grants each entry.
pub fn set_acl(path: &Path, drop_inherited: bool, grants: &[String]) -> Result<()> {
    let icacls = system_root().join("System32").join("icacls.exe");
    let mut command = Command::new(&icacls);
    command.arg(path);
    if drop_inherited {
        command.arg("/inheritance:r");
    }
    command
        .arg("/grant")
        .args(grants)
        .arg("/Q")
        .creation_flags(CREATE_NO_WINDOW);
    let output = command
        .output()
        .map_err(|error| file_error("set access", path, error))?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(file_error(
        "set access",
        path,
        format!("icacls exited with {}: {message}", output.status),
    ))
}

fn system_root() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn a_text_file_is_replaced_and_never_emptied_first() {
        let dir = std::env::temp_dir().join(format!("nf-files-{}", std::process::id()));
        create_dir_all(&dir).expect("folder");
        let path = dir.join("backup.json");
        write_text(&path, "the original").expect("first");
        let mut open = fs::File::open(&path).expect("open");
        let reader = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            let mut seen = String::new();
            open.read_to_string(&mut seen).expect("read");
            seen
        });
        write_text(&path, "new").expect("replace");
        assert_eq!(reader.join().expect("reader"), "the original");
        assert_eq!(read_text(&path).expect("read"), "new");
        remove_dir_all(&dir).expect("remove");
    }
}
