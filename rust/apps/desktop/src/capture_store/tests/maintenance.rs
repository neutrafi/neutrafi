use super::*;

fn scratch(label: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("nf-maint-{label}-{}-{unique}", std::process::id()))
}

#[test]
fn delete_survey_refuses_bad_ids_and_removes_files_and_memory() {
    let root = scratch("delete");
    let store = CaptureStore::with_root(&root);
    store
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .unwrap();
    store
        .insert(capture("survey-a", "p1", CaptureChannel::Right))
        .unwrap();
    for bad in ["", "..", "a/b", "bad\\name"] {
        let error = store.delete_survey(bad).expect_err("bad id refused");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "id {bad:?}");
    }
    assert_eq!(store.stats().captures, 2, "refused ids remove nothing");
    link_draft(&root, "srv_phone_1", "survey-a");
    assert_eq!(store.delete_survey("survey-a").unwrap(), 2);
    assert!(!root.join("surveys/srv_phone_1").exists(), "its phone link");
    assert!(!root.join("surveys/survey-a").exists());
    assert_eq!(store.survey_len("survey-a"), 0);
    assert_eq!(store.stats(), CaptureStoreStats::default());
    assert_eq!(store.delete_survey("survey-a").unwrap(), 0, "already gone");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn delete_survey_also_removes_phone_impulse_folder() {
    let root = scratch("phone-ir");
    let ir = root.join("room/srv_phone_9/ir");
    std::fs::create_dir_all(&ir).unwrap();
    std::fs::write(ir.join("pt_001.wav"), b"wav").unwrap();
    let store = CaptureStore::with_root(&root);
    store.delete_survey("srv_phone_9").unwrap();
    assert!(!root.join("room/srv_phone_9/ir").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn storage_usage_counts_saved_recordings_and_phone_impulses() {
    let root = scratch("usage");
    let store = CaptureStore::with_root(&root);
    assert_eq!(store.storage_usage().unwrap(), 0, "no folders yet");
    assert_eq!(CaptureStore::new().storage_usage().unwrap(), 0, "no root");

    store
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .unwrap();
    let after_insert = store.storage_usage().unwrap();
    assert!(after_insert > 0);
    assert_eq!(store.survey_usage("survey-a").unwrap(), after_insert);
    assert_eq!(store.survey_usage("survey-gone").unwrap(), 0);
    assert!(store.survey_usage("../room").is_err());

    // Phone impulses count only for a valid srv_ survey folder.
    std::fs::create_dir_all(root.join("surveys/srv_ok1")).unwrap();
    std::fs::create_dir_all(root.join("room/srv_ok1/ir")).unwrap();
    std::fs::write(root.join("room/srv_ok1/ir/pt.wav"), [0_u8; 10]).unwrap();
    std::fs::create_dir_all(root.join("surveys/plain")).unwrap();
    std::fs::create_dir_all(root.join("room/plain/ir")).unwrap();
    std::fs::write(root.join("room/plain/ir/pt.wav"), [0_u8; 500]).unwrap();
    assert_eq!(store.storage_usage().unwrap(), after_insert + 10);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn clear_all_removes_everything_and_is_safe_when_empty() {
    let root = scratch("clear");
    let store = CaptureStore::with_root(&root);
    store.clear_all().expect("nothing to clear");
    store
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .unwrap();
    std::fs::create_dir_all(root.join("surveys/srv_gone")).unwrap();
    std::fs::create_dir_all(root.join("room/srv_gone/ir")).unwrap();
    std::fs::write(root.join("room/srv_gone/ir/pt.wav"), b"x").unwrap();
    store.clear_all().unwrap();
    assert!(!root.join("surveys").exists());
    assert!(!root.join("room/srv_gone/ir").exists());
    assert_eq!(store.stats(), CaptureStoreStats::default());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn retention_keeps_loose_files_and_drops_old_folders_without_captures() {
    let root = scratch("retain-skip");
    std::fs::create_dir_all(root.join("surveys/no-captures")).unwrap();
    std::fs::write(root.join("surveys/loose.txt"), b"not a survey").unwrap();
    let store = CaptureStore::with_root(&root);
    let now = std::time::SystemTime::now();
    store.retain_recent(now).unwrap();
    assert!(root.join("surveys/no-captures").exists());
    let far_future = now + std::time::Duration::from_secs(90 * 86400);
    store.retain_recent(far_future).unwrap();
    assert!(!root.join("surveys/no-captures").exists());
    assert!(root.join("surveys/loose.txt").exists());
    std::fs::remove_dir_all(root).unwrap();
    // No root and no surveys folder are both fine.
    CaptureStore::new()
        .retain_recent(std::time::SystemTime::now())
        .unwrap();
}
