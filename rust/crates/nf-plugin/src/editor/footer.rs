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
    let switch_on = state.params.neutrafi_enabled.value();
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
                        let name = current_profile_label(state, snapshot);
                        let (status, tone) =
                            footer_status(snapshot, &name, systemwide_active, switch_on, bypassed);
                        let latency = latency_text(snapshot.latency_samples, snapshot.sample_rate);
                        let room = ui.available_width() - FOOTER_DOT - FOOTER_GAP;
                        let status_text = footer_text(ui, &status, room, status_color(tone, theme));
                        let status_width = status_text.size().x;
                        let shortened = status_text.elided;
                        let latency_width =
                            footer_text(ui, &latency, f32::INFINITY, theme.text_tertiary)
                                .size()
                                .x;
                        let show_latency =
                            footer_fits(ui.available_width(), status_width, latency_width);
                        let mut status_label = ui.label(status_text);
                        if shortened {
                            status_label = status_label.on_hover_text(status);
                        }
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

/// One footer text on one line, cut with "…" at `width` points.
fn footer_text(ui: &egui::Ui, text: &str, width: f32, color: Color32) -> Arc<egui::Galley> {
    let font = FontId::monospace(10.5);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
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

/// `name` is the profile or stored correction that the picker shows.
pub(super) fn footer_status(
    snapshot: &EditorSnapshot,
    name: &str,
    systemwide_active: bool,
    switch_on: bool,
    bypassed: bool,
) -> (String, FooterTone) {
    let (text, tone) = if !switch_on {
        ("Off · Original sound", FooterTone::Idle)
    } else if bypassed {
        ("Bypassed · Original sound", FooterTone::Warning)
    } else if systemwide_active {
        ("Double correction · warning", FooterTone::Warning)
    } else if snapshot.status.sample_rate_mismatch {
        ("Rate mismatch · recomputed", FooterTone::Warning)
    } else if snapshot.status.state == ProfileRuntimeState::Error {
        // `profile_id` is only set when a last good profile is still in use; a
        // stored correction has none and stays on as well.
        if snapshot.status.profile_id.is_some() || snapshot.changes_the_sound() {
            ("Profile error · last good kept", FooterTone::Danger)
        } else {
            ("Profile error · staying flat", FooterTone::Danger)
        }
    } else if snapshot.status.state == ProfileRuntimeState::NoProfile {
        ("No desktop profile", FooterTone::Idle)
    } else if snapshot.status.state == ProfileRuntimeState::Loading {
        ("Loading profile…", FooterTone::Idle)
    } else {
        let plays = if !snapshot.changes_the_sound() {
            "Nothing to change"
        } else if snapshot.corrects {
            name
        } else {
            // A profile holds no EQ, so only the target is left.
            "Target only"
        };
        return (format!("On · {plays}"), FooterTone::Active);
    };
    (text.to_string(), tone)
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
