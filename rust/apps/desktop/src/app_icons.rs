//! Application icons for the per-app rows.
//!
//! `app_icon(identifier)` returns a PNG or SVG data URL for the app's real
//! icon, or `None`. The identifier is what `AudioProcess::bundle_id` holds:
//! a bundle id on macOS, an executable name on Windows, and a desktop-entry
//! file name, program name or application name on Linux. `name` is the row's
//! name, a second chance on Linux, where Chrome's stream only says `chrome`.
//! Lookup runs off the window thread; macOS calls AppKit on the main thread, as
//! AppKit requires.

use base64::Engine;
#[cfg(any(target_os = "windows", test))]
use std::path::Path;
use tauri::AppHandle;
#[cfg(target_os = "windows")]
use tauri::Manager;

/// Longest identifier accepted from the UI.
const MAX_IDENTIFIER: usize = 256;
/// Largest icon file read, in bytes.
#[cfg(any(target_os = "linux", target_os = "windows", test))]
const MAX_ICON_BYTES: u64 = 1024 * 1024;

#[tauri::command]
pub async fn app_icon(identifier: String, name: String, app: AppHandle) -> Option<String> {
    if identifier.is_empty() || identifier.len() > MAX_IDENTIFIER || identifier.contains('\0') {
        return None;
    }
    let _ = (&app, &name);

    #[cfg(target_os = "macos")]
    {
        return mac_lookup(&app, identifier).await;
    }

    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            let paths = linux::LinuxPaths::from_env();
            linux::linux_lookup(&identifier, &paths).or_else(|| linux::linux_lookup(&name, &paths))
        })
        .await
        .ok()
        .flatten()
    }

    #[cfg(target_os = "windows")]
    {
        let data_dir = app.path().app_data_dir().ok();
        tauri::async_runtime::spawn_blocking(move || {
            windows_lookup(&identifier, data_dir.as_deref())
        })
        .await
        .ok()
        .flatten()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

#[cfg(any(target_os = "macos", test))]
/// Bundle ids to try, longest first, stopping at two parts. Audio for
/// `com.google.Chrome.helper` can belong to Chrome itself.
fn bundle_id_candidates(identifier: &str) -> Vec<String> {
    let parts: Vec<&str> = identifier.split('.').collect();
    if parts.len() < 2 {
        return vec![identifier.to_string()];
    }
    (2..=parts.len())
        .rev()
        .map(|end| parts[..end].join("."))
        .collect()
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
fn png_data_url(bytes: &[u8]) -> String {
    data_url("image/png", bytes)
}

/// A tiny PNG encoder (RGBA, stored zlib blocks) so the Windows path needs no
/// image crate. Only used for the 64 px program icon.
#[cfg(any(target_os = "windows", test))]
fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row = width as usize * 4;
    let mut raw = Vec::with_capacity((row + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * row..(y + 1) * row]);
    }

    let mut zlib = vec![0x78, 0x01];
    for (index, chunk) in raw.chunks(65535).enumerate() {
        let last = index + 1 == raw.chunks(65535).len();
        zlib.push(u8::from(last));
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &header);
    png_chunk(&mut out, b"IDAT", &zlib);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(any(target_os = "windows", test))]
fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

#[cfg(any(target_os = "windows", test))]
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(any(target_os = "windows", test))]
fn adler32(bytes: &[u8]) -> u32 {
    let mut a = 1_u32;
    let mut b = 0_u32;
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

/// File name inside `app-icons/`; a hash keeps the identifier out of paths.
#[cfg(any(target_os = "windows", test))]
fn cache_file_name(identifier: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(identifier.as_bytes());
    format!(
        "{}.png",
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

// ---------------------------------------------------------------------------
// Linux: XDG desktop entry and icon theme lookup
// ---------------------------------------------------------------------------

#[cfg(any(target_os = "linux", test))]
mod linux {
    use super::{data_url, MAX_ICON_BYTES};
    use std::path::{Path, PathBuf};

    #[derive(Debug, Clone, Default)]
    pub(super) struct LinuxPaths {
        pub(super) applications: Vec<PathBuf>,
        pub(super) icons: Vec<PathBuf>,
        pub(super) pixmaps: Vec<PathBuf>,
    }

    impl LinuxPaths {
        #[cfg(target_os = "linux")]
        pub(super) fn from_env() -> Self {
            Self::from_values(
                std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
                std::env::var("XDG_DATA_DIRS").ok(),
                std::env::var_os("HOME").map(PathBuf::from),
            )
        }

        pub(super) fn from_values(
            data_home: Option<PathBuf>,
            data_dirs: Option<String>,
            home: Option<PathBuf>,
        ) -> Self {
            let data_home = data_home.unwrap_or_else(|| {
                home.as_ref()
                    .map(|home| home.join(".local/share"))
                    .unwrap_or_else(|| PathBuf::from("/"))
            });
            let mut roots = vec![data_home.clone()];
            match data_dirs {
                Some(value) if !value.is_empty() => roots.extend(
                    value
                        .split(':')
                        .filter(|part| !part.is_empty())
                        .map(PathBuf::from),
                ),
                _ => roots.extend(["/usr/local/share", "/usr/share"].map(PathBuf::from)),
            }
            roots.push(data_home.join("flatpak/exports/share"));
            roots.push(PathBuf::from("/var/lib/flatpak/exports/share"));

            let below = |folder: &str| roots.iter().map(|root| root.join(folder)).collect();
            let applications = below("applications");
            let mut icons: Vec<PathBuf> = below("icons");
            icons.extend(home.map(|home| home.join(".icons")));
            let pixmaps = below("pixmaps");

            Self {
                applications,
                icons,
                pixmaps,
            }
        }
    }

    #[derive(Debug, Default)]
    struct DesktopEntry {
        name: Option<String>,
        icon: Option<String>,
        exec: Option<String>,
        startup_wm_class: Option<String>,
    }

    fn parse_desktop_entry(text: &str) -> Option<DesktopEntry> {
        let mut entry = DesktopEntry::default();
        let mut in_main = false;
        let mut seen_main = false;
        for raw in text.lines() {
            let line = raw.trim();
            if line.starts_with('[') && line.ends_with(']') {
                let group = &line[1..line.len() - 1];
                if group == "Desktop Entry" && !seen_main {
                    in_main = true;
                    seen_main = true;
                } else {
                    in_main = false;
                }
                continue;
            }
            if !in_main || line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "Name" => entry.name = Some(value.to_string()),
                "Icon" => entry.icon = Some(value.to_string()),
                "Exec" => entry.exec = Some(value.to_string()),
                "StartupWMClass" => entry.startup_wm_class = Some(value.to_string()),
                _ => {}
            }
        }
        seen_main.then_some(entry)
    }

    fn split_exec(exec: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        let mut current = String::new();
        let mut chars = exec.chars().peekable();
        let mut single = false;
        let mut double = false;
        let mut started = false;
        while let Some(character) = chars.next() {
            match character {
                '\\' if single => current.push(character),
                '\\' if double => match chars.peek().copied() {
                    Some(next) if matches!(next, '"' | '\\' | '`' | '$') => {
                        current.push(chars.next().unwrap_or(next));
                        started = true;
                    }
                    Some(_) => current.push('\\'),
                    None => current.push('\\'),
                },
                '\\' => match chars.next() {
                    Some(next) => {
                        current.push(next);
                        started = true;
                    }
                    None => current.push('\\'),
                },
                '\'' if !double => {
                    single = !single;
                    started = true;
                }
                '"' if !single => {
                    double = !double;
                    started = true;
                }
                c if c.is_whitespace() && !single && !double => {
                    if started || !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                c => {
                    current.push(c);
                    started = true;
                }
            }
        }
        if started || !current.is_empty() {
            tokens.push(current);
        }
        tokens
    }

    fn basename(token: &str) -> &str {
        token.rsplit('/').next().unwrap_or(token)
    }

    fn exec_program(exec: &str) -> Option<String> {
        let tokens = split_exec(exec);
        let mut index = 0;
        if tokens
            .get(index)
            .is_some_and(|token| basename(token) == "env")
        {
            index += 1;
            while let Some(token) = tokens.get(index) {
                if token == "--" {
                    index += 1;
                    break;
                }
                if token == "-u" || token == "-C" || token == "--chdir" || token == "--unset" {
                    index += 2;
                    continue;
                }
                if token.starts_with('-') || (token.contains('=') && !token.starts_with('/')) {
                    index += 1;
                    continue;
                }
                break;
            }
        }
        let program = tokens.get(index)?;
        if basename(program) == "flatpak" {
            let mut probe = index + 1;
            while let Some(token) = tokens.get(probe) {
                if let Some(command) = token.strip_prefix("--command=") {
                    return Some(basename(command).to_string());
                }
                if token == "--command" {
                    return tokens
                        .get(probe + 1)
                        .map(|value| basename(value).to_string());
                }
                probe += 1;
            }
            return None;
        }
        Some(basename(program).to_string())
    }

    fn find_desktop_entry(identifier: &str, paths: &LinuxPaths) -> Option<String> {
        let wanted = identifier.to_lowercase();
        let mut best: Option<(u8, Option<String>)> = None;
        for dir in &paths.applications {
            let Ok(reader) = std::fs::read_dir(dir) else {
                continue;
            };
            let mut files: Vec<PathBuf> = reader
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("desktop"))
                })
                .collect();
            files.sort();
            for path in files {
                let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                let Ok(metadata) = std::fs::metadata(&path) else {
                    continue;
                };
                if !metadata.is_file() || metadata.len() > MAX_ICON_BYTES {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Some(entry) = parse_desktop_entry(&text) else {
                    continue;
                };
                let program = entry.exec.as_deref().and_then(exec_program);
                let tier = if stem.to_lowercase() == wanted {
                    1
                } else if entry
                    .startup_wm_class
                    .as_deref()
                    .is_some_and(|value| value.to_lowercase() == wanted)
                {
                    2
                } else if program
                    .as_deref()
                    .is_some_and(|value| value.to_lowercase() == wanted)
                {
                    3
                } else if entry
                    .name
                    .as_deref()
                    .is_some_and(|value| value.to_lowercase() == wanted)
                {
                    4
                } else {
                    continue;
                };
                if best.as_ref().is_none_or(|(rank, _)| tier < *rank) {
                    best = Some((tier, entry.icon));
                    if tier == 1 {
                        break;
                    }
                }
            }
        }
        best.and_then(|(_, icon)| icon)
    }

    fn icon_file_ok(path: &Path) -> bool {
        let Ok(metadata) = std::fs::metadata(path) else {
            return false;
        };
        metadata.is_file() && metadata.len() <= MAX_ICON_BYTES
    }

    fn icon_data_url_from_file(path: &Path) -> Option<String> {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())?
            .to_ascii_lowercase();
        let mime = match extension.as_str() {
            "png" => "image/png",
            "svg" => "image/svg+xml",
            _ => return None,
        };
        if !icon_file_ok(path) {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        if bytes.len() as u64 > MAX_ICON_BYTES {
            return None;
        }
        Some(data_url(mime, &bytes))
    }

    fn icon_candidates(dir: &Path, name: &str) -> Option<PathBuf> {
        let lower = name.to_ascii_lowercase();
        let mut names = Vec::new();
        if lower.ends_with(".png") || lower.ends_with(".svg") {
            names.push(name.to_string());
        } else {
            names.push(format!("{name}.png"));
            names.push(format!("{name}.svg"));
        }
        names
            .into_iter()
            .map(|file| dir.join(file))
            .find(|path| icon_file_ok(path))
    }

    fn parse_icon_size(dir_name: &str) -> Option<u32> {
        let (width, rest) = dir_name.split_once('x')?;
        let height = rest.split('@').next()?;
        let width = width.parse::<u32>().ok()?;
        let height = height.parse::<u32>().ok()?;
        (width == height && width > 0).then_some(width)
    }

    fn resolve_icon_value(value: &str, paths: &LinuxPaths) -> Option<String> {
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        let path = Path::new(value);
        if path.is_absolute() {
            return icon_data_url_from_file(path);
        }
        if value.contains('/') {
            return None;
        }

        let mut sized = std::collections::BTreeMap::<u32, PathBuf>::new();
        let mut scalable: Option<PathBuf> = None;
        for root in &paths.icons {
            let hicolor = root.join("hicolor");
            let Ok(entries) = std::fs::read_dir(&hicolor) else {
                continue;
            };
            for entry in entries.flatten() {
                let Some(dir_name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let directory = entry.path();
                if dir_name == "scalable" {
                    if scalable.is_none() {
                        scalable = icon_candidates(&directory.join("apps"), value);
                    }
                    continue;
                }
                let Some(size) = parse_icon_size(&dir_name) else {
                    continue;
                };
                if let Some(candidate) = icon_candidates(&directory.join("apps"), value) {
                    sized.entry(size).or_insert(candidate);
                }
            }
        }
        let found = sized
            .range(64..)
            .next()
            .map(|(_, path)| path.clone())
            .or(scalable)
            .or_else(|| sized.iter().next_back().map(|(_, path)| path.clone()))
            .or_else(|| {
                paths
                    .pixmaps
                    .iter()
                    .find_map(|dir| icon_candidates(dir, value))
            })?;
        icon_data_url_from_file(&found)
    }

    pub(super) fn linux_lookup(identifier: &str, paths: &LinuxPaths) -> Option<String> {
        let icon = find_desktop_entry(identifier, paths)?;
        resolve_icon_value(&icon, paths)
    }
}

// ---------------------------------------------------------------------------
// macOS: AppKit shim
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
extern "C" {
    fn nf_app_icon_png(bundle_id: *const std::ffi::c_char, out_len: *mut usize) -> *mut u8;
    fn nf_app_icon_free(pointer: *mut std::ffi::c_void);
}

#[cfg(target_os = "macos")]
fn mac_icon_png(identifier: &str) -> Option<Vec<u8>> {
    for candidate in bundle_id_candidates(identifier) {
        let Ok(candidate) = std::ffi::CString::new(candidate) else {
            continue;
        };
        let mut len = 0_usize;
        // SAFETY: `candidate` is a NUL-terminated CString that lives past the call. `len` is a
        // local that the shim sets only when it returns a buffer. A non-null pointer is a malloc'd
        // buffer that must go back through nf_app_icon_free.
        let pointer = unsafe { nf_app_icon_png(candidate.as_ptr(), &mut len) };
        if pointer.is_null() {
            continue;
        }
        // SAFETY: `pointer` is non-null here, and `len` is the length the shim reported for it.
        let bytes = if len > 0 {
            // SAFETY: `pointer` is non-null and `len` is the length the shim reported for it.
            unsafe { std::slice::from_raw_parts(pointer, len).to_vec() }
        } else {
            Vec::new()
        };
        // SAFETY: `pointer` is the non-null buffer returned above, freed exactly once here after
        // its bytes were copied out.
        unsafe { nf_app_icon_free(pointer.cast()) };
        if !bytes.is_empty() {
            return Some(bytes);
        }
    }
    None
}

#[cfg(target_os = "macos")]
async fn mac_lookup(app: &AppHandle, identifier: String) -> Option<String> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    if app
        .run_on_main_thread(move || {
            let _ = sender.send(mac_icon_png(&identifier));
        })
        .is_err()
    {
        return None;
    }
    let bytes = tauri::async_runtime::spawn_blocking(move || receiver.recv().ok().flatten())
        .await
        .ok()
        .flatten()?;
    Some(png_data_url(&bytes))
}

// ---------------------------------------------------------------------------
// Windows: running process path, program icon, and an on-disk cache
// ---------------------------------------------------------------------------

#[cfg(any(windows, test))]
const ICON_CACHE_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

#[cfg(windows)]
mod windows_lookup {
    use super::encode_png_rgba;
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO,
    };

    const ICON_PIXELS: i32 = 64;

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                // SAFETY: `self.0` is non-null and not INVALID_HANDLE_VALUE, checked just above.
                // Handle only wraps handles this module opened itself (the snapshot and the process
                // handle), so this is the single close.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    struct Bitmap(HGDIOBJ);
    impl Drop for Bitmap {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is non-null, checked just above. It is an HBITMAP that
                // GetIconInfo handed to the caller, which must delete it, and Bitmap wraps only
                // those, so each bitmap is deleted once.
                unsafe { DeleteObject(self.0) };
            }
        }
    }

    fn wide_string(wide: &[u16]) -> String {
        let len = wide
            .iter()
            .position(|&code| code == 0)
            .unwrap_or(wide.len());
        String::from_utf16_lossy(&wide[..len])
    }

    // Each helper's Win32 calls take handles and buffers that this module owns
    // for the duration of the call.
    unsafe fn process_image_path(identifier: &str) -> Option<Vec<u16>> {
        // SAFETY: the snapshot is checked for null and INVALID_HANDLE_VALUE before it is wrapped in
        // Handle, so it is closed once. `entry` is zeroed and its dwSize is set before each
        // Toolhelp call, as the API requires. A process handle is wrapped only when OpenProcess
        // returned one.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot.is_null() || snapshot == INVALID_HANDLE_VALUE {
                return None;
            }
            let snapshot = Handle(snapshot);
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snapshot.0, &mut entry) == 0 {
                return None;
            }
            loop {
                if wide_string(&entry.szExeFile).eq_ignore_ascii_case(identifier) {
                    let process =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                    if !process.is_null() {
                        let process = Handle(process);
                        let mut buffer = vec![0_u16; 32_768];
                        let mut size = buffer.len() as u32;
                        let ok = QueryFullProcessImageNameW(
                            process.0,
                            0,
                            buffer.as_mut_ptr(),
                            &mut size,
                        );
                        if ok != 0 && size > 0 {
                            buffer.truncate(size as usize);
                            return Some(buffer);
                        }
                    }
                }
                if Process32NextW(snapshot.0, &mut entry) == 0 {
                    return None;
                }
            }
        }
    }

    unsafe fn icon_png(icon: HICON) -> Option<Vec<u8>> {
        // SAFETY: `info` is a zeroed ICONINFO that GetIconInfo fills, and each bitmap is wrapped in
        // Bitmap only when non-null, so it is deleted once. `bitmap` is a zeroed BITMAP, and
        // `pixels` is sized for the 32-bit rows GetDIBits writes (a negative biHeight makes them
        // top-down). The device context is released on every path after GetDC.
        unsafe {
            let mut info: ICONINFO = std::mem::zeroed();
            if GetIconInfo(icon, &mut info) == 0 {
                return None;
            }
            let color = if info.hbmColor.is_null() {
                None
            } else {
                Some(Bitmap(info.hbmColor as HGDIOBJ))
            };
            let _mask = if info.hbmMask.is_null() {
                None
            } else {
                Some(Bitmap(info.hbmMask as HGDIOBJ))
            };
            let color = color?;
            let mut bitmap: BITMAP = std::mem::zeroed();
            if GetObjectW(
                color.0,
                size_of::<BITMAP>() as i32,
                (&mut bitmap as *mut BITMAP).cast::<c_void>(),
            ) == 0
            {
                return None;
            }
            let width = bitmap.bmWidth;
            let height = bitmap.bmHeight;
            if width <= 0 || height <= 0 || width > 512 || height > 512 {
                return None;
            }
            let mut info_header: BITMAPINFO = std::mem::zeroed();
            info_header.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info_header.bmiHeader.biWidth = width;
            info_header.bmiHeader.biHeight = -height;
            info_header.bmiHeader.biPlanes = 1;
            info_header.bmiHeader.biBitCount = 32;
            info_header.bmiHeader.biCompression = BI_RGB;
            let mut pixels = vec![0_u8; width as usize * height as usize * 4];
            let device = GetDC(std::ptr::null_mut());
            if device.is_null() {
                return None;
            }
            let scanlines = GetDIBits(
                device,
                color.0.cast(),
                0,
                height as u32,
                pixels.as_mut_ptr().cast(),
                &mut info_header,
                DIB_RGB_COLORS,
            );
            ReleaseDC(std::ptr::null_mut(), device);
            if scanlines == 0 {
                return None;
            }
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            if !pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0) {
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    pixel[3] = u8::from(pixel[0] != 0 || pixel[1] != 0 || pixel[2] != 0) * 255;
                }
            }
            Some(encode_png_rgba(width as u32, height as u32, &pixels))
        }
    }

    unsafe fn program_icon_png(path: &[u16]) -> Option<Vec<u8>> {
        let mut wide_path = path.to_vec();
        wide_path.push(0);
        // SAFETY: `wide_path` ends in the NUL pushed above and lives for the call. `icon` is
        // written only on success and is destroyed once, after icon_png has read it.
        unsafe {
            let mut icon: HICON = std::ptr::null_mut();
            let count = PrivateExtractIconsW(
                wide_path.as_ptr(),
                0,
                ICON_PIXELS,
                ICON_PIXELS,
                &mut icon,
                std::ptr::null_mut(),
                1,
                0,
            );
            if count != 1 || icon.is_null() {
                return None;
            }
            let png = icon_png(icon);
            DestroyIcon(icon);
            png
        }
    }

    pub fn live_icon(identifier: &str) -> Option<Vec<u8>> {
        // SAFETY: neither call has a precondition beyond the Win32 contracts documented on them.
        // process_image_path returns an owned Vec<u16> and no handle escapes. program_icon_png
        // copies that path into its own NUL-terminated buffer before passing a pointer to
        // PrivateExtractIconsW.
        unsafe {
            let path = process_image_path(identifier)?;
            program_icon_png(&path)
        }
    }
}

#[cfg(any(windows, test))]
fn read_cache(path: &Path) -> Option<Vec<u8>> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    if let Ok(modified) = metadata.modified() {
        if modified.elapsed().is_ok_and(|age| age > ICON_CACHE_MAX_AGE) {
            let _ = std::fs::remove_file(path);
            return None;
        }
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_ICON_BYTES {
        return None;
    }
    Some(bytes)
}

#[cfg(any(windows, test))]
fn write_cache(path: &Path, bytes: &[u8]) -> Option<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    std::fs::write(path, bytes).ok()
}

#[cfg(windows)]
fn windows_lookup(identifier: &str, data_dir: Option<&Path>) -> Option<String> {
    let cache_path = data_dir.map(|dir| dir.join("app-icons").join(cache_file_name(identifier)));
    if let Some(bytes) = windows_lookup::live_icon(identifier) {
        if let Some(path) = &cache_path {
            let _ = write_cache(path, &bytes);
        }
        return Some(png_data_url(&bytes));
    }
    let bytes = read_cache(cache_path.as_deref()?)?;
    Some(png_data_url(&bytes))
}

#[cfg(test)]
mod tests {
    use super::linux::*;
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("nf-app-icons-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: PathBuf, contents: impl AsRef<[u8]>) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    fn fixture_paths(root: &Path) -> LinuxPaths {
        LinuxPaths {
            applications: vec![root.join("share/applications")],
            icons: vec![root.join("share/icons")],
            pixmaps: vec![root.join("share/pixmaps")],
        }
    }

    #[test]
    fn shortens_helper_bundle_ids_but_not_below_two_parts() {
        assert_eq!(
            bundle_id_candidates("com.google.Chrome.helper"),
            vec![
                "com.google.Chrome.helper",
                "com.google.Chrome",
                "com.google"
            ]
        );
        assert_eq!(
            bundle_id_candidates("com.example.app.helper.renderer"),
            vec![
                "com.example.app.helper.renderer",
                "com.example.app.helper",
                "com.example.app",
                "com.example"
            ]
        );
        assert_eq!(bundle_id_candidates("com.example"), vec!["com.example"]);
        assert_eq!(bundle_id_candidates("spotify"), vec!["spotify"]);
    }

    #[test]
    fn cache_file_name_is_a_hash_not_the_identifier() {
        assert_eq!(
            cache_file_name("com.example.player"),
            "8f805091770497ca3a68e2bffcd708aa25812f8ff768d01fb7eabacfb8919748.png"
        );
        let name = cache_file_name("../../evil/../path");
        assert!(!name.contains("evil"));
        assert!(!name.contains('/'));
        assert!(name.ends_with(".png"));
    }

    #[test]
    fn png_encoder_writes_a_valid_rgba_png() {
        let png = encode_png_rgba(2, 1, &[255, 0, 0, 255, 0, 255, 0, 128]);
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 2);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 1);
        assert_eq!(png[25], 6);
    }

    #[test]
    fn path_builder_follows_xdg_and_flatpak_exports() {
        let root = Fixture::new("paths");
        let home = root.0.join("home");
        let data_home = home.join(".local/share");
        let paths = LinuxPaths::from_values(
            Some(data_home.clone()),
            Some("/opt/share:/usr/share".to_string()),
            Some(home.clone()),
        );
        assert_eq!(paths.applications[0], data_home.join("applications"));
        assert!(paths
            .applications
            .contains(&PathBuf::from("/opt/share/applications")));
        assert!(paths
            .applications
            .contains(&data_home.join("flatpak/exports/share/applications")));
        assert!(paths.applications.contains(&PathBuf::from(
            "/var/lib/flatpak/exports/share/applications"
        )));
        assert!(paths
            .icons
            .contains(&PathBuf::from("/var/lib/flatpak/exports/share/icons")));
        assert!(paths.icons.contains(&home.join(".icons")));
        assert!(paths.icons.contains(&PathBuf::from("/opt/share/icons")));
        assert!(paths.pixmaps.contains(&PathBuf::from("/usr/share/pixmaps")));
    }

    #[test]
    fn matches_flatpak_id_by_file_name_and_icon_name() {
        let root = Fixture::new("flatpak");
        let png = [1_u8, 2, 3, 4];
        write(
            root.0.join("share/applications/org.fixture.Music.desktop"),
            "[Desktop Entry]\nName=Fixture Music\nExec=/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=fixture-music org.fixture.Music\nIcon=org.fixture.Music\n",
        );
        write(
            root.0
                .join("share/icons/hicolor/128x128/apps/org.fixture.Music.png"),
            png,
        );
        let url = linux_lookup("org.fixture.Music", &fixture_paths(&root.0)).unwrap();
        assert_eq!(url, png_data_url(&png));
    }

    #[test]
    fn matches_wm_class_and_returns_svg_data_url() {
        let root = Fixture::new("wmclass");
        let svg =
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"64\" height=\"64\"/></svg>";
        write(
            root.0.join("share/applications/fixture-player.desktop"),
            "[Desktop Entry]\nName=Fixture Player\nStartupWMClass=FixturePlayerWM\nExec=/usr/bin/something-else\nIcon=fixture-icon\n",
        );
        write(
            root.0
                .join("share/icons/hicolor/scalable/apps/fixture-icon.svg"),
            svg,
        );
        let url = linux_lookup("fixtureplayerwm", &fixture_paths(&root.0)).unwrap();
        assert_eq!(url, data_url("image/svg+xml", svg));
    }

    #[test]
    fn matches_exec_program_through_env() {
        let root = Fixture::new("env");
        let png = [9_u8, 8, 7];
        write(
            root.0.join("share/applications/env-app.desktop"),
            "[Desktop Entry]\nName=Env App\nExec=env SOME_VAR=1 /usr/bin/fixture-env-app --flag %U\nIcon=env-icon\n",
        );
        write(
            root.0.join("share/icons/hicolor/64x64/apps/env-icon.png"),
            png,
        );
        let url = linux_lookup("FIXTURE-ENV-APP", &fixture_paths(&root.0)).unwrap();
        assert_eq!(url, png_data_url(&png));
    }

    #[test]
    fn matches_application_name_and_prefers_nearest_size() {
        let root = Fixture::new("sizes");
        let small = [1_u8];
        let near = [2_u8];
        let large = [3_u8];
        write(
            root.0.join("share/applications/named.desktop"),
            "[Desktop Entry]\nName=Fixture Named App\nExec=/usr/bin/named\nIcon=named-icon\n",
        );
        write(
            root.0.join("share/icons/hicolor/48x48/apps/named-icon.png"),
            small,
        );
        write(
            root.0
                .join("share/icons/hicolor/128x128/apps/named-icon.png"),
            large,
        );
        write(
            root.0.join("share/icons/hicolor/64x64/apps/named-icon.png"),
            near,
        );
        write(
            root.0
                .join("share/icons/hicolor/scalable/apps/named-icon.svg"),
            b"<svg/>",
        );
        let url = linux_lookup("fixture named app", &fixture_paths(&root.0)).unwrap();
        assert_eq!(url, png_data_url(&near));
    }

    #[test]
    fn absolute_icon_path_is_read_directly() {
        let root = Fixture::new("absolute");
        let png = [4_u8, 3, 2, 1];
        let icon = root.0.join("icons/absolute.png");
        write(icon.clone(), png);
        write(
            root.0.join("share/applications/absolute.desktop"),
            format!(
                "[Desktop Entry]\nName=Absolute\nExec=/usr/bin/absolute\nIcon={}\n",
                icon.display()
            ),
        );
        let url = linux_lookup("absolute", &fixture_paths(&root.0)).unwrap();
        assert_eq!(url, png_data_url(&png));
    }

    #[test]
    fn missing_icon_and_oversize_file_return_none() {
        let root = Fixture::new("missing");
        write(
            root.0.join("share/applications/missing.desktop"),
            "[Desktop Entry]\nName=Missing\nExec=/usr/bin/missing\nIcon=fixture-missing-icon\n",
        );
        assert_eq!(linux_lookup("missing", &fixture_paths(&root.0)), None);

        write(
            root.0.join("share/applications/oversize.desktop"),
            "[Desktop Entry]\nName=Oversize\nExec=/usr/bin/oversize\nIcon=oversize-icon\n",
        );
        write(
            root.0
                .join("share/icons/hicolor/64x64/apps/oversize-icon.png"),
            vec![0_u8; MAX_ICON_BYTES as usize + 1],
        );
        assert_eq!(linux_lookup("oversize", &fixture_paths(&root.0)), None);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_folder_is_refused() {
        let root = Fixture::new("link");
        let folder = root.0.join("folder.png");
        fs::create_dir_all(&folder).unwrap();
        let link = root.0.join("link.png");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        write(
            root.0.join("share/applications/link.desktop"),
            format!(
                "[Desktop Entry]\nName=Link\nExec=/usr/bin/link\nIcon={}\n",
                link.display()
            ),
        );
        assert_eq!(linux_lookup("link", &fixture_paths(&root.0)), None);
    }

    #[test]
    fn filename_match_beats_wm_class_match() {
        let root = Fixture::new("priority");
        let png = [7_u8, 7, 7];
        write(
            root.0.join("share/applications/wm-first.desktop"),
            "[Desktop Entry]\nName=Other\nStartupWMClass=fixture-target\nExec=/usr/bin/other\nIcon=wrong\n",
        );
        write(
            root.0.join("share/applications/fixture-target.desktop"),
            "[Desktop Entry]\nName=Target\nExec=/usr/bin/target\nIcon=right\n",
        );
        write(
            root.0.join("share/icons/hicolor/64x64/apps/wrong.png"),
            [0_u8, 0, 0],
        );
        write(root.0.join("share/icons/hicolor/64x64/apps/right.png"), png);
        let url = linux_lookup("fixture-target", &fixture_paths(&root.0)).unwrap();
        assert_eq!(url, png_data_url(&png));
    }

    #[test]
    fn cache_round_trip_and_expiry() {
        let root = Fixture::new("cache");
        let path = root.0.join("app-icons").join(cache_file_name("app.exe"));
        assert_eq!(read_cache(&path), None);
        write_cache(&path, b"png-bytes").unwrap();
        assert_eq!(read_cache(&path), Some(b"png-bytes".to_vec()));

        let old = std::time::SystemTime::now() - ICON_CACHE_MAX_AGE - ICON_CACHE_MAX_AGE;
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        assert_eq!(read_cache(&path), None);
        assert!(!path.exists());
    }
}
