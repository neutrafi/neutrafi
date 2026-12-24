//! `setup`: back up each output, plan and write its effect lists, register the
//! CLSIDs and restart the audio services. Any failure rolls back what was changed.

use super::folders::prepare;
use super::journal::{Journal, Log, Undo};
use super::register::register;
use super::restore::{apply_plan, create_fx, output_key};
use crate::backup::BackupFile;
use crate::error::{EffectError, Result};
use crate::host::{Audio, Host, Output};
use crate::ids::{self, EffectPaths};
use crate::plan::{plan_setup, replaced_since, stripped, MakerEffects};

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
    // Nothing to undo yet, and no log: the folder it would be in can be somebody else's.
    let warnings = prepare(host, paths).map_err(|cause| EffectError::Failed {
        step: "create the data folder".to_string(),
        cause: cause.to_string(),
        rollback_errors: Vec::new(),
    })?;
    let mut journal = Journal::default();
    let log = Log::new(&paths.log_file());
    match run(host, paths, &targets, warnings, &mut journal, &log) {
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
    mut warnings: Vec<String>,
    journal: &mut Journal,
    log: &Log,
) -> Result<SetupReport> {
    journal.step("write the log");
    log.line(
        host,
        &format!("setup {} for {} output(s)", paths.version, targets.len()),
    )?;
    for warning in &warnings {
        log.line(host, warning)?;
    }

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
        outputs.push(set_up_output(
            host,
            paths,
            target,
            &mut warnings,
            journal,
            log,
        )?);
    }

    journal.step("start the audio services");
    host.start_services()?;

    // The services have loaded the new setup: nothing from here on may undo it.
    warnings.extend(delete_older_copies(host, paths, log));
    let _ = log.line(host, "audio services started, setup done");
    Ok(SetupReport { outputs, warnings })
}

fn set_up_output<H: Host>(
    host: &mut H,
    paths: &EffectPaths,
    target: &Output,
    warnings: &mut Vec<String>,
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
        let output_sddl = host.security(output_key(&key))?;
        journal.push(Undo::CreatedFx {
            key: key.clone(),
            output_sddl: output_sddl.clone(),
        });
        create_fx(host, &key, &output_sddl)?;
    }

    // A backup from an earlier setup is the original state, so it is kept as it is, unless a
    // driver update has replaced the values since: then those are the original.
    let live = existing.as_deref().unwrap_or_default();
    let earlier = if host.exists(&backup_path)? {
        Some(host.read_text(&backup_path)?)
    } else {
        None
    };
    let kept = match earlier
        .as_deref()
        .map(|text| BackupFile::parse(&backup_path, text))
    {
        Some(Ok(backup)) => Some(backup).filter(|backup| !replaced_since(&backup.values, live)),
        // One damaged file must not keep every output from its setup.
        Some(Err(error)) => {
            let warning = format!(
                "{error}. It is replaced by a new one. If the maker's effects are missing after \
                 a removal, reinstall the output's audio driver to get them back."
            );
            log.line(host, &warning)?;
            warnings.push(warning);
            None
        }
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
