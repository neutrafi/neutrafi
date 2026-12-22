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
    let state = ui_state(String::new(), GlobalEq::default(), None).expect("ui state");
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
