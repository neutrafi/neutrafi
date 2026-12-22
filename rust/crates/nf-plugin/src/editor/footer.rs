//! Footer status line.
#![allow(clippy::wildcard_imports)]

use super::*;

pub(super) fn draw_footer(
    ui: &mut egui::Ui,
    state: &EditorState,
    snapshot: &EditorSnapshot,
    systemwide_active: bool,
    theme: &Theme,
) {
    let correction_on = state.params.correction_enabled.value();
    let bypassed = state.params.bypass.value();
    Frame::new()
        .fill(theme.base)
        .inner_margin(Margin::symmetric(4, 2))
        .show(ui, |ui| {
            ui.set_height(FOOTER_HEIGHT - 4.0);
            let available = ui.available_width();
            ui.horizontal(|ui| {
                // Split the footer explicitly instead of relying on a nested
                // right-to-left layout, which otherwise pushes the status text
                // past the right edge and clips it at the default width.
                ui.allocate_ui_with_layout(
                    Vec2::new(available * 0.52, FOOTER_HEIGHT - 4.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(available * 0.52);
                        ui.label(
                            RichText::new("CLAP · VST3 · AU")
                                .monospace()
                                .size(10.5)
                                .strong()
                                .color(theme.text_secondary),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{:.1} kHz · AGPL-3.0 · local only",
                                snapshot.sample_rate as f32 / 1000.0
                            ))
                            .monospace()
                            .size(10.5)
                            .color(theme.text_tertiary),
                        );
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), FOOTER_HEIGHT - 4.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = FOOTER_GAP;
                        let (status, tone) =
                            footer_status(snapshot, systemwide_active, correction_on, bypassed);
                        let latency = latency_text(snapshot.latency_samples, snapshot.sample_rate);
                        let status_width = footer_text_width(ui, status);
                        let latency_width = footer_text_width(ui, &latency);
                        let show_latency =
                            footer_fits(ui.available_width(), status_width, latency_width);
                        let status_label = ui.label(
                            RichText::new(status)
                                .monospace()
                                .size(10.5)
                                .color(status_color(tone, theme)),
                        );
                        let (dot, _) =
                            ui.allocate_exact_size(Vec2::splat(FOOTER_DOT), Sense::hover());
                        ui.painter().circle_filled(
                            dot.center(),
                            FOOTER_DOT / 2.0,
                            status_dot_color(tone, theme),
                        );
                        if show_latency {
                            ui.label(
                                RichText::new(latency)
                                    .monospace()
                                    .size(10.5)
                                    .color(theme.text_tertiary),
                            );
                        } else {
                            // Too narrow for both: the latency moves into the status hover text.
                            status_label.on_hover_text(format!("Latency {latency}"));
                        }
                    },
                );
            });
        });
}

/// Gap between the footer's status, dot and latency, in points.
const FOOTER_GAP: f32 = 6.0;
/// Diameter of the status dot, in points.
const FOOTER_DOT: f32 = 7.0;

/// Laid-out width of one footer text, measured with the footer's font.
fn footer_text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            FontId::monospace(10.5),
            Color32::PLACEHOLDER,
        )
        .size()
        .x
}

/// Whether the status text, its dot and the latency text fit side by side in
/// `available` points. The widths are the laid-out text widths.
pub(super) fn footer_fits(available: f32, status_width: f32, latency_width: f32) -> bool {
    status_width + FOOTER_DOT + latency_width + 2.0 * FOOTER_GAP <= available
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FooterTone {
    Active,
    Warning,
    Danger,
    Idle,
}

pub(super) fn footer_status(
    snapshot: &EditorSnapshot,
    systemwide_active: bool,
    correction_on: bool,
    bypassed: bool,
) -> (&'static str, FooterTone) {
    if !correction_on {
        ("Correction off", FooterTone::Idle)
    } else if bypassed {
        ("Bypassed", FooterTone::Warning)
    } else if systemwide_active {
        ("Double correction · warning", FooterTone::Warning)
    } else if snapshot.status.sample_rate_mismatch {
        ("Rate mismatch · recomputed", FooterTone::Warning)
    } else if snapshot.status.state == ProfileRuntimeState::Error {
        // `profile_id` is only set when a last good profile is still in use; a
        // stored correction has none and stays on as well.
        if snapshot.status.profile_id.is_some() || snapshot.plays_a_correction() {
            ("Profile error · last good kept", FooterTone::Danger)
        } else {
            ("Profile error · staying flat", FooterTone::Danger)
        }
    } else if snapshot.status.state == ProfileRuntimeState::NoProfile {
        ("No desktop profile", FooterTone::Idle)
    } else if snapshot.status.state == ProfileRuntimeState::Loading {
        ("Loading profile…", FooterTone::Idle)
    } else if snapshot.status.state == ProfileRuntimeState::StoredCorrection {
        ("Stored correction · local only", FooterTone::Active)
    } else {
        ("Correction active · local only", FooterTone::Active)
    }
}

pub(super) fn status_color(tone: FooterTone, theme: &Theme) -> Color32 {
    match tone {
        FooterTone::Active => theme.text_secondary,
        FooterTone::Warning => theme.warning,
        FooterTone::Danger => theme.danger,
        FooterTone::Idle => theme.text_tertiary,
    }
}

pub(super) fn status_dot_color(tone: FooterTone, theme: &Theme) -> Color32 {
    match tone {
        FooterTone::Active => theme.live,
        FooterTone::Warning => theme.warning,
        FooterTone::Danger => theme.danger,
        FooterTone::Idle => theme.text.gamma_multiply(0.5),
    }
}

/// The latency shown in the header badge and footer is the active correction
/// bank's latency, the value the plugin reports to the host.
pub(super) fn latency_text(latency_samples: u32, sample_rate: u32) -> String {
    let sample_rate = sample_rate.max(1);
    let latency_ms = latency_samples as f32 / sample_rate as f32 * 1000.0;
    format!(
        "{:.1} ms · {:.1} k",
        latency_ms,
        sample_rate as f32 / 1000.0
    )
}
