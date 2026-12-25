use super::*;
use nf_profile::HeadphoneCorrectionKind;
use nf_test_support::{apply_text_mutation, env_cases, TextMutation};

const PARAMETRIC: &str = include_str!("../../../fixtures/headphones/synthetic-parametric.txt");
const GRAPHIC: &str = include_str!("../../../fixtures/headphones/synthetic-graphic.txt");
const RAW_CSV: &str = include_str!("../../../fixtures/headphones/synthetic-raw.csv");
const GAIN_CSV: &str = include_str!("../../../fixtures/headphones/synthetic-gain.csv");
const PARAMETRIC_SHA: &str = "97ead2eed70156bcbc0af9ba43a9edde4d935adc22138ee90dcf86b6994d73d1";

fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/headphones")
        .join(name)
}

#[test]
fn sha256_hex_matches_known_values() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(sha256_hex(PARAMETRIC.as_bytes()), PARAMETRIC_SHA);
}

#[test]
fn detects_each_supported_format() {
    assert_eq!(
        detect_format(PARAMETRIC).unwrap(),
        HeadphoneCorrectionKind::Parametric
    );
    assert_eq!(
        detect_format(GRAPHIC).unwrap(),
        HeadphoneCorrectionKind::Graphic
    );
    assert_eq!(
        detect_format(RAW_CSV).unwrap(),
        HeadphoneCorrectionKind::Response
    );
    assert_eq!(
        detect_format(GAIN_CSV).unwrap(),
        HeadphoneCorrectionKind::Response
    );
}

#[test]
fn imports_parametric_aliases_and_shape() {
    let correction = import_text(
        PARAMETRIC,
        "My HD 600",
        "synthetic-parametric.txt",
        PARAMETRIC_SHA,
    )
    .expect("import");
    assert_eq!(correction.kind, HeadphoneCorrectionKind::Parametric);
    assert_eq!(correction.model_name, "My HD 600");
    assert_eq!(correction.source, "synthetic-parametric.txt");
    assert_eq!(correction.file_sha256, PARAMETRIC_SHA);
    assert!((correction.preamp_db + 6.0).abs() < 1e-6);
    assert_eq!(correction.bands.len(), 4);
    assert_eq!(correction.bands[0].kind, nf_eq::FilterKind::LowShelf);
    assert_eq!(correction.bands[3].kind, nf_eq::FilterKind::HighShelf);
    assert_eq!(correction.bands[2].frequency_hz, 3_000.0);
    assert_eq!(correction.suggested_headroom_db(), 5.5);
    assert!(correction.to_global_eq().is_some());
}

#[test]
fn imports_graphic_points_without_fitting() {
    let correction = import_text(
        GRAPHIC,
        "Graphic test",
        "synthetic-graphic.txt",
        PARAMETRIC_SHA,
    )
    .expect("import");
    assert_eq!(correction.kind, HeadphoneCorrectionKind::Graphic);
    assert_eq!(correction.points.len(), 11);
    assert!((correction.preamp_db + 1.5).abs() < 1e-6);
    assert!((correction.point_response_db(20.0).unwrap() + 6.0).abs() < 1e-6);
    assert!(correction.point_response_db(1_000.0).unwrap().abs() < 1e-6);
    assert!(correction.point_response_db(20_000.0).is_some());
    assert!(correction.point_response_db(19_999.0).is_some());
    assert!(correction.point_response_db(20_001.0).is_none());
    assert!(correction.point_response_db(19.0).is_none());
    assert!(correction.to_global_eq().is_none());
}

/// A `raw` table every 1/12 octave: the reference moved to 90 dB, plus `error`.
fn measurement(error: impl Fn(f64) -> f64) -> String {
    let mut text = "frequency,raw\n".to_string();
    for step in 0..=119 {
        let hz = 20.0 * 2.0_f64.powf(f64::from(step) / 12.0);
        let level = 90.0 + nf_target::headphone_reference_db(hz) + error(hz);
        writeln!(text, "{hz:.3},{level:.3}").unwrap();
    }
    text
}

fn import_measurement(error: impl Fn(f64) -> f64) -> HeadphoneCorrection {
    import_text(&measurement(error), "Test", "file", &"a".repeat(64)).expect("import")
}

#[test]
fn imports_a_raw_csv_as_the_correction_of_the_measurement() {
    let correction =
        import_text(RAW_CSV, "Raw test", "synthetic-raw.csv", PARAMETRIC_SHA).expect("import");
    assert_eq!(correction.kind, HeadphoneCorrectionKind::Response);
    assert!(correction.bands.is_empty());
    assert_eq!(correction.points.len(), 11);
    assert!((correction.point_response_db(1_000.0).unwrap()).abs() < 1e-6);
    // The fixture falls towards the treble without the resonance of the ear,
    // so the correction lifts 4 kHz.
    assert!(correction.point_response_db(4_000.0).unwrap() > 3.0);
    assert!((correction.preamp_db).abs() < 1e-6);
}

#[test]
fn a_headphone_that_measures_like_the_reference_needs_no_correction() {
    for point in import_measurement(|_| 0.0).points {
        assert!(point.db.abs() < 0.01, "{} Hz: {} dB", point.hz, point.db);
    }
}

#[test]
fn a_measured_excess_is_cut_and_a_lack_is_boosted() {
    let correction = import_measurement(|hz| match hz {
        ..=150.0 => 8.0,
        5_000.0.. => -4.0,
        _ => 0.0,
    });
    let bass = correction.point_response_db(50.0).unwrap();
    assert!((bass + 8.0).abs() < 0.01, "bass {bass}");
    let treble = correction.point_response_db(10_000.0).unwrap();
    assert!((treble - 4.0).abs() < 0.01, "treble {treble}");
}

#[test]
fn a_steep_end_of_a_measurement_is_limited_not_refused() {
    let correction = import_measurement(|hz| match hz {
        ..=30.0 => -40.0,
        12_000.0.. => 40.0,
        _ => 0.0,
    });
    assert_eq!(correction.points.first().unwrap().db, 6.0);
    assert_eq!(correction.points.last().unwrap().db, -20.0);
}

#[test]
fn a_narrow_notch_in_a_measurement_is_not_boosted() {
    let correction = import_measurement(|hz| {
        if (7_800.0..8_300.0).contains(&hz) {
            -25.0
        } else {
            0.0
        }
    });
    let gain = correction.point_response_db(8_000.0).unwrap();
    assert!((0.0..1.5).contains(&gain), "{gain} dB");
}

#[test]
fn raw_tables_that_cannot_be_corrected_are_refused() {
    let refused = |text: &str| {
        import_text(text, "Test", "file", &"a".repeat(64))
            .unwrap_err()
            .to_string()
    };
    assert!(refused("frequency,raw\n1000,90\n").contains("between 2 and"));
    assert!(refused("frequency,raw\n500,90\n1000,1e300\n2000,90\n").contains("finite"));
    let mut long = "frequency,raw\n".to_string();
    for row in 0..200_000 {
        writeln!(long, "{},90", 20.0 + f64::from(row) / 10.0).unwrap();
    }
    assert!(refused(&long).contains("between 2 and"));
}

#[test]
fn imports_gain_csv_verbatim() {
    let correction =
        import_text(GAIN_CSV, "Gain test", "synthetic-gain.csv", PARAMETRIC_SHA).expect("import");
    assert_eq!(correction.kind, HeadphoneCorrectionKind::Response);
    assert!((correction.point_response_db(20.0).unwrap() - 5.0).abs() < 1e-6);
    assert!((correction.point_response_db(20_000.0).unwrap() + 5.0).abs() < 1e-6);
}

#[test]
fn import_file_hashes_exact_bytes() {
    let correction =
        import_file(fixture_path("synthetic-parametric.txt"), "File test").expect("import file");
    assert_eq!(correction.file_sha256, PARAMETRIC_SHA);
    assert_eq!(correction.source, "synthetic-parametric.txt");
    assert_eq!(correction.bands.len(), 4);
}

#[test]
fn parametric_boost_cap_is_line_numbered() {
    let text = "Preamp: -6.0 dB\nFilter 1: ON PK Fc 100 Hz Gain 21.0 dB Q 1.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("line 2"), "{message}");
    assert!(
        message.contains("headphone correction range -20..+20 dB"),
        "{message}"
    );
}

#[test]
fn parametric_headphone_caps_accept_plus_and_minus_twenty() {
    let text = "Preamp: -20.0 dB\nFilter 1: ON PK Fc 100 Hz Gain 20.0 dB Q 1.0\nFilter 2: ON PK Fc 3000 Hz Gain -20.0 dB Q 1.0\n";
    let correction =
        import_text(text, "Test", "file", &"a".repeat(64)).expect("within headphone caps");
    assert_eq!(correction.bands.len(), 2);
    assert_eq!(correction.bands[0].gain_db, 20.0);
    assert_eq!(correction.bands[1].gain_db, -20.0);
}

#[test]
fn parametric_cut_cap_is_line_numbered() {
    let text = "Preamp: -6.0 dB\nFilter 1: ON PK Fc 100 Hz Gain -21.0 dB Q 1.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 2"), "{error}");
    assert!(
        error
            .to_string()
            .contains("headphone correction range -20..+20 dB"),
        "{error}"
    );
}

#[test]
fn graphic_non_monotonic_and_duplicate_are_rejected() {
    let text = "# header\nGraphicEQ: 100 0.0; 50 1.0; 1000 0.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 2"), "{error}");
    assert!(error.to_string().contains("strictly increasing"), "{error}");

    let text = "# header\nGraphicEQ: 100 0.0; 100 1.0; 1000 0.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 2"), "{error}");
    assert!(error.to_string().contains("strictly increasing"), "{error}");
}

#[test]
fn graphic_nan_and_out_of_range_are_line_numbered() {
    let text = "GraphicEQ: 20 NaN; 1000 0.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 1"), "{error}");
    assert!(error.to_string().contains("finite"), "{error}");

    let text = "GraphicEQ: 20 21.0; 1000 0.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 1"), "{error}");
    assert!(
        error.to_string().contains("headphone correction range"),
        "{error}"
    );
}

#[test]
fn csv_errors_are_line_numbered() {
    let text = "frequency,gain\n20,0.0\n10,1.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 3"), "{error}");
    assert!(error.to_string().contains("strictly increasing"), "{error}");

    let text = "frequency,gain\n20,21.0\n1000,0.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 2"), "{error}");
    assert!(
        error.to_string().contains("headphone correction range"),
        "{error}"
    );
}

#[test]
fn raw_csv_must_cover_one_khz_and_never_extrapolates() {
    let text = "frequency,raw\n20,90.0\n100,89.0\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 1"), "{error}");
    assert!(error.to_string().contains("1 kHz"), "{error}");
}

#[test]
fn positive_preamp_is_rejected_with_a_line() {
    let text = "# header\nGraphicEQ: 20 0.0; 1000 0.0\nPreamp: 2.0 dB\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("line 3"), "{error}");
    assert!(error.to_string().contains("preamp"), "{error}");
}

#[test]
fn unsupported_and_empty_inputs_are_rejected() {
    assert!(import_text("Hello world", "Test", "file", &"a".repeat(64)).is_err());
    assert!(import_text("Preamp: -6 dB\n", "Test", "file", &"a".repeat(64)).is_err());
    assert!(import_text(PARAMETRIC, "", "file", &"a".repeat(64)).is_err());
    assert!(import_text(PARAMETRIC, "Test", "", &"a".repeat(64)).is_err());
}

#[test]
fn mixed_graphic_and_parametric_is_rejected() {
    let text = "GraphicEQ: 20 0.0; 1000 0.0\nFilter 1: ON PK Fc 100 Hz Gain 1 dB Q 1\n";
    let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
    assert!(error.to_string().contains("mixes"), "{error}");
}

#[test]
fn invalid_sha_is_reported_by_profile_validation() {
    let error = import_text(PARAMETRIC, "Test", "file", "not-a-hash").unwrap_err();
    assert!(matches!(
        error,
        ImportError::Profile(nf_profile::ProfileError::InvalidSha256 { .. })
    ));
}

#[test]
fn headerless_two_column_csv_is_a_gain_table() {
    let text = "20,1.0\n1000,0.0\n20000,-2.0\n";
    let correction = import_text(text, "Test", "file", &"a".repeat(64)).expect("import");
    assert_eq!(correction.kind, HeadphoneCorrectionKind::Response);
    assert!((correction.point_response_db(20.0).unwrap() - 1.0).abs() < 1e-6);
}

use proptest::prelude::*;

const APO: &str = include_str!("../../../fixtures/global-eq.apo");
const REW: &str = include_str!("../../../fixtures/eq/rew-filter-settings.txt");

const INSERT_TOKENS: &[&str] = &[
    "NaN",
    "inf",
    "-inf",
    "1e309",
    "999999999999",
    "\n",
    " ",
    ",",
    ";",
    "\t",
    "[",
    "\"",
    "\u{feff}",
];

fn text_mutation() -> impl Strategy<Value = TextMutation> {
    nf_test_support::text_mutation(INSERT_TOKENS)
}

fn mutated_text(sample: &str) -> impl Strategy<Value = String> {
    let sample = sample.to_string();
    prop::collection::vec(text_mutation(), 0..=4).prop_map(move |mutations| {
        mutations.iter().fold(sample.clone(), |text, mutation| {
            apply_text_mutation(text, mutation)
        })
    })
}

fn exercise_importers(text: &str) {
    let hash = "a".repeat(64);
    let _ = detect_format(text);
    let _ = import_text(text, "Parser test", "sample.txt", &hash);
    let _ = crate::eq_file::detect_eq_format(text);
    let _ = crate::eq_file::import_eq_text(text, "sample.txt");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn importers_never_panic_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
        let text = String::from_utf8_lossy(&bytes);
        exercise_importers(&text);
    }

    #[test]
    fn importers_never_panic_on_mutated_parametric(text in mutated_text(PARAMETRIC)) {
        exercise_importers(&text);
    }

    #[test]
    fn importers_never_panic_on_mutated_graphic(text in mutated_text(GRAPHIC)) {
        exercise_importers(&text);
    }

    #[test]
    fn importers_never_panic_on_mutated_gain_csv(text in mutated_text(GAIN_CSV)) {
        exercise_importers(&text);
    }

    #[test]
    fn importers_never_panic_on_mutated_raw_csv(text in mutated_text(RAW_CSV)) {
        exercise_importers(&text);
    }

    #[test]
    fn importers_never_panic_on_mutated_apo(text in mutated_text(APO)) {
        exercise_importers(&text);
    }

    #[test]
    fn importers_never_panic_on_mutated_rew(text in mutated_text(REW)) {
        exercise_importers(&text);
    }
}
