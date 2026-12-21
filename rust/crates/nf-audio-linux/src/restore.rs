//! The restore file: the default and the stream pins the engine changed
//! before a crash. It holds `{"previous":"<sink>","pins":[...]}`;
//! `"previous":"unset"` means no default was configured. Older files without
//! `pins` still load.

use crate::graph::base_name;
use crate::LinuxAudioError;
use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::Path;

const UNSET: &str = "unset";

/// One application stream the engine pinned, with its old target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub node: u32,
    pub name: String,
    pub previous: Option<(String, String)>,
}

/// What a crash recovery restores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub previous: Option<String>,
    pub pins: Vec<Pin>,
}

/// Writes the file through a temp file and a rename, creating parent folders.
pub fn write(path: &Path, saved: &Saved) -> Result<(), LinuxAudioError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error)?;
    }
    let pins: Vec<Value> = saved
        .pins
        .iter()
        .map(|pin| {
            let previous = match &pin.previous {
                Some((ty, value)) => json!({ "type": ty, "value": value }),
                None => Value::Null,
            };
            json!({ "node": pin.node, "name": base_name(&pin.name), "previous": previous })
        })
        .collect();
    let previous = saved
        .previous
        .as_deref()
        .map_or(UNSET, |name| base_name(name));
    let json = json!({
        "previous": previous,
        "pins": pins,
    })
    .to_string();
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    fs::write(&temp, json).map_err(io_error)?;
    fs::rename(&temp, path).map_err(io_error)
}

/// `None` when there is no file.
pub fn read(path: &Path) -> Result<Option<Saved>, LinuxAudioError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_error(err)),
    };
    let json: Value = serde_json::from_str(&text)
        .map_err(|err| LinuxAudioError::PipeWire(format!("restore file: {err}")))?;
    let previous = json
        .get("previous")
        .and_then(Value::as_str)
        .ok_or_else(|| LinuxAudioError::PipeWire("restore file has no previous".into()))?;
    let previous = (previous != UNSET).then(|| base_name(previous).to_owned());
    let mut pins = Vec::new();
    if let Some(items) = json.get("pins").and_then(Value::as_array) {
        for item in items {
            let node = item
                .get("node")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| LinuxAudioError::PipeWire("restore pin has no node".into()))?;
            let name = item.get("name").and_then(Value::as_str).unwrap_or_default();
            let name = base_name(name).to_owned();
            let previous = match item.get("previous") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let ty = value.get("type").and_then(Value::as_str).ok_or_else(|| {
                        LinuxAudioError::PipeWire("restore pin target has no type".into())
                    })?;
                    let old = value.get("value").and_then(Value::as_str).ok_or_else(|| {
                        LinuxAudioError::PipeWire("restore pin target has no value".into())
                    })?;
                    Some((ty.to_owned(), old.to_owned()))
                }
            };
            pins.push(Pin {
                node,
                name,
                previous,
            });
        }
    }
    Ok(Some(Saved { previous, pins }))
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
