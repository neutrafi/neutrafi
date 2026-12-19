use super::*;

mod contrast;

fn appearance(theme: ThemeMode, accent: AccentPreset, contrast: f32) -> AppearanceSettings {
    AppearanceSettings {
        accent,
        contrast,
        theme,
    }
}

#[test]
fn new_instances_default_to_dark_graphite() {
    let settings = AppearanceSettings::default();
    assert_eq!(settings.accent, AccentPreset::Graphite);
    assert_eq!(settings.theme, ThemeMode::Dark);
    assert_eq!(settings.contrast, 0.0);
    // A state document without any appearance keys gets the same defaults.
    let empty: AppearanceSettings = serde_json::from_str("{}").expect("empty appearance");
    assert_eq!(empty, settings);
}

#[test]
fn dark_zero_contrast_is_exactly_liquid_glass() {
    let theme = Theme::resolve(AppearanceSettings::default());
    assert_eq!(theme.mode, ThemeMode::Dark);
    assert_eq!(theme.base, rgb(0x000000));
    assert_eq!(theme.text, rgb(0xFFFFFF));
    assert_eq!(theme.text_secondary, rgb(0xD1D1D1));
    assert_eq!(theme.text_tertiary, rgb(0xB4B4B4));
    // Glass: the gradient runs light to dark and the card sits between.
    assert!(luminance(theme.glass_top) > luminance(theme.raised));
    assert!(luminance(theme.raised) > luminance(theme.glass_bottom));
    assert!(luminance(theme.glass_bottom) > luminance(theme.base));
    assert!(theme.highlight.a() > 0);
}

#[test]
fn light_peer_uses_the_liquid_glass_light_tokens() {
    let theme = Theme::resolve(appearance(ThemeMode::Light, AccentPreset::Graphite, 0.0));
    assert_eq!(theme.base, rgb(0xFFFFFF));
    assert_eq!(theme.text, rgb(0x000000));
    assert!(contrast(theme.text, theme.base) >= 12.0);
}

#[test]
fn contrast_one_hundred_reaches_the_high_contrast_endpoint() {
    let theme = Theme::resolve(appearance(ThemeMode::Dark, AccentPreset::Graphite, 100.0));
    assert_eq!(theme.base, rgb(0x000000));
    assert_eq!(theme.text, rgb(0xFFFFFF));
    assert_eq!(theme.border, rgb(0x4A4A4A));
    assert_eq!(theme.highlight.a(), 0);
    assert!(contrast(theme.text_tertiary, theme.raised) >= 7.0);

    let light = Theme::resolve(appearance(ThemeMode::Light, AccentPreset::Blue, 100.0));
    assert_eq!(light.base, rgb(0xFFFFFF));
    assert_eq!(light.text, rgb(0x000000));
    assert_eq!(light.border, rgb(0x8A8A8A));
}

#[test]
fn every_accent_keeps_text_and_ui_contrast_in_both_themes() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        for contrast_value in [0.0_f32, 50.0, 100.0] {
            for accent in AccentPreset::ALL {
                let theme = Theme::resolve(appearance(mode, accent, contrast_value));
                let name = accent.label();
                assert!(
                    contrast(theme.accent_fg, theme.accent) >= 4.5,
                    "{name} text on accent in {mode:?} at {contrast_value}: {}",
                    contrast(theme.accent_fg, theme.accent)
                );
                assert!(
                    contrast(theme.accent, theme.raised) >= 3.0,
                    "{name} accent against raised in {mode:?} at {contrast_value}: {}",
                    contrast(theme.accent, theme.raised)
                );
                assert!(
                    contrast(theme.accent_focus, theme.raised) >= 4.5,
                    "{name} focus against raised in {mode:?} at {contrast_value}"
                );
                assert!(
                    contrast(theme.accent_subtle_fg, theme.accent_subtle) >= 4.5,
                    "{name} subtle foreground in {mode:?} at {contrast_value}"
                );
                // Selected rows draw primary text on the subtle accent.
                assert!(
                    contrast(theme.text, theme.accent_subtle) >= 4.5,
                    "{name} text on subtle accent in {mode:?} at {contrast_value}"
                );
            }
        }
    }
}

#[test]
fn the_result_curve_follows_the_accent_and_status_colours_do_not() {
    let graphite = Theme::resolve(appearance(ThemeMode::Dark, AccentPreset::Graphite, 0.0));
    let pink = Theme::resolve(appearance(ThemeMode::Dark, AccentPreset::Pink, 0.0));
    assert_eq!(graphite.series_result, graphite.accent);
    assert_eq!(pink.series_result, pink.accent);
    assert_ne!(graphite.series_result, pink.series_result);
    assert_eq!(graphite.series_target, pink.series_target);
    assert_eq!(graphite.series_correction, pink.series_correction);
    assert_eq!(graphite.series_band, pink.series_band);
    assert_eq!(graphite.live, pink.live);
    assert_eq!(graphite.warning, pink.warning);
    assert_eq!(graphite.danger, pink.danger);
}

#[test]
fn kept_accent_ids_load_unchanged() {
    for (id, preset) in [
        ("blue", AccentPreset::Blue),
        ("amber", AccentPreset::Amber),
        ("teal", AccentPreset::Teal),
        ("violet", AccentPreset::Violet),
    ] {
        let json = format!(r#"{{"accent":"{id}","contrast":35.0,"theme":"light"}}"#);
        let settings: AppearanceSettings = serde_json::from_str(&json).expect("kept id loads");
        assert_eq!(settings.accent, preset, "{id}");
        assert_eq!(settings.contrast, 35.0);
        assert_eq!(settings.theme, ThemeMode::Light);
        // Saving writes the same id back.
        let saved = serde_json::to_string(&settings).expect("serialises");
        assert!(saved.contains(&format!(r#""accent":"{id}""#)), "{saved}");
    }
}

#[test]
fn removed_accent_ids_load_as_the_nearest_liquid_glass_preset() {
    for (id, preset) in [
        ("coral", AccentPreset::Pink),
        ("rust", AccentPreset::Amber),
        ("cyan", AccentPreset::Teal),
        ("green", AccentPreset::Teal),
    ] {
        let json = format!(r#"{{"accent":"{id}","contrast":62.0,"theme":"dark"}}"#);
        let settings: AppearanceSettings =
            serde_json::from_str(&json).expect("removed id still loads");
        assert_eq!(settings.accent, preset, "{id}");
        // The rest of the appearance is kept, not reset.
        assert_eq!(settings.contrast, 62.0);
        assert_eq!(settings.theme, ThemeMode::Dark);
    }
}

#[test]
fn new_accent_ids_round_trip() {
    for preset in AccentPreset::ALL {
        let settings = appearance(ThemeMode::Dark, preset, 10.0);
        let json = serde_json::to_string(&settings).expect("serialises");
        let back: AppearanceSettings = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, settings, "{json}");
    }
}

#[test]
fn text_on_surface_pairs_meet_wcag_aa_at_every_contrast() {
    // WCAG 2.2 AA body text is 4.5:1. The editor uses these token pairs for
    // the Corrections label, graph legend, axis labels, metadata and
    // footer at the default contrast and at both ends of the slider.
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        for contrast_value in [0.0_f32, 50.0, 100.0] {
            let theme = Theme::resolve(appearance(mode, AccentPreset::Graphite, contrast_value));
            let surfaces = [
                ("base", theme.base),
                ("raised", theme.raised),
                ("glass top", theme.glass_top),
                ("glass bottom", theme.glass_bottom),
                ("sunken", theme.sunken),
                ("overlay", theme.overlay),
                ("control", theme.control),
                ("control hover", theme.control_hover),
                ("warning surface", theme.warning_surface),
                ("danger surface", theme.danger_surface),
                ("neutral surface", theme.neutral_surface),
            ];
            for (surface_name, surface) in surfaces {
                for (name, color) in [
                    ("text", theme.text),
                    ("secondary text", theme.text_secondary),
                    ("tertiary text", theme.text_tertiary),
                ] {
                    let ratio = contrast(color, surface);
                    assert!(
                        ratio >= 4.5,
                        "{name} on {surface_name} in {mode:?} at contrast \
                         {contrast_value}: {ratio:.2}:1"
                    );
                }
            }
            for (surface_name, surface) in [
                ("base", theme.base),
                ("raised", theme.raised),
                ("sunken", theme.sunken),
                ("overlay", theme.overlay),
                ("chart canvas", theme.chart_canvas),
            ] {
                let ratio = contrast(theme.axis_label, surface);
                assert!(
                    ratio >= 4.5,
                    "axis label on {surface_name} in {mode:?} at contrast \
                     {contrast_value}: {ratio:.2}:1"
                );
            }
            // Status text (CLIP, warnings) on the card glass.
            for (name, color) in [
                ("warning", theme.warning),
                ("danger", theme.danger),
                ("live", theme.live),
            ] {
                let ratio = contrast(color, theme.raised);
                assert!(
                    ratio >= 4.5,
                    "{name} on raised in {mode:?} at contrast {contrast_value}: {ratio:.2}:1"
                );
            }
        }
    }
}
