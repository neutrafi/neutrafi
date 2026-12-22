//! Changing the EQ or moving a control while audio plays: no step, no dip in
//! the bass, and no level above full scale.

use super::*;

const RATE: u32 = 48_000;

/// Largest sample-to-sample step on either channel while `settings` replace the
/// defaults on a constant signal, across the block border.
fn worst_step(processor: &mut MonitorProcessor, settings: &MonitorSettings) -> f32 {
    let mut left = vec![0.5_f32; 2_400];
    let mut right = vec![-0.25_f32; 2_400];
    processor.process_block(
        &mut left[..1_200],
        &mut right[..1_200],
        &MonitorSettings::default(),
    );
    processor.process_block(&mut left[1_200..], &mut right[1_200..], settings);
    let steps = |samples: &[f32]| {
        samples
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max)
    };
    steps(&left).max(steps(&right))
}

#[test]
fn moving_a_level_control_ramps_instead_of_stepping() {
    let default = MonitorSettings::default();
    let cases = [
        (
            "trim",
            MonitorSettings {
                output_trim_db: -24.0,
                ..default
            },
        ),
        (
            "headroom",
            MonitorSettings {
                preamp_db: -24.0,
                ..default
            },
        ),
        (
            "strength",
            MonitorSettings {
                dry_wet: 0.0,
                ..default
            },
        ),
        (
            "mono",
            MonitorSettings {
                mono: true,
                ..default
            },
        ),
        (
            "solo",
            MonitorSettings {
                solo: SoloMode::Right,
                ..default
            },
        ),
    ];
    for (name, settings) in cases {
        // -12 dB of EQ preamp, so Strength changes the level as well.
        let mut processor = processor_with(&GlobalEq {
            preamp_db: -12.0,
            ..GlobalEq::default()
        });
        let worst = worst_step(&mut processor, &settings);
        // The widest swing here is under 0.5, spread over 480 samples.
        assert!(worst < 0.5 / 480.0 * 1.5, "{name} stepped by {worst}");
    }
}

#[test]
fn a_stopped_plugin_starts_at_the_set_level() {
    let mut processor = processor_with(&GlobalEq::default());
    let settings = MonitorSettings {
        output_trim_db: -20.0,
        ..MonitorSettings::default()
    };
    let mut left = [1.0_f32; 8];
    let mut right = left;
    processor.process_block(&mut left, &mut right, &settings);
    assert!((left[0] - 0.1).abs() < 1e-6, "started at {}", left[0]);
}

/// A narrow bass boost and one treble band, as a stored correction holds them.
fn bass_and_treble(treble_db: f32) -> BankSet {
    let mut eq = peaking(40.0, 9.0);
    eq.parametric.bands[0].q = 4.0;
    eq.parametric.bands.push(ParametricBand {
        frequency_hz: 8_000.0,
        gain_db: treble_db,
        ..eq.parametric.bands[0].clone()
    });
    BankSet::new(
        CorrectionCoreBank::flat(RATE),
        EqBank::from_settings(RATE, &eq).expect("EQ bank"),
    )
    .with_auto_headroom(false)
}

/// Level of one 40 Hz cycle, which is 1,200 frames at 48 kHz.
fn bass_cycle_db(processor: &mut MonitorProcessor) -> f32 {
    let mut left: Vec<f32> = (0..1_200)
        .map(|n| 0.1 * (std::f32::consts::TAU * n as f32 / 1_200.0).sin())
        .collect();
    let mut right = left.clone();
    processor.process_block(&mut left, &mut right, &MonitorSettings::default());
    10.0 * (left.iter().map(|s| s * s).sum::<f32>() / 1_200.0).log10()
}

#[test]
fn an_eq_change_keeps_the_bass_level() {
    let mut processor = MonitorProcessor::new(RATE);
    processor.set_banks(bass_and_treble(2.0));
    let settled = (0..80)
        .map(|_| bass_cycle_db(&mut processor))
        .last()
        .expect("cycle");
    // Only the treble band moves, as when a target slider is dragged.
    processor.set_banks(bass_and_treble(3.0));
    let lowest = (0..40)
        .map(|_| bass_cycle_db(&mut processor))
        .fold(f32::MAX, f32::min);
    assert!(
        lowest > settled - 0.3,
        "the bass fell from {settled} to {lowest} dB"
    );
}

#[test]
fn a_graphic_change_keeps_the_bass_level() {
    let bank = |treble_db: f32| {
        let mut bands = [0.0; GRAPHIC_BAND_COUNT];
        bands[0] = 12.0;
        bands[9] = treble_db;
        merged_banks(RATE, [0.0; GRAPHIC_BAND_COUNT], &graphic_eq(bands)).with_auto_headroom(false)
    };
    let mut processor = MonitorProcessor::new(RATE);
    processor.set_banks(bank(0.0));
    let settled = (0..80)
        .map(|_| bass_cycle_db(&mut processor))
        .last()
        .expect("cycle");
    processor.set_banks(bank(1.0));
    let lowest = (0..40)
        .map(|_| bass_cycle_db(&mut processor))
        .fold(f32::MAX, f32::min);
    assert!(
        lowest > settled - 0.3,
        "the bass fell from {settled} to {lowest} dB"
    );
}

#[test]
fn a_louder_eq_comes_in_without_passing_full_scale() {
    let bank = |gain_db: f32| {
        BankSet::new(
            CorrectionCoreBank::flat(RATE),
            EqBank::from_settings(RATE, &peaking(1_000.0, gain_db)).expect("EQ bank"),
        )
    };
    let full_scale = |start: usize| -> Vec<f32> {
        (start..start + 4_800)
            .map(|n| (std::f64::consts::TAU * 1_000.0 * n as f64 / f64::from(RATE)).sin() as f32)
            .collect()
    };
    for (from_db, to_db) in [(0.0, 12.0), (12.0, 0.0), (12.0, -12.0)] {
        let mut processor = MonitorProcessor::new(RATE);
        processor.set_banks(bank(from_db));
        let settings = MonitorSettings::default();
        let (mut left, mut right) = (full_scale(0), full_scale(0));
        processor.process_block(&mut left, &mut right, &settings);
        processor.set_banks(bank(to_db));
        let (mut left, mut right) = (full_scale(4_800), full_scale(4_800));
        processor.process_block(&mut left, &mut right, &settings);
        let peak = left
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        let peak_db = 20.0 * peak.log10();
        assert!(
            peak_db < 0.25,
            "{from_db} to {to_db} dB: the change peaks at {peak_db} dBFS"
        );
    }
}
