//! `status`: what the effect did to each output. Needs no administrator rights
//! and changes nothing.

use super::folders::is_safe;
use crate::backup::BackupFile;
use crate::error::Result;
use crate::host::{Host, Registry};
use crate::ids::{self, EffectPaths};
use crate::plan::{self, maker_effects, names_our_endpoint, replaced_since, MakerEffects};
use serde::Serialize;
use std::fmt::Write;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusReport {
    pub outputs: Vec<OutputStatus>,
    /// Backups that exist but cannot be read; `remove` cannot restore those outputs from them.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutputStatus {
    pub id: String,
    pub name: String,
    pub state: &'static str,
    /// True when the output's endpoint list names our endpoint effect.
    pub set_up: bool,
    /// True when a readable backup exists, so restore can return the maker's effects.
    pub backup: bool,
    /// The maker's effects, from the backup when there is one, else from the live values.
    pub maker: MakerEffects,
}

pub fn status<H: Host>(host: &H, paths: &EffectPaths) -> Result<StatusReport> {
    let mut outputs = Vec::new();
    let mut warnings: Vec<String> = distrust(host, paths).into_iter().collect();
    let trusted = warnings.is_empty();
    for output in host.render_outputs()? {
        let Some(guid) = ids::render_guid(&output.id) else {
            continue;
        };
        let live = host.read_values(&ids::fx_key(guid))?;
        // Whether the effect is set up does not depend on the backup, so a bad one is no failure.
        let backup = if trusted {
            read_backup(host, &paths.backup_file(guid)).unwrap_or_else(|error| {
                warnings.push(error.to_string());
                None
            })
        } else {
            None
        };
        let live = live.unwrap_or_default();
        // A backup from before a driver update is not this output's original any more.
        let backup = backup.filter(|backup| !replaced_since(&backup.values, &live));
        let source = backup.as_ref().map_or(&live, |backup| &backup.values);
        outputs.push(OutputStatus {
            id: output.id.clone(),
            name: output.name.clone(),
            state: output.state.name(),
            set_up: names_our_endpoint(&live),
            backup: backup.is_some(),
            maker: maker_effects(source),
        });
    }
    Ok(StatusReport { outputs, warnings })
}

/// Whether the user turned the audio enhancements of an output or a microphone off.
pub fn enhancements_off<R: Registry>(host: &R, endpoint_id: &str) -> Result<bool> {
    let Some(key) = ids::endpoint_fx_key(endpoint_id) else {
        return Ok(false);
    };
    let values = host.read_values(&key)?.unwrap_or_default();
    Ok(plan::enhancements_off(&values))
}

/// Why the backups may not be ours, if so: `remove` does not use them either. An ordinary user
/// may look at these two folders, but not at the data folder between them.
fn distrust<H: Host>(host: &H, paths: &EffectPaths) -> Option<String> {
    let folders = [paths.root_dir().to_path_buf(), paths.backup_dir()];
    folders
        .iter()
        .find_map(|folder| match is_safe(host, folder) {
            Ok(true) => None,
            Ok(false) => Some(format!(
                "{} was not made by an administrator; its backups are not used",
                folder.display()
            )),
            Err(error) => Some(error.to_string()),
        })
}

/// The backup at `path`, or `None` when the output has none.
fn read_backup<H: Host>(host: &H, path: &Path) -> Result<Option<BackupFile>> {
    if !host.exists(path)? {
        return Ok(None);
    }
    BackupFile::parse(path, &host.read_text(path)?).map(Some)
}

/// One line per output, for people reading the terminal.
pub fn render_text(report: &StatusReport) -> String {
    if report.outputs.is_empty() {
        return "Windows effect: no render outputs found.".to_string();
    }
    let mut text = String::new();
    for output in &report.outputs {
        let maker = output.maker.names();
        let maker_text = if maker.is_empty() {
            "none".to_string()
        } else {
            maker.join(", ")
        };
        let _ = writeln!(
            text,
            "{} {} [{}]: set up {}, backup {}, maker effects: {}",
            output.id,
            output.name,
            output.state,
            yes_no(output.set_up),
            yes_no(output.backup),
            maker_text,
        );
    }
    for warning in &report.warnings {
        let _ = writeln!(text, "Warning: {warning}");
    }
    text
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}
