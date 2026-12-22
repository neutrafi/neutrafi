//! Settings and state files of the Windows session. Writes are atomic (a
//! temporary file in the same folder, then replacement); reads enforce the
//! DLL's size bounds because another process can write the state file.

use nf_audio_windows::ids::{effect_state_path, live_lock_path, live_settings_path};
use nf_audio_windows::state::{parse_state, settings_tag, EffectState, MAX_STATE_BYTES};
use nf_live::LiveParams;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Largest settings file the DLL accepts.
pub const MAX_SETTINGS_BYTES: usize = 64 * 1024;

/// The settings JSON bytes for `params`, refused when larger than the DLL's limit.
pub fn settings_bytes(params: &LiveParams) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(params).map_err(|error| error.to_string())?;
    if bytes.len() > MAX_SETTINGS_BYTES {
        return Err(format!(
            "the correction settings are {} bytes, over the 64 KiB limit of the Windows effect",
            bytes.len()
        ));
    }
    Ok(bytes)
}

/// One output's three files, keyed by its endpoint GUID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputPaths {
    pub settings: PathBuf,
    pub lock: PathBuf,
    pub state: PathBuf,
}

impl OutputPaths {
    pub fn new(data_dir: &Path, endpoint_id: &str) -> Result<Self, String> {
        let guid = nf_audio_windows::ids::render_guid(endpoint_id)
            .ok_or_else(|| format!("`{endpoint_id}` is not a render output ID"))?;
        Ok(Self {
            settings: live_settings_path(data_dir, guid),
            lock: live_lock_path(data_dir, guid),
            state: effect_state_path(data_dir, guid),
        })
    }
}

/// The folder the effect of every output writes its state file to.
pub fn state_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("state")
}

/// Replaces the settings file in one step, creating its folder when missing.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let write = || {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        nf_audio_windows::atomic::write_atomic(path, bytes)
    };
    write().map_err(|error| error.to_string())
}

/// The tag of the settings file on disk, as the effect reports the file it read.
pub fn settings_stamp(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    Some(settings_tag(meta.len(), meta.modified().ok()))
}

/// Whether the settings file on disk asks the effect to process sound.
pub fn written_process(path: &Path) -> Option<bool> {
    let params: LiveParams = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    Some(params.process)
}

/// Reads and validates the state file. `Ok(None)` when it does not exist.
/// A link, oversized file or invalid content is an error naming no content.
pub fn read_state_file(path: &Path) -> Result<Option<EffectState>, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err("the state path is not a plain file".to_string());
    }
    if meta.len() > MAX_STATE_BYTES as u64 {
        return Err("the state file is larger than 1 KiB".to_string());
    }
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_STATE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > MAX_STATE_BYTES {
        return Err("the state file is larger than 1 KiB".to_string());
    }
    parse_state(&bytes)
        .map(Some)
        .map_err(|error| error.describe())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_audio_windows::ids::{endpoint_key, render_guid};
    use nf_audio_windows::state::{SettingsStatus, STATE_VERSION};
    use std::time::{SystemTime, UNIX_EPOCH};

    const ENDPOINT: &str = "{0.0.0.00000000}.{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}";

    fn temp(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "nf-windows-audio-{name}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn output_paths_follow_the_data_folder_and_key() {
        let dir = Path::new(r"C:\ProgramData\Neutrafi\effect");
        let paths = OutputPaths::new(dir, ENDPOINT).expect("paths");
        let guid = render_guid(ENDPOINT).expect("guid");
        let key = endpoint_key(guid);
        assert_eq!(paths.settings, dir.join("live").join(format!("{key}.json")));
        assert_eq!(paths.lock, dir.join("live").join(format!("{key}.lock")));
        assert_eq!(paths.state, dir.join("state").join(format!("{key}.json")));
        assert!(OutputPaths::new(dir, "not-an-output").is_err());
    }

    #[test]
    fn atomic_write_replaces_whole_content_and_leaves_no_temp() {
        let dir = temp("write");
        let path = dir.join("live.json");
        write_atomic(&path, b"first").expect("first");
        write_atomic(&path, b"second").expect("second");
        assert_eq!(fs::read(&path).expect("read"), b"second");
        assert_eq!(fs::read_dir(&dir).expect("list").count(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn state_reads_refuse_links_big_files_and_bad_content() {
        let dir = temp("state");
        let path = dir.join("state.json");
        assert_eq!(read_state_file(&path), Ok(None));

        let good = EffectState {
            version: STATE_VERSION,
            locked: true,
            processing: true,
            sample_rate: Some(48_000),
            channels: Some(2),
            block_frames: Some(512),
            settings: SettingsStatus::Accepted,
            settings_stamp: Some("a:0".to_string()),
            settings_error: None,
            fault: None,
            clips: 0,
        };
        fs::write(&path, good.to_bytes().expect("bytes")).expect("write");
        assert_eq!(read_state_file(&path), Ok(Some(good)));

        fs::write(&path, vec![b' '; MAX_STATE_BYTES + 1]).expect("write");
        assert!(read_state_file(&path).is_err());
        fs::write(&path, b"{").expect("write");
        assert!(read_state_file(&path).is_err());

        #[cfg(unix)]
        {
            let link = dir.join("link.json");
            std::os::unix::fs::symlink(&path, &link).expect("link");
            assert!(read_state_file(&link).is_err());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn oversized_settings_are_refused_before_writing() {
        let dir = temp("settings");
        let params = LiveParams {
            version: nf_live::LIVE_PARAMS_VERSION,
            process: true,
            correction: nf_correction::CorrectionSettings::none(),
            night: None,
            channel_delay_ms: [0.0, 0.0],
            bypassed: false,
            compare: false,
            auto_headroom: false,
            target: Vec::new(),
            eq: nf_eq::GlobalEq::default(),
            compare_offset_db: 0.0,
            check: None,
            limiter_ceiling_dbfs: nf_live::DEFAULT_LIMITER_CEILING_DBFS,
            route: nf_live::Route::default(),
        };
        let bytes = settings_bytes(&params).expect("bytes");
        assert!(bytes.len() <= MAX_SETTINGS_BYTES);
        let path = dir.join("live.json");
        write_atomic(&path, &bytes).expect("write");
        assert_eq!(fs::read(&path).expect("read"), bytes);
        let _ = fs::remove_dir_all(dir);
    }
}
