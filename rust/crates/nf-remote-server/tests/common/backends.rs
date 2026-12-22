//! Backends for tests that need more than `TestBackend`: one that leaves
//! every survey, capture and mic method to the trait defaults, and one whose
//! survey and capture replies a test scripts.

use super::*;

pub type JoinHook =
    Box<dyn Fn(&str, Option<&str>) -> Result<SurveySession, BackendError> + Send + Sync>;
pub type ReadyHook = Box<dyn Fn(&str, &str) -> Result<(), BackendError> + Send + Sync>;
pub type CaptureHook =
    Box<dyn Fn(CapturedPoint) -> Result<CaptureOutcome, BackendError> + Send + Sync>;

/// The required methods every backend here shares.
macro_rules! required_methods {
    () => {
        fn state(&self) -> State {
            TestBackend::new().state()
        }

        fn set_volume(&self, _volume: f64) -> Result<(), BackendError> {
            Ok(())
        }

        fn set_mute(&self, _mute: bool) -> Result<(), BackendError> {
            Ok(())
        }

        fn set_correction(&self, _enabled: bool) -> Result<(), BackendError> {
            Ok(())
        }

        fn bypass_hold(&self) -> Result<bool, BackendError> {
            Ok(false)
        }

        fn bypass_release(&self) -> Result<(), BackendError> {
            Ok(())
        }

        fn switch_profile(&self, _profile_id: &str) -> Result<(), BackendError> {
            Ok(())
        }
    };
}

/// Survey, capture, mic, remote and output methods are all the trait defaults.
pub struct Plain;

impl RemoteBackend for Plain {
    required_methods!();
}

/// Like `Plain`, but joining a survey succeeds. Capture, mic and remote
/// methods stay at their defaults.
pub struct Joining;

impl RemoteBackend for Joining {
    required_methods!();

    fn join_survey(
        &self,
        _device_id: &str,
        survey_id: Option<&str>,
        _role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        let survey_id = survey_id.unwrap_or("srv_test");
        Ok(SurveySession {
            status: SurveyStatus {
                survey_id: survey_id.to_string(),
                point_index: 1,
                point_count: 3,
                role: SurveyRole::PhoneMic,
            },
            guidance: guidance(survey_id, 1),
            capture_request: None,
        })
    }
}

/// `TestBackend` with optional scripted replies for join, ready and capture.
/// A hook that is `None` delegates to `TestBackend`.
pub struct Scripted {
    pub inner: Arc<TestBackend>,
    join: Option<JoinHook>,
    ready: Option<ReadyHook>,
    capture: Option<CaptureHook>,
}

impl Scripted {
    pub fn new(
        join: Option<JoinHook>,
        ready: Option<ReadyHook>,
        capture: Option<CaptureHook>,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: TestBackend::new(),
            join,
            ready,
            capture,
        })
    }
}

impl RemoteBackend for Scripted {
    fn state(&self) -> State {
        self.inner.state()
    }

    fn set_volume(&self, volume: f64) -> Result<(), BackendError> {
        self.inner.set_volume(volume)
    }

    fn set_mute(&self, mute: bool) -> Result<(), BackendError> {
        self.inner.set_mute(mute)
    }

    fn set_correction(&self, enabled: bool) -> Result<(), BackendError> {
        self.inner.set_correction(enabled)
    }

    fn bypass_hold(&self) -> Result<bool, BackendError> {
        self.inner.bypass_hold()
    }

    fn bypass_release(&self) -> Result<(), BackendError> {
        self.inner.bypass_release()
    }

    fn switch_profile(&self, profile_id: &str) -> Result<(), BackendError> {
        self.inner.switch_profile(profile_id)
    }

    fn switch_output(&self, device_id: &str) -> Result<(), BackendError> {
        self.inner.switch_output(device_id)
    }

    fn accept_phone_log(&self, text: &str) -> Result<(), BackendError> {
        self.inner.accept_phone_log(text)
    }

    fn join_survey(
        &self,
        device_id: &str,
        survey_id: Option<&str>,
        role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        match &self.join {
            Some(hook) => hook(device_id, survey_id),
            None => self.inner.join_survey(device_id, survey_id, role),
        }
    }

    fn capture_ready(&self, survey_id: &str, point_id: &str) -> Result<(), BackendError> {
        match &self.ready {
            Some(hook) => hook(survey_id, point_id),
            None => self.inner.capture_ready(survey_id, point_id),
        }
    }

    fn capture_complete(&self, capture: CapturedPoint) -> Result<CaptureOutcome, BackendError> {
        match &self.capture {
            Some(hook) => hook(capture),
            None => self.inner.capture_complete(capture),
        }
    }

    fn mic_stream_started(&self, survey_id: &str, stream_no: u32) {
        self.inner.mic_stream_started(survey_id, stream_no);
    }

    fn mic_stream_chunk(&self, chunk: MicStreamChunk) {
        self.inner.mic_stream_chunk(chunk);
    }

    fn mic_stream_ended(&self, survey_id: &str, stream_no: u32, reason: &str) {
        self.inner.mic_stream_ended(survey_id, stream_no, reason);
    }

    fn phone_left(&self, survey_id: &str) {
        self.inner.phone_left(survey_id);
    }

    fn motion_state(&self, survey_id: &str, still: bool) {
        self.inner.motion_state(survey_id, still);
    }

    fn remote_action(
        &self,
        survey_id: &str,
        action: nf_remote_proto::RemoteActionId,
        value: Option<&serde_json::Value>,
    ) -> Result<(), BackendError> {
        self.inner.remote_action(survey_id, action, value)
    }
}

/// Start a loopback server on `backend`. `tweak` adjusts the config first.
pub async fn start_with(
    label: &str,
    backend: Arc<dyn RemoteBackend>,
    tweak: impl FnOnce(&mut RemoteServerConfig),
) -> (Arc<RemoteServer>, PathBuf) {
    let dir = temp_dir(label);
    let mut config = RemoteServerConfig::loopback_for_tests(&dir);
    config.desktop_name = "Studio Mac".to_string();
    config.app_version = "0.1.0".to_string();
    config.advertised_host = Some("127.0.0.1".to_string());
    config.ping_interval = Duration::from_secs(10);
    config.idle_timeout = Duration::from_secs(30);
    tweak(&mut config);
    let server = RemoteServer::start(config, backend).await.unwrap();
    (server, dir)
}

/// Read until an `error` arrives and return its payload.
pub async fn next_error(socket: &mut Socket) -> nf_remote_proto::ErrorPayload {
    for _ in 0..24 {
        if let MessageBody::Error(error) = receive(socket).await.body {
            return error;
        }
    }
    panic!("never received an error");
}
