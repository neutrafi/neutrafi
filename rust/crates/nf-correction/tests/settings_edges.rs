//! Correction settings through the public API: every validation cap at its
//! edge, boost accounting, and how each profile correction mode is turned
//! into the document the live stage applies.

use nf_correction::{
    CorrectionBank, CorrectionError, CorrectionSettings, CorrectionSource, MAX_CORRECTION_BANDS,
    MAX_ROOM_CORRECTION_BOOST_DB, MIN_ROOM_CORRECTION_GAIN_DB,
};
use nf_eq::{Channel, FilterKind, ParametricBand, GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ};
use nf_profile::{
    ChannelDelayMs, Correction, HeadphoneCorrection, HeadphoneCorrectionKind, Profile,
    ResponsePoint, RoomRef,
};

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn band(kind: FilterKind, frequency_hz: f32, gain_db: f32, q: f32) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind,
        frequency_hz,
        gain_db,
        q,
        channel: Channel::Both,
    }
}

fn peaking(frequency_hz: f32, gain_db: f32) -> ParametricBand {
    band(FilterKind::Peaking, frequency_hz, gain_db, 1.0)
}

fn settings(bands: Vec<ParametricBand>) -> CorrectionSettings {
    CorrectionSettings {
        bands,
        ..CorrectionSettings::default()
    }
}

fn fixture() -> Profile {
    Profile::from_json(include_str!(
        "../../../fixtures/profiles/example-profile.json"
    ))
    .expect("fixture profile")
}

fn headphone(kind: HeadphoneCorrectionKind) -> HeadphoneCorrection {
    HeadphoneCorrection {
        model_name: "Model".to_string(),
        source: "model.txt".to_string(),
        file_sha256: SHA.to_string(),
        kind,
        bands: Vec::new(),
        points: Vec::new(),
        preamp_db: -3.0,
    }
}

fn room_ref(bands: Vec<ParametricBand>, preamp_db: f32) -> RoomRef {
    RoomRef {
        channel_delay_ms: ChannelDelayMs::default(),
        profile_id: "room-1".to_string(),
        path: "rooms/room-1.json".to_string(),
        sha256: SHA.to_string(),
        bands,
        preamp_db,
        target: None,
        saved_targets: Vec::new(),
    }
}

#[test]
fn band_frequency_and_q_caps_are_inclusive_at_their_edges() {
    let cases: &[(f32, f32, bool)] = &[
        (1.0, 1.0, true),
        (24_000.0, 1.0, true),
        (0.999, 1.0, false),
        (24_000.5, 1.0, false),
        (f32::NAN, 1.0, false),
        (1_000.0, 0.1, true),
        (1_000.0, 18.0, true),
        (1_000.0, 0.09, false),
        (1_000.0, 18.5, false),
        (1_000.0, f32::INFINITY, false),
    ];
    for &(frequency_hz, q, ok) in cases {
        let result = settings(vec![band(FilterKind::Peaking, frequency_hz, 0.0, q)]).validate();
        assert_eq!(result.is_ok(), ok, "frequency {frequency_hz} q {q}");
    }
}

#[test]
fn invalid_frequency_and_q_report_the_band_index() {
    let bands = vec![
        peaking(1_000.0, 0.0),
        band(FilterKind::Peaking, 30_000.0, 0.0, 1.0),
    ];
    assert_eq!(
        settings(bands).validate(),
        Err(CorrectionError::InvalidFrequency {
            index: 1,
            value: 30_000.0
        })
    );
    let bands = vec![band(FilterKind::Peaking, 1_000.0, 0.0, 0.05)];
    assert_eq!(
        settings(bands).validate(),
        Err(CorrectionError::InvalidQ {
            index: 0,
            value: 0.05
        })
    );
}

#[test]
fn gain_caps_apply_only_to_gain_filters() {
    let boost_edge = settings(vec![peaking(1_000.0, MAX_ROOM_CORRECTION_BOOST_DB)]);
    assert!(boost_edge.validate().is_ok());
    let cut_edge = settings(vec![peaking(1_000.0, MIN_ROOM_CORRECTION_GAIN_DB)]);
    assert!(cut_edge.validate().is_ok());

    let bad_gains = [
        MAX_ROOM_CORRECTION_BOOST_DB + 0.01,
        MIN_ROOM_CORRECTION_GAIN_DB - 0.01,
        f32::NAN,
        f32::NEG_INFINITY,
    ];
    for gain in bad_gains {
        let result = settings(vec![peaking(1_000.0, gain)]).validate();
        assert!(
            matches!(result, Err(CorrectionError::InvalidGain { index: 0, .. })),
            "gain {gain}: {result:?}"
        );
    }

    // A low-pass has no gain, so an out-of-range value is not a gain error.
    let lowpass = band(FilterKind::LowPass, 1_000.0, 50.0, 0.7);
    assert!(settings(vec![lowpass]).validate().is_ok());
}

#[test]
fn preamp_must_be_finite_and_between_the_caps() {
    let mut document = CorrectionSettings::default();
    for preamp in [-24.0_f32, -12.0, 0.0] {
        document.preamp_db = preamp;
        assert!(document.validate().is_ok(), "preamp {preamp}");
    }
    for preamp in [-24.5_f32, 0.5, f32::NAN, f32::INFINITY] {
        document.preamp_db = preamp;
        assert!(
            matches!(document.validate(), Err(CorrectionError::InvalidPreamp(_))),
            "preamp {preamp}"
        );
    }
}

#[test]
fn band_count_is_capped_at_the_stage_maximum() {
    let full = settings(vec![peaking(1_000.0, 0.0); MAX_CORRECTION_BANDS]);
    assert!(full.validate().is_ok());
    let over = settings(vec![peaking(1_000.0, 0.0); MAX_CORRECTION_BANDS + 1]);
    assert_eq!(
        over.validate(),
        Err(CorrectionError::TooManyBands(MAX_CORRECTION_BANDS + 1))
    );
}

#[test]
fn none_is_disabled_and_the_default_stays_enabled() {
    let none = CorrectionSettings::none();
    assert!(!none.enabled);
    assert_eq!(none.source, CorrectionSource::None);
    assert!(none.bands.is_empty());
    assert_eq!(none.preamp_db, 0.0);
    assert!(CorrectionSettings::default().enabled);
}

#[test]
fn max_boost_ignores_disabled_and_non_gain_bands() {
    let mut disabled = peaking(1_000.0, 5.0);
    disabled.enabled = false;
    let bands = vec![
        disabled,
        band(FilterKind::LowPass, 2_000.0, 6.0, 0.7),
        peaking(500.0, 2.5),
        peaking(4_000.0, -4.0),
    ];
    assert_eq!(settings(bands).max_band_boost_db(), 2.5);
    assert_eq!(
        settings(vec![peaking(1_000.0, -4.0)]).max_band_boost_db(),
        0.0
    );
}

#[test]
fn to_room_bands_returns_the_bands_unchanged() {
    let bands = vec![
        peaking(100.0, 3.0),
        band(FilterKind::HighShelf, 8_000.0, -2.0, 0.7),
    ];
    let document = settings(bands.clone());
    assert_eq!(document.to_room_bands(), bands);
}

#[test]
fn profile_without_correction_yields_the_disabled_document() {
    let mut profile = fixture();
    profile.correction = Correction::None;
    let document = CorrectionSettings::from_profile(&profile).expect("none");
    assert_eq!(document, CorrectionSettings::none());
}

#[test]
fn room_correction_carries_its_bands_and_preamp() {
    let mut profile = fixture();
    let bands = vec![peaking(250.0, -4.0), peaking(3_000.0, 2.0)];
    profile.correction = Correction::Room(room_ref(bands.clone(), -2.0));
    let document = CorrectionSettings::from_profile(&profile).expect("room");
    assert!(document.enabled);
    assert_eq!(document.source, CorrectionSource::Room);
    assert_eq!(document.bands, bands);
    assert_eq!(document.preamp_db, -2.0);
}

#[test]
fn room_correction_with_an_invalid_band_is_a_profile_error() {
    let mut profile = fixture();
    profile.correction = Correction::Room(room_ref(vec![peaking(1_000.0, 9.0)], -3.0));
    let error = CorrectionSettings::from_profile(&profile).expect_err("gain cap");
    assert!(matches!(error, CorrectionError::Profile(_)), "{error:?}");
    assert!(error.to_string().starts_with("correction profile: "));
}

#[test]
fn parametric_headphone_correction_keeps_its_bands() {
    let mut correction = headphone(HeadphoneCorrectionKind::Parametric);
    correction.bands = vec![peaking(105.0, 4.0), peaking(3_000.0, -3.0)];
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction.clone());
    let document = CorrectionSettings::from_profile(&profile).expect("parametric");
    assert_eq!(document.source, CorrectionSource::Headphone);
    assert_eq!(document.bands, correction.bands);
    assert_eq!(document.preamp_db, -3.0);
}

#[test]
fn headphone_bands_outside_the_correction_caps_are_a_profile_error() {
    let mut correction = headphone(HeadphoneCorrectionKind::Parametric);
    correction.bands = vec![peaking(1_000.0, -20.5)];
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction);
    let error = CorrectionSettings::from_profile(&profile).expect_err("cut cap");
    assert!(matches!(error, CorrectionError::Profile(_)), "{error:?}");
}

#[test]
fn graphic_and_response_imports_play_the_file_s_curve_at_the_iso_centres() {
    let points = vec![
        ResponsePoint { hz: 20.0, db: 0.0 },
        ResponsePoint {
            hz: 20_000.0,
            db: -6.0,
        },
    ];
    for kind in [
        HeadphoneCorrectionKind::Graphic,
        HeadphoneCorrectionKind::Response,
    ] {
        let mut correction = headphone(kind);
        correction.points = points.clone();
        let mut profile = fixture();
        profile.correction = Correction::Headphone(correction.clone());

        let document = CorrectionSettings::from_profile(&profile).expect("sampled");
        assert_eq!(document.bands.len(), GRAPHIC_BAND_COUNT);
        for (band, frequency) in document.bands.iter().zip(GRAPHIC_FREQUENCIES_HZ) {
            assert_eq!(band.frequency_hz, frequency);
            assert_eq!(band.kind, FilterKind::Peaking);
            assert_eq!(band.q, 1.0);
        }
        // The bands overlap, so the curve must hold for what they play together.
        let bank = CorrectionBank::from_settings(48_000, &document).expect("bank");
        for frequency in GRAPHIC_FREQUENCIES_HZ {
            let wanted = correction.point_response_db(frequency).expect("in range");
            let played = bank.channel_filter_response_db(0, frequency);
            assert!(
                (played - wanted).abs() < 0.05,
                "{frequency} Hz plays {played} dB, the file says {wanted} dB"
            );
        }
    }
}

#[test]
fn split_moves_sampled_graphic_gains_out_of_the_cascade() {
    let mut correction = headphone(HeadphoneCorrectionKind::Graphic);
    correction.points = vec![
        ResponsePoint { hz: 20.0, db: 0.0 },
        ResponsePoint {
            hz: 20_000.0,
            db: 4.0,
        },
    ];
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction);

    let unsplit = CorrectionSettings::from_profile(&profile).expect("unsplit");
    let (document, graphic_db) = CorrectionSettings::from_profile_split(&profile).expect("split");
    assert!(document.bands.is_empty());
    assert_eq!(document.source, CorrectionSource::Headphone);
    for (slot, band) in graphic_db.iter().zip(unsplit.bands) {
        assert_eq!(*slot, band.gain_db, "{} Hz", band.frequency_hz);
    }
}

#[test]
fn split_keeps_parametric_bands_in_the_cascade_with_zero_graphic_gains() {
    let mut correction = headphone(HeadphoneCorrectionKind::Parametric);
    correction.bands = vec![peaking(1_000.0, 2.0)];
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction);

    let (document, graphic_db) = CorrectionSettings::from_profile_split(&profile).expect("split");
    assert_eq!(document.bands, vec![peaking(1_000.0, 2.0)]);
    assert_eq!(graphic_db, [0.0; GRAPHIC_BAND_COUNT]);
}

#[test]
fn split_of_a_profile_without_correction_is_flat() {
    let mut profile = fixture();
    profile.correction = Correction::None;
    let (document, graphic_db) = CorrectionSettings::from_profile_split(&profile).expect("split");
    assert_eq!(document, CorrectionSettings::none());
    assert_eq!(graphic_db, [0.0; GRAPHIC_BAND_COUNT]);
}

#[test]
fn split_of_a_room_correction_keeps_its_bands_in_the_cascade() {
    let mut profile = fixture();
    let bands = vec![peaking(60.0, -5.0)];
    profile.correction = Correction::Room(room_ref(bands.clone(), -5.0));
    let (document, graphic_db) = CorrectionSettings::from_profile_split(&profile).expect("split");
    assert_eq!(document.bands, bands);
    assert_eq!(graphic_db, [0.0; GRAPHIC_BAND_COUNT]);
}

#[test]
fn a_single_point_import_has_no_range_and_samples_as_flat() {
    // One point gives no interpolation range, so every centre reads 0 dB.
    let mut correction = headphone(HeadphoneCorrectionKind::Graphic);
    correction.points = vec![ResponsePoint {
        hz: 1_000.0,
        db: 2.0,
    }];
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction);
    let document = CorrectionSettings::from_profile(&profile).expect("sampled");
    assert_eq!(document.bands.len(), GRAPHIC_BAND_COUNT);
    assert!(document.bands.iter().all(|band| band.gain_db == 0.0));
}

/// What a headphone table plays at `hz`, and the gains the plug-in gets.
fn played(points: &[(f32, f32)], hz: f32) -> f32 {
    let mut correction = headphone(HeadphoneCorrectionKind::Graphic);
    correction.points = points
        .iter()
        .map(|&(hz, db)| ResponsePoint { hz, db })
        .collect();
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction);
    let document = CorrectionSettings::from_profile(&profile).expect("sampled");
    let (_, plugin_db) = CorrectionSettings::from_profile_split(&profile).expect("split");
    for (gain, band) in plugin_db.iter().zip(&document.bands) {
        assert_eq!(*gain, band.gain_db, "{} Hz", band.frequency_hz);
    }
    let bank = CorrectionBank::from_settings(48_000, &document).expect("bank");
    bank.channel_filter_response_db(0, hz)
}

#[test]
fn a_curve_that_ends_beside_a_band_still_sets_that_band() {
    // The usual labels of the lowest band, and the last point just short of 16 kHz.
    for (low, high) in [(31.25, 15_900.0), (31.5, 15_500.0), (32.0, 15_400.0)] {
        let curve = [(low, 6.0), (125.0, 6.0), (1_000.0, 0.0), (high, -4.0)];
        for (hz, wanted) in [(31.0, 6.0), (16_000.0, -4.0)] {
            let db = played(&curve, hz);
            assert!((db - wanted).abs() < 0.05, "{low} to {high}: {db} at {hz}");
        }
    }
    // Further away the file says nothing about the band, so it stays flat.
    let curve = [(33.0, 6.0), (125.0, 6.0), (1_000.0, 0.0), (15_000.0, -4.0)];
    for hz in [31.0, 16_000.0] {
        let db = played(&curve, hz);
        assert!(db.abs() < 0.05, "{db} at {hz}");
    }
}
