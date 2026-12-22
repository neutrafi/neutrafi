use super::*;

#[test]
fn restore_draft_adds_phone_recordings_and_keeps_the_newest_per_position() {
    let root = temp_root("merge");
    link_draft(&root, "srv_phone_1", "draft-1");
    let store = CaptureStore::with_root(&root);
    // Position 1: desktop L/R (t=1000) against a phone recording (t=2000). Phone is newer.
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
        "draft-1",
        "p0",
        CaptureChannel::Right,
        impulse(0.0, 2_048),
        1_000,
        None,
    );
    store_at(
        &store,
        "srv_phone_1",
        "pt_001",
        CaptureChannel::Both,
        impulse(0.5, 2_048),
        2_000,
        Some("sha-first"),
    );
    // Position 2: desktop L/R (t=5000) against a phone recording (t=3000). Desktop is newer.
    store_at(
        &store,
        "draft-1",
        "p1",
        CaptureChannel::Left,
        impulse(0.0, 2_048),
        5_000,
        None,
    );
    store_at(
        &store,
        "draft-1",
        "p1",
        CaptureChannel::Right,
        impulse(0.0, 2_048),
        5_000,
        None,
    );
    store_at(
        &store,
        "srv_phone_1",
        "pt_002",
        CaptureChannel::Both,
        impulse(0.5, 2_048),
        3_000,
        Some("sha-second"),
    );
    // Position 3: only a phone recording, so it is added.
    store_at(
        &store,
        "srv_phone_1",
        "pt_003",
        CaptureChannel::Both,
        impulse(0.5, 2_048),
        100,
        None,
    );

    // A fresh store reloads everything from disk, as after a restart.
    let fresh = CaptureStore::with_root(&root);
    let result = fresh.restore_draft("draft-1").unwrap();
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    assert_eq!(
        handles_of(&result),
        vec![
            "draft-1/p0/both".to_string(),
            "draft-1/p1/left".to_string(),
            "draft-1/p1/right".to_string(),
            "draft-1/p2/both".to_string(),
        ]
    );
    let adopted_first = result
        .restored
        .iter()
        .find(|s| s.handle == "draft-1/p0/both")
        .unwrap();
    assert_eq!(adopted_first.survey_id, "draft-1");
    assert_eq!(adopted_first.point_id, "p0");
    assert_eq!(adopted_first.upload_sha256.as_deref(), Some("sha-first"));
    assert_eq!(adopted_first.captured_at_ms, Some(2_000));

    // Analysis resolves the draft's handles, and the phone samples are the ones stored.
    let resolved = fresh
        .resolve("draft-1", &handles_of(&result))
        .expect("every restored handle resolves under the draft");
    assert_eq!(resolved.len(), 4);
    let phone_samples = fresh
        .resolve("srv_phone_1", &["srv_phone_1/pt_001/both".to_string()])
        .unwrap()
        .remove(0)
        .samples;
    let adopted = resolved
        .iter()
        .find(|capture| capture.summary.handle == "draft-1/p0/both")
        .unwrap();
    assert_eq!(adopted.samples, phone_samples);

    // Restoring again changes nothing: no duplicates, no double counting.
    let again = fresh.restore_draft("draft-1").unwrap();
    assert_eq!(handles_of(&again), handles_of(&result));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_position_captured_in_both_channel_modes_counts_once() {
    let root = temp_root("collision");
    link_draft(&root, "srv_phone_2", "draft-mono");
    link_draft(&root, "srv_phone_3", "draft-sub");
    let store = CaptureStore::with_root(&root);
    // Mono draft: the desktop "both" recording shares the phone's handle. The phone is newer.
    store_at(
        &store,
        "draft-mono",
        "p0",
        CaptureChannel::Both,
        impulse(0.0, 2_048),
        1_000,
        None,
    );
    store_at(
        &store,
        "srv_phone_2",
        "pt_001",
        CaptureChannel::Both,
        impulse(0.5, 2_048),
        2_000,
        Some("sha-mono"),
    );
    // Sub draft: the desktop recording is newer, so the phone one is left out.
    store_at(
        &store,
        "draft-sub",
        "p0",
        CaptureChannel::Both,
        impulse(0.0, 2_048),
        9_000,
        None,
    );
    store_at(
        &store,
        "srv_phone_3",
        "pt_001",
        CaptureChannel::Both,
        impulse(0.5, 2_048),
        2_000,
        Some("sha-sub"),
    );

    let fresh = CaptureStore::with_root(&root);
    let mono = fresh.restore_draft("draft-mono").unwrap();
    assert_eq!(handles_of(&mono), vec!["draft-mono/p0/both".to_string()]);
    assert_eq!(mono.restored[0].upload_sha256.as_deref(), Some("sha-mono"));

    let sub = fresh.restore_draft("draft-sub").unwrap();
    assert_eq!(handles_of(&sub), vec!["draft-sub/p0/both".to_string()]);
    assert_eq!(sub.restored[0].upload_sha256, None);
    assert_eq!(sub.restored[0].captured_at_ms, Some(9_000));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_draft_without_a_link_restores_only_its_own_recordings() {
    let root = temp_root("unlinked");
    let store = CaptureStore::with_root(&root);
    store_at(
        &store,
        "draft-solo",
        "p0",
        CaptureChannel::Left,
        impulse(0.0, 2_048),
        1_000,
        None,
    );
    store_at(
        &store,
        "srv_elsewhere",
        "pt_001",
        CaptureChannel::Both,
        impulse(0.5, 2_048),
        2_000,
        None,
    );
    let result = CaptureStore::with_root(&root)
        .restore_draft("draft-solo")
        .unwrap();
    assert_eq!(handles_of(&result), vec!["draft-solo/p0/left".to_string()]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn upload_hash_and_capture_time_survive_a_restart_and_old_sidecars_still_load() {
    let root = temp_root("sidecar");
    let store = CaptureStore::with_root(&root);
    store_at(
        &store,
        "srv_sidecar",
        "pt_001",
        CaptureChannel::Both,
        impulse(0.0, 2_048),
        4_242,
        Some("abc123"),
    );
    // A recording saved without a time gets the store's clock.
    let desktop = store
        .insert(NewCapture {
            survey_id: "srv_sidecar".into(),
            point_id: "pt_002".into(),
            label: "pt_002".into(),
            channel: CaptureChannel::Left,
            sample_rate: SAMPLE_RATE,
            samples: impulse(0.0, 2_048),
            arrival_ms: None,
            clipped: false,
            drift_ppm: None,
            drift_warning: None,
        })
        .unwrap();
    assert!(desktop.captured_at_ms.is_some());

    let restored = CaptureStore::with_root(&root)
        .load_survey("srv_sidecar")
        .unwrap();
    let phone = restored
        .restored
        .iter()
        .find(|s| s.point_id == "pt_001")
        .unwrap();
    assert_eq!(phone.upload_sha256.as_deref(), Some("abc123"));
    assert_eq!(phone.captured_at_ms, Some(4_242));

    // A sidecar written before these fields existed loads with them empty.
    let sidecar = root.join("surveys/srv_sidecar/captures/pt_001-both.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("uploadSha256");
    value.as_object_mut().unwrap().remove("capturedAtMs");
    value["metrics"]
        .as_object_mut()
        .unwrap()
        .remove("uploadSha256");
    value["metrics"]
        .as_object_mut()
        .unwrap()
        .remove("capturedAtMs");
    std::fs::write(&sidecar, serde_json::to_vec(&value).unwrap()).unwrap();
    let legacy = CaptureStore::with_root(&root)
        .load_survey("srv_sidecar")
        .unwrap();
    let old = legacy
        .restored
        .iter()
        .find(|s| s.point_id == "pt_001")
        .unwrap();
    assert_eq!(old.upload_sha256, None);
    assert_eq!(old.captured_at_ms, None);
    assert!(legacy.failures.is_empty(), "{:?}", legacy.failures);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn parses_channel_spellings() {
    assert_eq!(CaptureChannel::parse("L"), Some(CaptureChannel::Left));
    assert_eq!(CaptureChannel::parse("left"), Some(CaptureChannel::Left));
    assert_eq!(CaptureChannel::parse(" R "), Some(CaptureChannel::Right));
    assert_eq!(CaptureChannel::parse("both"), Some(CaptureChannel::Both));
    assert_eq!(CaptureChannel::parse("mono"), Some(CaptureChannel::Both));
    assert_eq!(CaptureChannel::parse("centre"), None);
    assert_eq!(CaptureChannel::Left.as_str(), "left");
}
