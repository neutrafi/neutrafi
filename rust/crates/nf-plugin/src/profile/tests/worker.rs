use super::*;

#[test]
fn background_worker_publishes_a_loaded_profile() {
    let temp = TempDir::new();
    let mut selected = profile("worker", "Worker profile");
    selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "Test".to_string(),
        source: "user.txt".to_string(),
        file_sha256: "c".repeat(64),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: vec![parametric_band()],
        points: Vec::new(),
        preamp_db: 0.0,
    });
    write_profile(temp.path(), &selected);
    write_active(temp.path(), "worker");

    let (producer, mut consumer) = nf_correction::triple_buffer(BankSet::flat(48_000));
    let (control, commands) = profile_worker_channel();
    let snapshot = Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(48_000)));
    let mut worker = ProfileWorker::start(
        WorkerRequest {
            sample_rate: 48_000,
            selection: ProfileSelection {
                mode: ProfileMode::FollowActiveDesktop,
                profile_id: None,
            },
            fallback_correction_json: crate::correction::default_correction_json(),
            profiles_dir: Some(temp.path().to_path_buf()),
            target: TargetSettings::default(),
        },
        producer,
        control,
        commands,
        snapshot,
        Arc::new(PluginParams::default()),
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let status = worker.status();

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let current = status.lock().expect("status lock").clone();
        if current.state == ProfileRuntimeState::Loaded {
            assert_eq!(current.profile_name.as_deref(), Some("Worker profile"));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "worker did not load the profile in time: {current:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }

    // The worker must have published the compiled bank, not just updated
    // status; a parametric band means one stage.
    let stage_count = consumer.read().correction.stage_count();
    assert!(
        stage_count > 0,
        "the worker must publish a compiled correction bank"
    );

    // Polling must not republish an unchanged profile: otherwise the audio
    // thread would reset its filter state every 300 ms.
    let first_build = consumer.read().build_id();
    thread::sleep(PROFILE_POLL_INTERVAL * 2 + Duration::from_millis(100));
    assert_eq!(
        consumer.read().build_id(),
        first_build,
        "an unchanged profile must not be republished by polling"
    );
    worker.stop();
}

#[test]
fn background_worker_loads_a_correction_file_and_keeps_the_last_good_one() {
    let temp = TempDir::new();
    let good = temp.path().join("good.json");
    let eq = GlobalEq {
        preamp_db: -4.0,
        ..GlobalEq::default()
    };
    let good_text = serde_json::to_string(&eq).expect("serialise");
    fs::write(&good, &good_text).expect("write good file");
    let bad = temp.path().join("bad.json");
    fs::write(&bad, "{\n  \"enabled\": true,\n  broken\n").expect("write bad file");

    let (producer, mut consumer) = nf_correction::triple_buffer(BankSet::flat(48_000));
    let (control, commands) = profile_worker_channel();
    let editor_control = control.clone();
    let snapshot = Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(48_000)));
    let params = Arc::new(PluginParams::default());
    let mut worker = ProfileWorker::start(
        WorkerRequest {
            sample_rate: 48_000,
            selection: ProfileSelection::default(),
            fallback_correction_json: crate::correction::default_correction_json(),
            profiles_dir: Some(temp.path().to_path_buf()),
            target: TargetSettings::default(),
        },
        producer,
        control,
        commands,
        Arc::clone(&snapshot),
        Arc::clone(&params),
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let status = worker.status();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let current = status.lock().expect("status lock").clone();
        if current.state == ProfileRuntimeState::StoredCorrection {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "initial load timed out: {current:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }

    assert!(editor_control.load_file(good.clone()));
    let expected_preamp = 10.0_f32.powf(-4.0 / 20.0);
    loop {
        let loaded = params.correction_file_name().as_deref() == Some("good.json");
        let preamp = consumer.read().eq.preamp_linear();
        if loaded && (preamp - expected_preamp).abs() < 1e-4 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "correction file load timed out: {loaded}, preamp {preamp}"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(params.correction_json_string(), good_text);
    assert_eq!(
        params.profile_selection().mode,
        ProfileMode::StoredCorrection
    );

    // A broken file must not replace the last good correction; the red
    // notice gets the parser's line and column.
    let deadline = Instant::now() + Duration::from_secs(5);
    assert!(editor_control.load_file(bad));
    loop {
        let current = snapshot.lock().expect("snapshot lock").status.clone();
        if current.state == ProfileRuntimeState::Error {
            assert!(current.detail.contains("Could not load correction file"));
            assert!(current.detail.contains("line 3"), "{}", current.detail);
            assert!(current.detail.contains("column"), "{}", current.detail);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "error status timed out: {current:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(params.correction_file_name().as_deref(), Some("good.json"));
    assert_eq!(params.correction_json_string(), good_text);
    let preamp = consumer.read().eq.preamp_linear();
    assert!(
        (preamp - expected_preamp).abs() < 1e-4,
        "last good bank changed: {preamp}"
    );
    worker.stop();
}

#[test]
fn an_unchanged_profile_is_not_republished() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("steady", "Steady"));
    write_active(temp.path(), "steady");

    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::FollowActiveDesktop,
        profile_id: None,
    });
    assert!(
        runtime.refresh(48_000, "{}", Some(temp.path())).is_some(),
        "the first load publishes a bank"
    );
    assert!(
        runtime.refresh(48_000, "{}", Some(temp.path())).is_none(),
        "polling an unchanged profile must not reset audio state"
    );
    assert_eq!(runtime.status().state, ProfileRuntimeState::Loaded);

    let mut changed = profile("steady", "Steady");
    changed.safety.headroom_db = 6.0;
    write_profile(temp.path(), &changed);
    assert!(
        runtime.refresh(48_000, "{}", Some(temp.path())).is_some(),
        "a changed profile is republished"
    );
}

#[test]
fn sample_rate_mismatch_is_reported_but_still_loaded() {
    let temp = TempDir::new();
    let mut selected = profile("rate", "Rate");
    selected.output.sample_rate = 96_000;
    write_profile(temp.path(), &selected);

    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("rate".to_string()),
    });
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_some());
    let status = runtime.status();
    assert_eq!(status.designed_sample_rate, Some(96_000));
    assert!(status.sample_rate_mismatch);
}
