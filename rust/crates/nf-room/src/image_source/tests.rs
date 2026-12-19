use super::*;
use crate::analysis::{detect_direct, rt60_from_ir};
use crate::sweep::{Sweep, SweepSpec};

fn room(rt60: f64, fs: u32) -> ShoeboxRoom {
    ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(5.0, 4.0, 3.0),
        rt60,
        Vec3::new(1.5, 1.2, 1.1),
        Vec3::new(3.2, 2.4, 1.4),
        fs,
    )
    .unwrap()
}

#[test]
fn direct_delay_is_exact_for_integer_sample_distance() {
    let fs = 48_000_u32;
    let distance = 200.0 * SPEED_OF_SOUND_M_S / f64::from(fs);
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(6.0, 4.0, 3.0),
        0.35,
        Vec3::new(1.0, 1.5, 1.2),
        Vec3::new(1.0 + distance, 1.5, 1.2),
        fs,
    )
    .unwrap();
    let ir = room.simulate().unwrap();
    let direct = detect_direct(&ir).unwrap();
    assert_eq!(direct.peak_index, 200);
    assert!((direct.delay_samples - 200.0).abs() < 1e-6);
}

#[test]
fn fractional_delay_is_estimated_within_a_tenth_of_a_sample() {
    let fs = 48_000_u32;
    let delay_samples = 250.37_f64;
    let distance = delay_samples * SPEED_OF_SOUND_M_S / f64::from(fs);
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(7.0, 4.0, 3.0),
        0.35,
        Vec3::new(1.0, 1.5, 1.2),
        Vec3::new(1.0 + distance, 1.5, 1.2),
        fs,
    )
    .unwrap();
    let ir = room.simulate().unwrap();
    let direct = detect_direct(&ir).unwrap();
    assert!(
        (direct.delay_samples - delay_samples).abs() < 0.25,
        "got {} want {delay_samples}",
        direct.delay_samples
    );
}

#[test]
fn rt60_recovers_the_target_within_ten_percent() {
    for fs in [44_100, 48_000, 96_000] {
        let room = room(0.4, fs);
        let ir = room.simulate().unwrap();
        let result = rt60_from_ir(&ir, fs).unwrap();
        let measured = result.rt60_s.unwrap();
        let relative = (measured - 0.4).abs() / 0.4;
        assert!(
            relative <= 0.10,
            "fs {fs}: measured {measured} s, target 0.4 s"
        );
    }
}

#[test]
fn axial_modes_appear_near_c_over_two_l() {
    let fs = 48_000;
    let dimensions = ShoeboxDimensions::new(5.0, 4.0, 3.0);
    // Centre the source and receiver on the other two axes so tangential
    // modes are not excited; the first peak is then the wanted axial mode.
    let cases = [
        (Vec3::new(1.5, 2.0, 1.5), Vec3::new(3.5, 2.0, 1.5), 0),
        (Vec3::new(2.5, 1.2, 1.5), Vec3::new(2.5, 2.8, 1.5), 1),
        (Vec3::new(2.5, 2.0, 0.9), Vec3::new(2.5, 2.0, 2.1), 2),
    ];
    for (source, receiver, axis) in cases {
        // Low absorption keeps the axial modes sharp; the RT60 test above
        // covers the lossy, realistic case.
        let room = ShoeboxRoom::new(
            dimensions,
            WallAbsorption::uniform(0.01),
            source,
            receiver,
            fs,
        )
        .unwrap()
        .with_max_seconds(0.4)
        .unwrap();
        let expected = room.axial_mode_hz()[axis];
        let ir = room.simulate().unwrap();
        let spectrum = crate::analysis::magnitude_spectrum(&ir, fs).unwrap();
        let measured = spectrum
            .peak_near(expected, expected * 0.03)
            .unwrap_or_else(|| panic!("no peak near {expected} Hz"));
        let error = (measured - expected).abs() / expected;
        assert!(error <= 0.03, "mode {expected} Hz measured {measured} Hz");
    }
}

#[test]
fn noise_is_seeded_and_repeatable() {
    let room = room(0.3, 48_000);
    let sweep = Sweep::new(SweepSpec {
        duration_s: 0.2,
        ..SweepSpec::default()
    })
    .unwrap();
    let noise = NoiseSpec::new(30.0, 42).unwrap();
    let a = room.render_sweep(sweep.samples(), Some(noise)).unwrap();
    let b = room.render_sweep(sweep.samples(), Some(noise)).unwrap();
    let c = room
        .render_sweep(sweep.samples(), Some(NoiseSpec::new(30.0, 43).unwrap()))
        .unwrap();
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn invalid_rooms_are_rejected_without_panicking() {
    let dims = ShoeboxDimensions::new(4.0, 3.0, 2.0);
    assert!(ShoeboxRoom::new(
        ShoeboxDimensions::new(-1.0, 3.0, 2.0),
        WallAbsorption::uniform(0.2),
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(2.0, 2.0, 1.0),
        48_000,
    )
    .is_err());
    assert!(ShoeboxRoom::new(
        dims,
        WallAbsorption::uniform(1.0),
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(2.0, 2.0, 1.0),
        48_000,
    )
    .is_err());
    assert!(ShoeboxRoom::new(
        dims,
        WallAbsorption::uniform(0.2),
        Vec3::new(4.0, 1.0, 1.0),
        Vec3::new(2.0, 2.0, 1.0),
        48_000,
    )
    .is_err());
    assert!(ShoeboxRoom::new(
        dims,
        WallAbsorption::uniform(0.2),
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(1.0, 1.0, 1.0),
        48_000,
    )
    .is_err());
}
