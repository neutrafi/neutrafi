//! The editor's control handle to the profile worker: requests are queued
//! while the worker is alive and report failure once it has stopped.

use super::*;

fn request() -> WorkerRequest {
    WorkerRequest {
        sample_rate: 48_000,
        selection: ProfileSelection::default(),
        fallback_correction_json: "{}".to_string(),
        profiles_dir: None,
        target: TargetSettings::default(),
    }
}

#[test]
fn control_handle_queues_requests_while_the_worker_runs() {
    let (control, commands) = profile_worker_channel();
    assert!(control.reload());
    assert!(control.update(request()));
    assert!(control.load_file(PathBuf::from("room.json")));
    // Three commands are waiting for the worker.
    let queued = std::iter::from_fn(|| commands.command_rx.try_recv().ok()).count();
    assert_eq!(queued, 3);
}

#[test]
fn control_handle_reports_failure_once_the_worker_has_stopped() {
    let (control, commands) = profile_worker_channel();
    drop(commands);
    assert!(!control.reload());
    assert!(!control.update(request()));
    assert!(!control.load_file(PathBuf::from("room.json")));
}
