use super::rew_grid::rew_export;
use super::*;

const NULL_HZ: f64 = 110.0;

/// A speaker and one strong reflection that cancel each other at [`NULL_HZ`].
fn reflection() -> Vec<f64> {
    let mut impulse = vec![0.0; 48_000];
    impulse[100] = 0.5;
    let lag = 24_000.0 / NULL_HZ;
    impulse[100 + lag as usize] += 0.475 * (1.0 - lag.fract());
    impulse[101 + lag as usize] += 0.475 * lag.fract();
    impulse
}

fn assert_not_filled(from: &str, design: &RoomDesignResult) {
    let curves = match &design.channels {
        Some(channels) => vec![&channels.left.correction, &channels.right.correction],
        None => vec![&design.correction],
    };
    for curve in curves {
        let boost = interpolate_curve(curve, NULL_HZ).expect("inside the curve");
        assert!(boost <= 0.35, "{from}: {boost:.2} dB of boost in the dip");
    }
}

fn design(analysis: &RoomAnalysis) -> RoomDesignResult {
    design_blocking(
        Some(analysis.analysis_id.clone()),
        None,
        TargetParams::default(),
        None,
        false,
        None,
        Some(RoomTargetSpec::default()),
    )
    .expect("design")
}

#[test]
fn no_way_to_a_correction_fills_a_cancellation() {
    let temp = TempDir::new();
    let impulse = reflection();
    let path = temp.path.join("room.wav");
    for channels in [
        vec![impulse.clone()],
        vec![impulse.clone(), impulse.clone()],
    ] {
        write_impulse_wav(&path, &channels, DEFAULT_SAMPLE_RATE).expect("wav");
        let wav = import_ir_blocking(
            Some(path.to_string_lossy().into_owned()),
            None,
            "wav".to_string(),
            None,
        );
        let from = format!("WAV with {} channels", channels.len());
        assert_not_filled(&from, &design(&wav.expect("wav")));
    }

    let rew = analyze_rew_text(&rew_export(&impulse), "room.txt".to_string()).expect("rew");
    assert_not_filled("REW text", &design(&rew));

    let survey = CaptureStore::new();
    let handles = [CaptureChannel::Left, CaptureChannel::Right].map(|channel| {
        let capture = crate::capture_store::NewCapture {
            survey_id: "survey-a".to_string(),
            point_id: "p0".to_string(),
            label: "Main seat".to_string(),
            channel,
            sample_rate: DEFAULT_SAMPLE_RATE,
            samples: impulse.clone(),
            arrival_ms: None,
            clipped: false,
            drift_ppm: None,
            drift_warning: None,
        };
        survey.insert(capture).expect("insert").handle
    });
    let measured = analyze_captures_blocking(&survey, "survey-a", &handles, None, &HashMap::new())
        .expect("analysis");
    let measured_design = design(&measured);
    assert_not_filled("survey", &measured_design);

    let store = ProfileStore::new(temp.path.join("profiles"));
    let request = SaveRequest {
        analysis: measured,
        design: measured_design,
        captures: survey.resolve("survey-a", &handles).expect("resolve"),
        ..save_request("Den", None)
    };
    let saved = save_room_profile_blocking(temp.path.clone(), store, request).expect("save");
    let flat = RoomTargetSpec {
        preset: RoomTargetPreset::StudioFlat,
        ..RoomTargetSpec::default()
    };
    let (_, again) = redesign_blocking(&temp.path, &saved.profile, flat).expect("redesign");
    assert_not_filled("redesign", &again);
}
