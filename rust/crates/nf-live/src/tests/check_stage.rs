//! The fades into, out of and between device emulations.

use super::process_fade::{params, prepared, run, RATE};
use crate::{CheckPacket, CheckParams, LiveParams};
use nf_eq::{FilterKind, GlobalEq, ParametricBand};

/// A chain that plays an emulation with one boost, and the user's level.
fn emulating(frequency_hz: f32, gain_db: f32, offset_db: f32) -> LiveParams {
    let mut curve = GlobalEq::default();
    curve.parametric.bands = vec![ParametricBand {
        kind: FilterKind::Peaking,
        frequency_hz,
        gain_db,
        q: 1.0,
        ..ParametricBand::default()
    }];
    LiveParams {
        eq: GlobalEq::default(),
        check: Some(CheckParams {
            curve: Some(curve),
            matrix: CheckPacket::IDENTITY,
            offset_db,
        }),
        ..params(true)
    }
}

/// A 5 kHz tone, far from the boosts, `frames` long from frame `start`.
fn tone(start: usize, frames: usize) -> Vec<f32> {
    (start..start + frames)
        .flat_map(|frame| {
            let turns = 5_000.0 * frame as f64 / f64::from(RATE);
            let value = 0.05 * (std::f64::consts::TAU * turns).sin() as f32;
            [value, value]
        })
        .collect()
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |max, s| max.max(s.abs()))
}

#[test]
fn a_fade_of_an_emulation_is_never_louder_than_its_two_ends() {
    let plain = LiveParams {
        eq: GlobalEq::default(),
        ..params(true)
    };
    let offset_only = LiveParams {
        check: Some(CheckParams {
            curve: None,
            matrix: CheckPacket::IDENTITY,
            offset_db: 6.0,
        }),
        ..plain.clone()
    };
    // 12 dB of make-up gain with the level at +6 dB, so the gain is over 4.
    let bass = emulating(60.0, 12.0, 6.0);
    let mid = emulating(400.0, 12.0, 6.0);
    // Turned down, the emulation is quieter than the plain sound.
    let quiet = emulating(60.0, 24.0, -6.0);
    for (name, from, to) in [
        ("leave", &bass, &plain),
        ("enter", &plain, &bass),
        ("leave a quiet one", &quiet, &plain),
        ("enter a quiet one", &plain, &quiet),
        ("keep the level", &bass, &offset_only),
        ("change the device", &bass, &mid),
    ] {
        let half = RATE as usize / 2;
        let (mut chain, mut publisher) = prepared(from);
        let before = run(&mut chain, &tone(0, half));
        publisher.publish(to).expect("publish");
        let across = run(&mut chain, &tone(half, half));
        let ends = peak(&before[half..]).max(peak(&across[half..]));
        // Between two devices the plain sound at the user's level plays.
        let loudest = if name == "change the device" {
            0.05 * 1.996
        } else {
            ends
        };
        assert!(
            peak(&across) <= loudest * 1.01,
            "{name}: {} above {loudest}",
            peak(&across)
        );
        // The fades last 15 ms each: out, and in again.
        let settled = RATE as usize * 35 / 1_000 * 2;
        let end = peak(&across[half..]);
        let early = peak(&across[settled..settled + 960]);
        assert!((early - end).abs() < end * 0.01, "{name}: {early}, {end}");
    }
}
