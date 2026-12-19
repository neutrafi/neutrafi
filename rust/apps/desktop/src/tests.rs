use super::*;
use crate::eq_commands::ui_state;
#[cfg(target_os = "macos")]
use nf_audio_macos::StereoProcessor;

#[test]
pub(super) fn command_errors_serialize_as_code_and_message_only() {
    let error = make_band("nope".to_string(), None, None, None).unwrap_err();
    let value = serde_json::to_value(&error).expect("serialize");
    assert_eq!(
        value,
        serde_json::json!({"code": "eq.band.invalid", "message": "unknown filter type nope"})
    );
}

#[test]
pub(super) fn default_ui_state_has_flat_response_and_ten_bands() {
    let state = ui_state(GlobalEq::default()).expect("ui state");
    assert_eq!(state.graphic_band_count, 10);
    assert_eq!(state.sample_rate, 48_000);
    assert!(state.response.iter().all(|point| point.db.abs() < 0.001));
}

#[test]
pub(super) fn make_band_accepts_apo_type_names_and_clamps_nothing_invalid() {
    let band = make_band("lowShelf".to_string(), Some(80.0), Some(3.0), Some(0.707)).expect("band");
    assert_eq!(band.kind, nf_eq::FilterKind::LowShelf);
    assert!((band.frequency_hz - 80.0).abs() < 0.01);
    assert!(make_band("nope".to_string(), None, None, None).is_err());
}

#[cfg(target_os = "macos")]
#[test]
pub(super) fn live_processor_applies_gain_in_place() {
    let mut eq = GlobalEq::default();
    eq.parametric.bands.push(ParametricBand {
        enabled: true,
        kind: nf_eq::FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: 6.0,
        q: 1.0,
        channel: nf_eq::Channel::Both,
    });
    let mut control = correction_commands::CorrectionControl::default();
    control.set_eq(eq);
    let headroom_db = control.snapshot().headroom_db;
    let runtime = control.prepare_session(48_000).expect("correction runtime");
    let mut processor = LiveEqProcessor::new(runtime);
    processor.prepare(48_000.0, 8192);
    let frames = 4_800;
    let mut input = vec![0.0_f32; frames * 2];
    for frame in 0..frames {
        let value = (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / 48_000.0).sin() * 0.1;
        input[frame * 2] = value;
        input[frame * 2 + 1] = value;
    }
    let mut output = vec![0.0_f32; frames * 2];
    processor.process(&input, &mut output, frames);
    let input_peak = input
        .iter()
        .fold(0.0_f32, |peak, value| peak.max(value.abs()));
    let output_peak = output
        .iter()
        .fold(0.0_f32, |peak, value| peak.max(value.abs()));
    // +6 dB peak, less the automatic whole-chain headroom for it.
    let expected = input_peak * 10.0_f32.powf((6.0 + headroom_db) / 20.0);
    assert!(
        (output_peak / expected - 1.0).abs() < 0.1,
        "input {input_peak} output {output_peak} expected {expected}"
    );
}

#[cfg(target_os = "macos")]
#[test]
pub(super) fn correction_bypass_leaves_the_user_eq_stage_running() {
    // User EQ: -12 dB at 1 kHz. Correction: +6 dB at 1 kHz with automatic
    // -6 dB headroom. Active correction therefore adds exactly 2x relative
    // to bypass, while the user EQ attenuates both paths equally.
    let mut user_eq = GlobalEq::default();
    user_eq.parametric.bands.push(ParametricBand {
        enabled: true,
        kind: nf_eq::FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: -12.0,
        q: 1.0,
        channel: nf_eq::Channel::Both,
    });

    let mut control = correction_commands::CorrectionControl::default();
    control
        .set_settings(nf_correction::CorrectionSettings {
            enabled: true,
            source: nf_correction::CorrectionSource::Room,
            bands: vec![ParametricBand {
                enabled: true,
                kind: nf_eq::FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db: 6.0,
                q: 1.0,
                channel: nf_eq::Channel::Both,
            }],
            preamp_db: 0.0,
        })
        .expect("correction settings");
    control.set_eq(user_eq);
    let runtime = control.prepare_session(48_000).expect("runtime");
    let bypassed = control.bypassed_flag();
    let mut processor = LiveEqProcessor::new(runtime);
    processor.prepare(48_000.0, 8192);

    let frames = 4_800;
    let mut input = vec![0.0_f32; frames * 2];
    for frame in 0..frames {
        let value = (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / 48_000.0).sin() * 0.1;
        input[frame * 2] = value;
        input[frame * 2 + 1] = value;
    }
    // First pass settles the filters; the second is measured.
    let mut warmup = vec![0.0_f32; frames * 2];
    processor.process(&input, &mut warmup, frames);
    let mut active = vec![0.0_f32; frames * 2];
    processor.process(&input, &mut active, frames);
    let active_peak = active
        .iter()
        .fold(0.0_f32, |peak, value| peak.max(value.abs()));

    bypassed.store(true, std::sync::atomic::Ordering::Release);
    // Let the 10 ms bypass ramp finish before measuring the dry path.
    processor.process(&input, &mut warmup, frames);
    let mut dry = vec![0.0_f32; frames * 2];
    processor.process(&input, &mut dry, frames);
    let dry_peak = dry
        .iter()
        .fold(0.0_f32, |peak, value| peak.max(value.abs()));

    let ratio = active_peak / dry_peak;
    assert!(
        (ratio - 2.0).abs() < 0.2,
        "active {active_peak}, bypassed {dry_peak}, ratio {ratio}"
    );
}
