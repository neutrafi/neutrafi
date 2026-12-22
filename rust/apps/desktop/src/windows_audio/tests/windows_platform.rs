use super::*;
use crate::windows_audio::platform_windows::WindowsPlatform;

struct TempWindowsPlatform {
    dir: PathBuf,
    output: OutputInfo,
}

impl Platform for TempWindowsPlatform {
    fn data_dir(&self) -> Result<PathBuf, String> {
        Ok(self.dir.clone())
    }

    fn default_output(&self) -> Result<Option<OutputInfo>, String> {
        Ok(Some(self.output.clone()))
    }

    fn setup_state(&self, _output: &OutputInfo) -> Result<SetupState, String> {
        Ok(SetupState::SetUp)
    }

    fn set_up_outputs(&self) -> Result<Vec<String>, String> {
        Ok(vec![self.output.id.clone()])
    }

    fn try_lock(&self, path: &Path) -> LockAttempt {
        WindowsPlatform.try_lock(path)
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        WindowsPlatform.write_file(path, bytes)
    }

    fn audio_activity(&self, _output_id: &str) -> bool {
        false
    }

    fn enhancements_off(&self, _output_id: &str) -> bool {
        false
    }
}

#[test]
fn the_session_writes_and_locks_in_a_temporary_data_folder_on_windows() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("windows-session");
    // Setup makes both folders; the app cannot.
    fs::create_dir_all(dir.join("live")).expect("live dir");
    fs::create_dir_all(dir.join("state")).expect("state dir");
    let out = output(OUT_A, "Speakers");
    let platform = Arc::new(TempWindowsPlatform {
        dir: dir.clone(),
        output: out.clone(),
    });
    let notify: crate::windows_audio::Notify = Arc::new(|| {});
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        Arc::new(|_| params(-6.0)),
        notify,
        Duration::from_secs(2),
    )
    .expect("start on Windows");
    let paths = paths_for(&dir, OUT_A);
    let bytes = fs::read(&paths.settings).expect("settings file");
    assert_eq!(
        NeutrafiEffect::parse(&bytes).expect("DLL validation"),
        params(-6.0)
    );
    assert!(paths.lock.exists());
    // The held lock refuses a second no-sharing writer.
    assert!(matches!(
        WindowsPlatform.try_lock(&paths.lock),
        LockAttempt::Busy
    ));
    fs::write(
        &paths.state,
        state(true, true, SettingsStatus::Accepted)
            .to_bytes()
            .unwrap(),
    )
    .expect("state");
    assert!(wait_for(1500, || matches!(
        session.info().state,
        LiveState::Live { .. }
    )));
    session.stop();
    // After the session stops the lock can be taken again.
    match WindowsPlatform.try_lock(&paths.lock) {
        LockAttempt::Acquired(_) => {}
        _ => panic!("lock was not released"),
    }
    let _ = fs::remove_dir_all(dir);
}
