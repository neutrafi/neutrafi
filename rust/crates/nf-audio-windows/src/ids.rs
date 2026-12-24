//! Fixed identifiers, registry key names and the data-folder layout. Pure data,
//! built on every platform so the tests run on Linux.

use std::path::{Path, PathBuf};

/// The endpoint effect: does the correction.
pub const ENDPOINT_EFFECT_CLSID: &str = "{6352742C-3C92-4D21-8B7A-0676F34A422B}";
/// Pass-through stream host, so the maker's stream effects can run in place later.
pub const STREAM_HOST_CLSID: &str = "{9EAC4346-BB63-4731-A8F8-836C55A74952}";
/// Pass-through mode host, so the maker's mode effects can run in place later.
pub const MODE_HOST_CLSID: &str = "{853FDDD6-BED3-4200-9ED8-086A16C79854}";

/// Windows' default processing mode. The lab wrote it to the mode keys.
pub const DEFAULT_PROCESSING_MODE: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";
pub const ZERO_GUID: &str = "{00000000-0000-0000-0000-000000000000}";
pub const APO_INTERFACE: &str = "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}";

/// Effect property set of an endpoint's FxProperties key. Each index is one list or value.
pub const EFFECT_SET: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}";
/// Processing-mode property set. Index 5, 6 and 7 match the stream, mode and endpoint lists.
pub const MODE_SET: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b}";

/// Windows' "Audio enhancements" switch of one endpoint, in its FxProperties: a DWORD that is not
/// 0 means off. A missing value means on. Off does not prove that no effect runs: Windows 11 25H2
/// (26200.8037) still loaded our endpoint effect, which corrected as before.
pub const DISABLE_EFFECTS: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";

pub const DLL_NAME: &str = "NeutrafiEffect.dll";
/// Prefix of every versioned copy of the DLL in the effect folder.
pub const VERSIONED_DLL_PREFIX: &str = "NeutrafiEffect-";
/// Services stopped and started together. `audiosrv` hosts `audiodg.exe`, which loads the DLL.
pub const AUDIO_SERVICES: [&str; 2] = ["AudioEndpointBuilder", "audiosrv"];

/// Index suffixes inside `EFFECT_SET`.
pub mod index {
    pub const ZERO: u32 = 0;
    pub const LEGACY_STREAM: u32 = 1;
    pub const LEGACY_MODE: u32 = 2;
    pub const SINGLE_STREAM: u32 = 5;
    pub const SINGLE_MODE: u32 = 6;
    pub const SINGLE_ENDPOINT: u32 = 7;
    pub const COMPOSITE_STREAM: u32 = 13;
    pub const COMPOSITE_MODE: u32 = 14;
    pub const COMPOSITE_ENDPOINT: u32 = 15;
    pub const OFFLOAD_FIRST: u32 = 19;
    pub const OFFLOAD_SECOND: u32 = 20;
}

const RENDER_ROOT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render";
const CAPTURE_ROOT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture";
const CLSID_ROOT: &str = r"SOFTWARE\Classes\CLSID";
const APO_ROOT: &str = r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects";
/// Render endpoint IDs start with this; the GUID after it names the registry key.
const RENDER_ID_PREFIX: &str = "{0.0.0.00000000}.";
const CAPTURE_ID_PREFIX: &str = "{0.0.1.00000000}.";

/// The three registered effect CLSIDs with their display names.
pub const EFFECT_CLSIDS: [(&str, &str); 3] = [
    (ENDPOINT_EFFECT_CLSID, "Neutrafi endpoint effect"),
    (STREAM_HOST_CLSID, "Neutrafi stream host"),
    (MODE_HOST_CLSID, "Neutrafi mode host"),
];

/// `EFFECT_SET,<index>`, for example `{d04e05a6-...},15`.
pub fn effect_value(index: u32) -> String {
    format!("{EFFECT_SET},{index}")
}

/// `MODE_SET,<index>`, for example `{d3993a3f-...},5`.
pub fn mode_value(index: u32) -> String {
    format!("{MODE_SET},{index}")
}

/// Registry key of one output's FxProperties, relative to HKLM.
pub fn fx_key(endpoint_guid: &str) -> String {
    format!(r"{RENDER_ROOT}\{endpoint_guid}\FxProperties")
}

/// The FxProperties key of an output or a microphone, or `None` for any other ID. Read only:
/// setup changes outputs alone, see [`render_guid`].
pub fn endpoint_fx_key(endpoint_id: &str) -> Option<String> {
    if let Some(guid) = render_guid(endpoint_id) {
        return Some(fx_key(guid));
    }
    let guid = endpoint_id.strip_prefix(CAPTURE_ID_PREFIX)?;
    is_guid(guid).then(|| format!(r"{CAPTURE_ROOT}\{guid}\FxProperties"))
}

pub fn clsid_key(clsid: &str) -> String {
    format!(r"{CLSID_ROOT}\{clsid}")
}

pub fn inproc_key(clsid: &str) -> String {
    format!(r"{}\InprocServer32", clsid_key(clsid))
}

pub fn apo_key(clsid: &str) -> String {
    format!(r"{APO_ROOT}\{clsid}")
}

/// The endpoint GUID inside a render endpoint ID, such as `{b0a6...}`.
/// Returns `None` for any other ID, so a bad `--output` value never reaches a key path.
pub fn render_guid(endpoint_id: &str) -> Option<&str> {
    let guid = endpoint_id.strip_prefix(RENDER_ID_PREFIX)?;
    is_guid(guid).then_some(guid)
}

fn is_guid(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 38 || bytes[0] != b'{' || bytes[37] != b'}' {
        return false;
    }
    bytes[1..37].iter().enumerate().all(|(i, &byte)| match i {
        8 | 13 | 18 | 23 => byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    })
}

/// Name of a versioned DLL copy, such as `NeutrafiEffect-0.1.0.dll`.
pub fn is_versioned_copy(file_name: &str) -> bool {
    file_name.starts_with(VERSIONED_DLL_PREFIX) && file_name.ends_with(".dll")
}

/// Where the effect's files live for one app version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectPaths {
    /// Folder of the installed `neutrafi.exe`.
    pub install_dir: PathBuf,
    /// `%ProgramData%\Neutrafi\effect`.
    pub data_dir: PathBuf,
    pub version: String,
}

impl EffectPaths {
    pub fn new(install_dir: &Path, program_data: &Path, version: &str) -> Self {
        Self {
            install_dir: install_dir.to_path_buf(),
            data_dir: effect_data_dir(program_data),
            version: version.to_string(),
        }
    }

    /// `%ProgramData%\Neutrafi`, which holds nothing but the data folder.
    pub fn root_dir(&self) -> &Path {
        self.data_dir.parent().unwrap_or(&self.data_dir)
    }

    /// The DLL the installer copies in. A build step produces it.
    pub fn dll_source(&self) -> PathBuf {
        self.effect_dir().join(DLL_NAME)
    }

    pub fn effect_dir(&self) -> PathBuf {
        self.install_dir.join("effect")
    }

    /// The copy this version registers. Audio keeps a loaded DLL locked, so each version has its own file.
    pub fn registered_dll(&self) -> PathBuf {
        self.effect_dir().join(self.registered_file_name())
    }

    pub fn registered_file_name(&self) -> String {
        format!("{VERSIONED_DLL_PREFIX}{}.dll", self.version)
    }

    /// Per-output settings files the app writes (a later task).
    pub fn live_dir(&self) -> PathBuf {
        self.data_dir.join("live")
    }

    /// One backup JSON per output.
    pub fn backup_dir(&self) -> PathBuf {
        self.data_dir.join("backup")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    /// Per-output state files the effect DLL writes; created by setup.
    pub fn state_dir(&self) -> PathBuf {
        self.data_dir.join("state")
    }

    pub fn log_file(&self) -> PathBuf {
        self.logs_dir().join("setup.log")
    }

    /// Backup file of one output, named by its GUID without braces.
    pub fn backup_file(&self, endpoint_guid: &str) -> PathBuf {
        self.backup_dir()
            .join(format!("{}.json", endpoint_key(endpoint_guid)))
    }
}

/// File name stem of one output's files: its GUID, lower case, without braces.
pub fn endpoint_key(endpoint_guid: &str) -> String {
    endpoint_guid.trim_matches(['{', '}']).to_ascii_lowercase()
}

/// `%ProgramData%\Neutrafi\effect` for the given ProgramData folder. The effect DLL
/// has no install folder of its own, so it starts from this.
pub fn effect_data_dir(program_data: &Path) -> PathBuf {
    program_data.join("Neutrafi").join("effect")
}

/// The settings file the app writes for one output. The DLL only reads it.
pub fn live_settings_path(data_dir: &Path, endpoint_guid: &str) -> PathBuf {
    data_dir
        .join("live")
        .join(format!("{}.json", endpoint_key(endpoint_guid)))
}

/// The lock file the app holds open for writing, without write sharing, while it runs.
pub fn live_lock_path(data_dir: &Path, endpoint_guid: &str) -> PathBuf {
    data_dir
        .join("live")
        .join(format!("{}.lock", endpoint_key(endpoint_guid)))
}

/// The state file the effect DLL writes for one output. The app only reads it.
pub fn effect_state_path(data_dir: &Path, endpoint_guid: &str) -> PathBuf {
    data_dir
        .join("state")
        .join(format!("{}.json", endpoint_key(endpoint_guid)))
}

/// The DLL's own log, next to the setup log.
pub fn effect_log_path(data_dir: &Path) -> PathBuf {
    data_dir.join("logs").join("effect.log")
}

#[cfg(test)]
#[path = "ids_tests.rs"]
mod tests;
