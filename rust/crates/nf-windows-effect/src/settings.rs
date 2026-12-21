//! The settings file the app writes for one output: read, parse and validate.
//! A refused file gives the kind of error for the log, never its content.

#[cfg(test)]
mod tests;
mod validate;

pub use validate::{validate, validate_for_rate};

use crate::fsx::{is_plain_file, open_read};
use nf_correction::CorrectionSettings;
use nf_eq::GlobalEq;
use nf_live::{check_version, LiveParams, DEFAULT_LIMITER_CEILING_DBFS, LIVE_PARAMS_VERSION};
use serde::Deserialize;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::SystemTime;

/// Largest settings file read. Anything bigger is refused before it is parsed.
pub const MAX_SETTINGS_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    Missing,
    TooLarge,
    NotPlainFile,
    Unreadable,
    BadJson,
    WrongVersion,
    /// A value outside the accepted range, named by its settings key.
    Invalid(&'static str),
}

impl SettingsError {
    /// The log text for this error. It names the kind and the key, never the file's content.
    pub fn describe(&self) -> String {
        match self {
            Self::Missing => "no settings file".to_string(),
            Self::TooLarge => "settings file is larger than 64 KiB".to_string(),
            Self::NotPlainFile => "settings path is not a plain file".to_string(),
            Self::Unreadable => "settings file could not be read".to_string(),
            Self::BadJson => "settings file is not valid JSON".to_string(),
            Self::WrongVersion => "settings file has an unsupported version".to_string(),
            Self::Invalid(key) => format!("settings value {key} is invalid"),
        }
    }

    /// Stable short kind for the effect's state file, never file content.
    pub fn kind(&self) -> String {
        match self {
            Self::Missing => "missing".to_string(),
            Self::TooLarge => "too_large".to_string(),
            Self::NotPlainFile => "not_plain_file".to_string(),
            Self::Unreadable => "unreadable".to_string(),
            Self::BadJson => "bad_json".to_string(),
            Self::WrongVersion => "wrong_version".to_string(),
            Self::Invalid(key) => format!("invalid:{key}"),
        }
    }
}

/// Plays nothing: the chain's state before any settings are accepted.
pub fn idle_params() -> LiveParams {
    LiveParams {
        version: LIVE_PARAMS_VERSION,
        process: false,
        correction: CorrectionSettings::none(),
        night: None,
        channel_delay_ms: [0.0, 0.0],
        bypassed: false,
        compare: false,
        auto_headroom: false,
        eq: GlobalEq::default(),
        compare_offset_db: 0.0,
        check: None,
        limiter_ceiling_dbfs: DEFAULT_LIMITER_CEILING_DBFS,
    }
}

#[derive(Deserialize)]
struct Header {
    version: u32,
}

/// Parses and validates settings bytes. The version is read first, so a file
/// from another format version is reported as such, not as a parse error.
pub fn parse(bytes: &[u8]) -> Result<LiveParams, SettingsError> {
    let header: Header = serde_json::from_slice(bytes).map_err(|_| SettingsError::BadJson)?;
    if header.version != LIVE_PARAMS_VERSION {
        return Err(SettingsError::WrongVersion);
    }
    let params: LiveParams = serde_json::from_slice(bytes).map_err(|_| SettingsError::BadJson)?;
    check_version(&params).map_err(|_| SettingsError::WrongVersion)?;
    validate(&params)?;
    Ok(params)
}

/// What changed on disk: the length and the modified time. A change in either
/// means the file is read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub(crate) len: u64,
    pub(crate) modified: Option<SystemTime>,
}

impl Stamp {
    /// Short tag of the file this stamp describes: its length and modified
    /// time in milliseconds since the Unix epoch, hexadecimal. Nothing from
    /// the file's content enters the state file.
    pub fn tag(self) -> String {
        let millis = self
            .modified
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |elapsed| elapsed.as_millis());
        format!("{:x}:{millis:x}", self.len)
    }
}

/// One output's settings file.
#[derive(Debug, Clone)]
pub struct FileSettings {
    path: PathBuf,
}

impl FileSettings {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The file name for the log, such as `live\{guid}.json`'s last part.
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    }

    /// The stamp of the file as it is now, or `None` when it is missing or cannot be seen.
    pub fn stamp(&self) -> Option<Stamp> {
        let meta = fs::symlink_metadata(&self.path).ok()?;
        Some(Stamp {
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }

    /// Reads and validates the file. It is opened read-only and never through a link.
    pub fn read(&self) -> Result<LiveParams, SettingsError> {
        let meta = match fs::symlink_metadata(&self.path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(SettingsError::Missing)
            }
            Err(_) => return Err(SettingsError::Unreadable),
        };
        if !is_plain_file(&meta) {
            return Err(SettingsError::NotPlainFile);
        }
        if meta.len() > MAX_SETTINGS_BYTES {
            return Err(SettingsError::TooLarge);
        }
        let file = open_read(&self.path).map_err(|_| SettingsError::Unreadable)?;
        let opened = file.metadata().map_err(|_| SettingsError::Unreadable)?;
        if !is_plain_file(&opened) {
            return Err(SettingsError::NotPlainFile);
        }
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| SettingsError::Unreadable)?;
        if bytes.len() as u64 > MAX_SETTINGS_BYTES {
            return Err(SettingsError::TooLarge);
        }
        parse(&bytes)
    }
}
