//! Shoebox image-source room, white noise and wall absorption through the
//! public API: constructor and builder limits, derived quantities with exact
//! values, simulate and render guards, and seeded noise at a measured SNR.

use nf_room::image_source::{
    add_white_noise, NoiseSpec, RoomError, ShoeboxDimensions, ShoeboxRoom, Vec3, WallAbsorption,
};

const RATE: u32 = 48_000;

fn room_5x4x3() -> ShoeboxRoom {
    ShoeboxRoom::new(
        ShoeboxDimensions::new(5.0, 4.0, 3.0),
        WallAbsorption::uniform(0.3),
        Vec3::new(1.0, 1.0, 1.5),
        Vec3::new(3.0, 2.5, 1.2),
        RATE,
    )
    .expect("valid room")
}

#[test]
fn constructor_refuses_bad_positions_rates_and_geometry() {
    let dims = ShoeboxDimensions::new(5.0, 4.0, 3.0);
    let absorption = WallAbsorption::uniform(0.3);
    let inside = Vec3::new(1.0, 1.0, 1.0);
    let other = Vec3::new(2.0, 2.0, 2.0);

    let on_wall = ShoeboxRoom::new(dims, absorption, Vec3::new(0.0, 1.0, 1.0), other, RATE);
    assert!(matches!(
        on_wall,
        Err(RoomError::InvalidPosition { name: "source", .. })
    ));
    let outside_receiver =
        ShoeboxRoom::new(dims, absorption, inside, Vec3::new(5.0, 1.0, 1.0), RATE);
    assert!(matches!(
        outside_receiver,
        Err(RoomError::InvalidPosition {
            name: "receiver",
            ..
        })
    ));
    assert!(matches!(
        ShoeboxRoom::new(dims, absorption, inside, inside, RATE),
        Err(RoomError::SameSourceAndReceiver)
    ));
    assert!(matches!(
        ShoeboxRoom::new(dims, absorption, inside, other, 7_999),
        Err(RoomError::InvalidSampleRate(7_999))
    ));
    let thin = ShoeboxRoom::new(
        ShoeboxDimensions::new(0.05, 4.0, 3.0),
        absorption,
        inside,
        other,
        RATE,
    );
    assert!(matches!(
        thin,
        Err(RoomError::InvalidDimension { name: "length", .. })
    ));
}

#[test]
fn rt60_target_sets_the_tail_and_rejects_out_of_range_times() {
    let dims = ShoeboxDimensions::new(5.0, 4.0, 3.0);
    let source = Vec3::new(1.0, 1.0, 1.0);
    let receiver = Vec3::new(2.0, 2.0, 2.0);
    for rt60 in [0.0, -1.0, f64::NAN, 30.5] {
        assert!(
            matches!(
                ShoeboxRoom::with_rt60(dims, rt60, source, receiver, RATE),
                Err(RoomError::InvalidRt60(_))
            ),
            "rt60 {rt60}"
        );
    }
    let room = ShoeboxRoom::with_rt60(dims, 0.4, source, receiver, RATE).unwrap();
    let tail = room.max_seconds.expect("tail set by the target");
    assert!((tail - 0.6).abs() < 1e-12, "1.5 x RT60, got {tail}");
    assert!((room.tail_seconds() - 0.6).abs() < 1e-12);
    assert_eq!(
        room.impulse_len(),
        (room.tail_seconds() * f64::from(RATE)).ceil() as usize + 1
    );
    assert!(room.estimated_rt60_s().is_finite() && room.estimated_rt60_s() > 0.0);
}

#[test]
fn builder_limits_on_tail_and_order_are_enforced() {
    let base = room_5x4x3();
    for seconds in [0.001, 61.0, f64::INFINITY] {
        assert!(
            matches!(
                base.clone().with_max_seconds(seconds),
                Err(RoomError::InvalidTail(_))
            ),
            "{seconds} s"
        );
    }
    let tail = base.clone().with_max_seconds(0.5).unwrap();
    assert!((tail.tail_seconds() - 0.5).abs() < 1e-12);
    for order in [0, 1025] {
        assert!(
            matches!(
                base.clone().with_max_order(order),
                Err(RoomError::InvalidMaxOrder(got)) if got == order
            ),
            "order {order}"
        );
    }
    assert_eq!(base.clone().with_max_order(1).unwrap().max_order, 1);
}

#[test]
fn derived_values_match_the_closed_forms() {
    let room = room_5x4x3();
    // Sabine: V = 60 m^3, S = 94 m^2, alpha = 0.3 gives 0.161 * 60 / (94 * 0.3).
    let expected = 0.161 * 60.0 / (94.0 * 0.3);
    assert!((room.estimated_rt60_s() - expected).abs() < 1e-9);
    let modes = room.axial_mode_hz();
    assert!((modes[0] - 343.0 / 10.0).abs() < 1e-9);
    assert!((modes[1] - 343.0 / 8.0).abs() < 1e-9);
    assert!((modes[2] - 343.0 / 6.0).abs() < 1e-9);
    assert!((room.source.distance(room.receiver) - (4.0_f64 + 2.25 + 0.09).sqrt()).abs() < 1e-12);
}

#[test]
fn a_perfectly_reflective_room_has_an_infinite_decay_estimate() {
    let silent_walls = ShoeboxRoom::new(
        ShoeboxDimensions::new(5.0, 4.0, 3.0),
        WallAbsorption::uniform(0.0),
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(2.0, 2.0, 2.0),
        RATE,
    )
    .unwrap();
    assert!(silent_walls.estimated_rt60_s().is_infinite());
}

#[test]
fn simulate_puts_the_direct_arrival_at_its_flight_time() {
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(5.0, 4.0, 3.0),
        0.3,
        Vec3::new(1.0, 1.0, 1.5),
        Vec3::new(3.0, 2.5, 1.2),
        RATE,
    )
    .unwrap();
    let ir = room.simulate().expect("simulate");
    assert_eq!(ir.len(), room.impulse_len());
    let distance = room.source.distance(room.receiver);
    let expected = (distance / room.speed_of_sound * f64::from(RATE)).round() as usize;
    let first = ir
        .iter()
        .position(|sample| sample.abs() > 1e-12)
        .expect("direct sound");
    assert!(
        first.abs_diff(expected) <= 2,
        "arrival {first} vs {expected}"
    );
    assert!(ir.iter().any(|sample| *sample != 0.0));
}

#[test]
fn simulate_refuses_plans_beyond_its_image_and_order_limits() {
    let mut too_many = room_5x4x3();
    too_many.max_images = 1;
    assert!(matches!(
        too_many.simulate(),
        Err(RoomError::TooManyImages { limit: 1, .. })
    ));

    let mut shallow = room_5x4x3().with_max_seconds(1.0).unwrap();
    shallow.max_order = 1;
    assert!(matches!(
        shallow.simulate(),
        Err(RoomError::OrderExceeded { limit: 1, .. })
    ));

    let mut silent_air = room_5x4x3();
    silent_air.speed_of_sound = 0.0;
    assert!(matches!(
        silent_air.simulate(),
        Err(RoomError::InvalidSpeedOfSound(_))
    ));
}

#[test]
fn render_refuses_empty_and_non_finite_excitations() {
    let room = room_5x4x3();
    assert!(matches!(
        room.render_sweep(&[], None),
        Err(RoomError::EmptyExcitation)
    ));
    assert!(matches!(
        room.render_sweep(&[1.0, f64::NAN], None),
        Err(RoomError::NonFiniteExcitation)
    ));
    let rendered = room.render_sweep(&[1.0, 0.0, 0.0], None).expect("render");
    assert!(rendered.len() >= 3);
}

#[test]
fn noise_spec_and_white_noise_refuse_bad_inputs() {
    for snr in [161.0, -41.0, f64::NAN] {
        assert!(matches!(
            NoiseSpec::new(snr, 1),
            Err(RoomError::InvalidSnr(_))
        ));
        assert!(matches!(
            add_white_noise(&[1.0], snr, 1),
            Err(RoomError::InvalidSnr(_))
        ));
    }
    assert!(matches!(
        add_white_noise(&[], 20.0, 1),
        Err(RoomError::EmptyExcitation)
    ));
    assert!(NoiseSpec::new(20.0, 7).is_ok());
}

#[test]
fn white_noise_is_seeded_and_lands_at_the_requested_snr() {
    let signal: Vec<f64> = (0..200_000).map(|n| (n as f64 * 0.05).sin()).collect();
    let a = add_white_noise(&signal, 20.0, 42).unwrap();
    let b = add_white_noise(&signal, 20.0, 42).unwrap();
    assert_eq!(a, b, "same seed, same output");

    let noise: Vec<f64> = a.iter().zip(&signal).map(|(x, s)| x - s).collect();
    let signal_power = signal.iter().map(|s| s * s).sum::<f64>() / signal.len() as f64;
    let noise_power = noise.iter().map(|s| s * s).sum::<f64>() / noise.len() as f64;
    let measured = 10.0 * (signal_power / noise_power).log10();
    assert!((measured - 20.0).abs() < 0.5, "measured SNR {measured} dB");
}

#[test]
fn silence_gets_no_noise() {
    let silent = vec![0.0; 64];
    assert_eq!(add_white_noise(&silent, 10.0, 3).unwrap(), silent);
}
