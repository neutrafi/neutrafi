//! The small state file the effect DLL writes for one output, next to `live\`.
//! The DLL writes it with whole-file replacement; the app reads it to know
//! what the effect is really doing, instead of trusting that it wrote a file.

use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::time::SystemTime;

/// Format version of [`EffectState`]. A reader refuses any other version.
pub const STATE_VERSION: u32 = 1;
/// Largest state file accepted. The file is far smaller; anything bigger was
/// not written by the DLL.
pub const MAX_STATE_BYTES: usize = 1024;
/// Channel counts the effect corrects the front pair of. Any other count passes through.
pub const CORRECTED_CHANNELS: RangeInclusive<u32> = 2..=8;
/// Sample rates the effect can build its chain for. Any other rate passes through.
pub const CORRECTED_RATES: RangeInclusive<u32> = 8_000..=384_000;
/// Longest settings stamp the DLL writes, such as `12a3:18f2c0d1`.
pub const MAX_STAMP_LEN: usize = 48;
/// Longest settings error kind, such as `bad_json` or `invalid:eq`.
pub const MAX_ERROR_LEN: usize = 64;
/// Longest fault text.
pub const MAX_FAULT_LEN: usize = 128;

/// Short tag of a settings file: its length and modified time in milliseconds
/// since the Unix epoch, hexadecimal. The effect reports the file it read with
/// it, and the app compares it with the file on disk.
pub fn settings_tag(len: u64, modified: Option<SystemTime>) -> String {
    let millis = modified
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_millis());
    format!("{len:x}:{millis:x}")
}

/// Whether the DLL accepted the settings file it last read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingsStatus {
    /// No settings file has been read yet.
    #[default]
    None,
    /// The last settings file passed validation.
    Accepted,
    /// The last settings file was refused; `settings_error` says why.
    Refused,
}

/// What one endpoint's effect reports. All fields are plain data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectState {
    pub version: u32,
    /// True between LockForProcess and UnlockForProcess.
    pub locked: bool,
    /// True while the chain processes audio (settings accepted, app running, no fault).
    pub processing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u16>,
    /// Most frames one block can hold, from LockForProcess.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_frames: Option<u32>,
    #[serde(default)]
    pub settings: SettingsStatus,
    /// Short tag of the settings file the settings came from (length and modified time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_stamp: Option<String>,
    /// Kind of refusal, never file content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_error: Option<String>,
    /// Set when the audio path faulted and passes sound through until restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<String>,
    /// Blocks the limiter/clip counter has seen since the stream locked.
    #[serde(default)]
    pub clips: u32,
}

impl EffectState {
    /// The state before the effect locks: intentionally empty.
    pub fn unlocked() -> Self {
        Self {
            version: STATE_VERSION,
            locked: false,
            processing: false,
            sample_rate: None,
            channels: None,
            block_frames: None,
            settings: SettingsStatus::None,
            settings_stamp: None,
            settings_error: None,
            fault: None,
            clips: 0,
        }
    }

    /// Stable JSON bytes for the state file. Fails if the state is invalid or
    /// does not fit [`MAX_STATE_BYTES`].
    pub fn to_bytes(&self) -> Result<Vec<u8>, StateError> {
        validate_state(self)?;
        let bytes = serde_json::to_vec(self).map_err(|_| StateError::BadJson)?;
        if bytes.len() > MAX_STATE_BYTES {
            return Err(StateError::TooLarge);
        }
        Ok(bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateError {
    TooLarge,
    BadJson,
    WrongVersion,
    Invalid(&'static str),
}

impl StateError {
    /// Log text; names the kind and field, never content.
    pub fn describe(self) -> String {
        match self {
            Self::TooLarge => "state file is larger than 1 KiB".to_string(),
            Self::BadJson => "state file is not valid JSON".to_string(),
            Self::WrongVersion => "state file has an unsupported version".to_string(),
            Self::Invalid(field) => format!("state value {field} is invalid"),
        }
    }
}

/// Parses and checks state bytes from disk. Another process can write the
/// file, so every number and string is bounded.
pub fn parse_state(bytes: &[u8]) -> Result<EffectState, StateError> {
    if bytes.len() > MAX_STATE_BYTES {
        return Err(StateError::TooLarge);
    }
    let state: EffectState = serde_json::from_slice(bytes).map_err(|_| StateError::BadJson)?;
    validate_state(&state)?;
    Ok(state)
}

/// Checks every field of a state value.
pub fn validate_state(state: &EffectState) -> Result<(), StateError> {
    if state.version != STATE_VERSION {
        return Err(StateError::WrongVersion);
    }
    if state.processing && !state.locked {
        return Err(StateError::Invalid("processing"));
    }
    if let Some(rate) = state.sample_rate {
        if !CORRECTED_RATES.contains(&rate) {
            return Err(StateError::Invalid("sampleRate"));
        }
    }
    if let Some(channels) = state.channels {
        if !(1..=32).contains(&channels) {
            return Err(StateError::Invalid("channels"));
        }
    }
    if let Some(frames) = state.block_frames {
        if !(1..=65_536).contains(&frames) {
            return Err(StateError::Invalid("blockFrames"));
        }
    }
    if let Some(stamp) = &state.settings_stamp {
        if stamp.is_empty()
            || stamp.len() > MAX_STAMP_LEN
            || !stamp
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'-' | b'_'))
        {
            return Err(StateError::Invalid("settingsStamp"));
        }
    }
    if let Some(error) = &state.settings_error {
        if error.is_empty()
            || error.len() > MAX_ERROR_LEN
            || !error
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'-' | b'_'))
        {
            return Err(StateError::Invalid("settingsError"));
        }
    }
    if let Some(fault) = &state.fault {
        if fault.is_empty()
            || fault.len() > MAX_FAULT_LEN
            || !fault.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        {
            return Err(StateError::Invalid("fault"));
        }
    }
    // Serialised size is checked again so a hand-edited float-like or huge
    // unicode string cannot grow beyond the read bound.
    if serde_json::to_vec(state).map_or(true, |bytes| bytes.len() > MAX_STATE_BYTES) {
        return Err(StateError::TooLarge);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> EffectState {
        EffectState {
            version: STATE_VERSION,
            locked: true,
            processing: true,
            sample_rate: Some(48_000),
            channels: Some(2),
            block_frames: Some(1_024),
            settings: SettingsStatus::Accepted,
            settings_stamp: Some("1a2:1f4c3d2e".to_string()),
            settings_error: None,
            fault: None,
            clips: 7,
        }
    }

    #[test]
    fn a_state_round_trips_within_the_limit() {
        let original = state();
        let bytes = original.to_bytes().expect("bytes");
        assert!(bytes.len() <= MAX_STATE_BYTES);
        assert_eq!(parse_state(&bytes), Ok(original));
    }

    #[test]
    fn unlocked_state_round_trips() {
        let bytes = EffectState::unlocked().to_bytes().expect("bytes");
        assert_eq!(parse_state(&bytes), Ok(EffectState::unlocked()));
    }

    #[test]
    fn oversized_bytes_and_too_many_fields_are_refused() {
        assert_eq!(
            parse_state(&vec![b' '; MAX_STATE_BYTES + 1]),
            Err(StateError::TooLarge)
        );
        let mut big = state();
        big.settings_error = Some("a".repeat(MAX_ERROR_LEN + 1));
        assert_eq!(big.to_bytes(), Err(StateError::Invalid("settingsError")));
        assert_eq!(
            validate_state(&big),
            Err(StateError::Invalid("settingsError"))
        );
        let mut huge = state();
        huge.fault = Some("x".repeat(MAX_FAULT_LEN));
        huge.settings_error = Some("a".repeat(MAX_ERROR_LEN));
        huge.settings_stamp = Some("b".repeat(MAX_STAMP_LEN));
        assert!(huge.to_bytes().is_ok());
        let mut text = serde_json::to_string(&state()).unwrap();
        while text.len() <= MAX_STATE_BYTES {
            text.push(' ');
        }
        assert_eq!(parse_state(text.as_bytes()), Err(StateError::TooLarge));
    }

    #[test]
    fn bad_json_and_wrong_version_are_refused() {
        assert_eq!(parse_state(b"{"), Err(StateError::BadJson));
        let text = serde_json::to_string(&state())
            .unwrap()
            .replace("\"version\":1", "\"version\":2");
        assert_eq!(parse_state(text.as_bytes()), Err(StateError::WrongVersion));
    }

    #[test]
    fn out_of_range_numbers_are_refused() {
        for (field, change) in [
            (
                "sampleRate",
                Box::new(|s: &mut EffectState| s.sample_rate = Some(1_000))
                    as Box<dyn Fn(&mut EffectState)>,
            ),
            (
                "channels",
                Box::new(|s: &mut EffectState| s.channels = Some(0)),
            ),
            (
                "blockFrames",
                Box::new(|s: &mut EffectState| s.block_frames = Some(0)),
            ),
            (
                "processing",
                Box::new(|s: &mut EffectState| s.locked = false),
            ),
        ] {
            let mut bad = state();
            change(&mut bad);
            assert_eq!(
                validate_state(&bad),
                Err(StateError::Invalid(field)),
                "{field}"
            );
        }
    }

    #[test]
    fn text_fields_refuse_markup_and_long_content() {
        let mut bad = state();
        bad.settings_stamp = Some("a/b".to_string());
        assert_eq!(
            validate_state(&bad),
            Err(StateError::Invalid("settingsStamp"))
        );
        bad = state();
        bad.settings_error = Some("x".repeat(MAX_ERROR_LEN + 1));
        assert_eq!(
            validate_state(&bad),
            Err(StateError::Invalid("settingsError"))
        );
        bad = state();
        bad.fault = Some("bad\ncontent".to_string());
        assert_eq!(validate_state(&bad), Err(StateError::Invalid("fault")));
    }
}
