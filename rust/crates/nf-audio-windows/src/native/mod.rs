//! The real Windows machine behind the `host` traits. Compiled only on Windows,
//! and verified by the maintainer on a Windows PC: none of it runs in the tests.

mod audio;
mod files;
mod folder;
mod privilege;
mod registry;
mod security;
mod wide;

use crate::error::Result;
use crate::host::{Audio, Files, FolderKind, Output, Registry};
use crate::ids::EffectPaths;
use crate::value::RegValue;
use std::path::{Path, PathBuf};

/// Fallback when the `ProgramData` variable is missing, as on every stock install.
const DEFAULT_PROGRAM_DATA: &str = r"C:\ProgramData";

/// The running machine: registry, files and audio services of this PC.
#[derive(Debug, Default)]
pub struct WindowsHost;

/// Paths for the installed app: `install_dir` is the folder of `neutrafi.exe`.
pub fn paths(install_dir: &Path, version: &str) -> EffectPaths {
    let program_data = std::env::var_os("ProgramData")
        .map_or_else(|| PathBuf::from(DEFAULT_PROGRAM_DATA), PathBuf::from);
    EffectPaths::new(install_dir, &program_data, version)
}

impl Registry for WindowsHost {
    fn read_values(&self, key: &str) -> Result<Option<Vec<RegValue>>> {
        registry::read_values(key)
    }

    fn set_value(&mut self, key: &str, value: &RegValue) -> Result<()> {
        registry::set_value(key, value)
    }

    fn delete_value(&mut self, key: &str, name: &str) -> Result<()> {
        registry::delete_value(key, name)
    }

    fn create_key(&mut self, key: &str) -> Result<()> {
        registry::create_key(key)
    }

    fn delete_key_tree(&mut self, key: &str) -> Result<()> {
        registry::delete_key_tree(key)
    }

    fn security(&self, key: &str) -> Result<String> {
        security::read_sddl(key)
    }

    fn take_ownership(&mut self, key: &str) -> Result<()> {
        security::take_ownership(key)
    }

    fn set_security(&mut self, key: &str, sddl: &str, auto_inherit: bool) -> Result<()> {
        security::set_sddl(key, sddl, auto_inherit)
    }
}

impl Files for WindowsHost {
    fn exists(&self, path: &Path) -> Result<bool> {
        files::exists(path)
    }

    fn read_text(&self, path: &Path) -> Result<String> {
        files::read_text(path)
    }

    fn write_text(&mut self, path: &Path, text: &str) -> Result<()> {
        files::write_text(path, text)
    }

    fn append_line(&mut self, path: &Path, line: &str) -> Result<()> {
        files::append_line(path, line)
    }

    fn create_dir_all(&mut self, path: &Path) -> Result<()> {
        files::create_dir_all(path)
    }

    fn same_content(&self, one: &Path, other: &Path) -> Result<bool> {
        files::same_content(one, other)
    }

    fn copy(&mut self, from: &Path, to: &Path) -> Result<()> {
        files::copy(from, to)
    }

    fn list_files(&self, dir: &Path) -> Result<Vec<String>> {
        files::list_files(dir)
    }

    fn remove_file(&mut self, path: &Path) -> Result<()> {
        files::remove_file(path)
    }

    fn remove_dir_all(&mut self, path: &Path) -> Result<()> {
        files::remove_dir_all(path)
    }

    fn remove_empty_dir(&mut self, path: &Path) -> Result<()> {
        files::remove_empty_dir(path)
    }

    fn folder_kind(&self, path: &Path) -> Result<FolderKind> {
        folder::kind(path)
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        files::rename(from, to)
    }

    fn protect_folder(&mut self, path: &Path, sddl: &str) -> Result<()> {
        folder::protect(path, sddl)
    }
}

impl Audio for WindowsHost {
    fn render_outputs(&self) -> Result<Vec<Output>> {
        audio::render_outputs()
    }

    fn stop_services(&mut self) -> Result<()> {
        audio::stop_services()
    }

    fn start_services(&mut self) -> Result<()> {
        audio::start_services()
    }

    fn is_elevated(&self) -> bool {
        privilege::is_elevated()
    }
}
