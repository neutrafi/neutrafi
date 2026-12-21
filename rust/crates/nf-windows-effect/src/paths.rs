//! Where the DLL's files are: `%ProgramData%\Neutrafi\effect`. Tests redirect
//! the folder with `NF_EFFECT_TEST_DATA_DIR`; that variable is read only in test
//! builds, so the installed DLL cannot be pointed elsewhere.

use std::path::PathBuf;

/// The ProgramData folder when the variable is missing, as on every stock install.
const DEFAULT_PROGRAM_DATA: &str = r"C:\ProgramData";

pub fn data_dir() -> PathBuf {
    if let Some(dir) = test_override() {
        return dir;
    }
    let program_data = std::env::var_os("ProgramData")
        .map_or_else(|| PathBuf::from(DEFAULT_PROGRAM_DATA), PathBuf::from);
    nf_audio_windows::ids::effect_data_dir(&program_data)
}

#[cfg(test)]
fn test_override() -> Option<PathBuf> {
    std::env::var_os("NF_EFFECT_TEST_DATA_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

#[cfg(not(test))]
fn test_override() -> Option<PathBuf> {
    None
}
