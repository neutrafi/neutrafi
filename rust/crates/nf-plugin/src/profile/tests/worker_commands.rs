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
        WorkerRequest {
            sample_rate: 48_000,
            selection,
            fallback_correction_json: crate::correction::default_correction_json(),
            profiles_dir: Some(dir.to_path_buf()),
            target: TargetSettings::default(),
        },
        producer,
        control,
        commands,
        snapshot,
        params,
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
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
