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

/// The correction curve must be what the saved bands do in the audio path, at
/// every point of the chart.
fn assert_correction_is_what_the_bands_play(design: &RoomDesignResult, side: &RoomChannelDesign) {
    let rate = design.sample_rate as f32;
    for point in &side.correction {
        let played: f64 = side
            .bands
            .iter()
            .map(|band| {
                let coeffs = nf_eq::BiquadCoeffs::new(
                    band.filter_kind(),
                    rate,
                    band.hz as f32,
                    band.gain_db as f32,
                    band.q as f32,
                );
                f64::from(coeffs.response_db(point.hz as f32, rate))
            })
            .sum();
        assert!(
            (played - point.db).abs() < 0.1,
            "{:.0} Hz: the bands play {played:.2} dB, the chart says {:.2} dB",
            point.hz,
            point.db
        );
    }
}

#[test]
fn the_predicted_curve_follows_the_filter_past_the_end_of_the_design_range() {
    let (store, handles) = survey_store();
    let analysis = analyze_captures_blocking(&store, "survey-a", &handles, None, &HashMap::new())
        .expect("analysis");
    for max_hz in [300.0, 10_000.0] {
        let mut request = options(None);
        request.caps = Some(RoomCapsInput {
            max_hz,
            ..normal_caps()
        });
        let design = design_blocking_with(Some(analysis.analysis_id.clone()), None, request)
            .expect("design");
        let channels = design.channels.as_ref().expect("per-channel design");
        assert_correction_is_what_the_bands_play(&design, &channels.left);
        assert_correction_is_what_the_bands_play(&design, &channels.right);
    }
}

#[test]
fn matching_the_level_turns_the_louder_speaker_down_over_the_whole_range() {
    let (store, handles) = survey_store();
    let analysis = analyze_captures_blocking(&store, "survey-a", &handles, None, &HashMap::new())
        .expect("analysis");
    let mut request = options(None);
    request.correct_level = true;
    let design =
        design_blocking_with(Some(analysis.analysis_id.clone()), None, request).expect("design");
    let channels = design.channels.as_ref().expect("per-channel design");
    let left = &channels.left;
    assert!(left.gain_trim_db < -3.0, "the louder left is cut");
    assert_correction_is_what_the_bands_play(&design, left);

    // Each curve is drawn from its own 0 dB, so the trim is not a deviation.
    assert!(
        left.deviation_after.rms_200_10k_db < left.deviation_before.rms_200_10k_db,
        "after {:.2} dB, before {:.2} dB",
        left.deviation_after.rms_200_10k_db,
        left.deviation_before.rms_200_10k_db
    );
    // Turning a speaker down needs no headroom.
    let boost = [left, &channels.right]
        .iter()
        .flat_map(|channel| &channel.correction)
        .map(|point| point.db)
        .fold(0.0_f64, f64::max);
    assert!(
        -design.preamp_db < boost + 0.5,
        "preamp {:.2} dB for a boost of {boost:.2} dB",
        design.preamp_db
    );
}

#[test]
fn a_design_carries_the_curves_of_the_main_seat_not_of_the_average() {
    let (store, handles) = survey_store();
    let analysis = analyze_captures_blocking(&store, "survey-a", &handles, None, &HashMap::new())
        .expect("analysis");
    let design = design_for(&analysis);
    let seat = design.seat.expect("seat");
    assert_eq!(seat.point_id, "p0");
    let alone = analyze_captures_blocking(&store, "survey-a", &handles[..2], None, &HashMap::new())
        .expect("p0");
    let alone = alone.channels.expect("channels");
    assert_eq!(seat.left, alone.left.map(|left| left.magnitude));
    assert_eq!(seat.right, alone.right.map(|right| right.magnitude));
    let channels = design.channels.expect("channels");
    assert_ne!(seat.left, Some(channels.left.measured));
}
