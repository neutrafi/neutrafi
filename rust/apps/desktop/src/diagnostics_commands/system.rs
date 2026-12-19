//! System information, time formatting and bundle path resolution.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Civil date from days since 1970-01-01 (proleptic Gregorian).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = (if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    }) / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    } as u32;
    let year = year_of_era as i64 + era * 400;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// `YYYY-MM-DDTHH:MM:SSZ` for a Unix timestamp in seconds.
pub(crate) fn iso_utc(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let seconds = unix_secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3_600,
        (seconds % 3_600) / 60,
        seconds % 60
    )
}

pub(super) fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

pub(super) fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

/// Turn the user's path into the zip file to write. `~/` expands to the home
/// folder; the path must be absolute, must not climb with `..`, and its folder
/// must already exist. A missing `.zip` extension is added.
pub(crate) fn resolve_bundle_path(path: &str, home: Option<&str>) -> Result<PathBuf, CommandError> {
    let trimmed = path.trim();
    let expanded = match (trimmed.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => format!("{}/{rest}", home.trim_end_matches('/')),
        (Some(_), None) => {
            return Err(CommandError::new(
                "report.path",
                "The home folder is not known, so ~ cannot be expanded.",
            ))
        }
        _ => trimmed.to_string(),
    };
    let mut file = PathBuf::from(&expanded);
    if !file.is_absolute() {
        return Err(CommandError::new(
            "report.path",
            "Enter an absolute path, for example ~/Documents/Neutrafi-report.zip.",
        ));
    }
    // The report stays in the folder the user picked; `..` could climb out.
    if file
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(CommandError::new(
            "report.path",
            "The report path cannot contain .. parts.",
        ));
    }
    if !expanded.to_ascii_lowercase().ends_with(".zip") {
        file = PathBuf::from(format!("{expanded}.zip"));
    }
    let name_ok = file
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.len() > ".zip".len());
    let parent_ok = file.parent().is_some_and(|parent| parent.is_dir());
    if !name_ok || !parent_ok {
        return Err(CommandError::new(
            "report.path",
            "The folder for the report must exist, and the file needs a name.",
        ));
    }
    Ok(file)
}

/// The OS family, version and architecture the report describes.
pub(crate) fn system_info() -> SystemInfo {
    let (platform, os_version) = os_details();
    SystemInfo {
        platform: platform.to_string(),
        os_version,
        arch: std::env::consts::ARCH.to_string(),
    }
}

#[cfg(target_os = "macos")]
fn os_details() -> (&'static str, String) {
    let version = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    ("macOS", version)
}

#[cfg(windows)]
fn os_details() -> (&'static str, String) {
    ("Windows", windows_version())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn os_details() -> (&'static str, String) {
    let text = fs::read_to_string("/etc/os-release").unwrap_or_default();
    (
        "Linux",
        parse_os_release(&text).unwrap_or_else(|| "unknown".to_string()),
    )
}

/// The `PRETTY_NAME` of an os-release file, else `NAME` and `VERSION_ID`.
// Only the Linux branch of `os_details` calls this; the unit tests cover it everywhere.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
pub(crate) fn parse_os_release(text: &str) -> Option<String> {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let rest = line.strip_prefix(key)?.strip_prefix('=')?;
            let unquoted = rest.trim().trim_matches(|c| c == '"' || c == '\'');
            (!unquoted.is_empty()).then(|| unquoted.to_string())
        })
    };
    value("PRETTY_NAME").or_else(|| match (value("NAME"), value("VERSION_ID")) {
        (Some(name), Some(version)) => Some(format!("{name} {version}")),
        (Some(name), None) => Some(name),
        _ => None,
    })
}

/// `11 24H2 (build 26100)` from the registry. Windows 11 starts at build 22000.
#[cfg(windows)]
fn windows_version() -> String {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key: Vec<u16> = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"
        .encode_utf16()
        .chain([0])
        .collect();
    let read = |name: &str| -> Option<String> {
        let value: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut len: u32 = 0;
        // SAFETY: the key and value names are NUL-terminated; a null data
        // pointer asks only for the size in bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                null_mut(),
                &mut len,
            )
        };
        if status != 0 || len < 2 {
            return None;
        }
        let mut buffer = vec![0u16; (len as usize).div_ceil(2)];
        // SAFETY: the buffer holds `len` bytes, the size the first call reported.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if status != 0 {
            return None;
        }
        let text = String::from_utf16_lossy(&buffer);
        let text = text.trim_end_matches('\0').trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    let build = read("CurrentBuild").unwrap_or_else(|| "unknown".to_string());
    let release = read("DisplayVersion")
        .or_else(|| read("ReleaseId"))
        .unwrap_or_default();
    let major = match build.parse::<u32>() {
        Ok(number) if number >= 22_000 => "11",
        _ => "10",
    };
    if release.is_empty() {
        format!("{major} (build {build})")
    } else {
        format!("{major} {release} (build {build})")
    }
}
