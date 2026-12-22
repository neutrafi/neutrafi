//! `setup`: back up each output, plan and write its effect lists, register the
//! CLSIDs and restart the audio services. Any failure rolls back what was changed.

use super::journal::{Journal, Log, Undo};
use super::register::register;
use super::restore::apply_plan;
use crate::backup::BackupFile;
use crate::error::{EffectError, Result};
use crate::host::{Audio, Host, Output};
use crate::ids::{self, EffectPaths};
use crate::plan::{plan_setup, replaced_since, stripped, MakerEffects};

/// Data folder: Administrators and SYSTEM full control, LOCAL SERVICE modify. Inherited ACEs dropped.
const DATA_FOLDER_GRANTS: [&str; 3] = [
    "*S-1-5-18:(OI)(CI)F",
    "*S-1-5-32-544:(OI)(CI)F",
    "*S-1-5-19:(OI)(CI)M",
];
/// The `live` folder adds BUILTIN\Users modify, so per-output settings can be written from the app.
const LIVE_FOLDER_GRANTS: [&str; 1] = ["*S-1-5-32-545:(OI)(CI)M"];
/// BUILTIN\Users read what the effect reports in `state`, what `effect status` shows from
/// `backup` and what `logs` says about a failed setup: the app runs without administrator rights.
const READ_FOLDER_GRANTS: [&str; 1] = ["*S-1-5-32-545:(OI)(CI)R"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupReport {
    pub outputs: Vec<SetupOutput>,
    /// Problems that did not stop setup, such as an old DLL copy that could not be deleted.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupOutput {
    pub id: String,
    pub name: String,
    pub maker: MakerEffects,
    /// True when an earlier setup had already written the backup, which is kept.
    pub kept_backup: bool,
}

/// Sets the effect up on every render output, or on the one with `only`.
pub fn setup<H: Host>(
    host: &mut H,
    paths: &EffectPaths,
    only: Option<&str>,
) -> Result<SetupReport> {
    if !host.is_elevated() {
        return Err(EffectError::NotElevated);
    }
    let targets = targets(host, only)?;
    let dll = paths.dll_source();
    if !host.exists(&dll)? {
        return Err(EffectError::MissingDll { path: dll });
    }
    let mut journal = Journal::default();
    let log = Log::new(&paths.log_file());
    match run(host, paths, &targets, &mut journal, &log) {
        Ok(report) => {
            journal.commit();
            Ok(report)
        }
        Err(cause) => {
            let step = journal.current_step().to_string();
            let rollback_errors = journal.rollback(host, &log);
            Err(EffectError::Failed {
                step,
                cause: cause.to_string(),
                rollback_errors,
            })
        }
    }
}

/// The outputs setup covers: every render output, or the one named by `only`.
pub(crate) fn targets<H: Audio>(host: &H, only: Option<&str>) -> Result<Vec<Output>> {
    let outputs = host.render_outputs()?;
    match only {
        Some(id) => {
            if ids::render_guid(id).is_none() {
                return Err(EffectError::InvalidOutputId { id: id.to_string() });
            }
            outputs
                .into_iter()
                .find(|output| output.id.eq_ignore_ascii_case(id))
                .map(|output| vec![output])
                .ok_or_else(|| EffectError::UnknownOutput { id: id.to_string() })
        }
        None => Ok(outputs
            .into_iter()
            .filter(|output| ids::render_guid(&output.id).is_some())
            .collect()),
    }
}

fn run<H: Host>(
    host: &mut H,
    paths: &EffectPaths,
    targets: &[Output],
    journal: &mut Journal,
    log: &Log,
) -> Result<SetupReport> {
    journal.step("create the data folder");
    for dir in [
        paths.live_dir(),
        paths.state_dir(),
        paths.backup_dir(),
        paths.logs_dir(),
    ] {
        host.create_dir_all(&dir)?;
    }
    log.line(
        host,
        &format!("setup {} for {} output(s)", paths.version, targets.len()),
    )?;

    journal.step("set the data folder access");
    let grants = |list: &[&str]| {
        list.iter()
            .map(|grant| grant.to_string())
            .collect::<Vec<String>>()
    };
    host.set_acl(&paths.data_dir, true, &grants(&DATA_FOLDER_GRANTS))?;
    host.set_acl(&paths.live_dir(), false, &grants(&LIVE_FOLDER_GRANTS))?;
    for dir in [paths.state_dir(), paths.backup_dir(), paths.logs_dir()] {
        host.set_acl(&dir, false, &grants(&READ_FOLDER_GRANTS))?;
    }
    log.line(host, "data folder access set")?;

    // First, so a rollback starts the services last, when everything they load is back.
    journal.step("stop the audio services");
    journal.push(Undo::StartServices);
    host.stop_services()?;
    log.line(host, "audio services stopped")?;

    journal.step("copy the effect DLL");
    let registered = paths.registered_dll();
    let present = host.exists(&registered)?;
    if present && host.same_content(&paths.dll_source(), &registered)? {
        log.line(host, &format!("kept {}", registered.display()))?;
    } else {
        // A copy an interrupted setup left cut, or one from another build of this version.
        if !present {
            journal.push(Undo::RemoveFile(registered.clone()));
        }
        host.copy(&paths.dll_source(), &registered)?;
        log.line(host, &format!("copied to {}", registered.display()))?;
    }

    journal.step("register the effect CLSIDs");
    register(host, journal, paths)?;
    log.line(host, "registered the effect CLSIDs")?;

    let mut outputs = Vec::new();
    for target in targets {
        journal.step(&format!("set up {}", target.id));
        outputs.push(set_up_output(host, paths, target, journal, log)?);
    }

    journal.step("start the audio services");
    host.start_services()?;

    // The services have loaded the new setup: nothing from here on may undo it.
    let warnings = delete_older_copies(host, paths, log);
    let _ = log.line(host, "audio services started, setup done");
    Ok(SetupReport { outputs, warnings })
}

fn set_up_output<H: Host>(
    host: &mut H,
    paths: &EffectPaths,
    target: &Output,
    journal: &mut Journal,
    log: &Log,
) -> Result<SetupOutput> {
    let guid = ids::render_guid(&target.id).ok_or_else(|| EffectError::InvalidOutputId {
        id: target.id.clone(),
    })?;
    let key = ids::fx_key(guid);
    let backup_path = paths.backup_file(guid);

    let existing = host.read_values(&key)?;
    if existing.is_none() {
        host.create_key(&key)?;
        journal.push(Undo::DeleteKey(key.clone()));
    }

    // A backup from an earlier setup is the original state, so it is kept as it is, unless a
    // driver update has replaced the values since: then those are the original.
    let live = existing.as_deref().unwrap_or_default();
    let earlier = if host.exists(&backup_path)? {
        Some(host.read_text(&backup_path)?)
    } else {
        None
    };
    let kept = match &earlier {
        Some(text) => Some(BackupFile::parse(&backup_path, text)?)
            .filter(|backup| !replaced_since(&backup.values, live)),
        None => None,
    };
    let kept_backup = kept.is_some();
    let backup = match kept {
        Some(backup) => backup,
        None => {
            let security = host.security(&key)?;
            let backup = BackupFile::new(&target.id, existing.is_some(), security, stripped(live));
            journal.push(match earlier {
                Some(text) => Undo::WriteFile {
                    path: backup_path.clone(),
                    text,
                },
                None => Undo::RemoveFile(backup_path.clone()),
            });
            host.write_text(&backup_path, &backup.to_json())?;
            log.line(host, &format!("backup written for {}", target.id))?;
            backup
        }
    };

    let plan = plan_setup(&backup.values);
    let current_values = host.read_values(&key)?.unwrap_or_default();
    let current_sddl = host.security(&key)?;
    journal.push(Undo::Output {
        key: key.clone(),
        values: current_values,
        sddl: current_sddl.clone(),
    });
    apply_plan(host, &key, &current_sddl, &plan)?;
    log.line(
        host,
        &format!(
            "set up {} (maker effects: {:?})",
            target.id,
            plan.maker.names()
        ),
    )?;

    Ok(SetupOutput {
        id: target.id.clone(),
        name: target.name.clone(),
        maker: plan.maker,
        kept_backup,
    })
}

/// Deletes `NeutrafiEffect-*.dll` copies of other versions. A copy that cannot be
/// deleted is a warning, not a failure: the registration no longer uses it.
fn delete_older_copies<H: Host>(host: &mut H, paths: &EffectPaths, log: &Log) -> Vec<String> {
    let current = paths.registered_file_name();
    let mut warnings = Vec::new();
    for name in host.list_files(&paths.effect_dir()).unwrap_or_default() {
        if !ids::is_versioned_copy(&name) || name.eq_ignore_ascii_case(&current) {
            continue;
        }
        let path = paths.effect_dir().join(&name);
        if let Err(error) = host.remove_file(&path) {
            warnings.push(format!("could not delete {}: {error}", path.display()));
        } else {
            let _ = log.line(host, &format!("deleted older copy {name}"));
        }
    }
    warnings
}
