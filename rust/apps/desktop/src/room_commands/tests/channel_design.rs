use super::*;

fn options(channel: Option<&str>) -> DesignOptions {
    DesignOptions {
        target: TargetParams::default(),
        caps: Some(normal_caps()),
        correct_level: false,
        align_arrival: Some(false),
        room_target: None,
        fit_magnitude: false,
        channel_selection: channel.map(str::to_string),
    }
}

fn error_pair(error: &RoomCommandError) -> (String, String) {
    let value = serde_json::to_value(error).expect("serialize");
    (
        value["code"].as_str().expect("code").to_string(),
        value["message"].as_str().expect("message").to_string(),
    )
}

fn grid(count: usize) -> Vec<RoomPoint> {
    (0..count)
        .map(|index| RoomPoint {
            hz: 20.0 + index as f64 * 100.0,
            db: 0.0,
        })
        .collect()
}

#[test]
fn a_design_needs_eight_points_with_strictly_rising_frequencies() {
    let short = design_blocking_with(None, Some(grid(5)), options(None)).expect_err("short");
    assert_eq!(
        error_pair(&short),
        (
            "room.design".to_string(),
            "need at least 8 magnitude points (got 5)".to_string()
        )
    );

    let mut tied = grid(10);
    tied[6].hz = tied[5].hz;
    let error = design_blocking_with(None, Some(tied), options(None)).expect_err("tied");
    let (code, message) = error_pair(&error);
    assert_eq!(code, "room.design");
    assert_eq!(message, "magnitude frequencies must be strictly increasing");
}

#[test]
fn a_single_channel_design_names_that_channel_and_drops_the_stereo_view() {
    let temp = TempDir::new();
    let mut left = vec![0.0_f64; 2_048];
    let mut right = vec![0.0_f64; 2_048];
    left[240] = 1.0;
    right[260] = 0.5;
    let wav_path = temp.path.join("stereo.wav");
    write_impulse_wav(&wav_path, &[left, right], 48_000).expect("stereo wav");
    let analysis = import_ir_blocking(
        Some(wav_path.to_string_lossy().to_string()),
        None,
        "wav".to_string(),
        None,
    )
    .expect("import stereo");

    for channel in ["left", "right"] {
        let design = design_blocking_with(
            Some(analysis.analysis_id.clone()),
            None,
            options(Some(channel)),
        )
        .unwrap_or_else(|error| panic!("{channel}: {}", error.message()));
        assert!(design.channels.is_none(), "{channel}");
        assert!(!design.bands.is_empty(), "{channel} produced no bands");
        assert!(
            design.bands.iter().all(|band| band.channel == channel),
            "{channel} bands stayed on the other side"
        );
        assert_eq!(design.sample_rate, 48_000);
    }
}
