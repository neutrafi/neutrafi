//! Worker commands driven from the control handle: a reload picks up a
//! changed profile file, and a bad correction file is reported in the status
//! while the last good correction stays in use.

use super::*;

fn start_worker(dir: &Path, selection: ProfileSelection) -> (ProfileWorker, ProfileUpdateHandle) {
    let (producer, _consumer) = nf_correction::triple_buffer(BankSet::flat(48_000));
    let (control, commands) = profile_worker_channel();
    let handle = control.clone();
    // A reload reads the selection from the plugin params, not the request.
    let params = Arc::new(PluginParams::default());
    params
        .set_profile_selection(&selection)
        .expect("store selection");
    let snapshot = Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(48_000)));
    let worker = ProfileWorker::start(
        WorkerRequest::from_params(&params, 48_000, Some(dir.to_path_buf())),
        producer,
        control,
        commands,
        snapshot,
        params,
    );
    (worker, handle)
}

/// Poll the shared status until `done` accepts it, or fail after five seconds.
fn wait_for_status(
    status: &Arc<Mutex<ProfileStatus>>,
    what: &str,
    done: impl Fn(&ProfileStatus) -> bool,
) -> ProfileStatus {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let current = status.lock().expect("status lock").clone();
        if done(&current) {
            return current;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {current:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn reload_command_publishes_a_profile_edited_on_disk() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("edit", "Before the edit"));
    write_active(temp.path(), "edit");
    let (mut worker, control) = start_worker(
        temp.path(),
        ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: None,
        },
    );
    let status = worker.status();
    wait_for_status(&status, "the first load", |current| {
        current.profile_name.as_deref() == Some("Before the edit")
    });

    write_profile(temp.path(), &profile("edit", "After the edit"));
    assert!(control.reload(), "a running worker accepts a reload");

    let current = wait_for_status(&status, "the reloaded name", |current| {
        current.profile_name.as_deref() == Some("After the edit")
    });
    assert_eq!(current.state, ProfileRuntimeState::Loaded);
    worker.stop();
}

#[test]
fn a_bad_correction_file_is_reported_and_the_last_good_one_stays() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("steady", "Steady"));
    write_active(temp.path(), "steady");
    let (mut worker, control) = start_worker(
        temp.path(),
        ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: None,
        },
    );
    let status = worker.status();
    wait_for_status(&status, "the first load", |current| {
        current.profile_name.as_deref() == Some("Steady")
    });

    let bad = temp.path().join("broken-correction.json");
    fs::write(&bad, "{ not a correction").expect("write broken correction");
    assert!(control.load_file(bad));

    let current = wait_for_status(&status, "the file error", |current| {
        current.detail.contains("Could not load correction file")
    });
    assert!(
        current.detail.contains("broken-correction.json"),
        "{}",
        current.detail
    );
    assert!(
        current.detail.contains("keeping the last good correction"),
        "{}",
        current.detail
    );
    assert_eq!(current.profile_name.as_deref(), Some("Steady"));
    worker.stop();
}

#[test]
fn a_host_preset_loaded_while_playing_is_picked_up() {
    let temp = TempDir::new();
    let (producer, mut consumer) = nf_correction::triple_buffer(BankSet::flat(48_000));
    let (control, commands) = profile_worker_channel();
    let params = Arc::new(PluginParams::default());
    let mut worker = ProfileWorker::start(
        WorkerRequest::from_params(&params, 48_000, Some(temp.path().to_path_buf())),
        producer,
        control,
        commands,
        Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(48_000))),
        Arc::clone(&params),
    );
    wait_for_status(&worker.status(), "the first load", |current| {
        current.state == ProfileRuntimeState::StoredCorrection
    });

    // nice-plug writes the saved fields of a preset straight into the
    // parameters and sends the plugin no command.
    let preset = GlobalEq {
        preamp_db: -6.0,
        ..GlobalEq::default()
    };
    params.set_loaded_correction(
        &serde_json::to_string(&preset).expect("preset"),
        "preset.json",
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    while (consumer.read().eq.preamp_linear() - 0.5012).abs() > 0.001 {
        assert!(
            Instant::now() < deadline,
            "the preset's correction never reached the audio thread"
        );
        thread::sleep(Duration::from_millis(5));
    }
    worker.stop();
}

#[test]
fn a_target_automated_by_the_host_is_picked_up() {
    let temp = TempDir::new();
    let (producer, _consumer) = nf_correction::triple_buffer(BankSet::flat(48_000));
    let (control, commands) = profile_worker_channel();
    let params = Arc::new(PluginParams::default());
    let snapshot = Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(48_000)));
    // Built for Flat, while the parameter has moved on to Profile since.
    let mut request = WorkerRequest::from_params(&params, 48_000, Some(temp.path().to_path_buf()));
    request.target.mode = TargetMode::Flat;
    assert_eq!(params.target_settings().mode, TargetMode::Profile);
    let mut worker = ProfileWorker::start(
        request,
        producer,
        control,
        commands,
        Arc::clone(&snapshot),
        params,
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let current = snapshot.lock().expect("snapshot lock").clone();
        if current.revision > 0 && current.target_mode == TargetMode::Profile {
            break;
        }
        assert!(Instant::now() < deadline, "the old target still plays");
        thread::sleep(Duration::from_millis(5));
    }
    worker.stop();
}

#[test]
fn polling_leaves_the_profile_list_alone_until_the_picker_asks() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("first", "First"));
    write_active(temp.path(), "first");
    let (producer, _consumer) = nf_correction::triple_buffer(BankSet::flat(48_000));
    let (control, commands) = profile_worker_channel();
    let handle = control.clone();
    let params = Arc::new(PluginParams::default());
    params
        .set_profile_selection(&ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: None,
        })
        .expect("store selection");
    let snapshot = Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(48_000)));
    let mut worker = ProfileWorker::start(
        WorkerRequest::from_params(&params, 48_000, Some(temp.path().to_path_buf())),
        producer,
        control,
        commands,
        Arc::clone(&snapshot),
        params,
    );
    let listed = || snapshot.lock().expect("snapshot lock").profiles.len();
    let polls = || snapshot.lock().expect("snapshot lock").revision;
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait("the first load", &|| polls() > 0);
    assert_eq!(listed(), 1);

    write_profile(temp.path(), &profile("second", "Second"));
    let seen = polls();
    wait("two polls", &|| polls() >= seen + 2);
    assert_eq!(listed(), 1, "a poll read every profile in the store");

    handle.list_profiles();
    wait("the new list", &|| listed() == 2);
    worker.stop();
}
