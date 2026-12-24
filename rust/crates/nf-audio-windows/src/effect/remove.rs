//! `remove`: restore every backed-up output, delete the registrations, the DLL
//! copies and the data folder, then restart the audio services.

use super::folders::data_kind;
use super::journal::Log;
use super::register::registration_roots;
use super::restore::{apply_plan, restore_output};
use crate::backup::BackupFile;
use crate::error::{EffectError, Result};
use crate::host::{FolderKind, Host};
use crate::ids::{self, EffectPaths};
use crate::plan::{plan_strip, replaced_since};
use crate::value::RegValue;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoveReport {
    /// Endpoint IDs restored from a backup.
    pub restored: Vec<String>,
    /// Backed-up outputs whose driver has replaced or removed the FxProperties values since;
    /// nothing to restore there.
    pub skipped: Vec<String>,
    /// Problems that did not stop the removal, such as a folder that could not be deleted.
    pub warnings: Vec<String>,
}

/// Restores every output with a backup and removes the effect from the machine.
/// An output that fails keeps its backup and the registrations, so a second run can
/// finish; the other outputs are restored all the same. Returns the first failure.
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
    let mut report = RemoveReport::default();
    let mut failure = None;
    // Everything below runs with administrator rights: what is in a folder of somebody else must
    // not reach the registry, and nothing may be written or deleted where a link leads.
    let kind = data_kind(host, paths)?;
    let trusted = kind == FolderKind::Trusted;
    if !trusted && kind != FolderKind::Missing {
        report.warnings.push(format!(
            "{} was not made by an administrator; its backups are not used and it is not deleted",
            paths.data_dir.display()
        ));
    }
    let backups = if trusted {
        backup_files(host, paths)?
    } else {
        Vec::new()
    };
    for path in backups {
        if let Err(error) = restore_from(host, &path, log, &mut report) {
            note(host, log, &format!("not restored: {error}"));
            failure.get_or_insert(error);
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }

    for root in registration_roots() {
        host.delete_key_tree(&root)?;
    }
    if trusted {
        note(host, log, "registrations deleted");
    }

    // Every output is restored and nothing names the effect any more. A file still in use,
    // such as the lock of a running app, must not make the uninstaller stop here.
    for name in host.list_files(&paths.effect_dir()).unwrap_or_default() {
        if ids::is_versioned_copy(&name) {
            let deleted = host.remove_file(&paths.effect_dir().join(name));
            report.warnings.extend(deleted.err().map(|e| e.to_string()));
        }
    }
    if trusted {
        let deleted = host.remove_dir_all(&paths.data_dir);
        report.warnings.extend(deleted.err().map(|e| e.to_string()));
        let deleted = host.remove_empty_dir(paths.root_dir());
        report.warnings.extend(deleted.err().map(|e| e.to_string()));
    }
    Ok(report)
}

/// Logs a line. A full disk must not keep an output from being restored.
fn note<H: Host>(host: &mut H, log: &Log, message: &str) {
    let _ = log.line(host, message);
}

/// Restores the output of one backup file, then deletes the file: a later run must not
/// write these values over what the output has by then.
fn restore_from<H: Host>(
    host: &mut H,
    path: &Path,
    log: &Log,
    report: &mut RemoveReport,
) -> Result<()> {
    let text = host.read_text(path)?;
    let backup = match BackupFile::parse(path, &text) {
        Ok(backup) => backup,
        Err(error) => return strip_from(host, path, log, report, &error),
    };
    let guid =
        ids::render_guid(&backup.endpoint_id).ok_or_else(|| EffectError::InvalidOutputId {
            id: backup.endpoint_id.clone(),
        })?;
    let key = ids::fx_key(guid);
    let live = host.read_values(&key)?;
    if live
        .as_ref()
        .is_none_or(|live| replaced_since(&backup.values, live))
    {
        if let Some(live) = live {
            strip(host, &key, &live)?;
        }
        host.remove_file(path)?;
        note(
            host,
            log,
            &format!(
                "skipped {}: its driver has replaced or removed its effect values since setup",
                backup.endpoint_id
            ),
        );
        report.skipped.push(backup.endpoint_id);
        return Ok(());
    }
    // Setup never writes the audio enhancements switch. One that was there before setup keeps
    // the value the user gave it since. Otherwise it goes, which means on: some outputs show it
    // in Windows only while our effect is there, and nobody could turn it back on.
    let is_switch = |value: &RegValue| value.name.eq_ignore_ascii_case(ids::DISABLE_EFFECTS);
    let mut values = backup.values;
    if values.iter().any(is_switch) {
        values.retain(|value| !is_switch(value));
        values.extend(live.into_iter().flatten().filter(is_switch));
    }
    restore_output(host, &key, &values, &backup.security)?;
    if !backup.key_existed {
        host.delete_key_tree(&key)?;
    }
    host.remove_file(path)?;
    note(host, log, &format!("restored {}", backup.endpoint_id));
    report.restored.push(backup.endpoint_id);
    Ok(())
}

/// Takes our effects out of the output of a backup that cannot be parsed. Its original
/// values are lost, but the output must not name an effect that is gone.
fn strip_from<H: Host>(
    host: &mut H,
    path: &Path,
    log: &Log,
    report: &mut RemoveReport,
    error: &EffectError,
) -> Result<()> {
    let guid = path.file_stem().unwrap_or_default().to_string_lossy();
    let key = ids::fx_key(&format!("{{{guid}}}"));
    if let Some(live) = host.read_values(&key)? {
        strip(host, &key, &live)?;
    }
    host.remove_file(path)?;
    let warning = format!(
        "{error}. The Windows effect is off this output; reinstall the output's audio driver \
         to get the maker's effects back."
    );
    note(host, log, &warning);
    report.warnings.push(warning);
    Ok(())
}

/// Takes our effects out of an output and leaves every other value alone.
fn strip<H: Host>(host: &mut H, key: &str, live: &[RegValue]) -> Result<()> {
    let plan = plan_strip(live);
    if plan.writes.is_empty() && plan.deletes.is_empty() {
        return Ok(());
    }
    let sddl = host.security(key)?;
    apply_plan(host, key, &sddl, &plan)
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
