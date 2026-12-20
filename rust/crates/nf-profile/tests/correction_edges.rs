//! Headphone correction and the `Correction` mode enum through the public
//! API: every rejected field, the bands-or-points rule per kind, headroom,
//! the global EQ view, log interpolation of response tables, and mode
//! accessors.

use nf_eq::{Channel, FilterKind, ParametricBand};
use nf_profile::{
    Correction, HeadphoneCorrection, HeadphoneCorrectionKind, ProfileError, ResponsePoint, RoomRef,
    MAX_CORRECTION_BANDS,
};

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn band(kind: FilterKind, frequency_hz: f32, gain_db: f32) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind,
        frequency_hz,
        gain_db,
        q: 1.0,
        channel: Channel::Both,
    }
}

fn parametric(bands: Vec<ParametricBand>) -> HeadphoneCorrection {
    HeadphoneCorrection {
        model_name: "Model".to_string(),
        source: "AutoEQ".to_string(),
        file_sha256: SHA.to_string(),
        kind: HeadphoneCorrectionKind::Parametric,
        bands,
        points: Vec::new(),
        preamp_db: -3.0,
    }
}

fn response(kind: HeadphoneCorrectionKind, points: Vec<(f32, f32)>) -> HeadphoneCorrection {
    HeadphoneCorrection {
        model_name: "Model".to_string(),
        source: "Measurement".to_string(),
        file_sha256: SHA.to_string(),
        kind,
        bands: Vec::new(),
        points: points
            .into_iter()
            .map(|(hz, db)| ResponsePoint { hz, db })
            .collect(),
        preamp_db: 0.0,
    }
}

#[test]
fn identity_fields_and_the_digest_are_required() {
    let mut blank_model = parametric(vec![band(FilterKind::Peaking, 1_000.0, 2.0)]);
    blank_model.model_name = "  ".to_string();
    assert!(matches!(
        blank_model.validate(),
        Err(ProfileError::EmptyModelName)
    ));

    let mut blank_source = parametric(vec![band(FilterKind::Peaking, 1_000.0, 2.0)]);
    blank_source.source = String::new();
    assert!(matches!(
        blank_source.validate(),
        Err(ProfileError::EmptySource)
    ));

    let mut short_digest = parametric(vec![band(FilterKind::Peaking, 1_000.0, 2.0)]);
    short_digest.file_sha256 = "abc".to_string();
    assert!(matches!(
        short_digest.validate(),
        Err(ProfileError::InvalidSha256 {
            field: "fileSha256",
            ..
        })
    ));
    assert!(parametric(vec![band(FilterKind::Peaking, 1_000.0, 2.0)])
        .validate()
        .is_ok());
}

#[test]
fn preamp_must_sit_between_minus_24_and_zero_db() {
    for preamp in [1.0, -24.5, f32::NAN] {
        let mut correction = parametric(vec![band(FilterKind::Peaking, 1_000.0, 2.0)]);
        correction.preamp_db = preamp;
        assert!(
            matches!(
                correction.validate(),
                Err(ProfileError::CorrectionPreampOutOfRange(_))
            ),
            "preamp {preamp}"
        );
    }
}

#[test]
fn parametric_needs_bands_and_no_points() {
    let none = parametric(Vec::new());
    assert!(matches!(
        none.validate(),
        Err(ProfileError::InconsistentCorrection {
            kind: "parametric",
            ..
        })
    ));
    let mut mixed = parametric(vec![band(FilterKind::Peaking, 1_000.0, 2.0)]);
    mixed.points = vec![ResponsePoint { hz: 100.0, db: 0.0 }];
    assert!(matches!(
        mixed.validate(),
        Err(ProfileError::InconsistentCorrection {
            kind: "parametric",
            ..
        })
    ));
}

#[test]
fn parametric_band_count_gains_and_band_fields_are_checked() {
    let too_many = parametric(vec![
        band(FilterKind::Peaking, 1_000.0, 0.0);
        MAX_CORRECTION_BANDS + 1
    ]);
    assert!(matches!(
        too_many.validate(),
        Err(ProfileError::TooManyCorrectionBands(n)) if n == MAX_CORRECTION_BANDS + 1
    ));

    // Headphone correction takes ±20 dB; one step past either edge is refused.
    let edges = parametric(vec![
        band(FilterKind::Peaking, 1_000.0, 20.0),
        band(FilterKind::Peaking, 2_000.0, -20.0),
    ]);
    assert!(edges.validate().is_ok());
    let loud = parametric(vec![band(FilterKind::Peaking, 1_000.0, 20.5)]);
    assert!(matches!(
        loud.validate(),
        Err(ProfileError::CorrectionBandGainOutOfRange { index: 0, value, .. }) if value == 20.5
    ));
    let deep = parametric(vec![band(FilterKind::Peaking, 1_000.0, -20.5)]);
    assert!(matches!(
        deep.validate(),
        Err(ProfileError::CorrectionBandGainOutOfRange { index: 0, .. })
    ));

    // Gain is only checked for kinds that use it, so a 9 dB high-pass is fine.
    let pass = parametric(vec![band(FilterKind::HighPass, 80.0, 9.0)]);
    assert!(pass.validate().is_ok());

    let bad_frequency = parametric(vec![band(FilterKind::Peaking, 0.0, 1.0)]);
    assert!(matches!(
        bad_frequency.validate(),
        Err(ProfileError::InvalidCorrectionBand { index: 0, .. })
    ));
}

#[test]
fn graphic_and_response_need_points_and_no_bands() {
    for kind in [
        HeadphoneCorrectionKind::Graphic,
        HeadphoneCorrectionKind::Response,
    ] {
        let empty = response(kind, Vec::new());
        assert!(matches!(
            empty.validate(),
            Err(ProfileError::InconsistentCorrection { .. })
        ));
        let mut with_band = response(kind, vec![(20.0, 0.0), (1_000.0, 0.0)]);
        with_band.bands = vec![band(FilterKind::Peaking, 1_000.0, 1.0)];
        assert!(matches!(
            with_band.validate(),
            Err(ProfileError::InconsistentCorrection { .. })
        ));
        assert!(response(kind, vec![(20.0, 0.0), (1_000.0, -1.0)])
            .validate()
            .is_ok());
    }
}

#[test]
fn response_tables_need_two_ordered_in_range_points() {
    let single = response(HeadphoneCorrectionKind::Response, vec![(1_000.0, 0.0)]);
    assert!(matches!(
        single.validate(),
        Err(ProfileError::InvalidPointCount(1))
    ));

    let backwards = response(
        HeadphoneCorrectionKind::Graphic,
        vec![(1_000.0, 0.0), (500.0, 0.0)],
    );
    assert!(matches!(
        backwards.validate(),
        Err(ProfileError::NonMonotonicPoints { .. })
    ));

    let zero = response(
        HeadphoneCorrectionKind::Response,
        vec![(0.0, 0.0), (100.0, 0.0)],
    );
    assert!(matches!(
        zero.validate(),
        Err(ProfileError::InvalidPointFrequency { index: 0, .. })
    ));
}

#[test]
fn headroom_is_the_largest_enabled_boost_clamped_to_24_db() {
    let mut disabled = band(FilterKind::Peaking, 1_000.0, 9.0);
    disabled.enabled = false;
    let correction = parametric(vec![
        band(FilterKind::Peaking, 100.0, 3.0),
        band(FilterKind::Peaking, 3_000.0, -4.0),
        disabled,
        band(FilterKind::HighPass, 80.0, 12.0),
    ]);
    assert_eq!(correction.suggested_headroom_db(), 3.0);

    let mut table = response(
        HeadphoneCorrectionKind::Graphic,
        vec![(20.0, 0.0), (1_000.0, 10.0)],
    );
    assert_eq!(table.suggested_headroom_db(), 10.0);
    table.points[1].db = 40.0;
    assert_eq!(table.suggested_headroom_db(), 24.0);

    let cut_only = parametric(vec![band(FilterKind::Peaking, 100.0, -8.0)]);
    assert_eq!(cut_only.suggested_headroom_db(), 0.0);
}

#[test]
fn only_parametric_corrections_become_a_global_eq() {
    let bands = vec![
        band(FilterKind::Peaking, 100.0, 3.0),
        band(FilterKind::LowShelf, 60.0, -2.0),
    ];
    let eq = parametric(bands.clone())
        .to_global_eq()
        .expect("parametric");
    assert_eq!(eq.preamp_db, -3.0);
    assert_eq!(eq.parametric.bands, bands);
    assert!(response(
        HeadphoneCorrectionKind::Graphic,
        vec![(20.0, 0.0), (30.0, 0.0)]
    )
    .to_global_eq()
    .is_none());
}

#[test]
fn response_tables_interpolate_on_a_log_axis_and_refuse_outside_points() {
    let table = response(
        HeadphoneCorrectionKind::Response,
        vec![(20.0, 0.0), (1_000.0, 1.0), (20_000.0, -3.0)],
    );
    assert_eq!(table.point_response_db(1_000.0), Some(1.0), "exact point");
    // Halfway in log frequency between 20 Hz and 1 kHz is sqrt(20 * 1000).
    let midpoint = (20.0_f32 * 1_000.0).sqrt();
    assert!((table.point_response_db(midpoint).unwrap() - 0.5).abs() < 1e-4);
    let upper_mid = (1_000.0_f32 * 20_000.0).sqrt();
    assert!((table.point_response_db(upper_mid).unwrap() + 1.0).abs() < 1e-4);
    for hz in [19.0, 20_001.0, f32::NAN] {
        assert_eq!(table.point_response_db(hz), None, "{hz} Hz");
    }
    let parametric_only = parametric(vec![band(FilterKind::Peaking, 100.0, 1.0)]);
    assert_eq!(parametric_only.point_response_db(100.0), None);
}

#[test]
fn correction_modes_report_their_bands_preamp_and_validity() {
    assert!(Correction::None.is_none());
    assert!(Correction::None.bands().is_empty());
    assert_eq!(Correction::None.preamp_db(), 0.0);
    assert!(Correction::None.validate().is_ok());

    let headphone = Correction::Headphone(parametric(vec![band(FilterKind::Peaking, 100.0, 2.0)]));
    assert!(!headphone.is_none());
    assert_eq!(headphone.bands().len(), 1);
    assert_eq!(headphone.preamp_db(), -3.0);
    assert!(headphone.validate().is_ok());

    let mut broken = parametric(Vec::new());
    broken.model_name = String::new();
    assert!(Correction::Headphone(broken).validate().is_err());

    let room = Correction::Room(RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "rm_1".to_string(),
        path: "room/profile.json".to_string(),
        sha256: "a".repeat(64),
        bands: vec![band(FilterKind::Peaking, 200.0, 1.5)],
        preamp_db: -1.5,
        target: None,
        saved_targets: Vec::new(),
    });
    assert!(!room.is_none());
    assert_eq!(room.bands().len(), 1);
    assert_eq!(room.preamp_db(), -1.5);
    assert!(room.validate().is_ok());
}
