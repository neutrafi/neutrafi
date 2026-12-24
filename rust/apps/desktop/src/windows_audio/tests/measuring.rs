//! Settings that change while the output moves or a measurement runs.

use super::each_output::{eq, session_of, settings_of};
use super::*;
use crate::windows_audio::{follow_output, set_measurement_suspended};
use nf_live::{Route, RouteMode};

struct ResetSuspend;

impl Drop for ResetSuspend {
    fn drop(&mut self) {
        set_measurement_suspended(false);
    }
}

#[test]
fn a_change_while_measurement_is_suspended_stays_off_until_restored() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    let dir = temp("suspend");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let (session, state) = session_of(&platform);
    state.correction.lock().unwrap().set_eq_of(OUT_B, eq(-4.0));
    set_measurement_suspended(true);
    state.correction.lock().unwrap().set_eq(eq(-9.0));
    assert!(session.wait_passing(Duration::from_secs(1)));
    for (id, preamp_db) in [(OUT_A, -9.0), (OUT_B, -4.0)] {
        let suspended = settings_of(&dir, id).expect("settings");
        assert!(!suspended.process, "a sweep can play on any output");
        // The wait above ends once sound passes through; a changed EQ can come one write later.
        assert!(wait_for(|| {
            settings_of(&dir, id)
                .is_some_and(|settings| !settings.process && settings.eq.preamp_db == preamp_db)
        }));
    }

    set_measurement_suspended(false);
    for id in [OUT_A, OUT_B] {
        assert!(wait_for(|| {
            settings_of(&dir, id).is_some_and(|settings| settings.process)
        }));
    }
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_sweep_plays_without_routes_and_a_check_only_on_their_channels() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    let dir = temp("sweep-route");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let (session, state) = session_of(&platform);
    let rear = Route {
        channels: [2, 3],
        mode: RouteMode::Swap,
        trim_db: -6.0,
        balance: 10,
    };
    let routes = [OUT_A, OUT_B].map(|id| (id.to_string(), rear));
    let changed = state
        .correction
        .lock()
        .unwrap()
        .set_routes(routes.into(), Some(OUT_A));
    assert!(changed);
    let settled = |id: &str, process: bool, route: Route| {
        assert!(
            wait_for(|| settings_of(&dir, id).is_some_and(|settings| {
                (settings.process, settings.route) == (process, route)
            })),
            "{id}: {:?}",
            settings_of(&dir, id)
        );
    };
    settled(OUT_A, true, rear);
    settled(OUT_B, true, rear);

    set_measurement_suspended(true);
    assert!(session.wait_passing(Duration::from_secs(1)));
    for id in [OUT_A, OUT_B] {
        assert!(!settings_of(&dir, id).expect("settings").process);
    }
    set_measurement_suspended(false);

    state.correction.lock().unwrap().set_checking(true);
    let only_channels = Route {
        channels: rear.channels,
        ..Route::default()
    };
    settled(OUT_A, true, only_channels);
    settled(OUT_B, true, rear);
    state.correction.lock().unwrap().set_checking(false);
    settled(OUT_A, true, rear);
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_change_made_while_the_output_moves_plays_on_the_new_output() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("change-while-moving");
    let platform = Arc::new(FakePlatform::new(&dir));
    let (session, state) = session_of(&platform);

    platform.set_setup(OUT_B, SetupState::SetUp);
    platform.set_output(Some(output(OUT_B, "USB DAC")));
    let changed = Arc::clone(&state);
    *platform.during_look.lock().unwrap() = Some(Box::new(move || {
        let mut control = changed.correction.lock().unwrap();
        control.set_eq_of(OUT_B, eq(-9.0));
    }));
    follow_output(&session, &state.correction).expect("follow");
    assert_eq!(settings_of(&dir, OUT_B).expect("settings").eq, eq(-9.0));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn an_output_that_appears_during_a_measurement_stays_uncorrected() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    let dir = temp("move-while-measuring");
    let platform = Arc::new(FakePlatform::new(&dir));
    let (session, state) = session_of(&platform);
    state.correction.lock().unwrap().set_eq_of(OUT_B, eq(-9.0));

    set_measurement_suspended(true);
    platform.set_setup(OUT_B, SetupState::SetUp);
    platform.set_output(Some(output(OUT_B, "USB DAC")));
    follow_output(&session, &state.correction).expect("follow");
    let written = settings_of(&dir, OUT_B).expect("settings");
    assert!(!written.process, "the sweep must not pass the correction");
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_measurement_waits_for_every_effect_that_plays() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    let dir = temp("silent-output");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let (session, _state) = session_of(&platform);
    let report = |id: &str, effect: EffectState| {
        fs::write(paths_for(&dir, id).state, effect.to_bytes().unwrap()).expect("state");
    };
    let waited = || {
        let started = Instant::now();
        let passes = session.wait_passing(Duration::from_secs(1));
        (passes, started.elapsed())
    };
    // The effect ran before and unlocked when the last sound ended.
    report(OUT_A, EffectState::unlocked());
    set_measurement_suspended(true);
    let (passes, silent) = waited();
    assert!(
        passes && silent < Duration::from_millis(700),
        "nothing plays, so nothing has to stop: {silent:?}"
    );
    // An effect that loads for the sweep reads this file, so it must be written by now.
    assert!(!settings_of(&dir, OUT_A).expect("settings").process);

    // An app plays on the other output, and its effect does not stop.
    *platform.playing_on.lock().unwrap() = OUT_B.to_string();
    platform.activity.store(true, Ordering::SeqCst);
    report(OUT_B, state(true, true, SettingsStatus::Accepted));
    let (passes, corrected) = waited();
    assert!(!passes && corrected >= Duration::from_secs(1));

    // Nothing plays there: a crash left the report behind, and it must not stop a measurement.
    platform.activity.store(false, Ordering::SeqCst);
    assert!(waited().0);

    platform.activity.store(true, Ordering::SeqCst);
    report(OUT_B, state(true, false, SettingsStatus::Accepted));
    let (passes, stopped) = waited();
    assert!(passes && stopped < Duration::from_millis(700));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_measurement_does_not_start_when_an_effect_was_not_asked_to_stop() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    let dir = temp("not-asked");
    let platform = Arc::new(FakePlatform::new(&dir));
    let (session, _state) = session_of(&platform);
    // The settings file cannot be written any more.
    let settings = paths_for(&dir, OUT_A).settings;
    fs::remove_file(&settings).expect("remove settings");
    fs::create_dir(&settings).expect("block settings");
    set_measurement_suspended(true);
    assert!(!session.wait_passing(Duration::from_secs(1)));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}
