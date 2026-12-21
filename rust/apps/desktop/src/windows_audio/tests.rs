//! Session state machine tests on a fake platform; run on every platform.

use super::model::{LiveState, OutputInfo, SetupState};
use super::platform::{HeldLock, LockAttempt, Platform};
use super::session::WindowsLiveSession;
use super::store::{read_state_file, OutputPaths};
use nf_audio_windows::state::{EffectState, SettingsStatus, STATE_VERSION};
use nf_live::LiveParams;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const OUT_A: &str = "{0.0.0.00000000}.{aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa}";
const OUT_B: &str = "{0.0.0.00000000}.{bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb}";
const OUT_C: &str = "{0.0.0.00000000}.{cccccccc-cccc-4ccc-8ccc-cccccccccccc}";

static SERIAL: Mutex<()> = Mutex::new(());

fn params(preamp_db: f32) -> LiveParams {
    LiveParams {
        version: nf_live::LIVE_PARAMS_VERSION,
        process: true,
        correction: nf_correction::CorrectionSettings::none(),
        night: None,
        channel_delay_ms: [0.0, 0.0],
        bypassed: false,
        compare: false,
        auto_headroom: false,
        eq: nf_eq::GlobalEq {
            enabled: true,
            preamp_db,
            ..Default::default()
        },
        compare_offset_db: 0.0,
        check: None,
        limiter_ceiling_dbfs: nf_live::DEFAULT_LIMITER_CEILING_DBFS,
    }
}

fn state(locked: bool, processing: bool, settings: SettingsStatus) -> EffectState {
    EffectState {
        version: STATE_VERSION,
        locked,
        processing,
        sample_rate: Some(48_000),
        channels: Some(2),
        block_frames: Some(512),
        settings,
        settings_stamp: Some("a:0".to_string()),
        settings_error: if settings == SettingsStatus::Refused {
            Some("bad_json".to_string())
        } else {
            None
        },
        fault: None,
        clips: 0,
    }
}

fn temp(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "nf-win-session-{name}-{}-{unique}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("state")).expect("temp dir");
    dir
}

struct FakeLock {
    _file: File,
    releases: Arc<AtomicUsize>,
}

impl HeldLock for FakeLock {}

impl Drop for FakeLock {
    fn drop(&mut self) {
        self.releases.fetch_add(1, Ordering::SeqCst);
    }
}

struct FakePlatform {
    data_dir: PathBuf,
    output: Mutex<Option<OutputInfo>>,
    setup: Mutex<HashMap<String, SetupState>>,
    releases: Arc<AtomicUsize>,
    activity: Arc<AtomicBool>,
    fail_write: Arc<AtomicBool>,
    notifications: Arc<AtomicUsize>,
}

impl FakePlatform {
    fn new(dir: &Path) -> Self {
        let output = OutputInfo {
            id: OUT_A.to_string(),
            name: "Speakers".to_string(),
            sample_rate_hz: 48_000,
            channels: 2,
        };
        let mut setup = HashMap::new();
        setup.insert(OUT_A.to_string(), SetupState::SetUp);
        Self {
            data_dir: dir.to_path_buf(),
            output: Mutex::new(Some(output.clone())),
            setup: Mutex::new(setup),
            releases: Arc::new(AtomicUsize::new(0)),
            activity: Arc::new(AtomicBool::new(false)),
            fail_write: Arc::new(AtomicBool::new(false)),
            notifications: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn notify(&self) -> super::Notify {
        let count = Arc::clone(&self.notifications);
        Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn set_output(&self, output: Option<OutputInfo>) {
        *self.output.lock().expect("output") = output;
    }

    fn set_setup(&self, id: &str, setup: SetupState) {
        self.setup
            .lock()
            .expect("setup")
            .insert(id.to_string(), setup);
    }
}

impl Platform for FakePlatform {
    fn data_dir(&self) -> Result<PathBuf, String> {
        Ok(self.data_dir.clone())
    }

    fn default_output(&self) -> Result<Option<OutputInfo>, String> {
        Ok(self.output.lock().expect("output").clone())
    }

    fn setup_state(&self, output: &OutputInfo) -> Result<SetupState, String> {
        Ok(self
            .setup
            .lock()
            .expect("setup")
            .get(&output.id)
            .cloned()
            .unwrap_or(SetupState::NoOutput))
    }

    fn try_lock(&self, path: &Path) -> LockAttempt {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
        {
            Ok(file) => LockAttempt::Acquired(Box::new(FakeLock {
                _file: file,
                releases: Arc::clone(&self.releases),
            })),
            Err(error) => LockAttempt::Failed(error.to_string()),
        }
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        if self.fail_write.load(Ordering::SeqCst) {
            return Err("disk full".to_string());
        }
        super::store::write_atomic(path, bytes)
    }

    fn audio_activity(&self) -> bool {
        self.activity.load(Ordering::SeqCst)
    }
}

fn output(id: &str, name: &str) -> OutputInfo {
    OutputInfo {
        id: id.to_string(),
        name: name.to_string(),
        sample_rate_hz: 48_000,
        channels: 2,
    }
}

fn wait_for(deadline_ms: u64, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_millis(deadline_ms);
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    done()
}

fn paths_for(dir: &Path, id: &str) -> OutputPaths {
    OutputPaths::new(dir, id).expect("paths")
}

#[test]
fn a_session_writes_settings_and_lock_then_follows_the_state_file() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("basic");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        params(-6.0),
        platform.notify(),
        Duration::from_millis(80),
    )
    .expect("start");
    let paths = paths_for(&dir, OUT_A);
    let bytes = fs::read(&paths.settings).expect("settings");
    let parsed = NeutrafiEffect::parse(&bytes).expect("settings pass the DLL validation");
    assert_eq!(parsed, params(-6.0));
    assert!(
        paths.lock.exists(),
        "the lock file exists while the session runs"
    );

    let info = session.info();
    assert_eq!(info.state, LiveState::Ready);
    assert!(session.is_running() && !session.faulted());

    fs::write(
        &paths.state,
        state(true, true, SettingsStatus::Accepted)
            .to_bytes()
            .unwrap(),
    )
    .expect("state write");
    assert!(wait_for(1500, || matches!(
        session.info().state,
        LiveState::Live { .. }
    )));
    let info = session.info();
    assert_eq!(
        info.state,
        LiveState::Live {
            sample_rate: 48_000,
            channels: 2,
            block_frames: 512
        }
    );
    assert_eq!(info.sample_rate, 48_000.0);
    assert_eq!(info.buffer_frames, 512);
    assert!(session.is_running() && !session.faulted());

    fs::write(
        &paths.state,
        state(true, false, SettingsStatus::Refused)
            .to_bytes()
            .unwrap(),
    )
    .expect("refused state");
    assert!(wait_for(1500, || matches!(
        session.info().state,
        LiveState::Refused { .. }
    )));
    assert_eq!(
        session.info().state.message(),
        "Windows refused the correction settings (bad_json). Restart correction to try again."
    );
    assert!(session.faulted());

    session.stop();
    assert_eq!(platform.releases.load(Ordering::SeqCst), 1);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_changed_setting_reaches_the_file_and_unchanged_is_not_rewritten() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("publish");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        params(-6.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    let path = paths_for(&dir, OUT_A).settings;
    let first = fs::metadata(&path)
        .expect("meta")
        .modified()
        .expect("mtime");
    super::writer::publish_live(params(-9.0));
    let wanted = super::store::settings_bytes(&params(-9.0)).expect("bytes");
    assert!(wait_for(500, || fs::read(&path).ok().as_deref()
        == Some(wanted.as_slice())));
    let second = fs::metadata(&path)
        .expect("meta")
        .modified()
        .expect("mtime");
    assert!(second >= first);
    super::writer::publish_live(params(-9.0));
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(fs::read(&path).expect("read"), wanted);
    assert_eq!(
        fs::metadata(&path)
            .expect("meta")
            .modified()
            .expect("mtime"),
        second,
        "unchanged content is not written again"
    );
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_new_default_output_gets_the_settings_and_the_old_lock_is_released() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("switch");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        params(-3.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    let old_paths = paths_for(&dir, OUT_A);
    let new_paths = paths_for(&dir, OUT_B);
    assert!(old_paths.lock.exists());

    platform.set_output(Some(output(OUT_B, "USB DAC")));
    session.refresh_output(params(-8.0));
    assert_eq!(platform.releases.load(Ordering::SeqCst), 1);
    let bytes = fs::read(&new_paths.settings).expect("new settings");
    assert_eq!(NeutrafiEffect::parse(&bytes).expect("valid"), params(-8.0));
    assert!(new_paths.lock.exists());
    assert_eq!(session.info().state, LiveState::Ready);
    fs::write(
        &new_paths.state,
        state(true, true, SettingsStatus::Accepted)
            .to_bytes()
            .unwrap(),
    )
    .expect("state");
    assert!(wait_for(1500, || matches!(
        session.info().state,
        LiveState::Live { .. }
    )));

    // The new output has no effect set up: let the old output go and show the setup message.
    platform.set_setup(
        OUT_C,
        SetupState::NotSetUp {
            output_id: OUT_C.to_string(),
            output_name: "Headphones".to_string(),
        },
    );
    platform.set_output(Some(output(OUT_C, "Headphones")));
    session.refresh_output(params(-8.0));
    assert!(session.info().state.code() == "not_set_up");
    assert_eq!(
        session.info().state.message(),
        "Correction is not set up on Headphones."
    );
    assert_eq!(
        session.info().state.setup_target(),
        Some((OUT_C, "Headphones"))
    );
    assert_eq!(platform.releases.load(Ordering::SeqCst), 2);

    // After setup finishes on the new output, the next check arms it.
    platform.set_setup(OUT_C, SetupState::SetUp);
    session.refresh_output(params(-8.0));
    assert_eq!(session.info().state, LiveState::Ready);
    let third = paths_for(&dir, OUT_C);
    assert!(third.settings.exists() && third.lock.exists());
    session.stop();
    assert_eq!(platform.releases.load(Ordering::SeqCst), 3);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn activity_without_any_effect_report_shows_not_loaded() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("activity");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.activity.store(true, Ordering::SeqCst);
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        params(-3.0),
        platform.notify(),
        Duration::from_millis(80),
    )
    .expect("start");
    assert!(wait_for(1800, || session.info().state == LiveState::NotLoaded));
    assert_eq!(
        session.info().state.message(),
        "Windows has not loaded the effect on this output."
    );
    assert!(session.faulted());
    platform.activity.store(false, Ordering::SeqCst);
    assert!(wait_for(1800, || session.info().state == LiveState::Ready));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn invalid_or_oversized_state_is_a_fault_and_missing_is_ready() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("badstate");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        params(-3.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    let path = paths_for(&dir, OUT_A).state;
    fs::write(&path, b"not json").expect("write");
    assert!(wait_for(1500, || session.info().state.code() == "fault"));
    fs::remove_file(&path).expect("remove");
    assert!(wait_for(1500, || session.info().state == LiveState::Ready));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_failing_initial_write_refuses_to_start_without_taking_the_lock() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("writefail");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.fail_write.store(true, Ordering::SeqCst);
    let result = WindowsLiveSession::start_on(
        platform.clone(),
        params(-3.0),
        platform.notify(),
        Duration::from_secs(2),
    );
    assert!(result.is_err());
    assert_eq!(platform.releases.load(Ordering::SeqCst), 0);
    assert!(!paths_for(&dir, OUT_A).lock.exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn probe_and_idle_state_report_missing_setup_without_changing_anything() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("probe");
    let platform = FakePlatform::new(&dir);
    platform.set_setup(
        OUT_A,
        SetupState::NotSetUp {
            output_id: OUT_A.to_string(),
            output_name: "Speakers".to_string(),
        },
    );
    let error = WindowsLiveSession::probe_on(&platform).expect_err("not set up");
    assert_eq!(error, "Correction is not set up on Speakers.");
    let idle = WindowsLiveSession::idle_state_on(&platform);
    assert_eq!(idle.code(), "not_set_up");
    assert_eq!(idle.setup_target(), Some((OUT_A, "Speakers")));
    platform.set_output(None);
    assert_eq!(
        WindowsLiveSession::idle_state_on(&platform),
        LiveState::NoOutput
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn settings_of_a_large_legal_profile_pass_the_real_dll_parser() {
    // A full room correction with the most bands, the graphic EQ, the full
    // parametric EQ, Night shelves, Check and extreme legal values.
    use nf_eq::{
        Channel, FilterKind, GlobalEq, GraphicEq, ParametricBand, ParametricEq, GRAPHIC_BAND_COUNT,
        MAX_PARAMETRIC_BANDS,
    };
    let bands = (0..nf_correction::MAX_CORRECTION_BANDS)
        .map(|index| ParametricBand {
            enabled: true,
            kind: match index % 4 {
                0 => FilterKind::Peaking,
                1 => FilterKind::LowShelf,
                2 => FilterKind::HighShelf,
                _ => FilterKind::Peaking,
            },
            frequency_hz: 20.0 + index as f32 * 1_000.0,
            gain_db: if index % 2 == 0 { 6.0 } else { -12.0 },
            q: 4.0,
            channel: Channel::Both,
        })
        .collect();
    let parametric = (0..MAX_PARAMETRIC_BANDS)
        .map(|index| ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 30.0 + index as f32 * 500.0,
            gain_db: if index % 2 == 0 { -10.0 } else { 5.0 },
            q: 8.0,
            channel: Channel::Both,
        })
        .collect();
    let params = LiveParams {
        version: nf_live::LIVE_PARAMS_VERSION,
        process: true,
        correction: nf_correction::CorrectionSettings {
            enabled: true,
            source: nf_correction::CorrectionSource::Room,
            bands,
            preamp_db: -6.0,
        },
        night: nf_live::night_bands_for(
            &nf_correction::CorrectionSettings {
                enabled: true,
                source: nf_correction::CorrectionSource::Room,
                bands: Vec::new(),
                preamp_db: -6.0,
            },
            1.0,
            -20.0,
        ),
        channel_delay_ms: [20.0, 0.0],
        bypassed: false,
        compare: false,
        auto_headroom: true,
        eq: GlobalEq {
            enabled: true,
            preamp_db: -12.0,
            graphic: GraphicEq {
                enabled: true,
                bands_db: (0..GRAPHIC_BAND_COUNT)
                    .map(|index| if index % 2 == 0 { 12.0 } else { -12.0 })
                    .collect(),
            },
            parametric: ParametricEq {
                enabled: true,
                bands: parametric,
            },
        },
        compare_offset_db: -12.0,
        check: Some(nf_live::CheckParams {
            curve: Some(GlobalEq {
                enabled: true,
                preamp_db: 0.0,
                graphic: GraphicEq {
                    enabled: true,
                    bands_db: vec![6.0; GRAPHIC_BAND_COUNT],
                },
                parametric: ParametricEq::default(),
            }),
            matrix: [1.0, 0.0, 0.0, 1.0],
            offset_db: 6.0,
        }),
        limiter_ceiling_dbfs: nf_live::MAX_LIMITER_CEILING_DBFS,
    };
    let bytes = super::store::settings_bytes(&params).expect("bytes");
    assert!(
        bytes.len() <= 64 * 1024,
        "a legal profile is {} bytes; the 64 KiB limit must be raised",
        bytes.len()
    );
    let parsed = NeutrafiEffect::parse(&bytes).expect("the DLL accepts the legal profile");
    assert_eq!(parsed, params);
    let _ = read_state_file(Path::new("missing-state.json"));
}

fn read_settings(path: &Path) -> Option<LiveParams> {
    let bytes = fs::read(path).ok()?;
    NeutrafiEffect::parse(&bytes).ok()
}

struct ResetSuspend;

impl Drop for ResetSuspend {
    fn drop(&mut self) {
        super::set_measurement_suspended(false);
    }
}

#[test]
fn a_writer_error_after_an_output_change_shows_in_the_session_state() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("switch-writer-error");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        params(-3.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    platform.set_output(Some(output(OUT_B, "USB DAC")));
    session.refresh_output(params(-8.0));
    assert_eq!(session.info().state, LiveState::Ready);
    let new_paths = paths_for(&dir, OUT_B);
    // Block the new output's settings path so the next write fails.
    fs::remove_file(&new_paths.settings).expect("remove settings");
    fs::create_dir(&new_paths.settings).expect("block settings");
    super::writer::publish_live(params(-12.0));
    assert!(
        wait_for(1500, || session.info().state.code() == "fault"),
        "writer error after output change must show: {:?}",
        session.info().state
    );
    match session.info().state {
        LiveState::Fault { detail } => assert!(
            detail.contains("Could not write the correction settings"),
            "{detail}"
        ),
        other => panic!("expected fault, got {other:?}"),
    }
    fs::remove_dir(&new_paths.settings).expect("unblock");
    assert!(wait_for(1500, || session.info().state == LiveState::Ready));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_publish_while_measurement_is_suspended_stays_off_until_restored() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    super::set_measurement_suspended(false);
    let dir = temp("suspend");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        params(-6.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    let settings_path = paths_for(&dir, OUT_A).settings;
    super::set_measurement_suspended(true);
    super::publish_live(params(-9.0));
    assert!(wait_for(1500, || {
        read_settings(&settings_path).is_some_and(|params| !params.process)
    }));
    let suspended = read_settings(&settings_path).expect("suspended settings");
    assert_eq!(suspended.eq.preamp_db, -9.0);

    super::set_measurement_suspended(false);
    super::publish_live(params(-9.0));
    assert!(wait_for(1500, || {
        read_settings(&settings_path).is_some_and(|params| params.process)
    }));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[cfg(windows)]
mod windows_platform {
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

        fn try_lock(&self, path: &Path) -> LockAttempt {
            WindowsPlatform.try_lock(path)
        }

        fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
            WindowsPlatform.write_file(path, bytes)
        }

        fn audio_activity(&self) -> bool {
            false
        }
    }

    #[test]
    fn the_session_writes_and_locks_in_a_temporary_data_folder_on_windows() {
        let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let dir = temp("windows-session");
        fs::create_dir_all(dir.join("state")).expect("state dir");
        let out = output(OUT_A, "Speakers");
        let platform = Arc::new(TempWindowsPlatform {
            dir: dir.clone(),
            output: out.clone(),
        });
        let notify: crate::windows_audio::Notify = Arc::new(|| {});
        let session = WindowsLiveSession::start_on(
            platform.clone(),
            params(-6.0),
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
}
