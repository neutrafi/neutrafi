use super::super::*;
use nf_room::analysis::AnalysisError;
use nf_room::sweep::{SweepError, SweepSpec};

#[test]
fn every_error_maps_to_its_stable_code() {
    let cases = [
        (
            MeasureError::InvalidConfig("x".into()),
            "measure.invalid_config",
        ),
        (MeasureError::CoreAudio("x".into()), "measure.core_audio"),
        (MeasureError::PermissionDenied, "measure.permission"),
        (MeasureError::AlreadyRunning, "measure.busy"),
        (MeasureError::Cancelled, "measure.cancelled"),
        (
            MeasureError::CaptureTooShort {
                recorded: 1,
                expected: 2,
            },
            "measure.capture_short",
        ),
        (MeasureError::RingOverflow, "measure.overflow"),
        (MeasureError::NoSignal, "measure.no_signal"),
        (MeasureError::OutputLate, "measure.output_late"),
        (MeasureError::Unsupported("x".into()), "measure.unsupported"),
        (MeasureError::Backend("x".into()), "measure.backend"),
        (MeasureError::StillCorrected, "measure.still_corrected"),
        (
            MeasureError::Sweep(SweepError::EmptyRecording),
            "measure.sweep",
        ),
        (
            MeasureError::Analysis(AnalysisError::EmptyImpulseResponse),
            "measure.analysis",
        ),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code, "{error:?}");
    }
}

#[test]
fn warnings_and_stages_have_stable_codes_and_plain_words() {
    let warnings = [
        (MeasureWarning::Clipped, "measure.clipped"),
        (MeasureWarning::TooQuiet, "measure.too_quiet"),
        (MeasureWarning::NoisyRoom, "measure.noisy_room"),
        (
            MeasureWarning::DriftWithoutReference,
            "measure.no_drift_reference",
        ),
        (MeasureWarning::DriftTooHigh, "measure.drift"),
        (
            MeasureWarning::UsbMicWithoutReference,
            "measure.usb_mic_without_reference",
        ),
        (
            MeasureWarning::ReferenceMissing,
            "measure.reference_missing",
        ),
        (MeasureWarning::ProcessedInput, "measure.processed_input"),
    ];
    for (warning, code) in warnings {
        assert_eq!(warning.code(), code, "{warning:?}");
        assert!(!warning.message().is_empty());
        assert!(warning.message().ends_with('.'), "{warning:?}");
    }
    let stages = [
        (MeasureStage::Preparing, "preparing", "Preparing devices"),
        (MeasureStage::Recording, "recording", "Recording sweep"),
        (
            MeasureStage::Deconvolving,
            "deconvolving",
            "Deconvolving impulse response",
        ),
        (
            MeasureStage::Analyzing,
            "analyzing",
            "Analyzing impulse response",
        ),
        (MeasureStage::Done, "done", "Measurement complete"),
    ];
    for (stage, word, message) in stages {
        assert_eq!(stage.as_str(), word);
        let event = ProgressEvent::new(stage, 2.0, 3, 9);
        assert_eq!(event.fraction, 1.0);
        assert_eq!(event.message, message);
        assert_eq!(event.recorded_frames, 3);
        assert_eq!(event.total_frames, 9);
        assert_eq!(ProgressEvent::new(stage, -1.0, 0, 1).fraction, 0.0);
    }
}

#[test]
fn transports_and_permissions_serialize_with_their_names() {
    let transports = [
        (TransportType::BuiltIn, "builtIn", false),
        (TransportType::Usb, "usb", true),
        (TransportType::Bluetooth, "bluetooth", true),
        (TransportType::Virtual, "virtual", false),
        (TransportType::Aggregate, "aggregate", false),
        (TransportType::Hdmi, "hdmi", false),
        (TransportType::DisplayPort, "displayPort", false),
        (TransportType::AirPlay, "airPlay", true),
        (TransportType::Thunderbolt, "thunderbolt", false),
        (TransportType::FireWire, "fireWire", false),
        (TransportType::Pci, "pci", false),
        (TransportType::Unknown, "unknown", true),
    ];
    for (transport, word, independent) in transports {
        assert_eq!(transport.as_str(), word);
        assert_eq!(
            transport.has_independent_clock(),
            independent,
            "{transport:?}"
        );
    }
    let permissions = [
        (PermissionStatus::NotDetermined, "notDetermined"),
        (PermissionStatus::Restricted, "restricted"),
        (PermissionStatus::Denied, "denied"),
        (PermissionStatus::Authorized, "authorized"),
        (PermissionStatus::Unknown, "unknown"),
    ];
    for (status, word) in permissions {
        assert_eq!(status.as_str(), word);
        assert_eq!(
            status.is_authorized(),
            status == PermissionStatus::Authorized
        );
    }
}

#[test]
fn sweep_playback_validation_reports_each_bad_field() {
    let valid = || SweepPlaybackConfig {
        output_uid: "out".to_string(),
        output_channel: 0,
        sample_rate: 48_000,
        sweep_spec: SweepSpec {
            duration_s: 0.2,
            fade_s: 0.002,
            ..SweepSpec::default()
        },
        level_dbfs: -12.0,
        pre_roll_s: 0.05,
        tail_s: 0.05,
        timing_marks: false,
    };
    valid().validate().expect("valid sweep playback config");
    let mut bad = valid();
    bad.output_channel = 2_000;
    assert!(matches!(
        bad.validate(),
        Err(MeasureError::InvalidConfig(_))
    ));
    let mut bad = valid();
    bad.sample_rate = 12_345;
    assert!(matches!(
        bad.validate(),
        Err(MeasureError::InvalidConfig(_))
    ));
    let mut bad = valid();
    bad.sweep_spec.sample_rate = 44_100;
    assert!(matches!(
        bad.validate(),
        Err(MeasureError::InvalidConfig(_))
    ));
    let mut bad = valid();
    bad.level_dbfs = 5.0;
    assert!(matches!(
        bad.validate(),
        Err(MeasureError::InvalidConfig(_))
    ));
    let mut bad = valid();
    bad.pre_roll_s = -1.0;
    assert!(matches!(
        bad.validate(),
        Err(MeasureError::InvalidConfig(_))
    ));
    let mut bad = valid();
    bad.tail_s = f64::NAN;
    assert!(matches!(
        bad.validate(),
        Err(MeasureError::InvalidConfig(_))
    ));
}

#[test]
fn noise_burst_validation_and_route_errors_are_refused() {
    let valid = || NoiseBurstConfig {
        output_uid: "out".to_string(),
        sample_rate: 48_000,
        level_dbfs: -20.0,
        burst_s: 0.5,
        pad_s: 0.25,
    };
    let options = PlaybackOptions::new;
    for (level, burst, pad, rate) in [
        (5.0, 0.5, 0.25, 48_000),
        (-20.0, 0.1, 0.25, 48_000),
        (-20.0, 0.5, 3.0, 48_000),
        (-20.0, 0.5, 0.25, 1_000),
    ] {
        let mut bad = valid();
        bad.level_dbfs = level;
        bad.burst_s = burst;
        bad.pad_s = pad;
        bad.sample_rate = rate;
        assert!(
            matches!(
                play_noise_burst(&bad, options()),
                Err(MeasureError::InvalidConfig(_))
            ),
            "{level} {burst} {pad} {rate}"
        );
    }
    let error = play_noise_burst(
        &valid(),
        options().with_output_route(OutputRoute::Channels(Vec::new())),
    )
    .unwrap_err();
    assert!(
        matches!(error, MeasureError::InvalidConfig(ref message) if message.contains("empty")),
        "{error:?}"
    );
}
