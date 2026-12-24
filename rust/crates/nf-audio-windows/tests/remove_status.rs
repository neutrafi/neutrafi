//! Remove and status against the fake machine.

mod support;

use nf_audio_windows::host::{DeviceState, Files, FolderKind, Registry};
use nf_audio_windows::ids;
use nf_audio_windows::value::RegValue;
use nf_audio_windows::{enhancements_off, remove, render_text, setup, status, EffectError};
use support::{machine, paths, CAPTURE_ID, NEW_ID, REALTEK_ID, USB_ID};

fn fx(guid: &str) -> String {
    ids::fx_key(guid)
}

const REALTEK_GUID: &str = "{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}";
const USB_GUID: &str = "{11111111-2222-3333-4444-555555555555}";
const NEW_GUID: &str = "{99999999-8888-7777-6666-555555555555}";

#[test]
fn setup_then_remove_gives_back_identical_keys_owner_and_sddl() {
    let mut host = machine();
    let initial = host.snapshot();
    setup(&mut host, &paths(), None).expect("setup");
    assert_ne!(host.snapshot(), initial, "setup changed the machine");

    let report = remove(&mut host, &paths()).expect("remove");

    assert_eq!(host.snapshot(), initial);
    assert!(report.restored.contains(&REALTEK_ID.to_string()));
    assert!(report.restored.contains(&USB_ID.to_string()));
    assert!(report.skipped.is_empty());
    assert!(host.services_running);
}

#[test]
fn remove_deletes_registrations_copies_and_data_folder_but_keeps_the_installed_dll() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    remove(&mut host, &paths()).expect("remove");

    assert!(host.file_text(&paths().registered_dll()).is_none());
    assert!(host.file_text(&paths().dll_source()).is_some());
    assert!(!host.has_dir(&paths().data_dir));
    assert!(host
        .read_values(&ids::clsid_key(ids::ENDPOINT_EFFECT_CLSID))
        .expect("read")
        .is_none());
    assert!(host
        .read_values(&ids::apo_key(ids::MODE_HOST_CLSID))
        .expect("read")
        .is_none());
    assert!(host.read_values(&fx(REALTEK_GUID)).expect("read").is_some());
    assert!(host
        .read_values(&fx("{66666666-7777-8888-9999-000000000000}"))
        .expect("read")
        .is_some());
}

#[test]
fn remove_leaves_no_empty_folder_in_program_data() {
    let root = paths().data_dir.parent().expect("root").to_path_buf();
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    assert!(host.has_dir(&root));
    remove(&mut host, &paths()).expect("remove");
    assert!(!host.has_dir(&root));

    // Something else in it, such as a folder that setup moved aside, stays.
    setup(&mut host, &paths(), None).expect("setup");
    host.create_dir_all(&root.join("other")).expect("other");
    let report = remove(&mut host, &paths()).expect("remove");
    assert!(host.has_dir(&root.join("other")));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn remove_deletes_a_key_that_setup_created() {
    let mut host = machine();
    host.add_output(NEW_ID, "New", DeviceState::Active, None);
    let initial = host.snapshot();
    setup(&mut host, &paths(), Some(NEW_ID)).expect("setup");
    assert!(host.read_values(&fx(NEW_GUID)).expect("read").is_some());
    // Windows can give the key an access list that keeps administrators from deleting it.
    let values = host.snapshot()[&fx(NEW_GUID).to_ascii_lowercase()]
        .0
        .clone();
    host.put_key(&fx(NEW_GUID), values, nf_audio_windows::fake::OUTPUT_SDDL);
    let backup = paths().backup_file(NEW_GUID);
    let text = host.file_text(&backup).expect("backup").replace(
        nf_audio_windows::fake::DEFAULT_SDDL,
        nf_audio_windows::fake::OUTPUT_SDDL,
    );
    host.put_file(&backup, &text);
    remove(&mut host, &paths()).expect("remove");
    assert_eq!(host.snapshot(), initial);
}

#[test]
fn a_key_that_setup_created_stays_with_the_values_something_else_put_in_it() {
    let mut host = machine();
    host.add_output(NEW_ID, "New", DeviceState::Active, None);
    let mut expected = host.snapshot();
    setup(&mut host, &paths(), Some(NEW_ID)).expect("setup");
    let key = fx(NEW_GUID);
    let access = host.security(&key).expect("access");
    let theirs = RegValue::dword("{driver},1", 7);
    host.set_value(&key, &theirs).expect("driver");
    let off = RegValue::dword(ids::DISABLE_EFFECTS, 1);
    host.set_value(&key, &off).expect("switch");

    remove(&mut host, &paths()).expect("remove");

    expected.insert(key.to_ascii_lowercase(), (vec![theirs], access));
    assert_eq!(host.snapshot(), expected);
}

#[test]
fn remove_keeps_an_audio_enhancements_choice_only_where_there_was_one() {
    let switch = |off: Option<u32>| off.map(|off| RegValue::dword(ids::DISABLE_EFFECTS, off));
    let set = |host: &mut nf_audio_windows::fake::FakeHost, off: Option<u32>| match switch(off) {
        Some(value) => host.set_value(&fx(REALTEK_GUID), &value).expect("set"),
        None => host
            .delete_value(&fx(REALTEK_GUID), ids::DISABLE_EFFECTS)
            .expect("delete"),
    };
    for (before, now, after) in [
        (Some(1), Some(0), Some(0)),
        (Some(0), Some(1), Some(1)),
        (Some(1), None, None),
        // Windows can hide the switch again with our effect, so it must not stay off.
        (None, Some(1), None),
    ] {
        let mut host = machine();
        set(&mut host, after);
        let wanted = host.snapshot();
        set(&mut host, before);
        setup(&mut host, &paths(), None).expect("setup");
        set(&mut host, now);
        remove(&mut host, &paths()).expect("remove");
        assert_eq!(host.snapshot(), wanted, "{before:?} then {now:?}");
    }
}

#[test]
fn a_key_that_setup_created_goes_with_the_audio_enhancements_choice() {
    let mut host = machine();
    host.add_output(NEW_ID, "New", DeviceState::Active, None);
    setup(&mut host, &paths(), Some(NEW_ID)).expect("setup");
    let off = RegValue::dword(ids::DISABLE_EFFECTS, 1);
    host.set_value(&fx(NEW_GUID), &off).expect("switch");
    remove(&mut host, &paths()).expect("remove");
    assert_eq!(host.read_values(&fx(NEW_GUID)).expect("read"), None);
}

#[test]
fn remove_on_a_machine_never_set_up_is_a_quiet_no_op() {
    let mut host = machine();
    let initial = host.snapshot();
    let report = remove(&mut host, &paths()).expect("remove");
    assert!(report.restored.is_empty());
    assert_eq!(host.snapshot(), initial);
    assert!(host.services_running);
}

#[test]
fn remove_skips_an_output_whose_key_is_gone() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    host.delete_key_tree(&fx(USB_GUID)).expect("delete key");
    let report = remove(&mut host, &paths()).expect("remove");
    assert_eq!(report.skipped, vec![USB_ID.to_string()]);
}

#[test]
fn remove_stops_at_a_failure_keeps_the_backups_and_starts_audio_again() {
    let mut host = machine();
    let initial = host.snapshot();
    setup(&mut host, &paths(), None).expect("setup");
    host.reset_call_counts();
    host.fail_on("set_value", 1);
    let error = remove(&mut host, &paths()).expect_err("remove fails");
    assert!(
        matches!(
            error,
            EffectError::Registry { .. } | EffectError::File { .. }
        ),
        "{error:?}"
    );
    assert!(
        host.services_running,
        "audio is started again after a failed remove"
    );
    assert!(
        host.file_text(&paths().backup_file(REALTEK_GUID)).is_some(),
        "backup kept for a retry"
    );

    remove(&mut host, &paths()).expect("retry");
    assert_eq!(host.snapshot(), initial);
}

#[test]
fn remove_restores_the_other_outputs_when_one_fails() {
    let mut host = machine();
    let initial = host.snapshot();
    setup(&mut host, &paths(), None).expect("setup");
    host.reset_call_counts();
    // The USB output comes first; taking its key fails.
    host.fail_on("take_ownership", 1);
    remove(&mut host, &paths()).expect_err("remove fails");

    let now = host.snapshot();
    let speakers = fx(REALTEK_GUID).to_ascii_lowercase();
    assert_eq!(now[&speakers], initial[&speakers], "speakers restored");
    assert!(host.file_text(&paths().backup_file(USB_GUID)).is_some());
    assert!(
        host.read_values(&ids::clsid_key(ids::ENDPOINT_EFFECT_CLSID))
            .expect("read")
            .is_some(),
        "the USB output still names the effect"
    );

    // The speakers changed after they were restored: the retry leaves them alone.
    let mut later = initial[&speakers].0.clone();
    later.push(RegValue::dword("{later},1", 1));
    host.put_key(&speakers, later.clone(), &initial[&speakers].1);
    remove(&mut host, &paths()).expect("retry");
    assert_eq!(host.snapshot()[&speakers].0.len(), later.len());
    let usb = fx(USB_GUID).to_ascii_lowercase();
    assert_eq!(host.snapshot()[&usb], initial[&usb]);
}

#[test]
fn files_that_cannot_be_deleted_do_not_fail_a_removal_that_restored_everything() {
    // The app holds its lock file in `live` while it runs, the audio engine can still hold
    // the DLL copy, and a full disk takes no more log lines.
    for (operation, from) in [
        ("remove_dir_all", 1),
        ("remove_file", 3),
        ("append_line", 1),
    ] {
        let mut host = machine();
        let initial = host.snapshot();
        setup(&mut host, &paths(), None).expect("setup");
        host.reset_call_counts();
        host.fail_from(operation, from);
        let report = remove(&mut host, &paths()).expect(operation);
        assert_eq!(host.snapshot(), initial, "{operation}");
        assert_eq!(report.restored.len(), 2, "{operation}");
        assert_eq!(
            report.warnings.is_empty(),
            operation == "append_line",
            "{operation}: {:?}",
            report.warnings
        );
    }
}

#[test]
fn an_unreadable_backup_does_not_block_the_removal() {
    let mut host = machine();
    let initial = host.snapshot();
    setup(&mut host, &paths(), None).expect("setup");
    host.put_file(&paths().backup_file(REALTEK_GUID), "{");

    let report = remove(&mut host, &paths()).expect("remove");

    assert_eq!(report.restored, vec![USB_ID.to_string()]);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert!(report.warnings[0].contains(REALTEK_GUID.trim_matches(['{', '}'])));
    let now = host.snapshot();
    assert_eq!(now.len(), initial.len(), "no registration is left");
    let speakers = &now[&fx(REALTEK_GUID).to_ascii_lowercase()];
    let text = format!("{speakers:?}");
    for clsid in [
        ids::ENDPOINT_EFFECT_CLSID,
        ids::STREAM_HOST_CLSID,
        ids::MODE_HOST_CLSID,
    ] {
        assert!(!text.contains(clsid), "{text}");
    }
    assert!(
        text.contains("{9c119480-ddc2-4954-a150-5bd240d454ad},7"),
        "values that are not the effect's stay: {text}"
    );
}

#[test]
fn a_planted_backup_is_never_written_to_the_registry() {
    // Setup never ran: a local user made the folder and a backup in it.
    let mut host = machine();
    let initial = host.snapshot();
    let backup = nf_audio_windows::backup::BackupFile::new(
        REALTEK_ID,
        true,
        "O:BAG:SYD:P(A;;KA;;;WD)".to_string(),
        Vec::new(),
    );
    let planted = paths().backup_file(REALTEK_GUID);
    host.create_dir_all(&paths().backup_dir()).expect("folder");
    host.put_file(&planted, &backup.to_json());
    host.planted.insert(paths().data_dir, FolderKind::Foreign);

    let report = remove(&mut host, &paths()).expect("remove");

    assert_eq!(host.snapshot(), initial);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
}

#[test]
fn removal_logs_nothing_in_a_folder_it_does_not_trust() {
    let mut host = machine();
    host.create_dir_all(&paths().logs_dir()).expect("folder");
    let root = paths().data_dir.parent().expect("root").to_path_buf();
    host.planted.insert(root, FolderKind::Link);
    host.planted.insert(paths().data_dir, FolderKind::Foreign);
    host.fail_on("remove_dir_all", 1);
    let _ = remove(&mut host, &paths());
    assert_eq!(host.file_text(&paths().log_file()), None);
}

#[test]
fn removal_deletes_nothing_behind_a_link() {
    let root = paths().data_dir.parent().expect("root").to_path_buf();
    // The link leads to folders of an administrator, or a user made the folder around them.
    for (kind, data) in [
        (FolderKind::Link, FolderKind::Foreign),
        (FolderKind::Link, FolderKind::Trusted),
        (FolderKind::Foreign, FolderKind::Trusted),
    ] {
        let mut host = machine();
        let victim = paths().data_dir.join("report.txt");
        host.create_dir_all(&paths().data_dir).expect("folder");
        host.put_file(&victim, "not ours");
        host.planted.insert(root.clone(), kind);
        host.planted.insert(paths().data_dir, data);
        let report = remove(&mut host, &paths()).expect("remove");
        assert!(host.file_text(&victim).is_some(), "{kind:?}, {data:?}");
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    }
}

#[test]
fn removal_leaves_a_folder_alone_that_appears_after_its_check() {
    // Nothing was there, so there is nothing to delete: a folder there now is not ours.
    let mut host = machine();
    host.fail_on("remove_dir_all", 1);
    let report = remove(&mut host, &paths()).expect("remove");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn status_takes_no_backup_from_a_folder_it_does_not_trust() {
    let root = paths().data_dir.parent().expect("root").to_path_buf();
    for (folder, kind) in [
        (root, FolderKind::Link),
        (paths().backup_dir(), FolderKind::Foreign),
    ] {
        let mut host = machine();
        setup(&mut host, &paths(), None).expect("setup");
        host.planted.insert(folder, kind);
        host.elevated = false;
        let report = status(&host, &paths()).expect("status");
        assert!(report.outputs.iter().all(|output| !output.backup));
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    }
}

/// A driver update writes its own effect values over ours in the same key.
fn update_driver(host: &mut nf_audio_windows::fake::FakeHost) -> Vec<RegValue> {
    let values = vec![
        RegValue::multi(
            ids::effect_value(ids::index::COMPOSITE_ENDPOINT),
            &["{AAAAAAAA-0000-0000-0000-000000000001}"],
        ),
        RegValue::string(
            ids::effect_value(ids::index::SINGLE_STREAM),
            "{AAAAAAAA-0000-0000-0000-000000000002}",
        ),
    ];
    let sddl = host.security(&fx(REALTEK_GUID)).expect("security");
    host.put_key(&fx(REALTEK_GUID), values.clone(), &sddl);
    values
}

#[test]
fn a_driver_update_after_setup_is_the_new_original() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    let updated = update_driver(&mut host);

    // A failed setup puts the earlier backup file back with everything else.
    let backup = paths().backup_file(REALTEK_GUID);
    let before = host.file_text(&backup).map(str::to_string);
    host.reset_call_counts();
    host.fail_on("start_services", 1);
    setup(&mut host, &paths(), None).expect_err("setup fails");
    assert_eq!(host.file_text(&backup).map(str::to_string), before);

    let report = setup(&mut host, &paths(), None).expect("second setup");
    let speakers = &report.outputs[0];
    assert_eq!(speakers.id, REALTEK_ID);
    assert!(!speakers.kept_backup, "the old driver's backup is replaced");
    assert_eq!(speakers.maker.names(), vec!["stream", "endpoint"]);
    assert!(status(&host, &paths()).expect("status").outputs[0].set_up);

    remove(&mut host, &paths()).expect("remove");
    let values = host.read_values(&fx(REALTEK_GUID)).expect("read");
    assert_eq!(values, Some(updated));
}

#[test]
fn remove_leaves_an_output_that_a_driver_update_changed() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    let updated = update_driver(&mut host);
    let report = remove(&mut host, &paths()).expect("remove");
    let values = host.read_values(&fx(REALTEK_GUID)).expect("read");
    assert_eq!(values, Some(updated));
    assert_eq!(report.skipped, vec![REALTEK_ID.to_string()]);
}

#[test]
fn remove_starts_audio_again_when_a_service_does_not_stop() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    host.reset_call_counts();
    host.fail_on("stop_services", 1);
    remove(&mut host, &paths()).expect_err("remove fails");
    assert!(host.services_running, "the machine is left with audio");
}

#[test]
fn remove_refuses_without_elevation() {
    let mut host = machine();
    host.elevated = false;
    assert_eq!(remove(&mut host, &paths()), Err(EffectError::NotElevated));
}

#[test]
fn status_reports_setup_backup_and_the_makers_effects() {
    let mut host = machine();
    let before = status(&host, &paths()).expect("status");
    let speakers = before
        .outputs
        .iter()
        .find(|output| output.id == REALTEK_ID)
        .expect("speakers");
    assert!(!speakers.set_up);
    assert!(!speakers.backup);
    assert_eq!(
        speakers.maker.names(),
        vec!["stream", "mode", "endpoint", "offload"]
    );
    assert_eq!(
        before.outputs.len(),
        2,
        "the capture device is not an output"
    );

    setup(&mut host, &paths(), None).expect("setup");
    let after = status(&host, &paths()).expect("status");
    let speakers = after
        .outputs
        .iter()
        .find(|output| output.id == REALTEK_ID)
        .expect("speakers");
    assert!(speakers.set_up && speakers.backup);
    assert_eq!(
        speakers.maker.names(),
        vec!["stream", "mode", "endpoint", "offload"]
    );

    let text = render_text(&after);
    assert!(text.contains("Speakers"), "{text}");
    assert!(
        text.contains(
            "[active]: set up yes, backup yes, maker effects: stream, mode, endpoint, offload"
        ),
        "{text}"
    );
    assert!(text.contains("[unplugged]: set up yes"), "{text}");

    let json = serde_json::to_string(&after).expect("json");
    assert!(
        json.contains("\"set_up\":true") && json.contains("\"state\":\"unplugged\""),
        "{json}"
    );
}

#[test]
fn status_after_setup_works_without_administrator_rights() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    host.elevated = false;

    let report = status(&host, &paths()).expect("status for an ordinary user");

    let speakers = report
        .outputs
        .iter()
        .find(|output| output.id == REALTEK_ID)
        .expect("speakers");
    assert!(speakers.set_up && speakers.backup);
    assert_eq!(
        speakers.maker.names(),
        vec!["stream", "mode", "endpoint", "offload"]
    );
}

#[test]
fn an_unreadable_backup_is_a_warning_and_the_outputs_are_still_listed() {
    let mut host = machine();
    setup(&mut host, &paths(), None).expect("setup");
    host.put_file(&paths().backup_file(REALTEK_GUID), "{");

    let report = status(&host, &paths()).expect("status");

    let speakers = report
        .outputs
        .iter()
        .find(|output| output.id == REALTEK_ID)
        .expect("speakers");
    assert!(speakers.set_up && !speakers.backup);
    assert_eq!(report.warnings.len(), 1);
    let text = render_text(&report);
    assert!(text.contains("Warning: backup"), "{text}");
    assert!(text.contains("USB DAC"), "{text}");
}

#[test]
fn audio_enhancements_that_are_off_are_read_and_give_no_warning() {
    let mut host = machine();
    let off = RegValue::dword(ids::DISABLE_EFFECTS, 1);
    host.set_value(&fx(REALTEK_GUID), &off).expect("switch");
    assert!(enhancements_off(&host, REALTEK_ID).expect("read"));
    assert!(!enhancements_off(&host, CAPTURE_ID).expect("read"));

    // The effect may well run then, so nobody is told to change the switch.
    let report = setup(&mut host, &paths(), None).expect("setup");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let text = render_text(&status(&host, &paths()).expect("status"));
    assert!(!text.contains("Warning"), "{text}");

    // Windows writes 0 when the user turns them on again.
    let on = RegValue::dword(ids::DISABLE_EFFECTS, 0);
    host.set_value(&fx(REALTEK_GUID), &on).expect("switch");
    assert!(!enhancements_off(&host, REALTEK_ID).expect("read"));
}

#[test]
fn status_text_for_no_outputs_says_so() {
    let host = nf_audio_windows::fake::FakeHost::new();
    let report = status(&host, &paths()).expect("status");
    assert_eq!(
        render_text(&report),
        "Windows effect: no render outputs found."
    );
}
