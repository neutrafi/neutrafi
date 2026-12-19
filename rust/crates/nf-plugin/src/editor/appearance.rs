//! Appearance and systemwide help windows.
#![allow(clippy::wildcard_imports)]

use super::*;

pub(super) fn draw_appearance_window(ctx: &egui::Context, state: &mut EditorState) {
    let mut open = state.show_appearance;
    let theme = Theme::resolve(state.appearance);
    egui::Window::new("Appearance")
        .id(egui::Id::unique("nf-appearance"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(270.0)
        .show(ctx, |ui| {
            overline(ui, "ACCENT", &theme);
            ui.horizontal_wrapped(|ui| {
                for preset in AccentPreset::ALL {
                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    let color = Theme::resolve(AppearanceSettings {
                        accent: preset,
                        ..state.appearance
                    })
                    .accent;
                    ui.painter().circle_filled(rect.center(), 8.0, color);
                    if state.appearance.accent == preset {
                        ui.painter().circle_stroke(
                            rect.center(),
                            10.0,
                            Stroke::new(1.5_f32, theme.text),
                        );
                    }
                    if response.clicked() {
                        state.set_appearance(AppearanceSettings {
                            accent: preset,
                            ..state.appearance
                        });
                    }
                    response.on_hover_text(preset.label());
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(state.appearance.accent.label())
                        .size(10.5)
                        .strong()
                        .color(theme.text),
                );
                if state.appearance.accent == AccentPreset::default() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        Frame::new()
                            .fill(theme.accent_subtle)
                            .stroke(Stroke::new(1.0_f32, theme.accent_focus))
                            .corner_radius(CornerRadius::same(255))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Default")
                                        .size(9.0)
                                        .strong()
                                        .color(theme.accent_subtle_fg),
                                );
                            });
                    });
                }
            });
            ui.add_space(6.0);
            overline(ui, "CONTRAST", &theme);
            let mut contrast = state.appearance.contrast;
            if slider(
                ui,
                egui::Slider::new(&mut contrast, 0.0..=100.0)
                    .show_value(true)
                    .fixed_decimals(0)
                    .suffix(" / 100"),
            )
            .changed()
            {
                state.set_appearance(AppearanceSettings {
                    contrast,
                    ..state.appearance
                });
            }
            ui.add_space(6.0);
            overline(ui, "THEME", &theme);
            ui.horizontal(|ui| {
                for mode in [ThemeMode::Light, ThemeMode::Dark] {
                    if ui
                        .selectable_label(
                            state.appearance.theme == mode,
                            match mode {
                                ThemeMode::Light => "Light",
                                ThemeMode::Dark => "Dark",
                            },
                        )
                        .clicked()
                    {
                        state.set_appearance(AppearanceSettings {
                            theme: mode,
                            ..state.appearance
                        });
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Contrast interpolates text, border and surface tokens toward High Contrast Pro. Chart series stay fixed.",
                )
                .size(8.5)
                .color(theme.text_tertiary),
            );
        });
    state.show_appearance = open;
}

pub(super) fn draw_systemwide_help(ctx: &egui::Context, state: &mut EditorState) {
    let mut open = state.show_systemwide_help;
    let mut close = false;
    let theme = Theme::resolve(state.appearance);
    let ipc = state.ipc.snapshot();
    egui::Window::new("Disable systemwide correction")
        .id(egui::Id::unique("nf-systemwide-help"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(360.0)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(
                    "Neutrafi is reporting that systemwide correction is active as well as this plugin. You are hearing two corrections.",
                )
                .size(11.0)
                .color(theme.text),
            );
            ui.add_space(6.0);
            if ipc.connected {
                ui.label(
                    RichText::new(
                        "Neutrafi is connected on this machine. Disabling systemwide correction here performs the same action as turning the desktop Correction switch off; the plugin stays active. Correction stays on unless you bypass it.",
                    )
                    .size(10.0)
                    .color(theme.text_secondary),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Disable systemwide").size(10.0).strong(),
                            )
                            .fill(theme.accent)
                            .stroke(Stroke::new(1.0_f32, theme.accent)),
                        )
                        .clicked()
                    {
                        state.ipc.request_disable_systemwide();
                        close = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Close").size(10.0))
                                .fill(theme.sunken)
                                .stroke(Stroke::new(1.0_f32, theme.border)),
                        )
                        .clicked()
                    {
                        close = true;
                    }
                });
            } else {
                ui.label(
                    RichText::new(
                        "Open Neutrafi → Home and turn off Systemwide correction, or switch the desktop to a profile without it. Correction stays on unless you bypass it.",
                    )
                    .size(10.0)
                    .color(theme.text_secondary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "The desktop app does not have the local control endpoint open yet. Start Neutrafi and reopen this window; the action becomes available when the endpoint connects.",
                    )
                    .monospace()
                    .size(8.5)
                    .color(theme.text_tertiary),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Close").size(10.0))
                                .fill(theme.sunken)
                                .stroke(Stroke::new(1.0_f32, theme.border)),
                        )
                        .clicked()
                    {
                        close = true;
                    }
                });
            }
        });
    if close {
        open = false;
    }
    state.show_systemwide_help = open;
}
