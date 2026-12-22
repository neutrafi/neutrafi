//! `remove`: restore every backed-up output, delete the registrations, the DLL
//! copies and the data folder, then restart the audio services.

use super::journal::Log;
use super::register::registration_roots;
use super::restore::restore_output;
use crate::backup::BackupFile;
use crate::error::{EffectError, Result};
use crate::host::Host;
use crate::ids::{self, EffectPaths};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveReport {
    /// Endpoint IDs restored from a backup.
    pub restored: Vec<String>,
    /// Backed-up outputs whose FxProperties key is gone; nothing to restore there.
    pub skipped: Vec<String>,
}

/// Restores every output with a backup and removes the effect from the machine.
/// Stops at the first failure and keeps the data folder, so a second run can finish.
pub fn remove<H: Host>(host: &mut H, paths: &EffectPaths) -> Result<RemoveReport> {
    if !host.is_elevated() {
        return Err(EffectError::NotElevated);
    }
    let log = Log::new(&paths.log_file());
    let outcome = host
        .stop_services()
        .and_then(|()| restore_and_delete(host, paths, &log));
    // Start the services even after a failure, also one of two that did not stop, so the
    // machine is left with audio.
    let started = host.start_services();
    let report = outcome?;
    started?;
    Ok(report)
}

fn restore_and_delete<H: Host>(
    host: &mut H,
    paths: &EffectPaths,
    log: &Log,
) -> Result<RemoveReport> {
    let mut restored = Vec::new();
    let mut skipped = Vec::new();
    for path in backup_files(host, paths)? {
        let text = host.read_text(&path)?;
        let backup = BackupFile::parse(&path, &text)?;
        let guid =
            ids::render_guid(&backup.endpoint_id).ok_or_else(|| EffectError::InvalidOutputId {
                id: backup.endpoint_id.clone(),
            })?;
        let key = ids::fx_key(guid);
        if host.read_values(&key)?.is_none() {
            log.line(
                host,
                &format!("skipped {}: no FxProperties key", backup.endpoint_id),
            )?;
            skipped.push(backup.endpoint_id);
            continue;
        }
        restore_output(host, &key, &backup.values, &backup.security)?;
        if !backup.key_existed {
            host.delete_key_tree(&key)?;
        }
        log.line(host, &format!("restored {}", backup.endpoint_id))?;
        restored.push(backup.endpoint_id);
    }

    for root in registration_roots() {
        host.delete_key_tree(&root)?;
    }
    log.line(host, "registrations deleted")?;

    for name in host.list_files(&paths.effect_dir())? {
        if ids::is_versioned_copy(&name) {
            host.remove_file(&paths.effect_dir().join(name))?;
        }
    }
    host.remove_dir_all(&paths.data_dir)?;
    Ok(RemoveReport { restored, skipped })
}

/// Backup files in the backup folder, sorted by name for a stable order.
fn backup_files<H: Host>(host: &H, paths: &EffectPaths) -> Result<Vec<PathBuf>> {
    let mut names: Vec<String> = host
        .list_files(&paths.backup_dir())?
        .into_iter()
        .filter(|name| name.ends_with(".json"))
        .collect();
    names.sort();
    Ok(names
        .into_iter()
        .map(|name| paths.backup_dir().join(name))
        .collect())
}
