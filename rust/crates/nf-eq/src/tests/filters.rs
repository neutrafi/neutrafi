//! Filter vocabulary, band validation and biquad edge cases.

use super::*;
use crate::biquad::{finalize_sample, flush_subnormal, BiquadState, Complex};

#[test]
fn apo_codes_round_trip_and_accept_aliases() {
    let table = [
        ("PK", FilterKind::Peaking),
        ("peak", FilterKind::Peaking),
        ("  peaking ", FilterKind::Peaking),
        ("ls", FilterKind::LowShelf),
        ("LOW_SHELF", FilterKind::LowShelf),
        ("HS", FilterKind::HighShelf),
        ("highshelf", FilterKind::HighShelf),
        ("LP", FilterKind::LowPass),
        ("low_pass", FilterKind::LowPass),
        ("HP", FilterKind::HighPass),
        ("HIGH_PASS", FilterKind::HighPass),
        ("notch", FilterKind::Notch),
        ("NO", FilterKind::Notch),
        ("bp", FilterKind::BandPass),
        ("BAND_PASS", FilterKind::BandPass),
        ("allpass", FilterKind::AllPass),
        ("AP", FilterKind::AllPass),
    ];
    for (code, kind) in table {
        assert_eq!(FilterKind::from_apo_code(code), Some(kind), "{code}");
    }
    for kind in [
        FilterKind::Peaking,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
        FilterKind::LowPass,
        FilterKind::HighPass,
        FilterKind::Notch,
        FilterKind::BandPass,
        FilterKind::AllPass,
    ] {
        assert_eq!(FilterKind::from_apo_code(kind.apo_code()), Some(kind));
    }
    for unknown in ["", "XX", "PEAKY", "lowpasss"] {
        assert_eq!(FilterKind::from_apo_code(unknown), None, "{unknown:?}");
    }
}

#[test]
fn only_shelves_and_peaks_use_gain() {
    assert!(FilterKind::Peaking.uses_gain());
    assert!(FilterKind::LowShelf.uses_gain());
    assert!(FilterKind::HighShelf.uses_gain());
    assert!(!FilterKind::LowPass.uses_gain());
    assert!(!FilterKind::HighPass.uses_gain());
    assert!(!FilterKind::Notch.uses_gain());
    assert!(!FilterKind::BandPass.uses_gain());
    assert!(!FilterKind::AllPass.uses_gain());
}

#[test]
fn channel_routing_and_labels() {
    let table = [
        (Channel::Both, 0, true, "Both"),
        (Channel::Both, 1, true, "Both"),
        (Channel::Left, 0, true, "Left"),
        (Channel::Left, 1, false, "Left"),
        (Channel::Right, 0, false, "Right"),
        (Channel::Right, 1, true, "Right"),
    ];
    for (channel, index, applies, label) in table {
        assert_eq!(channel.applies_to(index), applies, "{channel:?} {index}");
        assert_eq!(channel.label(), label);
    }
}

#[test]
fn band_validation_rejects_out_of_range_values() {
    let base = ParametricBand::default();
    assert!(base.validate(0).is_ok());
    let cases: [(ParametricBand, &str); 8] = [
        (
            ParametricBand {
                frequency_hz: 0.5,
                ..base
            },
            "frequency",
        ),
        (
            ParametricBand {
                frequency_hz: 24_001.0,
                ..base
            },
            "frequency",
        ),
        (
            ParametricBand {
                frequency_hz: f32::INFINITY,
                ..base
            },
            "frequency",
        ),
        (
            ParametricBand {
                gain_db: 24.5,
                ..base
            },
            "gain",
        ),
        (
            ParametricBand {
                gain_db: -24.5,
                ..base
            },
            "gain",
        ),
        (
            ParametricBand {
                gain_db: f32::NAN,
                ..base
            },
            "gain",
        ),
        (ParametricBand { q: 0.05, ..base }, "Q"),
        (ParametricBand { q: 18.5, ..base }, "Q"),
    ];
    for (band, field) in cases {
        let err = band.validate(3).unwrap_err();
        assert!(err.to_string().contains(field), "{field}: {err}");
        assert!(err.to_string().starts_with("parametric band 3"), "{err}");
    }
    let edges = [
        ParametricBand {
            frequency_hz: 1.0,
            ..base
        },
        ParametricBand {
            frequency_hz: 24_000.0,
            gain_db: -24.0,
            ..base
        },
        ParametricBand {
            q: 0.1,
            gain_db: 24.0,
            ..base
        },
        ParametricBand { q: 18.0, ..base },
    ];
    for band in edges {
        assert!(band.validate(0).is_ok(), "{band:?}");
    }
}

#[test]
fn graphic_eq_set_band_clamps_and_rejects_bad_index() {
    let mut graphic = GraphicEq::default();
    assert!(graphic.set_band(0, 20.0));
    assert_eq!(graphic.bands_db[0], MAX_GRAPHIC_GAIN_DB);
    assert!(graphic.set_band(9, -20.0));
    assert_eq!(graphic.bands_db[9], -MAX_GRAPHIC_GAIN_DB);
    assert!(graphic.set_band(4, 3.5));
    assert_eq!(graphic.bands_db[4], 3.5);
    assert!(!graphic.set_band(GRAPHIC_BAND_COUNT, 1.0));
    assert_eq!(graphic.bands_db.len(), GRAPHIC_BAND_COUNT);
}

#[test]
fn graphic_eq_validation_names_the_bad_band() {
    let mut graphic = GraphicEq::default();
    graphic.bands_db[7] = f32::NAN;
    let err = graphic.validate().unwrap_err();
    assert!(
        matches!(err, EqError::InvalidGraphicGain { index: 7, .. }),
        "{err:?}"
    );
    graphic.bands_db = vec![0.0; GRAPHIC_BAND_COUNT - 1];
    assert_eq!(
        graphic.validate(),
        Err(EqError::InvalidGraphicBandCount(GRAPHIC_BAND_COUNT - 1))
    );
}

#[test]
fn global_validation_rejects_too_many_bands_and_bad_preamp() {
    let mut eq = GlobalEq::default();
    for _ in 0..=MAX_PARAMETRIC_BANDS {
        eq.parametric.bands.push(ParametricBand::default());
    }
    assert_eq!(
        eq.validate(),
        Err(EqError::TooManyParametricBands(MAX_PARAMETRIC_BANDS + 1))
    );
    for preamp in [MIN_PREAMP_DB - 0.1, MAX_PREAMP_DB + 0.1, f32::NAN] {
        let eq = GlobalEq {
            preamp_db: preamp,
            ..GlobalEq::default()
        };
        assert!(matches!(eq.validate(), Err(EqError::InvalidPreamp(_))));
    }
}

#[test]
fn suggested_preamp_ignores_disabled_sections_and_cuts() {
    let boost = |enabled: bool, kind: FilterKind, gain: f32| {
        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            enabled,
            kind,
            gain_db: gain,
            ..ParametricBand::default()
        });
        eq
    };
    let table: [(GlobalEq, f32); 6] = [
        (GlobalEq::default(), 0.0),
        (boost(true, FilterKind::Peaking, 4.0), -4.0),
        (boost(true, FilterKind::LowPass, 9.0), 0.0),
        (boost(false, FilterKind::Peaking, 9.0), 0.0),
        (boost(true, FilterKind::HighShelf, -6.0), 0.0),
        (boost(true, FilterKind::Peaking, 40.0), MIN_PREAMP_DB),
    ];
    for (eq, expected) in table {
        assert_eq!(eq.suggested_preamp_db(), expected, "{eq:?}");
    }

    let mut disabled = boost(true, FilterKind::Peaking, 6.0);
    disabled.parametric.enabled = false;
    assert_eq!(disabled.suggested_preamp_db(), 0.0);

    let mut graphic = GlobalEq::default();
    graphic.graphic.bands_db[2] = 5.0;
    assert_eq!(graphic.suggested_preamp_db(), -5.0);
    graphic.graphic.enabled = false;
    assert_eq!(graphic.suggested_preamp_db(), 0.0);
}

#[test]
fn flatness_ignores_disabled_and_non_gain_sections() {
    assert!(GlobalEq::default().is_flat());
    let mut eq = GlobalEq::default();
    eq.parametric.bands.push(ParametricBand {
        kind: FilterKind::Notch,
        gain_db: 9.0,
        ..ParametricBand::default()
    });
    assert!(eq.is_flat());
    eq.parametric.bands[0].kind = FilterKind::Peaking;
    assert!(!eq.is_flat());
    eq.parametric.bands[0].enabled = false;
    assert!(eq.is_flat());
    eq.preamp_db = -0.5;
    assert!(!eq.is_flat());
    eq.preamp_db = 0.0;
    eq.graphic.bands_db[0] = 1.0;
    assert!(!eq.is_flat());
    eq.graphic.enabled = false;
    assert!(eq.is_flat());
}

#[test]
fn response_frequencies_need_two_points_and_a_positive_range() {
    assert!(response_frequencies(20.0, 20_000.0, 0).is_empty());
    assert!(response_frequencies(20.0, 20_000.0, 1).is_empty());
    assert!(response_frequencies(0.0, 20_000.0, 8).is_empty());
    assert!(response_frequencies(-5.0, 20_000.0, 8).is_empty());
    assert!(response_frequencies(20_000.0, 20.0, 8).is_empty());
    assert!(response_frequencies(100.0, 100.0, 8).is_empty());
    let two = response_frequencies(20.0, 20_000.0, 2);
    assert_eq!(two.len(), 2);
    assert!((two[0] - 20.0).abs() < 1e-3 && (two[1] - 20_000.0).abs() < 1.0);
}

#[test]
fn finalize_sample_maps_non_finite_and_subnormal_to_silence() {
    assert_eq!(finalize_sample(f64::NAN), 0.0);
    assert_eq!(finalize_sample(f64::INFINITY), 0.0);
    assert_eq!(finalize_sample(f64::NEG_INFINITY), 0.0);
    assert_eq!(finalize_sample(1e-45), 0.0);
    assert_eq!(finalize_sample(f64::from(f32::MAX) * 4.0), 0.0);
    assert_eq!(finalize_sample(-0.5), -0.5);
}

#[test]
fn flush_subnormal_keeps_normal_values() {
    assert_eq!(flush_subnormal(1e-310), 0.0);
    assert_eq!(flush_subnormal(0.25), 0.25);
    assert_eq!(flush_subnormal(0.0), 0.0);
}

#[test]
fn biquad_state_resets_on_non_finite_input() {
    let coeffs = BiquadCoeffs::new(FilterKind::Peaking, 48_000.0, 1_000.0, 6.0, 1.0);
    let mut dirty = BiquadState::default();
    let mut fresh = BiquadState::default();
    for _ in 0..16 {
        dirty.process(0.5, &coeffs);
    }
    assert_eq!(dirty.process(f64::INFINITY, &coeffs), 0.0);
    assert_eq!(dirty.process(f64::NAN, &coeffs), 0.0);
    assert_eq!(dirty.process(0.25, &coeffs), fresh.process(0.25, &coeffs));
}

#[test]
fn filters_at_the_top_of_the_44_1_khz_range_are_stable_and_play_their_response() {
    const RATE: f32 = 44_100.0;
    for kind in [
        FilterKind::Peaking,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
        FilterKind::LowPass,
        FilterKind::HighPass,
        FilterKind::Notch,
        FilterKind::BandPass,
        FilterKind::AllPass,
    ] {
        // 24 kHz is the highest band a user can set; here it lies above Nyquist.
        for frequency_hz in [20_000.0, 22_000.0, 24_000.0] {
            for (gain_db, q) in [(24.0, 0.1), (-24.0, 0.1), (24.0, 18.0), (-24.0, 18.0)] {
                let label = format!("{kind:?} {frequency_hz} Hz {gain_db} dB Q {q}");
                let coeffs = BiquadCoeffs::new(kind, RATE, frequency_hz, gain_db, q);
                // Both poles inside the unit circle.
                assert!(
                    coeffs.a2.abs() < 1.0 && coeffs.a1.abs() < 1.0 + coeffs.a2,
                    "{label}: {coeffs:?}"
                );
                let mut state = BiquadState::default();
                let mut energy = 0.0;
                for index in 0..88_200 {
                    let phase = std::f64::consts::TAU * 1_000.0 * f64::from(index) / 44_100.0;
                    let out = state.process(phase.sin(), &coeffs);
                    if index >= 44_100 {
                        energy += out * out;
                    }
                }
                let played = (energy / 22_050.0).sqrt();
                let wanted = 10.0_f64.powf(f64::from(coeffs.response_db(1_000.0, RATE)) / 20.0);
                assert!(
                    (played - wanted).abs() < 1e-2 * wanted.max(0.01),
                    "{label}: 1 kHz plays at {played}, its response says {wanted}"
                );
            }
        }
    }
}

#[test]
fn biquad_design_degrades_to_identity_on_bad_sample_rate() {
    for rate in [0.0_f32, -48_000.0, f32::NAN, f32::INFINITY] {
        let coeffs = BiquadCoeffs::new(FilterKind::LowPass, rate, 1_000.0, 0.0, 0.7);
        assert_eq!(coeffs, BiquadCoeffs::identity(), "rate {rate}");
        assert_eq!(coeffs.response_db(1_000.0, rate), 0.0, "rate {rate}");
    }
}

#[test]
fn complex_division_by_zero_is_zero() {
    let quotient = Complex::new(3.0, 4.0).div(Complex::new(0.0, 0.0));
    assert_eq!(quotient.norm(), 0.0);
    let unit = Complex::new(0.0, 1.0).div(Complex::new(0.0, 1.0));
    assert!((unit.norm() - 1.0).abs() < 1e-12);
}
