use super::*;

fn left_or_right_capture(
    store: &CaptureStore,
    point: &str,
    channel: CaptureChannel,
    offset: f64,
) -> String {
    insert_capture(
        store,
        "survey-one",
        point,
        &format!("Point {point}"),
        channel,
        offset,
        1.0,
    )
}

#[test]
fn a_single_position_is_called_out_in_the_notes() {
    let store = CaptureStore::new();
    let handles = vec![
        left_or_right_capture(&store, "p0", CaptureChannel::Left, 0.0),
        left_or_right_capture(&store, "p0", CaptureChannel::Right, 0.05),
    ];
    let analysis = analyze_captures_blocking(&store, "survey-one", &handles, None, &HashMap::new())
        .expect("analysis");
    let channels = analysis.channels.expect("channels");
    assert_eq!(channels.positions, 1);
    assert!(analysis
        .notes
        .iter()
        .any(|note| note.starts_with("One position measured")));
    assert!(analysis
        .notes
        .iter()
        .any(|note| note == "Channels: 1 left position(s), 1 right position(s)."));
}

#[test]
fn a_left_only_survey_reports_the_left_curve_as_the_whole_magnitude() {
    let store = CaptureStore::new();
    let handles: Vec<String> = ["p0", "p1", "p2"]
        .iter()
        .enumerate()
        .map(|(index, point)| {
            left_or_right_capture(&store, point, CaptureChannel::Left, index as f64 * 0.1)
        })
        .collect();
    let analysis = analyze_captures_blocking(&store, "survey-one", &handles, None, &HashMap::new())
        .expect("analysis");
    let channels = analysis.channels.expect("channels");
    assert!(channels.right.is_none());
    assert_eq!(channels.level_match_db, None);
    assert_eq!(channels.delay_match_ms, None);
    let left = channels.left.expect("left");
    assert_eq!(left.points, 3);
    let whole: Vec<(f64, f64)> = analysis.magnitude.iter().map(|p| (p.hz, p.db)).collect();
    let left_curve: Vec<(f64, f64)> = left.magnitude.iter().map(|p| (p.hz, p.db)).collect();
    assert_eq!(whole, left_curve);
}

#[test]
fn a_right_only_survey_reports_the_right_curve_as_the_whole_magnitude() {
    let store = CaptureStore::new();
    let handles: Vec<String> = ["p0", "p1"]
        .iter()
        .enumerate()
        .map(|(index, point)| {
            left_or_right_capture(&store, point, CaptureChannel::Right, index as f64 * 0.1)
        })
        .collect();
    let analysis = analyze_captures_blocking(&store, "survey-one", &handles, None, &HashMap::new())
        .expect("analysis");
    let channels = analysis.channels.expect("channels");
    assert!(channels.left.is_none());
    let right = channels.right.expect("right");
    assert_eq!(right.points, 2);
    let whole: Vec<(f64, f64)> = analysis.magnitude.iter().map(|p| (p.hz, p.db)).collect();
    let right_curve: Vec<(f64, f64)> = right.magnitude.iter().map(|p| (p.hz, p.db)).collect();
    assert_eq!(whole, right_curve);
}

#[test]
fn a_capture_shorter_than_the_analysis_minimum_is_refused_by_handle() {
    let store = CaptureStore::new();
    let mut short = crate::capture_store::NewCapture {
        survey_id: "survey-one".to_string(),
        point_id: "p0".to_string(),
        label: "Point 0".to_string(),
        channel: CaptureChannel::Left,
        sample_rate: DEFAULT_SAMPLE_RATE,
        samples: synthetic_ir(0.0, 1.0),
        arrival_ms: None,
        clipped: false,
        drift_ppm: None,
        drift_warning: None,
    };
    short.samples.truncate(100);
    let error = store.insert(short).unwrap_err();
    assert_eq!(error.code(), "capture.invalid");
}
