use super::*;

fn scratch(label: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "nf-handles-{label}-{}-{unique}",
        std::process::id()
    ))
}

#[test]
fn release_handles_frees_only_the_named_spots_and_their_files() {
    let root = scratch("release");
    let store = CaptureStore::with_root(&root);
    store
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .unwrap();
    store
        .insert(capture("survey-a", "p1", CaptureChannel::Left))
        .unwrap();
    store
        .insert(capture("survey-a", "p2", CaptureChannel::Both))
        .unwrap();
    let dir = root.join("surveys/survey-a/captures");
    assert!(dir.join("p1-left.wav").exists());

    assert!(store.release_handles("", &[]).is_err(), "bad id refused");
    assert_eq!(store.release_handles("survey-a", &[]).unwrap(), 0);
    assert_eq!(store.stats().captures, 3, "an empty list releases nothing");
    assert_eq!(
        store
            .release_handles("survey-z", &["survey-a/p0/left".into()])
            .unwrap(),
        0
    );

    let handles = [
        "survey-a/p1/left".to_string(),
        "survey-a/p9/left".to_string(),
    ];
    assert_eq!(store.release_handles("survey-a", &handles).unwrap(), 1);
    assert!(!dir.join("p1-left.wav").exists());
    assert!(!dir.join("p1-left.json").exists());
    assert!(
        dir.join("p0-left.wav").exists(),
        "other spots keep their files"
    );
    assert_eq!(store.stats().captures, 2);
    assert!(store
        .resolve("survey-a", &["survey-a/p0/left".to_string()])
        .is_ok());
    assert_eq!(
        store
            .resolve("survey-a", &["survey-a/p1/left".to_string()])
            .unwrap_err()
            .code(),
        "capture.unknown"
    );

    let rest = [
        "survey-a/p0/left".to_string(),
        "survey-a/p2/both".to_string(),
    ];
    assert_eq!(store.release_handles("survey-a", &rest).unwrap(), 2);
    assert_eq!(store.stats(), CaptureStoreStats::default());
    let _ = std::fs::remove_dir_all(root);
}
