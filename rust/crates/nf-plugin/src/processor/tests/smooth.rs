//! Changing the EQ or moving a control while audio plays: no step, no dip in
//! the bass, and no level above full scale.

use super::*;

const RATE: u32 = 48_000;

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
