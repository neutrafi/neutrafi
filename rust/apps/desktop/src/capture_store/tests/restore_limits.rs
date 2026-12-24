use super::*;
use serde_json::Value;
use std::fs;

/// Insert `count` desktop recordings under `survey` through one store.
fn fill(root: &Path, survey: &str, count: usize) {
    let store = CaptureStore::with_root(root);
    for point in 0..count {
        store
            .insert(capture(survey, &format!("p{point}"), CaptureChannel::Left))
            .expect("insert within the capture limit");
    }
}

#[test]
fn a_survey_that_would_exceed_the_capture_count_is_reported_not_restored() {
    let root = temp_root("capture-count");
    fill(&root, "survey-a", MAX_CAPTURES);
    // A second store has an empty memory, so it can write one more spot to disk.
    CaptureStore::with_root(&root)
        .insert(capture("survey-a", "q0", CaptureChannel::Left))
        .expect("disk write");

    let store = CaptureStore::with_root(&root);
    let full = store.load_survey("survey-a").unwrap();
    assert_eq!(full.restored.len(), MAX_CAPTURES);
    assert_eq!(full.failures.len(), 1);
    assert_eq!(full.failures[0].position, "q0");
    assert_eq!(full.failures[0].channel, "left");
    assert_eq!(full.failures[0].reason, "capture store is full");
    assert_eq!(store.stats().captures, MAX_CAPTURES);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_new_survey_takes_the_memory_of_older_ones_which_stay_on_disk() {
    let root = temp_root("many-surveys");
    let store = CaptureStore::with_root(&root);
    let measure = |survey: &str| {
        for point in 0..30 {
            store
                .insert(capture(survey, &format!("p{point}"), CaptureChannel::Left))
                .unwrap_or_else(|error| panic!("{survey}, spot {point}: {error}"));
        }
    };
    for survey in ["survey-a", "survey-b", "survey-c"] {
        measure(survey);
    }
    assert_eq!(store.survey_len("survey-c"), 30);
    assert!(store.stats().captures <= MAX_CAPTURES);

    // An analysis of the first one, and Refine, read its files.
    let handles: Vec<String> = (0..30).map(|p| format!("survey-a/p{p}/left")).collect();
    assert_eq!(store.resolve("survey-a", &handles).unwrap().len(), 30);
    measure("survey-d");
    let restored = store.restore_draft("survey-a").unwrap();
    assert_eq!((restored.restored.len(), restored.failures.len()), (30, 0));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_draft_cannot_adopt_phone_recordings_when_the_store_is_already_full() {
    let root = temp_root("adopt-full");
    link_draft(&root, "srv_phone_1", "draft-1");
    let store = CaptureStore::with_root(&root);
    for point in 1..=MAX_CAPTURES {
        store_at(
            &store,
            "srv_phone_1",
            &format!("pt_{point:03}"),
            CaptureChannel::Both,
            impulse(0.5, 2_048),
            1_000 + point as u64,
            None,
        );
    }

    let result = CaptureStore::with_root(&root)
        .restore_draft("draft-1")
        .unwrap();
    assert!(result.restored.is_empty());
    assert_eq!(result.failures.len(), MAX_CAPTURES);
    for failure in &result.failures {
        assert_eq!(failure.channel, "both");
        assert!(
            failure.reason.starts_with("the capture store is full"),
            "{}",
            failure.reason
        );
    }
    assert_eq!(result.failures[0].position, "p0");
    assert_eq!(
        result.failures[MAX_CAPTURES - 1].position,
        format!("p{}", MAX_CAPTURES - 1)
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn phone_recordings_without_a_draft_position_are_skipped_silently() {
    let root = temp_root("unmapped-phone");
    link_draft(&root, "srv_phone_1", "draft-1");
    let store = CaptureStore::with_root(&root);
    store_at(
        &store,
        "draft-1",
        "p0",
        CaptureChannel::Left,
        impulse(0.0, 2_048),
        1_000,
        None,
    );
    store_at(
        &store,
        "srv_phone_1",
        "pt_0",
        CaptureChannel::Both,
        impulse(0.5, 2_048),
        9_000,
        None,
    );

    let result = CaptureStore::with_root(&root)
        .restore_draft("draft-1")
        .unwrap();
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    assert_eq!(handles_of(&result), vec!["draft-1/p0/left".to_string()]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_wav_that_is_not_a_wav_is_refused_even_with_a_matching_checksum() {
    let root = temp_root("not-a-wav");
    CaptureStore::with_root(&root)
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .expect("insert");
    let captures = root.join("surveys/survey-a/captures");
    let junk = b"this is not a WAV file".to_vec();
    fs::write(captures.join("p0-left.wav"), &junk).unwrap();
    let sidecar_path = captures.join("p0-left.json");
    let mut sidecar: Value = serde_json::from_slice(&fs::read(&sidecar_path).unwrap()).unwrap();
    sidecar["sha256"] = Value::String(digest(&junk));
    fs::write(&sidecar_path, serde_json::to_vec(&sidecar).unwrap()).unwrap();

    let result = CaptureStore::with_root(&root)
        .load_survey("survey-a")
        .unwrap();
    assert!(result.restored.is_empty());
    assert_eq!(result.failures.len(), 1);
    assert_eq!(result.failures[0].position, "p0");
    assert!(!result.failures[0].reason.is_empty());
    assert!(!result.failures[0].reason.contains("checksum"));
    fs::remove_dir_all(root).unwrap();
}
