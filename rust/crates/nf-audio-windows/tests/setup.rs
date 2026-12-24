//! Setup against the fake machine: outputs, backups, idempotence and rollback at every failure point.

mod support;

use nf_audio_windows::host::{DeviceState, Files, FolderKind, Registry};
use nf_audio_windows::ids::{self, index};
use nf_audio_windows::value::{RegData, RegValue};
use nf_audio_windows::{remove, setup, EffectError};
use support::{machine, paths, realtek_values, NEW_ID, REALTEK_ID, USB_ID};

fn fx(id: &str) -> String {
    ids::fx_key(ids::render_guid(id).expect("render id"))
}

fn backup_path(id: &str) -> std::path::PathBuf {
    paths().backup_file(ids::render_guid(id).expect("render id"))
}

#[test]
fn setup_writes_the_composite_lists_and_keeps_the_backup() {
    let mut host = machine();
    let report = setup(&mut host, &paths(), None).expect("setup");

    let speakers = report
        .outputs
        .iter()
        .find(|output| output.id == REALTEK_ID)
        .expect("realtek");
    assert!(
        speakers.maker.stream
            && speakers.maker.mode
            && speakers.maker.endpoint
            && speakers.maker.offload
    );
    assert!(!speakers.kept_backup);

    let values = host
        .read_values(&fx(REALTEK_ID))
        .expect("read")
        .expect("key");
    let list = |index: u32| {
        values
            .iter()
            .find(|value| value.name == ids::effect_value(index))
            .map(|value| value.data.clone())
    };
    assert_eq!(
        list(index::COMPOSITE_ENDPOINT),
        Some(RegData::MultiString(
            vec![ids::ENDPOINT_EFFECT_CLSID.into()]
        ))
    );
    assert_eq!(
        list(index::COMPOSITE_STREAM),
        Some(RegData::MultiString(vec![ids::STREAM_HOST_CLSID.into()]))
    );
    assert_eq!(
        list(index::COMPOSITE_MODE),
        Some(RegData::MultiString(vec![ids::MODE_HOST_CLSID.into()]))
    );
    assert_eq!(list(index::OFFLOAD_FIRST), None);
    assert_eq!(list(index::SINGLE_STREAM), None);

    // The backup holds the original values, untouched.
    let backup = host
        .file_text(&backup_path(REALTEK_ID))
        .expect("backup written")
        .to_string();
    assert!(backup.contains(&ids::effect_value(index::COMPOSITE_STREAM)));
    assert!(backup.contains(&ids::effect_value(index::OFFLOAD_FIRST)));
}

#[test]
fn setup_twice_keeps_the_first_backup_and_the_same_values() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("first setup");
    let first_backup = host
        .file_text(&backup_path(REALTEK_ID))
        .expect("backup")
        .to_string();
    let after_first = host.read_values(&fx(REALTEK_ID)).expect("read");

    let report = setup(&mut host, &paths(), None).expect("second setup");

    assert!(report.outputs.iter().all(|output| output.kept_backup));
    assert_eq!(
        host.file_text(&backup_path(REALTEK_ID)),
        Some(first_backup.as_str())
    );
    assert_eq!(
        host.read_values(&fx(REALTEK_ID)).expect("read"),
        after_first
    );
}

#[test]
fn a_damaged_backup_is_replaced_and_does_not_stop_a_later_setup() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("first setup");
    host.put_file(&backup_path(REALTEK_ID), "{");

    // A setup that fails puts the damaged file back too.
    host.reset_call_counts();
    host.fail_on("start_services", 1);
    setup(&mut host, &paths(), None).expect_err("setup fails");
    assert_eq!(host.file_text(&backup_path(REALTEK_ID)), Some("{"));

    let report = setup(&mut host, &paths(), None).expect("second setup");
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    let guid = ids::render_guid(REALTEK_ID).expect("guid");
    assert!(report.warnings[0].contains(guid.trim_matches(['{', '}'])));
    let kept = |id: &str| {
        let output = report.outputs.iter().find(|output| output.id == id);
        output.expect("output").kept_backup
    };
    assert!(!kept(REALTEK_ID) && kept(USB_ID));

    // The new backup is a good one, and it does not name our effect.
    let again = setup(&mut host, &paths(), None).expect("third setup");
    assert!(again.warnings.is_empty(), "{:?}", again.warnings);
    remove(&mut host, &paths()).expect("remove");
    let text = format!("{:?}", host.snapshot());
    for (clsid, _) in ids::EFFECT_CLSIDS {
        assert!(!text.contains(clsid), "{text}");
    }
}

#[test]
fn usb_output_with_no_values_gets_only_the_endpoint_list() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    let values = host.read_values(&fx(USB_ID)).expect("read").expect("key");
    let names: Vec<&str> = values.iter().map(|value| value.name.as_str()).collect();
    assert!(names.contains(&ids::effect_value(index::COMPOSITE_ENDPOINT).as_str()));
    assert!(!names.contains(&ids::effect_value(index::COMPOSITE_STREAM).as_str()));
    assert!(!names.contains(&ids::effect_value(index::COMPOSITE_MODE).as_str()));
}

#[test]
fn output_without_an_fx_key_gets_one_and_remembers_it_was_created() {
    let mut host = machine();
    host.add_output(NEW_ID, "New", DeviceState::Active, None);
    let output = fx(NEW_ID).replace(r"\FxProperties", "");
    let access = host.security(&output).expect("access");
    let report = setup(&mut host, &paths(), None).expect("setup");
    assert_eq!(report.outputs.len(), 3);
    assert!(host.read_values(&fx(NEW_ID)).expect("read").is_some());
    let backup = host.file_text(&backup_path(NEW_ID)).expect("backup");
    assert!(backup.contains("\"key_existed\": false"), "{backup}");
    assert_eq!(host.security(&output).expect("access"), access);
}

#[test]
fn a_failed_setup_leaves_a_value_that_something_else_put_in_a_new_key() {
    let mut host = machine();
    host.add_output(NEW_ID, "New", DeviceState::Active, None);
    let before = host.snapshot();
    host.on_create_key = Some(RegValue::dword("{driver},1", 7));
    host.fail_on("start_services", 1);
    setup(&mut host, &paths(), Some(NEW_ID)).expect_err("setup fails");
    let mut after = host.snapshot();
    let (values, _) = after.remove(&fx(NEW_ID).to_ascii_lowercase()).expect("key");
    assert_eq!(values, vec![RegValue::dword("{driver},1", 7)]);
    assert_eq!(after, before);
}

#[test]
fn only_the_named_output_is_changed() {
    let mut host = machine();
    let before_usb = host.read_values(&fx(USB_ID)).expect("read");
    setup(&mut host, &paths(), Some(REALTEK_ID)).expect("setup one");
    assert_eq!(host.read_values(&fx(USB_ID)).expect("read"), before_usb);
    assert!(host.file_text(&backup_path(USB_ID)).is_none());
}

#[test]
fn capture_devices_are_never_touched() {
    let mut host = machine();
    let capture_key = ids::fx_key("{66666666-7777-8888-9999-000000000000}");
    let before = host.read_values(&capture_key).expect("read");
    setup(&mut host, &paths(), None).expect("setup");
    assert_eq!(host.read_values(&capture_key).expect("read"), before);
}

#[test]
fn copies_the_dll_writes_the_log_and_removes_older_copies() {
    let mut host = machine();
    let report = setup(&mut host, &paths(), None).expect("setup");
    assert_eq!(host.file_text(&paths().registered_dll()), Some("dll-0.1.0"));
    assert!(host
        .file_text(&paths().effect_dir().join("NeutrafiEffect-0.0.9.dll"))
        .is_none());
    assert!(report.warnings.is_empty());
    let log = host.file_text(&paths().log_file()).expect("log");
    assert!(log.contains("registered the effect CLSIDs"), "{log}");
    assert!(log.contains("setup done"), "{log}");
    assert!(host.services_running);
}

#[test]
fn a_damaged_or_different_copy_of_this_version_is_replaced() {
    let mut host = machine();
    // An earlier setup ended while it copied.
    host.put_file(&paths().registered_dll(), "dl");
    setup(&mut host, &paths(), None).expect("setup");
    assert_eq!(host.file_text(&paths().registered_dll()), Some("dll-0.1.0"));

    // The same copy stays: Windows keeps a loaded DLL locked.
    host.reset_call_counts();
    host.fail_on("copy", 1);
    setup(&mut host, &paths(), None).expect("second setup");
}

/// The rights SDDL gives an account in one folder, or `None`.
fn rights<'a>(sddl: &'a str, account: &str) -> Option<&'a str> {
    sddl.split('(').find_map(|ace| {
        let mut parts = ace.trim_end_matches(')').split(';');
        (parts.clone().next_back() == Some(account))
            .then(|| parts.nth(2))
            .flatten()
    })
}

#[test]
fn users_write_only_settings_and_cannot_change_the_folders() {
    const MODIFY: &str = "0x1301bf";
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    let root = paths().data_dir.parent().expect("root").to_path_buf();
    let expected = [
        (root, Some("0x1200a9"), None),
        (paths().data_dir, None, Some("0x1200a9")),
        (paths().live_dir(), Some(MODIFY), Some(MODIFY)),
        (paths().state_dir(), Some("0x120089"), Some(MODIFY)),
        (paths().logs_dir(), Some("0x120089"), Some(MODIFY)),
        (paths().backup_dir(), Some("0x120089"), None),
    ];
    assert_eq!(host.folder_access.len(), expected.len());
    for (folder, users, service) in expected {
        let sddl = &host.folder_access[&folder];
        assert!(sddl.starts_with("O:BAD:P"), "{sddl}");
        assert_eq!(rights(sddl, "BU"), users, "{}", folder.display());
        assert_eq!(rights(sddl, "LS"), service, "{}", folder.display());
    }

    // The message about a failed setup sends an ordinary user to the log.
    host.elevated = false;
    host.read_text(&paths().log_file()).expect("log for a user");
}

#[test]
fn folders_another_user_planted_are_moved_aside() {
    // A folder made before setup, with a backup that names another security descriptor.
    let mut host = machine();
    let planted = paths().backup_file(ids::render_guid(REALTEK_ID).expect("guid"));
    host.create_dir_all(&paths().backup_dir()).expect("folder");
    host.put_file(&planted, "planted");
    host.planted.insert(paths().data_dir, FolderKind::Foreign);
    let report = setup(&mut host, &paths(), None).expect("setup");
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert!(host
        .file_text(&planted)
        .expect("our backup")
        .contains(REALTEK_ID));

    // `live` is open to users: one of them made it a link to a program folder.
    host.planted.insert(paths().live_dir(), FolderKind::Link);
    let report = setup(&mut host, &paths(), None).expect("second setup");
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert_eq!(
        host.folder_kind(&paths().live_dir()),
        Ok(FolderKind::Trusted)
    );
}

#[test]
fn a_root_folder_of_another_user_is_moved_aside_with_all_that_is_in_it() {
    // A user can move our own `live` folder away and use it here: it still belongs to
    // administrators, but holds what the user put in it.
    let mut host = machine();
    let planted = paths().backup_file(ids::render_guid(REALTEK_ID).expect("guid"));
    host.create_dir_all(&paths().backup_dir()).expect("folder");
    let backup = nf_audio_windows::backup::BackupFile::new(
        REALTEK_ID,
        true,
        "O:BAG:SYD:P(A;;KA;;;WD)".to_string(),
        Vec::new(),
    );
    host.put_file(&planted, &backup.to_json());
    let root = paths().data_dir.parent().expect("root").to_path_buf();
    host.planted.insert(root, FolderKind::Foreign);

    let report = setup(&mut host, &paths(), None).expect("setup");

    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert!(report.outputs.iter().all(|output| !output.kept_backup));
}

#[test]
fn a_failed_setup_logs_nothing_in_a_folder_it_does_not_trust() {
    let mut host = machine();
    host.create_dir_all(&paths().logs_dir()).expect("folder");
    let root = paths().data_dir.parent().expect("root").to_path_buf();
    host.planted.insert(root, FolderKind::Link);
    host.fail_on("rename", 1);
    let error = setup(&mut host, &paths(), None).expect_err("setup fails");
    assert!(
        matches!(&error, EffectError::Failed { step, .. } if step == "create the data folder"),
        "{error:?}"
    );
    assert_eq!(host.file_text(&paths().log_file()), None);
}

#[test]
fn refuses_without_elevation_and_for_bad_targets() {
    let mut host = machine();
    host.elevated = false;
    assert_eq!(
        setup(&mut host, &paths(), None),
        Err(EffectError::NotElevated)
    );

    let mut host = machine();
    assert!(matches!(
        setup(&mut host, &paths(), Some("not-an-id")),
        Err(EffectError::InvalidOutputId { .. })
    ));
    let missing = "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000001}";
    assert!(matches!(
        setup(&mut host, &paths(), Some(missing)),
        Err(EffectError::UnknownOutput { .. })
    ));
}

#[test]
fn refuses_when_the_dll_is_not_built() {
    let mut host = machine();
    host.remove_file(&paths().dll_source()).expect("remove");
    assert!(matches!(
        setup(&mut host, &paths(), None),
        Err(EffectError::MissingDll { .. })
    ));
}

#[test]
fn a_failure_at_any_step_restores_the_machine() {
    // Fail the nth call of each operation in turn, until the run succeeds.
    let operations = [
        "set_value",
        "delete_value",
        "create_key",
        "delete_key_tree",
        "take_ownership",
        "set_security",
        "copy",
        "write_text",
        "protect_folder",
        "remove_file",
        "stop_services",
        "start_services",
        "append_line",
    ];
    let mut cases = 0;
    for operation in operations {
        for nth in 1..=80 {
            let mut host = machine();
            host.add_output(NEW_ID, "New", DeviceState::Active, None);
            let initial = host.snapshot();
            host.fail_on(operation, nth);
            match setup(&mut host, &paths(), None) {
                Ok(_) => break,
                Err(EffectError::Failed { ref step, .. }) => {
                    cases += 1;
                    if let Some(loaded) = &host.loaded {
                        assert_eq!(
                            loaded, &initial,
                            "{operation} #{nth}: audio started after the rollback"
                        );
                    }
                    assert!(
                        !step.is_empty(),
                        "{operation} #{nth}: the failing step is named"
                    );
                    assert_eq!(
                        host.snapshot(),
                        initial,
                        "{operation} #{nth}: registry restored"
                    );
                    assert!(
                        host.services_running,
                        "{operation} #{nth}: audio services running"
                    );
                    assert!(
                        host.file_text(&paths().registered_dll()).is_none(),
                        "{operation} #{nth}: copy removed"
                    );
                    assert!(
                        host.file_text(&backup_path(REALTEK_ID)).is_none(),
                        "{operation} #{nth}: backup removed"
                    );
                    assert!(
                        host.file_text(&backup_path(USB_ID)).is_none(),
                        "{operation} #{nth}: usb backup removed"
                    );
                }
                Err(other) => panic!("{operation} #{nth}: unexpected error {other:?}"),
            }
        }
    }
    assert!(cases > 40, "the fault points were exercised: {cases}");
}

#[test]
fn an_interrupted_setup_keeps_the_original_backup() {
    let mut host = machine();
    let initial = host.snapshot();
    setup(&mut host, &paths(), None).expect("setup");
    let key = fx(REALTEK_ID).to_ascii_lowercase();
    let (original, sddl) = &initial[&key];
    let done = host.snapshot()[&key].0.clone();
    let deleted = original
        .iter()
        .filter(|old| !done.iter().any(|new| new.name == old.name))
        .count();
    let written: Vec<_> = done.iter().filter(|new| !original.contains(new)).collect();
    assert!(deleted > 0 && written.len() > 3);

    // The process ended after `cut` changes: nothing was rolled back.
    for cut in 0..deleted + written.len() {
        let mut values = original.clone();
        let mut deletes = cut.min(deleted);
        values.retain(|old| {
            let stays = deletes == 0 || done.iter().any(|new| new.name == old.name);
            deletes -= usize::from(!stays);
            stays
        });
        for new in &written[..cut.saturating_sub(deleted)] {
            values.retain(|old| old.name != new.name);
            values.push((*new).clone());
        }
        host.put_key(&key, values, sddl);

        let report = setup(&mut host, &paths(), None).expect("setup again");
        assert!(report.outputs.iter().all(|output| output.kept_backup));
        remove(&mut host, &paths()).expect("remove");
        assert_eq!(host.snapshot(), initial, "after {cut} changes");
        setup(&mut host, &paths(), None).expect("setup");
    }
}

#[test]
fn rollback_errors_are_reported_when_undo_also_fails() {
    let mut host = machine();
    // Setup fails when it starts the services, and the undo that starts them again fails too.
    host.fail_from("start_services", 1);
    let error = setup(&mut host, &paths(), None).expect_err("setup fails");
    let EffectError::Failed {
        rollback_errors, ..
    } = error
    else {
        panic!("expected a Failed error");
    };
    assert!(!rollback_errors.is_empty());
}

#[test]
fn realtek_fixture_matches_the_lab_values() {
    assert_eq!(realtek_values().len(), 9);
}
