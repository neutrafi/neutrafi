//! The restore file: the configured default the user had before Neutrafi took
//! over. It holds `{"previous":"<sink name>"}`, or `"unset"` when no default
//! was configured. A crash leaves it behind for `restore_after_crash`.

use crate::LinuxAudioError;
use std::fs;
use std::io;
use std::path::Path;

const UNSET: &str = "unset";

/// Writes the file through a temp file and a rename, creating parent folders.
pub fn write(path: &Path, previous: Option<&str>) -> Result<(), LinuxAudioError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error)?;
    }
    let json = serde_json::json!({ "previous": previous.unwrap_or(UNSET) }).to_string();
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    fs::write(&temp, json).map_err(io_error)?;
    fs::rename(&temp, path).map_err(io_error)
}

/// `None` when there is no file. `Some(None)` when the default was unset.
pub fn read(path: &Path) -> Result<Option<Option<String>>, LinuxAudioError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_error(err)),
    };
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|err| LinuxAudioError::PipeWire(format!("restore file: {err}")))?;
    let previous = json
        .get("previous")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| LinuxAudioError::PipeWire("restore file has no previous".into()))?;
    Ok(Some((previous != UNSET).then(|| previous.to_owned())))
}

/// Deletes the file. A missing file is not an error.
pub fn remove(path: &Path) -> Result<(), LinuxAudioError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_error(err)),
    }
}

fn io_error(err: io::Error) -> LinuxAudioError {
    LinuxAudioError::PipeWire(format!("restore file: {err}"))
}

#[cfg(test)]
mod tests;
