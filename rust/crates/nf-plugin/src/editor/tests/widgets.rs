//! Widget helpers: the latency labels shown in the picker, the slider's
//! drawn label, and the glass panel's highlight on narrow and wide shapes.

use super::draw::drawn_texts;
use super::*;

#[test]
fn latency_labels_name_each_mode() {
    let cases = [
        (LatencyMode::ZeroLatency, "Zero latency"),
        (LatencyMode::Balanced, "Balanced"),
        (LatencyMode::LinearPhase, "Linear phase"),
    ];
    for (mode, label) in cases {
        assert_eq!(latency_label(mode), label);
    }
}

#[test]
fn glass_panel_highlight_needs_room_beside_the_corners() {
    let theme = Theme::resolve(AppearanceSettings::default());
    let radius = 10.0;
    // Wider than the two corner radii: the top highlight line is added.
    let wide = glass_shapes(
        Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 40.0)),
        radius,
        theme.glass_top,
        theme.glass_bottom,
        &theme,
        false,
    );
    // Not wider than the corners: no highlight.
    let narrow = glass_shapes(
        Rect::from_min_size(Pos2::ZERO, Vec2::new(2.0 * radius, 40.0)),
        radius,
        theme.glass_top,
        theme.glass_bottom,
        &theme,
        false,
    );
    assert_eq!(wide.len(), narrow.len() + 1);
}

#[test]
fn slider_row_labels_the_control_and_its_unit() {
    let (state, _commands) = test_state();
    let dummy = DummyGui;
    let setter = ParamSetter::new(&dummy);
    let mut changed = true;
    let texts = drawn_texts(300.0, 60.0, |ui| {
        changed = param_slider(
            ui,
            &setter,
            &state.params.dry_wet,
            "Strength",
            0.0..=100.0,
            " %",
        );
    });
    assert!(!changed, "an undriven slider reports no edit");
    assert!(texts.iter().any(|text| text == "Strength"));
    assert!(texts.iter().any(|text| text == " %"));
}
