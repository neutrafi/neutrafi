//! Profile composition limits and file-read failures: out-of-range preamp and
//! graphic gains are clamped with a note, extra user parametric bands are
//! dropped with a note, and unreadable or oversized files are reported.

use super::*;

#[test]
fn an_out_of_range_preamp_is_clamped_and_noted() {
    let mut selected = profile("hot", "Hot");
    selected.eq.user_eq.preamp_db = 60.0;
    selected.safety.headroom_db = 0.0;

    let (eq, notes) = compose_profile_eq(&selected).expect("composition succeeds");

    assert!(
        eq.preamp_db < 60.0,
        "preamp must be clamped, got {}",
        eq.preamp_db
    );
    assert!(eq.preamp_db > 0.0);
    assert!(
        notes
            .iter()
            .any(|note| note.contains("preamp") && note.contains("clamped")),
        "{notes:?}"
    );
}

#[test]
fn an_out_of_range_graphic_band_is_clamped_and_noted() {
    let mut selected = profile("loud", "Loud");
    selected.eq.user_eq.graphic.enabled = true;
    selected.eq.user_eq.graphic.bands_db[0] = 100.0;

    let (eq, notes) = compose_profile_eq(&selected).expect("composition succeeds");

    assert!(eq.graphic.bands_db[0] < 100.0, "{}", eq.graphic.bands_db[0]);
    assert!(eq.graphic.bands_db[0] > 0.0);
    assert!(
        notes
            .iter()
            .any(|note| note.starts_with("graphic band") && note.contains("clamped")),
        "{notes:?}"
    );
}

#[test]
fn user_parametric_bands_past_the_limit_are_dropped_with_a_note() {
    let mut selected = profile("many", "Many bands");
    selected.eq.user_eq.parametric.enabled = true;
    let band_count = 40;
    selected.eq.user_eq.parametric.bands = (0..band_count)
        .map(|index| {
            let mut band = parametric_band();
            band.frequency_hz = 100.0 + index as f32;
            band
        })
        .collect();

    let (eq, notes) = compose_profile_eq(&selected).expect("composition succeeds");

    let dropped = notes
        .iter()
        .filter(|note| note.contains("was dropped"))
        .count();
    assert!(dropped > 0, "some bands must be dropped");
    assert_eq!(
        eq.parametric.bands.len() + dropped,
        band_count,
        "every band is either kept or noted"
    );
    assert!(eq.parametric.bands.len() < band_count);
}

#[test]
fn read_capped_reports_missing_non_utf8_and_oversized_files() {
    let temp = TempDir::new();

    let missing = read_capped(&temp.path().join("absent.json"), 64);
    assert!(
        matches!(missing, Err(ProfileLoadError::Io { .. })),
        "{missing:?}"
    );

    let binary = temp.path().join("binary.json");
    fs::write(&binary, [0xff, 0xfe, 0x00, 0x41]).expect("write binary file");
    match read_capped(&binary, 64) {
        Err(ProfileLoadError::Io { source, .. }) => {
            assert_eq!(source.kind(), io::ErrorKind::InvalidData);
        }
        other => panic!("non-UTF-8 must be an InvalidData error, got {other:?}"),
    }

    let large = temp.path().join("large.json");
    fs::write(&large, "0123456789ABCDEF").expect("write large file");
    assert!(matches!(
        read_capped(&large, 8),
        Err(ProfileLoadError::TooLarge { max: 8, .. })
    ));
    assert_eq!(
        read_capped(&large, 64).expect("fits the cap"),
        "0123456789ABCDEF"
    );
}

#[test]
fn read_correction_file_rejects_a_missing_file() {
    let temp = TempDir::new();

    let error = read_correction_file(&temp.path().join("gone.txt"), 48_000)
        .expect_err("a missing correction file must fail");

    assert!(!error.is_empty());
}
