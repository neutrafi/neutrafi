//! EQ changes while sound plays never step the output.

use super::process_fade::{params, prepared, run, RATE};

/// Largest change between neighbouring frames of the left channel, counting
/// the join with `previous`.
fn largest_step(previous: f32, output: &[f32]) -> f32 {
    let mut last = previous;
    output.iter().step_by(2).fold(0.0_f32, |max, sample| {
        let step = (sample - last).abs();
        last = *sample;
        max.max(step)
    })
}

#[test]
fn a_preamp_change_fades_instead_of_stepping() {
    let mut playing = params(true);
    playing.auto_headroom = false;
    let (mut chain, mut publisher) = prepared(&playing);
    let level = 0.5_f32;
    let input = vec![level; RATE as usize / 5 * 2];
    let settled = run(&mut chain, &input);
    let before = settled[settled.len() - 2];
    assert!((before - level).abs() < 1.0e-4);

    // Same bands, so the filter layout does not change: only the preamp does.
    playing.eq.preamp_db = -12.0;
    publisher.publish(&playing).expect("publish");
    let output = run(&mut chain, &input);
    let after = output[output.len() - 2];
    assert!((after - level * 0.251_19).abs() < 1.0e-4, "{after}");
    // A 10 ms linear fade moves by this much per frame; allow double.
    let allowed = (before - after) / (RATE as f32 / 100.0) * 2.0;
    let step = largest_step(before, &output);
    assert!(step <= allowed, "stepped {step}, allowed {allowed}");
}
