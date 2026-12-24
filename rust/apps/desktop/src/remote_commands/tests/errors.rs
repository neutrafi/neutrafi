use super::*;

#[test]
pub(super) fn survey_errors_map_to_stable_codes_and_keep_their_message() {
    let cases: Vec<(SurveyError, &str)> = vec![
        (SurveyError::AlreadyActive, "remote.survey.active"),
        (SurveyError::ResumeBlocked, "remote.survey.active"),
        (
            SurveyError::Link(LinkError::Expired),
            "remote.survey.link_expired",
        ),
        (
            SurveyError::Link(LinkError::PinChanged),
            "remote.survey.link_pin",
        ),
        (SurveyError::NotActive, "remote.survey.not_active"),
        (
            SurveyError::InvalidSweep("too short".into()),
            "remote.survey.sweep",
        ),
        (SurveyError::Sidecar("disk full".into()), "remote.survey.io"),
        (
            SurveyError::Io(std::io::Error::other("denied")),
            "remote.survey.io",
        ),
        (SurveyError::CaptureBusy, "measure.busy"),
        (SurveyError::CaptureCancelled, "measure.cancelled"),
        (SurveyError::PhoneLeft, "remote.capture.phone_left"),
        (SurveyError::CaptureTimeout, "remote.capture.timeout"),
        (
            SurveyError::CaptureFailed("bad audio".into()),
            "remote.capture.failed",
        ),
        // The survey pauses and names the outputs for this code, as for a wired mic.
        (
            SurveyError::Playback {
                code: "measure.backend".into(),
                message: "output device not found: dac".into(),
            },
            "measure.backend",
        ),
        (SurveyError::WrongSurvey("abc".into()), "remote.survey"),
        (SurveyError::Locked, "remote.survey"),
    ];
    for (error, code) in cases {
        let message = error.to_string();
        let mapped = RemoteError::from(error);
        assert_eq!(mapped.code, code, "code for {message}");
        assert_eq!(mapped.message, message);
    }
}

#[test]
pub(super) fn store_errors_map_to_store_code() {
    let cases = [
        StoreError::InvalidId("../x".into()),
        StoreError::NotFound("phone-1".into()),
    ];
    for error in cases {
        let message = error.to_string();
        let mapped = RemoteError::from(error);
        assert_eq!(mapped.code, "remote.store");
        assert_eq!(mapped.message, message);
    }
}

#[test]
pub(super) fn server_and_io_errors_keep_their_codes() {
    let server = RemoteError::from(ServerError::PairingUnavailable);
    assert_eq!(server.code, "remote");
    assert_eq!(
        server.message,
        "a new pairing session cannot be created right now"
    );
    let io = RemoteError::from(std::io::Error::other("port in use"));
    assert_eq!(io.code, "remote.io");
    assert_eq!(io.message, "port in use");
}

#[test]
pub(super) fn remote_error_serialises_as_code_and_message() {
    let value = serde_json::to_value(RemoteError::new("remote.io", "port in use")).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"code": "remote.io", "message": "port in use"})
    );
    let owned = RemoteError::new(String::from("measure.busy"), String::from("busy"));
    assert_eq!(owned.code, "measure.busy");
    assert_eq!(owned.message, "busy");
}
