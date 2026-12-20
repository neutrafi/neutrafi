mod correction;
mod helpers;
mod legacy;
mod merged;
mod response;
mod stress;

use super::*;
use nf_eq::headroom::MIN_AUTO_HEADROOM_DB;
use nf_eq::MAX_GRAPHIC_GAIN_DB;
use nf_eq::{Channel, ParametricBand};

fn peaking(frequency_hz: f32, gain_db: f32) -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.parametric.bands.push(ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz,
        gain_db,
        q: 1.0,
        channel: Channel::Both,
    });
    eq
}

fn processor_with(eq: &GlobalEq) -> MonitorProcessor {
    let mut processor = MonitorProcessor::new(48_000);
    processor
        .set_sample_rate(48_000, eq)
        .expect("valid correction");
    processor
}

fn legacy_correction_bank(sample_rate: u32) -> BankSet {
    BankSet::new(
        CorrectionCoreBank::flat(sample_rate),
        EqBank::from_settings(sample_rate, &peaking(1_000.0, 6.0)).expect("EQ bank"),
        true,
    )
}

/// Fill both channels with a phase-continuous monitor sine without
/// allocating, so tests can drive `process_block` inside `assert_no_alloc`.
fn fill_monitor_sine(left: &mut [f32], right: &mut [f32], sample_rate: u32, start_frame: usize) {
    let rate = sample_rate as f32;
    for (offset, sample) in left.iter_mut().enumerate() {
        let t = (start_frame + offset) as f32 / rate;
        let value = 0.2 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
        *sample = value;
        right[offset] = value;
    }
}

fn bits(slice: &[f32]) -> Vec<u32> {
    slice.iter().map(|sample| sample.to_bits()).collect()
}

/// Process `left`/`right` through the correction stage's fixed delay so the
/// settled output lines up with the input again. Tests that do not model
/// latency use this to inspect the steady-state samples.
fn process_settled(
    processor: &mut MonitorProcessor,
    left: &mut [f32],
    right: &mut [f32],
    settings: &MonitorSettings,
) {
    // Pad by the active bank's latency before and after the input: the
    // output then carries the settled input again, shifted past the line.
    let latency = processor.correction_bank().latency_samples();
    let mut shifted_left = vec![0.0_f32; latency];
    shifted_left.extend_from_slice(left);
    shifted_left.extend(std::iter::repeat_n(0.0, latency));
    let mut shifted_right = vec![0.0_f32; latency];
    shifted_right.extend_from_slice(right);
    shifted_right.extend(std::iter::repeat_n(0.0, latency));
    processor.process_block(&mut shifted_left, &mut shifted_right, settings);
    left.copy_from_slice(&shifted_left[2 * latency..2 * latency + left.len()]);
    right.copy_from_slice(&shifted_right[2 * latency..2 * latency + right.len()]);
}

fn correction_bank(settings: nf_correction::CorrectionSettings) -> CorrectionCoreBank {
    CorrectionCoreBank::from_settings(48_000, &settings).expect("valid correction bank")
}

fn render_processor_step(processor: &mut MonitorProcessor, frame: &mut usize) -> f32 {
    let rate = processor.sample_rate as f32;
    let mut left = vec![0.0_f32; 512];
    let mut right = vec![0.0_f32; 512];
    for index in 0..512 {
        let t = (*frame + index) as f32 / rate;
        let value = 0.2 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
        left[index] = value;
        right[index] = value;
    }
    *frame += 512;
    processor.process_block(&mut left, &mut right, &MonitorSettings::default());
    left.windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

/// Steady-state gain of the processor in dB at one frequency. A sine runs
/// through the whole `process_block` path and a Hann-windowed DFT of the
/// settled second half measures it, so this checks what the audio thread
/// plays rather than the coefficients alone.
fn measured_gain_db(
    processor: &mut MonitorProcessor,
    settings: &MonitorSettings,
    sample_rate: u32,
    frequency_hz: f32,
) -> f32 {
    use std::f64::consts::PI;
    let sr = f64::from(sample_rate);
    let f = f64::from(frequency_hz);
    let window = (0.3 * sr) as usize;
    let amp = 0.05_f64;
    let mut left: Vec<f32> = (0..2 * window)
        .map(|n| (amp * (2.0 * PI * f * n as f64 / sr).sin()) as f32)
        .collect();
    let mut right = left.clone();
    processor.process_block(&mut left, &mut right, settings);
    let (mut re, mut im, mut wsum) = (0.0_f64, 0.0_f64, 0.0_f64);
    for k in 0..window {
        let n = window + k;
        let w = 0.5 - 0.5 * (2.0 * PI * k as f64 / window as f64).cos();
        let theta = 2.0 * PI * f * n as f64 / sr;
        let y = f64::from(left[n]);
        re += w * y * theta.cos();
        im -= w * y * theta.sin();
        wsum += w;
    }
    let magnitude = (re * re + im * im).sqrt() * 2.0 / wsum;
    (20.0 * (magnitude / amp).log10()) as f32
}

/// Single-stage reference: one peaking biquad per ISO centre carrying the
/// given summed gain, plus the preamp in dB.
fn single_stage_db(
    sample_rate: u32,
    frequency_hz: f32,
    graphic_db: &[f32; GRAPHIC_BAND_COUNT],
    preamp_db: f32,
) -> f32 {
    let sr = sample_rate as f32;
    let mut total = preamp_db;
    for (index, gain_db) in graphic_db.iter().enumerate() {
        total += BiquadCoeffs::new(
            FilterKind::Peaking,
            sr,
            GRAPHIC_FREQUENCIES_HZ[index],
            *gain_db,
            1.0,
        )
        .response_db(frequency_hz, sr);
    }
    total
}

/// The ten ISO centres plus a 24-point log sweep from 20 Hz to 20 kHz.
fn check_frequencies() -> Vec<f32> {
    let mut frequencies = GRAPHIC_FREQUENCIES_HZ.to_vec();
    frequencies.extend((0..24).map(|i| 20.0 * 1_000.0_f32.powf(i as f32 / 23.0)));
    frequencies
}

fn graphic_eq(bands_db: [f32; GRAPHIC_BAND_COUNT]) -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = bands_db.to_vec();
    eq
}

/// A processor built the way the plugin publishes one: the correction's
/// ISO gains are merged with the EQ's graphic gains into one biquad per
/// centre, and the correction bank is headroom-compensated.
fn merged_processor(
    sample_rate: u32,
    correction_db: [f32; GRAPHIC_BAND_COUNT],
    eq: &GlobalEq,
    correction_enabled: bool,
) -> MonitorProcessor {
    let mut processor = MonitorProcessor::new(sample_rate);
    processor.set_banks(merged_banks(
        sample_rate,
        correction_db,
        eq,
        correction_enabled,
    ));
    processor
}

/// The published set behind [`merged_processor`], with automatic headroom on.
fn merged_banks(
    sample_rate: u32,
    correction_db: [f32; GRAPHIC_BAND_COUNT],
    eq: &GlobalEq,
    correction_enabled: bool,
) -> BankSet {
    let settings = nf_correction::CorrectionSettings {
        enabled: correction_enabled,
        source: nf_correction::CorrectionSource::Headphone,
        bands: Vec::new(),
        preamp_db: 0.0,
    };
    let correction = CorrectionCoreBank::from_settings_with_merged_graphic(
        sample_rate,
        &settings,
        correction_db,
    )
    .expect("merged correction");
    let eq =
        EqBank::from_settings_with_correction(sample_rate, eq, &correction.merged_graphic_db())
            .expect("merged EQ");
    BankSet::new(correction, eq, false)
}

/// The preamp a branch plays, in dB: the correction and EQ preamps plus
/// that branch's automatic headroom.
fn played_preamp_db(banks: &BankSet, branch_headroom_db: f32) -> f32 {
    20.0 * (banks.correction.preamp_linear() * banks.eq.preamp_linear()).log10()
        + branch_headroom_db
}

/// Correction gains and target+user gains used by the merged tests. The
/// EQ gains are the sum of a target and a user graphic.
const CORRECTION_DB: [f32; GRAPHIC_BAND_COUNT] =
    [-4.0, -2.5, -1.0, 0.0, 1.5, 2.5, 1.0, -1.5, -3.0, -4.5];
const EQ_DB: [f32; GRAPHIC_BAND_COUNT] = [4.0, 2.0, 0.0, 2.0, -0.5, -3.0, 1.0, -0.5, 0.5, 1.0];

/// Real per-centre gain limits behind the merged graphic stage, as enforced
/// by the code (not assumed):
///
/// * correction graphic gain is `-20 ..= +20` dB: `MIN_HEADPHONE_CORRECTION_GAIN_DB`
///   and `MAX_HEADPHONE_CORRECTION_BOOST_DB`, enforced by `CorrectionBank::build`.
///   The stress cases use the room caps their tolerances were set for. Headphone
///   graphic gains reach ±20 dB; `merged_gains_are_validated_on_the_control_thread`
///   covers that range at the guard and the loader, not in the tight stress tolerances.
/// * target + user graphic gain is `-12 ..= +12` dB: `MAX_GRAPHIC_GAIN_DB`,
///   enforced by `GraphicEq::validate`. The plugin's `profile::finalize_eq`
///   clamps the summed target + user band to the same range.
/// * the merged gain per centre is therefore `-32 ..= +32` dB. Nothing clamps
///   that sum: `EqBank` builds one biquad from `correction + EQ` unchanged.
const CORRECTION_LIMIT_MIN_DB: f32 = nf_correction::MIN_ROOM_CORRECTION_GAIN_DB;
const CORRECTION_LIMIT_MAX_DB: f32 = nf_correction::MAX_ROOM_CORRECTION_BOOST_DB;
const EQ_LIMIT_DB: f32 = MAX_GRAPHIC_GAIN_DB;
const SAMPLE_RATES: [u32; 3] = [44_100, 48_000, 96_000];

struct StressCase {
    name: &'static str,
    correction_db: [f32; GRAPHIC_BAND_COUNT],
    eq_db: [f32; GRAPHIC_BAND_COUNT],
}

fn stress_cases() -> Vec<StressCase> {
    let alternating_correction = core::array::from_fn(|index| {
        if index % 2 == 0 {
            CORRECTION_LIMIT_MAX_DB
        } else {
            CORRECTION_LIMIT_MIN_DB
        }
    });
    let alternating_eq = core::array::from_fn(|index| {
        if index % 2 == 0 {
            EQ_LIMIT_DB
        } else {
            -EQ_LIMIT_DB
        }
    });

    // A strong Preference target (maximum bass, maximum tilt) plus a user
    // curve. The target is sampled at the ISO centres the way the plugin
    // fits it, then the summed band is clamped as `finalize_eq` does.
    let target = nf_target::TargetParams {
        bass_db: nf_target::MAX_BASS_DB,
        tilt_db_at_20k: nf_target::MIN_TILT_DB,
        treble_db: 0.0,
    };
    let user_db = [-4.0, -2.0, 0.0, 0.0, 2.0, 4.0, 3.0, 0.0, -3.0, -6.0];
    let realistic_eq = core::array::from_fn(|index| {
        let target_db =
            nf_target::response_db(&target, f64::from(GRAPHIC_FREQUENCIES_HZ[index])) as f32;
        (target_db + user_db[index]).clamp(-EQ_LIMIT_DB, EQ_LIMIT_DB)
    });
    // A measured room correction: deep cut at 62 Hz, boost at 8 kHz.
    let room_correction = [-4.0, -12.0, -3.0, 0.0, -1.5, -1.0, 1.0, 2.5, 6.0, -2.0];

    vec![
        StressCase {
            name: "max boost at every centre",
            correction_db: [CORRECTION_LIMIT_MAX_DB; GRAPHIC_BAND_COUNT],
            eq_db: [EQ_LIMIT_DB; GRAPHIC_BAND_COUNT],
        },
        StressCase {
            name: "max cut at every centre",
            correction_db: [CORRECTION_LIMIT_MIN_DB; GRAPHIC_BAND_COUNT],
            eq_db: [-EQ_LIMIT_DB; GRAPHIC_BAND_COUNT],
        },
        StressCase {
            name: "alternating +max/-max",
            correction_db: alternating_correction,
            eq_db: alternating_eq,
        },
        StressCase {
            name: "room cut 62 Hz + boost 8 kHz with strong target and user EQ",
            correction_db: room_correction,
            eq_db: realistic_eq,
        },
    ]
}

fn summed_db(
    correction_db: &[f32; GRAPHIC_BAND_COUNT],
    eq_db: &[f32; GRAPHIC_BAND_COUNT],
) -> [f32; GRAPHIC_BAND_COUNT] {
    core::array::from_fn(|index| correction_db[index] + eq_db[index])
}

/// Full-scale (0 dBFS peak) sine through `process_block`. Returns the peak
/// over the whole block (transients included), the peak over the settled
/// second half, and whether every output sample is finite. The processor
/// is reset first so each frequency is measured in isolation.
fn full_scale_peak(
    processor: &mut MonitorProcessor,
    settings: &MonitorSettings,
    sample_rate: u32,
    frequency_hz: f32,
) -> (f32, f32, bool) {
    use std::f64::consts::PI;
    let sr = f64::from(sample_rate);
    let f = f64::from(frequency_hz);
    let length = (0.3 * sr) as usize;
    let mut left: Vec<f32> = (0..length)
        .map(|n| (2.0 * PI * f * n as f64 / sr).sin() as f32)
        .collect();
    let mut right = left.clone();
    processor.reset();
    processor.process_block(&mut left, &mut right, settings);
    let finite = left.iter().chain(right.iter()).all(|v| v.is_finite());
    let peak_of = |range: std::ops::Range<usize>| {
        left[range.clone()]
            .iter()
            .chain(right[range].iter())
            .fold(0.0_f32, |max, v| max.max(v.abs()))
    };
    (peak_of(0..length), peak_of(length / 2..length), finite)
}

/// Log grid of about 1/48 octave over 20 Hz to 20 kHz. The composite
/// response of overlapping peaking bands can peak between ISO centres, so
/// peak searches use this grid rather than the 34-point check set.
fn dense_frequencies() -> Vec<f32> {
    (0..=480)
        .map(|i| 20.0 * 1_000.0_f32.powf(i as f32 / 480.0))
        .collect()
}

/// Analytic peak of the full single-stage response, searched densely.
/// Returns the peak in dB and the frequency where it occurs.
fn composite_peak(
    sample_rate: u32,
    summed: &[f32; GRAPHIC_BAND_COUNT],
    preamp_db: f32,
) -> (f32, f32) {
    dense_frequencies()
        .into_iter()
        .map(|frequency| {
            (
                single_stage_db(sample_rate, frequency, summed, preamp_db),
                frequency,
            )
        })
        .fold((f32::NEG_INFINITY, 0.0), |best, candidate| {
            if candidate.0 > best.0 {
                candidate
            } else {
                best
            }
        })
}

/// Full-scale sweep frequencies: the check set, a 1/12-octave log grid from
/// 10 Hz to 99 % of Nyquist, and the branch's own composite peak. The grid
/// is 1/12 octave rather than finer so the debug-build test stays affordable.
fn sweep_frequencies(sample_rate: u32, peak_hz: f32) -> Vec<f32> {
    let top_hz = sample_rate as f32 * 0.5 * 0.99;
    let mut frequencies = check_frequencies();
    let mut step = 0_u32;
    loop {
        let frequency_hz = 10.0 * 2.0_f32.powf(step as f32 / 12.0);
        if frequency_hz > top_hz {
            break;
        }
        frequencies.push(frequency_hz);
        step += 1;
    }
    frequencies.push(peak_hz);
    frequencies
}

const ALLOC_RATE: u32 = 48_000;
const ALLOC_FRAMES: usize = 512;

fn alloc_stereo_blocks(count: usize, burst_block: Option<usize>) -> (Vec<Vec<f32>>, Vec<Vec<f32>>) {
    let mut left_blocks = Vec::with_capacity(count);
    let mut right_blocks = Vec::with_capacity(count);
    for block in 0..count {
        let mut left = vec![0.0_f32; ALLOC_FRAMES];
        let mut right = vec![0.0_f32; ALLOC_FRAMES];
        for frame in 0..ALLOC_FRAMES {
            let index = block * ALLOC_FRAMES + frame;
            let t = index as f32 / ALLOC_RATE as f32;
            let mut l = 0.98 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
            let mut r = 0.95 * (2.0 * std::f32::consts::PI * 1499.0 * t + 0.5).sin();
            if burst_block == Some(block) && (128..384).contains(&frame) {
                l = if (frame / 8) % 2 == 0 { 2.0 } else { -2.0 };
                r = -l;
            }
            left[frame] = l;
            right[frame] = r;
        }
        left_blocks.push(left);
        right_blocks.push(right);
    }
    (left_blocks, right_blocks)
}

fn warm_processor(processor: &mut MonitorProcessor, settings: &MonitorSettings) {
    let mut left = vec![0.1_f32; ALLOC_FRAMES];
    let mut right = vec![-0.1_f32; ALLOC_FRAMES];
    for _ in 0..8 {
        left.fill(0.1);
        right.fill(-0.1);
        processor.process_block(&mut left, &mut right, settings);
    }
}
