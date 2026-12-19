//! Level mapping edges: non-finite input, clamping and a 0 dB minimum.

use super::super::level::{db_to_level, decode, encode, level_to_db, Scale};

#[test]
fn encode_rejects_non_finite_and_clamps_range() {
    let linear = Scale::VendorLinear;
    assert_eq!(encode(linear, f32::NAN), None);
    assert_eq!(encode(linear, f32::NEG_INFINITY), None);
    assert_eq!(encode(linear, -3.0), Some(-32768));
    assert_eq!(encode(linear, 7.0), Some(-1));

    let decibel = Scale::Decibel {
        min: -12_800,
        max: 0,
    };
    assert_eq!(encode(decibel, f32::INFINITY), None);
    assert_eq!(encode(decibel, 0.0), Some(-12_800));
    assert_eq!(encode(decibel, 1.0), Some(0));
    assert_eq!(encode(decibel, 1.5), Some(0));
}

#[test]
fn zero_minimum_db_maps_to_a_step() {
    // With min_db >= 0 there is no taper: anything at or above 0 dB is unity.
    assert_eq!(db_to_level(0.0, 0.0), 1.0);
    assert_eq!(db_to_level(-3.0, 0.0), 0.0);
    assert_eq!(db_to_level(2.0, 5.0), 1.0);
}

#[test]
fn level_and_db_round_trip_inside_the_taper() {
    for level in [0.0_f32, 0.25, 0.5, 0.9, 1.0] {
        let db = level_to_db(level, -60.0);
        let back = db_to_level(db, -60.0);
        assert!((back - level).abs() < 1e-4, "{level} -> {db} -> {back}");
    }
    assert_eq!(level_to_db(2.0, -60.0), 0.0);
    assert_eq!(db_to_level(-100.0, -60.0), 0.0);
    assert_eq!(decode(Scale::VendorLinear, i16::MAX), 1.0);
}
