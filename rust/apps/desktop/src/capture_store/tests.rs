use super::*;

mod maintenance;
mod release_handles;
mod restore;
mod restore_damage;
mod restore_limits;

use crate::survey_link::{self, SurveyLink};
use crate::survey_session::SweepSettings;
use nf_room::{ShoeboxDimensions, ShoeboxRoom, Vec3};

const SAMPLE_RATE: u32 = 48_000;

fn impulse(offset: f64, length: usize) -> Vec<f64> {
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(5.0, 4.0, 3.0),
        0.3,
        Vec3::new(1.4, 1.2, 1.1),
        Vec3::new(3.0 + offset, 2.2, 1.3),
        SAMPLE_RATE,
    )
    .expect("room");
    let mut samples = room.simulate().expect("impulse");
    samples.resize(length.max(samples.len()), 0.0);
    samples
}

fn capture(survey: &str, point: &str, channel: CaptureChannel) -> NewCapture {
    NewCapture {
        survey_id: survey.to_string(),
        point_id: point.to_string(),
        label: format!("Point {point}"),
        channel,
        sample_rate: SAMPLE_RATE,
        samples: impulse(0.0, 2_048),
        arrival_ms: None,
        clipped: false,
        drift_ppm: Some(1.5),
        drift_warning: None,
    }
}

#[test]
fn disk_round_trip_and_corruption() {
    let root = std::env::temp_dir().join(format!(
        "nf-capture-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let source = capture("survey-a", "p0", CaptureChannel::Left);
    let expected: Vec<f64> = source
        .samples
        .iter()
        .map(|&s| f64::from(s as f32))
        .collect();
    CaptureStore::with_root(&root).insert(source).unwrap();
    let store = CaptureStore::with_root(&root);
    let result = store.load_survey("survey-a").unwrap();
    assert_eq!(result.restored.len(), 1);
    assert!(result.failures.is_empty());
    assert_eq!(
        store
            .resolve("survey-a", &["survey-a/p0/left".into()])
            .unwrap()[0]
            .samples,
        expected
    );
    std::fs::write(
        root.join("surveys/survey-a/captures/p0-left.wav"),
        b"broken",
    )
    .unwrap();
    let result = CaptureStore::with_root(&root)
        .load_survey("survey-a")
        .unwrap();
    assert!(result.restored.is_empty());
    assert_eq!(result.failures[0].position, "p0");
    assert!(result.failures[0].reason.contains("checksum"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn retention_uses_injected_clock() {
    let root = std::env::temp_dir().join(format!(
        "nf-retention-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = CaptureStore::with_root(&root);
    store
        .insert(capture("recent", "p0", CaptureChannel::Left))
        .unwrap();
    let now = std::time::SystemTime::now();
    store
        .retain_recent(now + std::time::Duration::from_secs(29 * 86400))
        .unwrap();
    assert!(store.storage_usage().unwrap() > 0);
    store
        .retain_recent(now + std::time::Duration::from_secs(31 * 86400))
        .unwrap();
    assert_eq!(store.storage_usage().unwrap(), 0);
    assert_eq!(store.stats().captures, 0);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn inserts_summarises_and_carries_a_small_preview() {
    let store = CaptureStore::new();
    let source = capture("survey-a", "p0", CaptureChannel::Left);
    let expected_samples = source.samples.len();
    let summary = store.insert(source).expect("insert");
    assert_eq!(summary.handle, "survey-a/p0/left");
    assert_eq!(summary.survey_id, "survey-a");
    assert_eq!(summary.point_id, "p0");
    assert_eq!(summary.channel, CaptureChannel::Left);
    assert_eq!(summary.samples, expected_samples);
    assert_eq!(summary.preview.len(), PREVIEW_POINTS);
    assert!(summary.points_free());
    assert!(summary.peak_db.is_finite() && summary.peak_db < 0.0);
    assert!(summary.level_db.is_finite() && summary.level_db <= summary.peak_db);
    assert!(summary.snr_db.is_none_or(f64::is_finite));
    assert!(summary.rt60_s.is_some());
    assert_eq!(
        summary.direct_delay_ms, None,
        "no loopback, no arrival time"
    );
    assert!(summary.drift_warning.is_none());
    assert!((summary.preview.first().unwrap().hz - 20.0).abs() < 1e-9);
    assert!(summary.preview.last().unwrap().hz >= 19_000.0);
    // The preview has 0 dB at its mean level from 500 Hz to 2 kHz.
    let middle: Vec<f64> = summary
        .preview
        .iter()
        .filter(|point| (500.0..=2_000.0).contains(&point.hz))
        .map(|point| point.db)
        .collect();
    let mean = middle.iter().sum::<f64>() / middle.len() as f64;
    assert!(mean.abs() < 1.0, "{mean} dB");
    assert_eq!(store.survey_len("survey-a"), 1);
    assert_eq!(store.stats().captures, 1);
}

#[test]
fn retrying_a_channel_replaces_instead_of_duplicating() {
    let store = CaptureStore::new();
    let first = store
        .insert(capture("survey-a", "p0", CaptureChannel::Right))
        .expect("first");
    let mut retry = capture("survey-a", "p0", CaptureChannel::Right);
    retry.samples = impulse(0.2, 2_048);
    let second = store.insert(retry).expect("retry");
    assert_eq!(first.handle, second.handle);
    assert_eq!(store.survey_len("survey-a"), 1);
    assert_eq!(store.stats().captures, 1);
    assert!(second.level_db.is_finite());
}

#[test]
fn resolves_handles_and_rejects_misuse() {
    let store = CaptureStore::new();
    store
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .expect("left");
    store
        .insert(capture("survey-a", "p0", CaptureChannel::Right))
        .expect("right");
    store
        .insert(capture("survey-b", "p0", CaptureChannel::Left))
        .expect("other survey");

    let handles = vec![
        "survey-a/p0/left".to_string(),
        "survey-a/p0/right".to_string(),
    ];
    let resolved = store.resolve("survey-a", &handles).expect("resolve");
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved[0].summary.channel, CaptureChannel::Left);
    assert_eq!(resolved[1].summary.channel, CaptureChannel::Right);
    assert!(!resolved[0].samples.is_empty());

    let unknown = vec!["survey-a/p9/left".to_string()];
    assert_eq!(
        store.resolve("survey-a", &unknown).unwrap_err().code(),
        "capture.unknown"
    );

    let foreign = vec!["survey-b/p0/left".to_string()];
    let error = store.resolve("survey-a", &foreign).unwrap_err();
    assert_eq!(error.code(), "capture.foreign");
    match error {
        CaptureStoreError::Foreign {
            actual, expected, ..
        } => {
            assert_eq!(actual, "survey-b");
            assert_eq!(expected, "survey-a");
        }
        other => panic!("expected foreign error, got {other:?}"),
    }

    let duplicate = vec![
        "survey-a/p0/left".to_string(),
        "survey-a/p0/left".to_string(),
    ];
    assert_eq!(
        store.resolve("survey-a", &duplicate).unwrap_err().code(),
        "capture.duplicate"
    );

    assert_eq!(
        store.resolve("", &handles).unwrap_err().code(),
        "capture.invalid"
    );
    assert_eq!(
        store.resolve("survey-a", &[]).unwrap_err().code(),
        "capture.invalid"
    );
}

#[test]
fn rejects_invalid_captures_with_clear_codes() {
    let store = CaptureStore::new();
    let mut short = capture("survey-a", "p0", CaptureChannel::Left);
    short.samples.truncate(8);
    assert_eq!(store.insert(short).unwrap_err().code(), "capture.invalid");

    let mut bad_rate = capture("survey-a", "p0", CaptureChannel::Left);
    bad_rate.sample_rate = 0;
    assert_eq!(
        store.insert(bad_rate).unwrap_err().code(),
        "capture.invalid"
    );

    let mut non_finite = capture("survey-a", "p0", CaptureChannel::Left);
    non_finite.samples[10] = f64::NAN;
    assert_eq!(
        store.insert(non_finite).unwrap_err().code(),
        "capture.invalid"
    );

    let mut empty_survey = capture("   ", "p0", CaptureChannel::Left);
    assert_eq!(
        store.insert(empty_survey.clone()).unwrap_err().code(),
        "capture.invalid"
    );
    empty_survey.survey_id = "survey-a".to_string();
    empty_survey.point_id = String::new();
    assert_eq!(
        store.insert(empty_survey).unwrap_err().code(),
        "capture.invalid"
    );

    for bad in ["..", "C:outside", "bad\\name", "bad\nname"] {
        let bad_capture = capture(bad, "p0", CaptureChannel::Left);
        assert_eq!(
            store.insert(bad_capture).unwrap_err().code(),
            "capture.invalid"
        );
    }

    let mut too_long = capture("survey-a", "p0", CaptureChannel::Left);
    too_long.samples = vec![0.0; MAX_CAPTURE_SAMPLES + 1];
    assert_eq!(store.insert(too_long).unwrap_err().code(), "capture.full");
}

#[test]
fn enforces_the_total_memory_bound_with_a_clear_error() {
    let store = CaptureStore::new();
    // Each capture is 400k samples; the global bound is 8M, so the 21st
    // capture would cross it.
    let per_capture = 400_000;
    for point in 0..MAX_TOTAL_SAMPLES / per_capture {
        let mut next = capture("survey-a", &format!("p{point}"), CaptureChannel::Left);
        next.samples = vec![0.0; per_capture];
        next.samples[0] = 1.0;
        store.insert(next).expect("within the bound");
    }
    let mut overflow = capture("survey-a", "too-many", CaptureChannel::Left);
    overflow.samples = vec![0.0; per_capture];
    overflow.samples[0] = 1.0;
    let error = store.insert(overflow).unwrap_err();
    assert_eq!(error.code(), "capture.full");
    match error {
        CaptureStoreError::Full {
            max_samples,
            samples,
            ..
        } => {
            assert_eq!(max_samples, MAX_TOTAL_SAMPLES);
            assert!(samples > MAX_TOTAL_SAMPLES);
        }
        other => panic!("expected full error, got {other:?}"),
    }
    // Replacing an existing capture is still possible at the bound.
    let mut retry = capture("survey-a", "p0", CaptureChannel::Left);
    retry.samples = vec![0.0; per_capture];
    retry.samples[0] = 1.0;
    store.insert(retry).expect("replace at the bound");
}

#[test]
fn releases_surveys_on_cancel_or_complete() {
    let store = CaptureStore::new();
    store
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .expect("a left");
    store
        .insert(capture("survey-a", "p0", CaptureChannel::Right))
        .expect("a right");
    store
        .insert(capture("survey-b", "p0", CaptureChannel::Both))
        .expect("b both");
    assert_eq!(store.stats().captures, 3);
    assert_eq!(store.release_survey("survey-a"), 2);
    assert_eq!(store.survey_len("survey-a"), 0);
    assert_eq!(store.stats().captures, 1);
    assert_eq!(store.release_survey("survey-a"), 0);
    assert_eq!(
        store
            .resolve("survey-a", &["survey-a/p0/left".to_string()])
            .unwrap_err()
            .code(),
        "capture.unknown"
    );
    assert_eq!(store.release_survey("survey-b"), 1);
    assert_eq!(store.stats(), CaptureStoreStats::default());
}

fn write_float_ir(path: &Path, samples: &[f64]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for &sample in samples {
        writer.write_sample(sample as f32).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn imports_legacy_phone_irs_once_and_reports_damage() {
    let root = std::env::temp_dir().join(format!(
        "nf-legacy-import-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let legacy = root.join("room/srv_legacy_1/ir");
    write_float_ir(&legacy.join("pt_001.wav"), &impulse(0.0, 2_048));
    std::fs::write(legacy.join("pt_002.wav"), b"RIFF but not really a wav").unwrap();
    let int_path = legacy.join("pt_003.wav");
    let int_spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut int_writer = hound::WavWriter::create(&int_path, int_spec).unwrap();
    for _ in 0..2_048 {
        int_writer.write_sample(0_i16).unwrap();
    }
    int_writer.finalize().unwrap();
    // Room profiles keep their own IRs and must never be imported as phone captures.
    write_float_ir(
        &root.join("room/room_profile/ir/pt_009.wav"),
        &impulse(0.0, 2_048),
    );

    let store = CaptureStore::with_root(&root);
    let first = store.import_legacy_phone_irs().unwrap();
    assert_eq!(first.imported, vec!["srv_legacy_1/pt_001/both".to_string()]);
    assert_eq!(first.already_stored, 0);
    assert_eq!(first.failures.len(), 2, "{:?}", first.failures);
    assert!(first
        .failures
        .iter()
        .any(|failure| failure.point_id == "pt_002"));
    assert!(first
        .failures
        .iter()
        .any(|failure| failure.point_id == "pt_003" && failure.reason.contains("unsupported")));
    assert!(!root.join("surveys/room_profile").exists());

    // A second run imports nothing new; damaged files are still reported.
    let second = store.import_legacy_phone_irs().unwrap();
    assert!(second.imported.is_empty());
    assert_eq!(second.already_stored, 1);
    assert_eq!(second.failures.len(), 2);

    // The imported position reloads through the normal sidecar path.
    let restored = CaptureStore::with_root(&root)
        .load_survey("srv_legacy_1")
        .unwrap();
    assert_eq!(restored.restored.len(), 1);
    assert_eq!(restored.restored[0].handle, "srv_legacy_1/pt_001/both");
    assert!(restored.failures.is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

fn temp_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "nf-restore-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

/// Store one recording with an explicit acceptance time.
fn store_at(
    store: &CaptureStore,
    survey_id: &str,
    point_id: &str,
    channel: CaptureChannel,
    samples: Vec<f64>,
    captured_at_ms: u64,
    upload_sha256: Option<&str>,
) -> CaptureSummary {
    store
        .insert_with_metadata(
            NewCapture {
                survey_id: survey_id.into(),
                point_id: point_id.into(),
                label: point_id.into(),
                channel,
                sample_rate: SAMPLE_RATE,
                samples,
                arrival_ms: None,
                clipped: false,
                drift_ppm: None,
                drift_warning: None,
            },
            CaptureMetadata {
                captured_at_ms: Some(captured_at_ms),
                upload_sha256: upload_sha256.map(str::to_string),
                ..Default::default()
            },
        )
        .unwrap()
}

/// A saved phone link for `draft` whose phone recordings live under `srv`.
fn link_draft(root: &Path, srv: &str, draft: &str) {
    let mut link = SurveyLink::new(srv, "Room", 3, SweepSettings::default(), 1_000);
    link.draft_id = Some(draft.to_string());
    survey_link::save(root, &link).unwrap();
}

fn handles_of(result: &RestoreResult) -> Vec<String> {
    let mut handles: Vec<String> = result.restored.iter().map(|s| s.handle.clone()).collect();
    handles.sort();
    handles
}

impl CaptureSummary {
    fn points_free(&self) -> bool {
        self.preview
            .iter()
            .all(|point| point.hz.is_finite() && point.db.is_finite())
    }
}
