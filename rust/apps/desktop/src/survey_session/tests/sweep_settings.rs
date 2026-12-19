use super::*;

fn refused(sweep: &SweepSettings) -> String {
    match sweep.validate() {
        Err(SurveyError::InvalidSweep(message)) => message,
        other => panic!("expected InvalidSweep, got {other:?}"),
    }
}

#[test]
fn output_route_must_hold_one_to_1024_channels_each_below_1024() {
    let route = |channels: Vec<u16>| SweepSettings {
        output_route: Some(channels),
        ..SweepSettings::default()
    };
    let refused_message = "output route must contain 1..=1024 channels below 1024";
    assert_eq!(refused(&route(Vec::new())), refused_message);
    assert_eq!(refused(&route(vec![1024])), refused_message);
    assert_eq!(refused(&route(vec![0, 2000])), refused_message);
    assert_eq!(refused(&route(vec![0; 1025])), refused_message);
    for accepted in [vec![0], vec![1023], vec![0; 1024]] {
        route(accepted).validate().expect("accepted route");
    }
}

#[test]
fn sample_rate_is_fixed_by_the_protocol() {
    for rate in [44_100, 96_000] {
        let sweep = SweepSettings {
            sample_rate_hz: rate,
            ..SweepSettings::default()
        };
        assert_eq!(
            refused(&sweep),
            "the protocol fixes the capture sample rate at 48000 Hz",
            "rate {rate}"
        );
    }
}

#[test]
fn capture_duration_must_stay_between_one_and_thirty_seconds() {
    let too_long = SweepSettings {
        tail_ms: 30_000,
        ..SweepSettings::default()
    };
    assert_eq!(
        refused(&too_long),
        "capture duration must be 1..=30 seconds"
    );
    assert!(too_long.capture_duration_ms() > 30_000);
}

#[test]
fn capture_duration_adds_the_duration_and_the_tail_exactly() {
    let base = SweepSettings::default();
    let longer_sweep = SweepSettings {
        duration_s: base.duration_s + 1.0,
        ..base.clone()
    };
    let longer_tail = SweepSettings {
        tail_ms: base.tail_ms + 250,
        ..base.clone()
    };
    assert_eq!(
        longer_sweep.capture_duration_ms(),
        base.capture_duration_ms() + 1_000
    );
    assert_eq!(
        longer_tail.capture_duration_ms(),
        base.capture_duration_ms() + 250
    );
}

#[test]
fn default_sweep_is_valid_and_has_no_output_route() {
    let sweep = SweepSettings::default();
    sweep.validate().expect("default");
    assert_eq!(sweep.output_route, None);
    assert_eq!(sweep.sample_rate_hz, CAPTURE_SAMPLE_RATE_HZ);
}
