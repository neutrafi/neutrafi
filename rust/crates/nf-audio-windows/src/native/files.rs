//! Files of the effect.

use crate::atomic::write_atomic;
use crate::error::{EffectError, Result};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

pub fn file_error(op: &'static str, path: &Path, error: impl std::fmt::Display) -> EffectError {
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

/// Deletes a folder that holds nothing. One that holds something stays.
pub fn remove_empty_dir(path: &Path) -> Result<()> {
    match fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Ok(())
        }
        Err(error) => Err(file_error("delete folder", path, error)),
    }
}

pub fn rename(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).map_err(|error| file_error("rename", from, error))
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
        remove_empty_dir(&dir).expect("not empty");
        assert!(path.exists());
        remove_file(&path).expect("file");
        remove_empty_dir(&dir).expect("empty");
        assert!(!dir.exists());
        remove_empty_dir(&dir).expect("gone");
    }
}
