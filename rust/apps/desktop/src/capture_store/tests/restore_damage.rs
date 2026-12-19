use super::*;
use serde_json::{json, Value};
use std::fs;

/// Save one desktop recording, then let `edit` change its sidecar before a
/// fresh store reloads the survey. Returns the reload result.
fn reload_after_sidecar_edit(label: &str, edit: impl FnOnce(&mut Value)) -> RestoreResult {
    let root = temp_root(label);
    CaptureStore::with_root(&root)
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .expect("insert");
    let sidecar_path = root.join("surveys/survey-a/captures/p0-left.json");
    let mut sidecar: Value =
        serde_json::from_slice(&fs::read(&sidecar_path).expect("sidecar")).expect("json");
    edit(&mut sidecar);
    fs::write(&sidecar_path, serde_json::to_vec(&sidecar).expect("encode")).expect("rewrite");
    let result = CaptureStore::with_root(&root)
        .load_survey("survey-a")
        .expect("load");
    fs::remove_dir_all(&root).expect("cleanup");
    result
}

#[test]
fn a_damaged_sidecar_is_reported_with_the_reason_and_not_restored() {
    type Edit = Box<dyn FnOnce(&mut Value)>;
    let cases: Vec<(&str, Edit, &str)> = vec![
        (
            "checksum",
            Box::new(|s: &mut Value| s["sha256"] = json!("0".repeat(64))),
            "recording checksum mismatch",
        ),
        (
            "sweep-not-object",
            Box::new(|s: &mut Value| s["sweepParams"] = json!("fast")),
            "invalid sweep parameters",
        ),
        (
            "start-too-low",
            Box::new(|s: &mut Value| s["sweepParams"] = json!({"startHz": 0.5})),
            "invalid sweep parameter startHz",
        ),
        (
            "start-not-a-number",
            Box::new(|s: &mut Value| s["sweepParams"] = json!({"startHz": "fast"})),
            "invalid sweep parameter startHz",
        ),
        (
            "end-above-192k",
            Box::new(|s: &mut Value| s["sweepParams"] = json!({"endHz": 250_000})),
            "invalid sweep parameter endHz",
        ),
        (
            "duration-over-60s",
            Box::new(|s: &mut Value| s["sweepParams"] = json!({"durationS": 61.0})),
            "invalid sweep parameter durationS",
        ),
        (
            "start-not-below-end",
            Box::new(|s: &mut Value| s["sweepParams"] = json!({"startHz": 1000, "endHz": 500})),
            "invalid sweep frequency range",
        ),
        (
            "sweep-rate-differs",
            Box::new(|s: &mut Value| s["sweepParams"] = json!({"sampleRate": 44_100})),
            "sweep sample rate mismatch",
        ),
        (
            "sidecar-rate-differs-from-summary",
            Box::new(|s: &mut Value| s["sampleRate"] = json!(44_100)),
            "recording parameters do not match",
        ),
        (
            "point-renamed",
            Box::new(|s: &mut Value| s["metrics"]["pointId"] = json!("p9")),
            "recording parameters do not match",
        ),
        (
            "sample-count-differs",
            Box::new(|s: &mut Value| s["metrics"]["samples"] = json!(10)),
            "invalid recording samples",
        ),
    ];
    for (label, edit, reason) in cases {
        let result = reload_after_sidecar_edit(label, edit);
        assert!(result.restored.is_empty(), "{label} restored");
        assert_eq!(result.failures.len(), 1, "{label}");
        assert_eq!(result.failures[0].reason, reason, "{label}");
        assert_eq!(result.failures[0].position, "p0", "{label}");
        assert_eq!(result.failures[0].channel, "left", "{label}");
    }
}

#[test]
fn sweep_parameters_that_match_the_recording_are_accepted() {
    let result = reload_after_sidecar_edit("sweep-ok", |s| {
        s["sweepParams"] = json!({
            "startHz": 20.0,
            "endHz": 20_000.0,
            "durationS": 8.0,
            "sampleRateHz": 48_000,
            "unrelated": "kept as data"
        });
    });
    assert!(
        result.failures.is_empty(),
        "{:?}",
        result.failures.first().map(|f| &f.reason)
    );
    assert_eq!(result.restored.len(), 1);
}

/// Replace the saved WAV with `spec` and `samples`, re-sealing the checksum
/// so only the WAV's own shape is refused.
fn reload_after_wav_replacement(
    label: &str,
    spec: hound::WavSpec,
    samples: &[f32],
    sample_count: usize,
) -> RestoreResult {
    let root = temp_root(label);
    CaptureStore::with_root(&root)
        .insert(capture("survey-a", "p0", CaptureChannel::Left))
        .expect("insert");
    let captures = root.join("surveys/survey-a/captures");
    let mut bytes = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut bytes, spec).expect("writer");
        for sample in samples {
            writer.write_sample(*sample).expect("sample");
        }
        writer.finalize().expect("finalize");
    }
    let bytes = bytes.into_inner();
    fs::write(captures.join("p0-left.wav"), &bytes).expect("replace wav");
    let sidecar_path = captures.join("p0-left.json");
    let mut sidecar: Value =
        serde_json::from_slice(&fs::read(&sidecar_path).expect("sidecar")).expect("json");
    sidecar["sha256"] = json!(digest(&bytes));
    sidecar["metrics"]["samples"] = json!(sample_count);
    fs::write(&sidecar_path, serde_json::to_vec(&sidecar).expect("encode")).expect("rewrite");
    let result = CaptureStore::with_root(&root)
        .load_survey("survey-a")
        .expect("load");
    fs::remove_dir_all(&root).expect("cleanup");
    result
}

fn float_mono(sample_rate: u32) -> hound::WavSpec {
    hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    }
}

#[test]
fn a_wav_of_the_wrong_shape_is_refused_even_with_a_matching_checksum() {
    let ramp: Vec<f32> = (0..2_048).map(|i| (i as f32 * 0.001).sin()).collect();
    let stereo = hound::WavSpec {
        channels: 2,
        ..float_mono(SAMPLE_RATE)
    };
    let cases = [
        ("stereo", stereo, "invalid WAV parameters"),
        (
            "other-rate",
            float_mono(SAMPLE_RATE / 2),
            "invalid WAV parameters",
        ),
    ];
    for (label, spec, reason) in cases {
        let result = reload_after_wav_replacement(label, spec, &ramp, ramp.len());
        assert!(result.restored.is_empty(), "{label} restored");
        assert_eq!(result.failures[0].reason, reason, "{label}");
    }
}

#[test]
fn a_recording_that_is_too_short_or_holds_a_non_finite_sample_is_refused() {
    let short: Vec<f32> = vec![0.25; 4];
    let result = reload_after_wav_replacement("short", float_mono(SAMPLE_RATE), &short, 4);
    assert!(result.restored.is_empty());
    assert_eq!(result.failures[0].reason, "invalid recording length");

    let mut poisoned: Vec<f32> = (0..2_048).map(|i| (i as f32 * 0.001).sin()).collect();
    poisoned[100] = f32::NAN;
    let result =
        reload_after_wav_replacement("nan", float_mono(SAMPLE_RATE), &poisoned, poisoned.len());
    assert!(result.restored.is_empty());
    assert_eq!(result.failures[0].reason, "invalid recording samples");
}

/// The error of a load that must fail; `RestoreResult` has no `Debug`.
fn refusal(result: Result<RestoreResult, CaptureStoreError>, what: &str) -> CaptureStoreError {
    match result {
        Ok(_) => panic!("{what} was loaded"),
        Err(error) => error,
    }
}

#[test]
fn loading_refuses_ids_that_are_not_plain_names() {
    let store = CaptureStore::new();
    for id in ["", ".", "..", "a/b"] {
        let error = refusal(store.load_survey(id), id);
        assert!(
            matches!(error, CaptureStoreError::Invalid(..)),
            "id {id:?} gave {error:?}"
        );
    }
}

#[test]
fn an_in_memory_store_or_a_survey_with_no_folder_restores_nothing() {
    let memory = CaptureStore::new();
    let result = memory.load_survey("survey-a").expect("in memory");
    assert!(result.restored.is_empty());
    assert!(result.failures.is_empty());

    let root = temp_root("no-folder");
    let result = CaptureStore::with_root(&root)
        .load_survey("survey-a")
        .expect("missing folder");
    assert!(result.restored.is_empty());
    assert!(result.failures.is_empty());
}

#[test]
fn a_captures_path_that_is_a_file_is_an_error_not_an_empty_survey() {
    let root = temp_root("file-in-place");
    fs::create_dir_all(root.join("surveys/survey-a")).expect("survey folder");
    fs::write(root.join("surveys/survey-a/captures"), b"not a folder").expect("file");
    let error = refusal(
        CaptureStore::with_root(&root).load_survey("survey-a"),
        "unreadable folder",
    );
    match error {
        CaptureStoreError::Invalid(id, message) => {
            assert_eq!(id, "survey-a");
            assert!(!message.is_empty());
        }
        other => panic!("unexpected {other:?}"),
    }
    fs::remove_dir_all(&root).expect("cleanup");
}
