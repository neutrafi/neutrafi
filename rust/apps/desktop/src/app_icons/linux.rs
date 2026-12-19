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
pub(super) struct DesktopEntry {
    pub(super) name: Option<String>,
    pub(super) icon: Option<String>,
    pub(super) exec: Option<String>,
    pub(super) startup_wm_class: Option<String>,
}

pub(super) fn parse_desktop_entry(text: &str) -> Option<DesktopEntry> {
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

pub(super) fn split_exec(exec: &str) -> Vec<String> {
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

pub(super) fn basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

pub(super) fn exec_program(exec: &str) -> Option<String> {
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

pub(super) fn find_desktop_entry(identifier: &str, paths: &LinuxPaths) -> Option<String> {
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

pub(super) fn icon_file_ok(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && metadata.len() <= MAX_ICON_BYTES
}

pub(super) fn icon_data_url_from_file(path: &Path) -> Option<String> {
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

pub(super) fn icon_candidates(dir: &Path, name: &str) -> Option<PathBuf> {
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

pub(super) fn parse_icon_size(dir_name: &str) -> Option<u32> {
    let (width, rest) = dir_name.split_once('x')?;
    let height = rest.split('@').next()?;
    let width = width.parse::<u32>().ok()?;
    let height = height.parse::<u32>().ok()?;
    (width == height && width > 0).then_some(width)
}

pub(super) fn resolve_icon_value(value: &str, paths: &LinuxPaths) -> Option<String> {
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
