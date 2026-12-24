//! Strength: 0 % is the sound without the correction, the target and the EQ, at
//! the level that 100 % plays, and everything in between is a plain blend.

use super::*;

const RATE: u32 = 48_000;

fn strength(percent: f32) -> MonitorSettings {
    MonitorSettings {
        dry_wet: percent / 100.0,
        ..MonitorSettings::default()
    }
}

/// A room correction with its own bands per speaker and a speaker delay.
fn room_banks(delay_ms: [f32; 2]) -> BankSet {
    let band = |frequency_hz, gain_db, channel| ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz,
        gain_db,
        q: 2.0,
        channel,
    };
    let correction = correction_bank(nf_correction::CorrectionSettings {
        enabled: true,
        source: nf_correction::CorrectionSource::Room,
        bands: vec![
            band(80.0, -9.0, Channel::Left),
            band(120.0, -6.0, Channel::Right),
            band(300.0, 5.0, Channel::Both),
        ],
        preamp_db: -5.0,
    })
    .with_channel_delay_ms(delay_ms)
    .expect("valid delay");
    BankSet::new(correction, EqBank::flat(RATE))
}

/// The three kinds of bank the plug-in plays: a room, a graphic headphone
/// correction with an EQ stage, and a stored correction with a preamp.
fn every_kind() -> [(&'static str, BankSet); 4] {
    let mut stored = peaking(1_000.0, 9.0);
    stored.preamp_db = -3.0;
    [
        ("room", room_banks([0.0; 2])),
        ("room with a speaker delay", room_banks([1.25, 0.0])),
        (
            "headphones",
            merged_banks(RATE, CORRECTION_DB, &graphic_eq(EQ_DB)),
        ),
        (
            "stored",
            BankSet::new(
                CorrectionCoreBank::flat(RATE),
                EqBank::from_settings(RATE, &stored).expect("EQ bank"),
            ),
        ),
    ]
}

/// Level in dB at each of `frequencies`, from what one click becomes.
fn response_db(banks: BankSet, percent: f32, frequencies: &[f32]) -> Vec<f32> {
    let mut processor = MonitorProcessor::new(RATE);
    processor.set_banks(banks);
    // A host resets between the first bank and the first block. That also puts
    // the speaker delay in place, which otherwise fades in.
    processor.reset();
    let mut left = vec![0.0_f32; 8_192];
    left[0] = 0.1;
    let mut right = left.clone();
    processor.process_block(&mut left, &mut right, &strength(percent));
    let level = |frequency_hz: &f32| {
        let turn = std::f64::consts::TAU * f64::from(*frequency_hz) / f64::from(RATE);
        let (mut re, mut im) = (0.0, 0.0);
        for (frame, sample) in left.iter().enumerate() {
            let (sin, cos) = (turn * frame as f64).sin_cos();
            re += f64::from(*sample) * cos;
            im += f64::from(*sample) * sin;
        }
        (20.0 * (re.hypot(im) / 0.1).log10()) as f32
    };
    frequencies.iter().map(level).collect()
}

#[test]
fn strength_0_is_the_uncorrected_sound_for_every_source() {
    let frequencies = check_frequencies();
    for (name, banks) in every_kind() {
        // What 100 % plays where no filter works.
        let level = played_preamp_db(&banks, banks.applied_headroom_db());
        let played = response_db(banks, 0.0, &frequencies);
        for (frequency, played) in frequencies.iter().zip(played) {
            assert!(
                (played - level).abs() < 0.05,
                "{name}: at 0 % {frequency:.0} Hz plays {played:.2} dB, not {level:.2} dB"
            );
        }
    }
}

#[test]
fn half_strength_lies_between_the_two_ends_without_a_comb() {
    // Close enough together to meet a notch of any delay up to 5 ms.
    let frequencies: Vec<f32> = (1..=180).map(|step| 100.0 * step as f32).collect();
    for (name, banks) in every_kind() {
        let [none, half, full] =
            [0.0, 50.0, 100.0].map(|percent| response_db(banks, percent, &frequencies));
        for (index, frequency) in frequencies.iter().enumerate() {
            let (none, half, full) = (none[index], half[index], full[index]);
            assert!(
                half > none.min(full) - 0.3 && half < none.max(full) + 0.1,
                "{name}: {frequency:.0} Hz plays {half:.2} dB at 50 %, {none:.2} dB at 0 % \
                 and {full:.2} dB at 100 %"
            );
        }
    }
}

#[test]
fn automated_strength_neither_steps_nor_passes_full_scale() {
    for (name, banks) in every_kind() {
        for frequency in [50.0_f32, 300.0, 1_000.0, 5_000.0] {
            let mut processor = MonitorProcessor::new(RATE);
            processor.set_banks(banks);
            let ordinary = std::f32::consts::TAU * frequency / RATE as f32;
            let (mut previous, mut step, mut peak) = (0.0_f32, 0.0_f32, 0.0_f32);
            let mut frame = 0;
            // A new value for every block, as a host sends automation.
            for (block, percent) in [100.0, 60.0, 0.0, 30.0, 100.0, 0.0, 100.0]
                .into_iter()
                .cycle()
                .take(140)
                .enumerate()
            {
                let mut left: Vec<f32> = (frame..frame + 512)
                    .map(|n| {
                        let cycles = f64::from(frequency) * n as f64 / f64::from(RATE);
                        (std::f64::consts::TAU * cycles).sin() as f32
                    })
                    .collect();
                let mut right = left.clone();
                frame += 512;
                processor.process_block(&mut left, &mut right, &strength(percent));
                for sample in left {
                    // The first blocks hold the start of the filters.
                    if block > 20 {
                        step = step.max((sample - previous).abs());
                        peak = peak.max(sample.abs());
                    }
                    previous = sample;
                }
            }
            assert!(peak <= 1.01, "{name}, {frequency} Hz: peaks at {peak}");
            // The full swing over the 480 samples of a ramp comes on top.
            let limit = ordinary * 1.05 + 2.0 / 480.0;
            assert!(step <= limit, "{name}, {frequency} Hz: a step of {step}");
        }
    }
}
