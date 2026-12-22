use super::*;
use nf_eq::{BiquadCoeffs, FilterKind};

const MIC_RATE: f32 = DEFAULT_SAMPLE_RATE as f32;

/// What `ir` looks like through a mic with a falling treble and a bass bump.
fn through_mic(ir: &[f64], mic: &[BiquadCoeffs]) -> Vec<f64> {
    mic.iter().fold(ir.to_vec(), |input, filter| {
        let (mut z1, mut z2) = (0.0, 0.0);
        input
            .into_iter()
            .map(|x| {
                let y = filter.b0 * x + z1;
                z1 = filter.b1 * x - filter.a1 * y + z2;
                z2 = filter.b2 * x - filter.a2 * y;
                y
            })
            .collect()
    })
}

fn insert(store: &CaptureStore, point: &str, samples: Vec<f64>) -> String {
    store
        .insert(crate::capture_store::NewCapture {
            survey_id: "mic".to_string(),
            point_id: point.to_string(),
            label: point.to_string(),
            channel: CaptureChannel::Left,
            sample_rate: DEFAULT_SAMPLE_RATE,
            samples,
            arrival_ms: None,
            clipped: false,
            drift_ppm: None,
            drift_warning: None,
        })
        .expect("insert")
        .handle
}

#[test]
fn a_calibration_file_takes_the_mic_out_of_the_measured_curve() {
    let mic = [
        BiquadCoeffs::new(FilterKind::HighShelf, MIC_RATE, 6_000.0, -6.0, 0.7),
        BiquadCoeffs::new(FilterKind::LowShelf, MIC_RATE, 60.0, 4.0, 0.7),
    ];
    let file: String = (0..=100)
        .map(|index| {
            let hz = 20.0 * 1_000f32.powf(index as f32 / 100.0);
            let db: f32 = mic.iter().map(|f| f.response_db(hz, MIC_RATE)).sum();
            format!("{hz:.2}\t{db:.3}\n")
        })
        .collect();
    let store = CaptureStore::new();
    let room = synthetic_ir(0.0, 1.0);
    let truth = insert(&store, "room", room.clone());
    let recorded = insert(&store, "recorded", through_mic(&room, &mic));
    let curve = |handle: String, text: Option<&str>| {
        analyze_captures_blocking(&store, "mic", &[handle], text, &HashMap::new())
            .expect("analysis")
            .magnitude
    };
    let truth = curve(truth, None);
    let corrected = curve(recorded, Some(&file));
    for (got, want) in corrected.iter().zip(&truth) {
        assert!(
            (got.db - want.db).abs() < 0.3,
            "{:.0} Hz: {:.2} dB, the room has {:.2} dB",
            got.hz,
            got.db,
            want.db
        );
    }
}

#[test]
fn a_broken_calibration_file_stops_the_analysis() {
    let store = CaptureStore::new();
    let handle = insert(&store, "room", synthetic_ir(0.0, 1.0));
    let error =
        analyze_captures_blocking(&store, "mic", &[handle], Some("20 1.0\n"), &HashMap::new())
            .expect_err("one point is no calibration");
    assert_eq!(error.code, "room.mic");
}

#[test]
fn each_capture_uses_the_file_of_the_mic_that_made_it() {
    let store = CaptureStore::new();
    // Flat from 400 Hz up, so the file leaves the 0 dB of the curve alone.
    let file = |db: f64| format!("20 {db}\n400 0\n1000 0\n20000 0\n");
    let handles = [
        insert(&store, "p0", synthetic_ir(0.0, 1.0)),
        insert(&store, "p1", synthetic_ir(0.0, 1.0)),
    ];
    let curve = |handles: &[String], text: Option<&str>, earlier: &HashMap<_, _>| {
        analyze_captures_blocking(&store, "mic", handles, text, earlier)
            .expect("analysis")
            .magnitude
    };
    let none = HashMap::new();
    let raw = curve(&handles, None, &none);
    let (old, new) = (file(6.0), file(-2.0));
    let both = curve(
        &handles,
        Some(&new),
        &HashMap::from([(handles[0].clone(), Some(old))]),
    );
    // -6 dB and +2 dB at 20 Hz average to -2 dB.
    assert!((both[0].db - raw[0].db + 2.0).abs() < 1e-6);
    let uncalibrated = curve(
        &handles,
        Some(&new),
        &HashMap::from([(handles[0].clone(), None)]),
    );
    assert!((uncalibrated[0].db - raw[0].db - 1.0).abs() < 1e-6);
}
