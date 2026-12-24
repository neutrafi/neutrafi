//! What the session believes about the output it follows: its format, and
//! which reports of the effect still count.

use super::*;

#[test]
fn a_format_changed_while_running_is_followed() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("format");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        platform.plays(-3.0),
        platform.notify(),
        Duration::from_millis(80),
    )
    .expect("start");
    assert_eq!(session.info().state, LiveState::Ready);

    // Windows sends no device event for a new format, and the effect cannot run at this rate.
    platform.set_output(Some(OutputInfo {
        sample_rate_hz: 768_000,
        ..output(OUT_A, "Speakers")
    }));
    platform.activity.store(true, Ordering::SeqCst);
    let unsupported = LiveState::UnsupportedFormat {
        sample_rate: 768_000,
        channels: 2,
    };
    assert!(
        wait_for(|| session.info().state == unsupported),
        "{:?}",
        session.info().state
    );

    // Back at 48 kHz the effect locks and says so; after it unlocks the old rate is forgotten.
    let path = paths_for(&dir, OUT_A).state;
    let live = state(true, true, SettingsStatus::Accepted);
    fs::write(&path, live.to_bytes().unwrap()).expect("state");
    assert!(wait_for(|| session.info().state.is_live()));
    platform.activity.store(false, Ordering::SeqCst);
    fs::write(&path, EffectState::unlocked().to_bytes().unwrap()).expect("state");
    assert!(wait_for(|| session.info().state == LiveState::Ready));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn audio_enhancements_that_are_off_only_explain_a_missing_effect() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("enhancements");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.enhancements_off.store(true, Ordering::SeqCst);
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        platform.plays(-3.0),
        platform.notify(),
        Duration::from_millis(80),
    )
    .expect("start");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(session.info().state, LiveState::Ready, "silence");

    platform.activity.store(true, Ordering::SeqCst);
    let shows = |enhancements_off| {
        let missing = LiveState::NotLoaded { enhancements_off };
        wait_for(|| session.info().state == missing)
    };
    assert!(shows(true), "{:?}", session.info().state);

    // Windows sends no device event for the switch.
    let before = platform.notifications.load(Ordering::SeqCst);
    platform.enhancements_off.store(false, Ordering::SeqCst);
    assert!(shows(false), "{:?}", session.info().state);
    assert!(wait_for(|| {
        platform.notifications.load(Ordering::SeqCst) > before
    }));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_failed_setup_check_is_shown_instead_of_a_missing_output() {
    let dir = temp("idle-error");
    let platform = FakePlatform::new(&dir);
    *platform.setup_error.lock().unwrap() = Some("Access is denied. (os error 5)".to_string());
    let message = WindowsLiveSession::idle_state_on(&platform).message();
    assert!(
        message.contains("Access is denied. (os error 5)"),
        "{message}"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_failed_setup_check_does_not_stop_a_running_session() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("refresh-error");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        platform.plays(-3.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    *platform.setup_error.lock().unwrap() = Some("the service is not running".to_string());
    assert!(session.refresh_output(|_| {}).is_err());
    assert_eq!(session.info().state, LiveState::Ready);
    assert_eq!(
        platform.releases.load(Ordering::SeqCst),
        0,
        "the lock is kept"
    );
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_report_left_behind_by_the_last_run_is_not_live() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("stale");
    // The computer lost power while sound played, so the effect never reported the end.
    let left = state(true, true, SettingsStatus::Accepted);
    let path = paths_for(&dir, OUT_A).state;
    fs::write(&path, left.to_bytes().unwrap()).expect("state");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        platform.plays(-3.0),
        platform.notify(),
        Duration::from_millis(80),
    )
    .expect("start");
    assert_eq!(session.info().state, LiveState::Ready);
    platform.activity.store(true, Ordering::SeqCst);
    assert!(wait_for(|| session.info().state.code() == "not_loaded"));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn an_effect_that_ignores_new_settings_is_no_longer_live() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("ignored");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        platform.plays(-3.0),
        platform.notify(),
        Duration::from_millis(80),
    )
    .expect("start");
    let paths = paths_for(&dir, OUT_A);
    let mut live = state(true, true, SettingsStatus::Accepted);
    live.settings_stamp = crate::windows_audio::store::settings_stamp(&paths.settings);
    fs::write(&paths.state, live.to_bytes().unwrap()).expect("state");
    assert!(wait_for(|| session.info().state.is_live()));
    std::thread::sleep(Duration::from_millis(600));
    assert!(
        session.info().state.is_live(),
        "a report about the current file counts for as long as it is current"
    );

    // Windows ended its sound process: the new settings get no answer.
    platform.plays(-9.0);
    assert!(wait_for(|| session.info().state == LiveState::Ready));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

/// A session whose effect plays with the settings on disk.
fn live_session(platform: &Arc<FakePlatform>, dir: &Path) -> WindowsLiveSession {
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        platform.plays(-3.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    let paths = paths_for(dir, OUT_A);
    let mut live = state(true, true, SettingsStatus::Accepted);
    live.settings_stamp = crate::windows_audio::store::settings_stamp(&paths.settings);
    fs::write(&paths.state, live.to_bytes().unwrap()).expect("state");
    session
}

#[test]
fn a_report_that_another_program_held_is_read_again_without_an_event() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("held-report");
    let platform = Arc::new(FakePlatform::new(&dir));
    *platform.fail_reads.lock().unwrap() = usize::MAX;
    let session = live_session(&platform, &dir);
    assert!(wait_for(|| session.info().state.code() == "fault"));
    // The last event about the file has come by now.
    std::thread::sleep(Duration::from_millis(500));

    *platform.fail_reads.lock().unwrap() = 0;
    std::thread::sleep(Duration::from_secs(1));
    assert!(session.info().state.is_live(), "{:?}", session.info().state);
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn reading_the_report_again_tells_nobody_when_nothing_changed() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("quiet-reads");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = live_session(&platform, &dir);
    assert!(wait_for(|| session.info().state.is_live()));
    std::thread::sleep(Duration::from_millis(500));
    let before = platform.notifications.load(Ordering::SeqCst);

    // One read fails: the last report still counts until the next read.
    *platform.fail_reads.lock().unwrap() = 1;
    assert!(wait_for(|| *platform.fail_reads.lock().unwrap() == 0));
    std::thread::sleep(Duration::from_millis(700));
    assert!(session.info().state.is_live(), "{:?}", session.info().state);
    assert_eq!(platform.notifications.load(Ordering::SeqCst), before);
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_second_neutrafi_leaves_the_settings_of_the_first_alone() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("second");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let theirs = b"settings of the Neutrafi another user runs";
    for id in [OUT_A, OUT_B] {
        let settings = paths_for(&dir, id).settings;
        fs::create_dir_all(settings.parent().unwrap()).expect("live folder");
        fs::write(settings, theirs).expect("their settings");
    }

    *platform.busy.lock().unwrap() = vec![OUT_A, OUT_B];
    let start = || {
        WindowsLiveSession::start_on(
            platform.clone(),
            platform.plays(-3.0),
            platform.notify(),
            Duration::from_secs(2),
        )
    };
    assert!(start().is_err());
    assert_eq!(fs::read(paths_for(&dir, OUT_A).settings).unwrap(), theirs);

    // The same for an output beside the default one, and when it becomes that.
    *platform.busy.lock().unwrap() = vec![OUT_B];
    let session = start().expect("start");
    platform.set_output(Some(output(OUT_B, "USB DAC")));
    session.refresh_output(|_| {}).expect("refresh");
    platform.plays(-9.0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fs::read(paths_for(&dir, OUT_B).settings).unwrap(), theirs);
    assert_eq!(session.info().state.code(), "fault");
    assert_eq!(
        session.info().state.message(),
        "Neutrafi could not start: Another Neutrafi is already running for this output. Restart Neutrafi to try again."
    );

    // The other one quit.
    platform.busy.lock().unwrap().clear();
    session.refresh_output(|_| {}).expect("refresh");
    assert_eq!(session.info().state, LiveState::Ready);
    let written = read_settings(&paths_for(&dir, OUT_B).settings).expect("settings");
    assert_eq!(written, params(-9.0));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn an_effect_removed_while_correction_runs_offers_the_setup_again() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("removed");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        platform.plays(-3.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    platform.set_setup(
        OUT_A,
        SetupState::NotSetUp {
            output_id: OUT_A.to_string(),
            output_name: "Speakers".to_string(),
        },
    );
    session.refresh_output(|_| {}).expect("refresh");
    assert_eq!(session.info().state.code(), "not_set_up");
    assert_eq!(
        platform.releases.load(Ordering::SeqCst),
        1,
        "the lock goes too"
    );
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn clips_that_the_effect_reports_are_counted_for_the_tray() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("clips");
    let platform = Arc::new(FakePlatform::new(&dir));
    let path = paths_for(&dir, OUT_A).state;
    let report = |clips: u32| {
        let mut state = state(true, true, SettingsStatus::Accepted);
        state.clips = clips;
        fs::write(&path, state.to_bytes().unwrap()).expect("state");
    };
    // Left from an earlier run: nothing clips now.
    report(5);
    let counter = Arc::new(AtomicU32::new(0));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        platform.plays(-3.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start")
    .count_clips(Arc::clone(&counter));
    let counted = |want: u32| wait_for(|| counter.load(Ordering::SeqCst) == want);
    report(6);
    assert!(counted(1), "{counter:?}");
    // The effect starts again and counts from 0.
    report(0);
    assert!(wait_for(|| session.info().state.is_live()));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    report(2);
    assert!(counted(2), "{counter:?}");
    session.stop();
    let _ = fs::remove_dir_all(dir);
}
