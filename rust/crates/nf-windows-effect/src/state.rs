//! The effect's state file sink, `state\<endpoint key>.json`. The worker writes
//! it whole with a temporary file and replacement, and only when the state
//! changed. Never called from `APOProcess`.

use nf_audio_windows::atomic::write_atomic;
use nf_audio_windows::ids::effect_state_path;
use nf_audio_windows::state::EffectState;
use std::path::PathBuf;

/// Where the worker reports state. Tests substitute a recorder.
pub trait StateSink: Send {
    fn write_state(&mut self, state: &EffectState) -> Result<(), String>;
}

/// One output's state file in the effect data folder.
pub struct FileStateSink {
    path: PathBuf,
}

impl FileStateSink {
    pub fn new(data_dir: &std::path::Path, key: &str) -> Self {
        Self {
            path: effect_state_path(data_dir, key),
        }
    }
}

impl StateSink for FileStateSink {
    fn write_state(&mut self, state: &EffectState) -> Result<(), String> {
        let bytes = state.to_bytes().map_err(|error| error.describe())?;
        write_atomic(&self.path, &bytes).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::TempDir;
    use nf_audio_windows::state::{parse_state, SettingsStatus, STATE_VERSION};

    #[test]
    fn writes_one_whole_state_file() {
        let dir = TempDir::new("state");
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).expect("state folder");
        let mut sink = FileStateSink::new(dir.path(), "{B0A636DC-770C-42BA-B8E9-E86BABF5C3F1}");
        let state = EffectState {
            version: STATE_VERSION,
            locked: true,
            processing: true,
            sample_rate: Some(48_000),
            channels: Some(2),
            block_frames: Some(512),
            settings: SettingsStatus::Accepted,
            settings_stamp: Some("10:ff".to_string()),
            settings_error: None,
            fault: None,
            clips: 2,
        };
        sink.write_state(&state).expect("write");
        let bytes = std::fs::read(state_dir.join("b0a636dc-770c-42ba-b8e9-e86babf5c3f1.json"))
            .expect("state file");
        assert_eq!(parse_state(&bytes), Ok(state));
        let names: Vec<_> = std::fs::read_dir(&state_dir)
            .expect("list")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(names.len(), 1, "no temporary file left behind: {names:?}");
    }
}
