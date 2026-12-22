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
        params(-3.0),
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
        wait_for(1800, || session.info().state == unsupported),
        "{:?}",
        session.info().state
    );

    // Back at 48 kHz the effect locks and says so; after it unlocks the old rate is forgotten.
    let path = paths_for(&dir, OUT_A).state;
    let live = state(true, true, SettingsStatus::Accepted);
    fs::write(&path, live.to_bytes().unwrap()).expect("state");
    assert!(wait_for(1500, || session.info().state.is_live()));
    platform.activity.store(false, Ordering::SeqCst);
    fs::write(&path, EffectState::unlocked().to_bytes().unwrap()).expect("state");
    assert!(wait_for(1500, || session.info().state == LiveState::Ready));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}
