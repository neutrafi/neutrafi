use super::*;
use crate::survey_session::helpers::{
    cardinal, next_point_index, point_id, response_preview, resume_hint_for,
};
use nf_room::magnitude_spectrum;

fn point(index: usize, captured: bool) -> SurveyPoint {
    SurveyPoint {
        id: point_id(index),
        label: format!("Seat {}", index + 1),
        x_m: 0.0,
        y_m: 0.0,
        note: String::new(),
        captured,
        phase: CapturePhase::Pending,
        playback_start_host_time_ns: None,
        capture: None,
    }
}

#[test]
fn point_ids_are_one_based_and_zero_padded() {
    let cases = [
        (0, "pt_001"),
        (8, "pt_009"),
        (41, "pt_042"),
        (998, "pt_999"),
    ];
    for (index, want) in cases {
        assert_eq!(point_id(index), want);
    }
}

#[test]
fn next_position_is_the_first_one_without_a_recording() {
    let captured = |ids: &[usize]| -> Vec<String> { ids.iter().map(|i| point_id(*i)).collect() };
    let cases = [
        (0, captured(&[]), 0),
        (3, captured(&[]), 1),
        (3, captured(&[0, 1]), 3),
        (3, captured(&[1]), 1),
        (3, captured(&[0, 2]), 2),
        (3, captured(&[0, 1, 2]), 3),
    ];
    for (count, ids, want) in cases {
        assert_eq!(
            next_point_index(count, &ids),
            want,
            "count {count} ids {ids:?}"
        );
    }
}

#[test]
fn resume_hint_lists_captured_points_and_points_at_the_first_gap() {
    let points = vec![
        point(0, true),
        point(1, false),
        point(2, true),
        point(3, false),
    ];
    let hint = resume_hint_for("survey-9", &points, true);
    assert_eq!(hint.survey_id, "survey-9");
    assert_eq!(hint.point_index, 2);
    assert_eq!(hint.point_count, 4);
    assert_eq!(hint.captured_point_ids, vec!["pt_001", "pt_003"]);
    assert!(hint.active);

    let done: Vec<SurveyPoint> = (0..2).map(|i| point(i, true)).collect();
    let hint = resume_hint_for("survey-9", &done, false);
    assert_eq!(hint.point_index, 2);
    assert!(!hint.active);

    let empty = resume_hint_for("survey-9", &[], false);
    assert_eq!((empty.point_index, empty.point_count), (0, 0));
    assert!(empty.captured_point_ids.is_empty());
}

#[test]
fn compass_words_split_the_circle_into_quarters_centred_on_the_axes() {
    let cases = [
        (0.0, "north"),
        (44.0, "north"),
        (-45.0, "north"),
        (45.0, "east"),
        (134.0, "east"),
        (135.0, "south"),
        (225.0, "west"),
        (-46.0, "west"),
        (315.0, "north"),
        (360.0, "north"),
    ];
    for (degrees, want) in cases {
        assert_eq!(cardinal(degrees), want, "{degrees} degrees");
    }
}

#[test]
fn response_preview_is_absent_without_a_spectrum_and_has_24_finite_points_with_one() {
    assert!(response_preview(None).is_none());

    let mut impulse = vec![0.0; 4_096];
    impulse[0] = 1.0;
    let spectrum = magnitude_spectrum(&impulse, 48_000).expect("spectrum");
    let preview = response_preview(Some(&spectrum)).expect("preview");
    assert_eq!(preview.len(), 24);
    assert!(preview
        .windows(2)
        .all(|pair| pair[1].frequency_hz > pair[0].frequency_hz));
    assert!(preview.first().unwrap().frequency_hz >= 60.0 - 1e-6);
    assert!(preview.last().unwrap().frequency_hz <= 16_000.0 + 1e-6);
    for point in &preview {
        assert!(point.spl_db.is_finite() && point.spl_db.abs() <= 160.0);
    }
}
