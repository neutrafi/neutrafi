//! The single-panel plugin editor.
//!
//! Layout (decision 12, single panel): header with profile, Correction and hold-to-bypass; the response
//! graph as the hero; one metadata/control panel; and a footer that names the
//! formats. The window is resizable with a 600×360 minimum.
//!
//! Threading contract: the editor reads host parameters and the worker-built
//! [`EditorSnapshot`], and writes parameters through `ParamSetter`. It never
//! touches the audio bank. The audio thread only reads parameter atomics and
//! the triple buffer; the editor's profile/target changes go through the
//! worker's lock-free command channel.

use std::sync::{Arc, Mutex};

use egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Pos2,
    Rect, Response, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::dpi::LogicalSize;
use nice_plug::prelude::*;
use nice_plug_egui::{
    create_egui_editor, resizable_window::ResizableWindow, EguiEditor, EguiEditorState,
    EguiNiceSettings, NiceEguiApp, RepaintNotifier,
};

use crate::ipc::IpcClient;
use crate::params::{LatencyMode, PluginParams};
use crate::processor::MeterState;
use crate::profile::{ProfileMode, ProfileRuntimeState, ProfileSelection, ProfileUpdateHandle};
use crate::snapshot::EditorSnapshot;
use crate::target::TargetMode;
use crate::theme::{AccentPreset, AppearanceSettings, Theme, ThemeMode};

/// Minimum width (decision 12: collapse below this is out of scope for v1).
pub const MIN_WIDTH: f32 = 600.0;
/// Minimum height.
pub const MIN_HEIGHT: f32 = 360.0;

const HEADER_HEIGHT: f32 = 46.0;
const COMPACT_HEADER_HEIGHT: f32 = 36.0;
const FOOTER_HEIGHT: f32 = 22.0;
const NOTICE_HEIGHT: f32 = 38.0;

#[derive(Clone, Copy)]
enum NoticeKind {
    Warning,
    Danger,
}

/// Create the nice-plug editor.
pub fn create_editor(
    params: Arc<PluginParams>,
    snapshot: Arc<Mutex<EditorSnapshot>>,
    control: ProfileUpdateHandle,
    sample_rate: u32,
    meter: Arc<MeterState>,
    egui_state: Arc<EguiEditorState>,
    repaint_notifier: RepaintNotifier,
) -> Option<EguiEditor<EditorState>> {
    let appearance = params.appearance();
    let params_target_mode = params.target_mode.value();
    let state = EditorState {
        params,
        snapshot,
        control,
        meter,
        gui_context: None,
        restore_size_pending: false,
        sample_rate,
        applied_appearance: appearance,
        appearance,
        meter_l: 0.0,
        meter_r: 0.0,
        held_bypass: false,
        previous_bypass: false,
        show_appearance: false,
        show_systemwide_help: false,
        target_mode_ui: params_target_mode,
        ipc: IpcClient::spawn(),
    };

    create_egui_editor(
        egui_state,
        repaint_notifier,
        EguiNiceSettings::new().with_resize_hint(resize_hint()),
        state,
    )
}

fn resize_hint() -> ResizeHint {
    ResizeHint::resizable().with_min_logical_size(LogicalSize::new(MIN_WIDTH, MIN_HEIGHT))
}

/// Editor fonts: Inter for text, JetBrains Mono for the wordmark, numbers and
/// overline labels. The built-in egui fonts stay as fallback for symbols the
/// two bundled faces lack.
fn font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "Inter Regular".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "JetBrains Mono Regular".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "Inter Regular".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "JetBrains Mono Regular".to_owned());
    fonts
}

fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions());
}

pub struct EditorState {
    params: Arc<PluginParams>,
    snapshot: Arc<Mutex<EditorSnapshot>>,
    control: ProfileUpdateHandle,
    meter: Arc<MeterState>,
    /// Set by `NiceEguiApp::build` while an editor window is open.
    gui_context: Option<GuiContext>,
    /// True until the first frame of each editor open has compared the saved
    /// window size with the current baseview window.
    restore_size_pending: bool,
    sample_rate: u32,
    applied_appearance: AppearanceSettings,
    appearance: AppearanceSettings,
    meter_l: f32,
    meter_r: f32,
    held_bypass: bool,
    previous_bypass: bool,
    show_appearance: bool,
    show_systemwide_help: bool,
    /// Last target mode drawn by the editor. Kept in the UI state so the
    /// picker updates on the same frame as the click instead of waiting for
    /// the worker snapshot. It is resynced from the host parameter every frame
    /// so host automation of `target` moves the picker.
    target_mode_ui: TargetMode,
    /// Local control endpoint to the desktop app. The background thread does
    /// all socket I/O; this field only carries the latest status and command
    /// channel to the GUI thread.
    ipc: IpcClient,
}

impl NiceEguiApp for EditorState {
    fn build(
        &mut self,
        egui_ctx: egui::Context,
        nice_gui_ctx: GuiContext,
        _frame: &mut nice_plug_egui::Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        install_fonts(&egui_ctx);
        self.apply_style(&egui_ctx);
        self.gui_context = Some(nice_gui_ctx);
        self.restore_size_pending = true;
        Ok(())
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut nice_plug_egui::Frame) {
        let ctx = ui.ctx().clone();
        let window_size = frame.baseview_window().size();
        let current_size =
            rounded_logical_size(window_size.logical.width, window_size.logical.height);
        if let Some(size) = self.take_initial_resize(current_size) {
            // Queue the resize for egui-baseview: it resizes the baseview
            // window (which calls `resized` and notifies the nice-plug host
            // resize callback) after this frame returns. Resizing from `build`
            // would re-enter `resized` while the app lock is held.
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        }
        self.apply_style_if_needed(&ctx);
        let snapshot = match self.snapshot.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        self.sample_rate = snapshot.sample_rate;
        let Some(gui_context) = self.gui_context.clone() else {
            return;
        };
        let setter = gui_context.param_setter();
        ResizableWindow::new("nf-plugin-editor")
            .min_size(Vec2::new(MIN_WIDTH, MIN_HEIGHT))
            .show(ui, |ui| {
                draw_panel(ui, self, &setter, &snapshot);
            });

        if self.show_appearance {
            draw_appearance_window(&ctx, self);
        }
        if self.show_systemwide_help {
            draw_systemwide_help(&ctx, self);
        }
    }

    fn resized(&mut self, new_size: nice_plug_egui::baseview::WindowSize) {
        let size = rounded_logical_size(new_size.logical.width, new_size.logical.height);
        self.record_resize(size);
    }

    fn editor_closed(&mut self) {
        self.gui_context = None;
        self.restore_size_pending = false;
    }
}

fn rounded_logical_size(width: f64, height: f64) -> (u32, u32) {
    (
        width.round().clamp(0.0, u32::MAX as f64) as u32,
        height.round().clamp(0.0, u32::MAX as f64) as u32,
    )
}

fn restored_window_size(saved: (u32, u32), current: (u32, u32)) -> Option<Vec2> {
    (saved != current).then(|| Vec2::new(saved.0 as f32, saved.1 as f32))
}

impl EditorState {
    /// Return a viewport size command once per editor open when the saved
    /// editor size differs from the window baseview opened with.
    /// Saves a new window size, except before the saved size is restored: the
    /// window reports its opening size (macOS also on its first scale update)
    /// before the first frame, and that must not replace the saved size.
    fn record_resize(&mut self, size: (u32, u32)) {
        if !self.restore_size_pending {
            self.params.editor_state.set_size(size);
        }
    }

    fn take_initial_resize(&mut self, current_size: (u32, u32)) -> Option<Vec2> {
        if !self.restore_size_pending {
            return None;
        }
        self.restore_size_pending = false;
        restored_window_size(self.params.editor_state.size(), current_size)
    }

    fn apply_style_if_needed(&mut self, ctx: &egui::Context) {
        let appearance = self.params.appearance();
        self.appearance = appearance;
        if appearance != self.applied_appearance {
            self.applied_appearance = appearance;
            self.apply_style(ctx);
        }
    }

    fn apply_style(&self, ctx: &egui::Context) {
        let theme = Theme::resolve(self.appearance);
        let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
        style.text_styles.insert(
            egui::TextStyle::Heading,
            FontId::new(16.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            FontId::new(12.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            FontId::new(11.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            FontId::new(10.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            FontId::new(10.5, FontFamily::Monospace),
        );
        style.spacing.item_spacing = Vec2::new(8.0, 5.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.slider_width = 120.0;

        let mut visuals = match theme.mode {
            ThemeMode::Light => egui::Visuals::light(),
            ThemeMode::Dark => egui::Visuals::dark(),
        };
        // Liquid Glass: capsule controls on opaque glass (egui has no blur).
        let capsule = CornerRadius::same(255);
        visuals.panel_fill = theme.base;
        visuals.window_fill = theme.overlay;
        visuals.extreme_bg_color = theme.sunken;
        visuals.faint_bg_color = theme.raised;
        visuals.override_text_color = Some(theme.text);
        visuals.hyperlink_color = theme.accent;
        visuals.window_stroke = Stroke::new(1.0_f32, theme.border);
        visuals.window_corner_radius = CornerRadius::same(16);
        visuals.menu_corner_radius = CornerRadius::same(12);
        visuals.window_shadow = egui::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: theme.shadow,
        };
        visuals.popup_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 16,
            spread: 0,
            color: theme.shadow,
        };
        visuals.slider_trailing_fill = true;
        visuals.widgets.noninteractive.bg_fill = theme.raised;
        visuals.widgets.noninteractive.weak_bg_fill = theme.raised;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, theme.border_subtle);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, theme.text_secondary);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);
        // `bg_fill` is the slider rail and handle; `weak_bg_fill` is the
        // button, combo and drag-value capsule.
        visuals.widgets.inactive.bg_fill = theme.sunken;
        visuals.widgets.inactive.weak_bg_fill = theme.control;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, theme.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.5_f32, theme.text);
        visuals.widgets.inactive.corner_radius = capsule;
        visuals.widgets.hovered.bg_fill = theme.control_hover;
        visuals.widgets.hovered.weak_bg_fill = theme.control_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, theme.border_strong);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, theme.text);
        visuals.widgets.hovered.corner_radius = capsule;
        // Pressed and keyboard-focused widgets: accent-lit rim (focus ring).
        visuals.widgets.active.bg_fill = theme.accent;
        visuals.widgets.active.weak_bg_fill = theme.accent_subtle;
        visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, theme.accent_focus);
        visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, theme.text);
        visuals.widgets.active.corner_radius = capsule;
        visuals.widgets.open.bg_fill = theme.control_hover;
        visuals.widgets.open.weak_bg_fill = theme.control_hover;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, theme.accent_focus);
        visuals.widgets.open.fg_stroke = Stroke::new(1.5_f32, theme.text);
        visuals.widgets.open.corner_radius = capsule;
        visuals.selection.bg_fill = theme.accent_subtle;
        visuals.selection.stroke = Stroke::new(1.0_f32, theme.accent_focus);
        style.visuals = visuals;
        ctx.set_theme(match theme.mode {
            ThemeMode::Light => egui::ThemePreference::Light,
            ThemeMode::Dark => egui::ThemePreference::Dark,
        });
        ctx.set_style_of(egui::Theme::Dark, style.clone());
        ctx.set_style_of(egui::Theme::Light, style);
    }

    fn set_appearance(&mut self, appearance: AppearanceSettings) {
        self.params.set_appearance(appearance);
        self.appearance = appearance.clamped();
        // Leave `applied_appearance` stale so `apply_style_if_needed()` applies
        // the new tokens on the next frame.
    }

    fn reload_worker(&self) {
        if !self.control.reload() {
            // The worker is not running yet (or has stopped). `initialize()`
            // builds the request from the current params, so this is not fatal.
            nice_plug::nice_warn!(
                "Neutrafi Monitor Correction: profile worker is not running; \
                 the change will apply on the next initialize"
            );
        }
    }

    /// Open the system's file dialog. macOS wants it created on this thread, but
    /// nothing may wait here: the host keeps sending frames while the dialog is
    /// open, and baseview panics when a frame arrives inside another one.
    fn load_file_dialog(&self) {
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter("Correction JSON", &["json"])
            .set_title("Load correction file")
            .pick_file();
        let control = self.control.clone();
        std::thread::spawn(move || {
            let Some(file) = pollster::block_on(dialog) else {
                return;
            };
            if !control.load_file(file.path().to_path_buf()) {
                nice_plug::nice_warn!(
                    "Neutrafi Monitor Correction: profile worker is not running; \
                     the correction file was not loaded"
                );
            }
        });
    }

    fn apply_profile_choice(&mut self, choice: ProfileChoice) {
        let selection = match choice {
            ProfileChoice::Stored => ProfileSelection::default(),
            ProfileChoice::FollowDesktop => ProfileSelection {
                mode: ProfileMode::FollowActiveDesktop,
                profile_id: None,
            },
            ProfileChoice::Fixed(id) => ProfileSelection {
                mode: ProfileMode::Fixed,
                profile_id: Some(id),
            },
        };
        if let Err(error) = self.params.set_profile_selection(&selection) {
            nice_plug::nice_error!(
                "Neutrafi Monitor Correction: could not store the profile selection: {error}"
            );
            return;
        }
        self.reload_worker();
    }
}

enum ProfileChoice {
    Stored,
    FollowDesktop,
    Fixed(String),
}

fn draw_panel(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
) {
    let theme = Theme::resolve(state.appearance);
    let window = ui.max_rect();
    let compact = window.width() < 700.0 || window.height() < 430.0;

    // Window glass: the base with a faint sheen toward the top edge.
    ui.painter().add(egui::Shape::mesh(gradient_mesh(
        window,
        0.0,
        crate::theme::mix(theme.base, Color32::WHITE, 0.035),
        theme.base,
    )));
    // Cards float on the window with an even gutter.
    let pad = if compact { 6.0 } else { 8.0 };
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("nf-panel")
            .max_rect(window.shrink(pad))
            .layout(Layout::top_down(Align::Min)),
    );
    draw_panel_contents(&mut content, state, setter, snapshot, &theme, compact);
}

fn draw_panel_contents(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
) {
    let width = ui.available_width();
    let height = ui.available_height();

    let header_height = if compact {
        COMPACT_HEADER_HEIGHT
    } else {
        HEADER_HEIGHT
    };
    draw_header(ui, state, setter, snapshot, theme, compact, header_height);

    // The desktop IPC status is authoritative while connected; the
    // active.json heuristic is only a fallback. This keeps the warning from
    // flickering when the file poll lags behind the user turning systemwide
    // correction off in Neutrafi.
    let systemwide_active = systemwide_active(state, snapshot);

    // At the minimum size there is only room for one banner. Keep the most
    // important one (error > double correction > rate mismatch) and let the
    // footer carry the rest instead of overflowing the panel.
    let mut has_double_warning = systemwide_active;
    let mut has_mismatch = snapshot.status.sample_rate_mismatch;
    let mut has_error = snapshot.status.state == ProfileRuntimeState::Error;
    let max_notices = if compact { 1 } else { 2 };
    while has_double_warning as usize + has_mismatch as usize + has_error as usize > max_notices {
        if has_mismatch {
            has_mismatch = false;
        } else if has_double_warning {
            has_double_warning = false;
        } else {
            has_error = false;
        }
    }

    if has_double_warning
        && draw_notice(
            ui,
            theme,
            NoticeKind::Warning,
            "Systemwide correction is also active",
            "You are hearing two corrections. Turn one off; the plugin is never silently bypassed.",
            Some("Disable systemwide"),
        )
    {
        // The banner's action is live when the desktop endpoint is connected.
        // Otherwise keep the instruction-only copy: the plugin never bypasses
        // itself and must not pretend it disabled something it cannot reach.
        if !state.ipc.request_disable_systemwide() {
            state.show_systemwide_help = true;
        }
    }
    if has_mismatch {
        let designed = snapshot
            .status
            .designed_sample_rate
            .unwrap_or(snapshot.sample_rate);
        let body = format!(
            "Profile built at {} kHz · host at {} kHz. Coefficients are recomputed; re-design it in Neutrafi for an exact match.",
            designed / 1000,
            snapshot.sample_rate / 1000
        );
        draw_notice(
            ui,
            theme,
            NoticeKind::Warning,
            "Sample-rate mismatch",
            &body,
            None,
        );
    }
    if has_error {
        draw_notice(
            ui,
            theme,
            NoticeKind::Danger,
            "Profile load failed",
            &snapshot.status.detail,
            None,
        );
    }

    // Measure the controls without consuming space so the graph takes the slack.
    let bounds = Rect::from_min_size(ui.cursor().min, Vec2::new(width, height));
    let mut measuring = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("controls-measure")
            .max_rect(bounds)
            .layout(Layout::top_down(Align::Min))
            .invisible(),
    );
    measuring.disable();
    let panel_height = draw_controls(&mut measuring, state, setter, snapshot, theme, compact);
    let chart_height =
        (ui.available_height() - panel_height - FOOTER_HEIGHT - 2.0 * ui.spacing().item_spacing.y)
            .max(0.0);
    draw_graph(ui, snapshot, theme, chart_height, compact);
    let actual_height = draw_controls(ui, state, setter, snapshot, theme, compact);
    let _ = actual_height;
    draw_footer(ui, state, snapshot, systemwide_active, theme);
}

fn draw_header(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
    height: f32,
) {
    // Liquid Glass toolbar: floating capsules on the window glass, no bar.
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let mut header = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("nf-header")
            .max_rect(row)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut header;
    ui.spacing_mut().item_spacing.x = if compact { 6.0 } else { 8.0 };

    glass_frame(
        ui,
        theme,
        255.0,
        Margin {
            left: 5,
            right: if compact { 5 } else { 14 },
            top: 4,
            bottom: 4,
        },
        true,
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let size = if compact { 22.0 } else { 26.0 };
                let (mark_rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
                paint_brand_mark(ui.painter(), mark_rect, theme);
                if !compact {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        // Wordmark: mono, capital N only.
                        ui.label(
                            RichText::new("Neutrafi")
                                .monospace()
                                .size(10.0)
                                .color(theme.text_secondary),
                        );
                        ui.label(
                            RichText::new("Monitor Correction")
                                .size(12.0)
                                .strong()
                                .color(theme.text),
                        );
                    });
                }
            });
        },
    );

    let mut choice = None;
    let mut load_file = false;
    let current = current_profile_label(state, snapshot);
    egui::ComboBox::from_id_salt("nf-profile-picker")
        .width(if compact { 138.0 } else { 176.0 })
        .selected_text(RichText::new(current).size(11.0).color(theme.text))
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(
                    snapshot.status.selection.mode == ProfileMode::StoredCorrection,
                    "Stored correction",
                )
                .clicked()
            {
                choice = Some(ProfileChoice::Stored);
            }
            if ui
                .selectable_label(
                    snapshot.status.selection.mode == ProfileMode::FollowActiveDesktop,
                    "Follow desktop active",
                )
                .clicked()
            {
                choice = Some(ProfileChoice::FollowDesktop);
            }
            ui.separator();
            if snapshot.profiles.is_empty() {
                ui.add_enabled(false, egui::Button::new("No desktop profiles"));
            }
            for profile in &snapshot.profiles {
                if ui
                    .selectable_label(
                        snapshot.status.profile_id.as_deref() == Some(profile.id.as_str()),
                        &profile.name,
                    )
                    .clicked()
                {
                    choice = Some(ProfileChoice::Fixed(profile.id.clone()));
                }
            }
            ui.separator();
            if ui.selectable_label(false, "Load file…").clicked() {
                load_file = true;
            }
        });
    if let Some(choice) = choice {
        state.apply_profile_choice(choice);
    }
    if load_file {
        state.load_file_dialog();
    }

    // Correction capsule: switch, state and hold-to-bypass, like the
    // desktop toolbar's "Correction on" pill.
    glass_frame(
        ui,
        theme,
        255.0,
        Margin {
            left: 5,
            right: 5,
            top: 4,
            bottom: 4,
        },
        true,
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let correction_on = state.params.correction_enabled.value();
                let switch = draw_switch(ui, correction_on, theme);
                if switch.clicked() {
                    setter.begin_set_parameter(&state.params.correction_enabled);
                    setter.set_parameter(&state.params.correction_enabled, !correction_on);
                    setter.end_set_parameter(&state.params.correction_enabled);
                }
                if compact {
                    ui.label(
                        RichText::new("CORR")
                            .monospace()
                            .size(9.0)
                            .color(theme.text_secondary),
                    );
                } else {
                    ui.label(
                        RichText::new(if correction_on {
                            "Correction on"
                        } else {
                            "Correction off"
                        })
                        .size(11.0)
                        .color(theme.text),
                    );
                }

                let held = state.held_bypass;
                let glow = ui.painter().add(egui::Shape::Noop);
                let hold = ui.add(
                    egui::Button::new(
                        RichText::new("Hold to bypass")
                            .size(9.0)
                            .strong()
                            .color(if held { theme.warning } else { theme.text }),
                    )
                    .corner_radius(CornerRadius::same(255))
                    .fill(if held {
                        theme.warning_surface
                    } else {
                        theme.control
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if held { theme.warning } else { theme.border },
                    )),
                );
                if held {
                    ui.painter().set(
                        glow,
                        glow_shape(hold.rect, 255.0, theme.warning, theme.glow),
                    );
                }
                let hold = hold.on_hover_text("Hold to hear the sound without correction");
                if hold.is_pointer_button_down_on() && !state.held_bypass {
                    state.held_bypass = true;
                    state.previous_bypass = state.params.bypass.value();
                    setter.begin_set_parameter(&state.params.bypass);
                    setter.set_parameter(&state.params.bypass, true);
                    setter.end_set_parameter(&state.params.bypass);
                } else if state.held_bypass && !hold.is_pointer_button_down_on() {
                    setter.begin_set_parameter(&state.params.bypass);
                    setter.set_parameter(&state.params.bypass, state.previous_bypass);
                    setter.end_set_parameter(&state.params.bypass);
                    state.held_bypass = false;
                }
            });
        },
    );

    if !compact {
        draw_meter(ui, state, theme, 26.0);
        badge(
            ui,
            theme,
            &latency_text(snapshot.latency_samples, snapshot.sample_rate),
        );
    }

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let size = if compact { 26.0 } else { 30.0 };
        if ui
            .add(
                egui::Button::new(RichText::new("Aa").size(11.0).strong().color(theme.text))
                    .corner_radius(CornerRadius::same(255))
                    .min_size(Vec2::splat(size))
                    .fill(theme.control)
                    .stroke(Stroke::new(1.0_f32, theme.border)),
            )
            .on_hover_text("Appearance: accent, contrast, light/dark")
            .clicked()
        {
            state.show_appearance = !state.show_appearance;
        }
    });
}

/// The Neutrafi mark: the white two-cycle sine on a near-black tile, with a cyan glow.
fn paint_brand_mark(painter: &egui::Painter, rect: Rect, theme: &Theme) {
    let radius = (rect.width() * 0.2237).round().clamp(0.0, 255.0) as u8;
    painter.rect_filled(
        rect,
        CornerRadius::same(radius),
        Color32::from_rgb(0x0B, 0x0C, 0x0F),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0_f32, theme.highlight),
        StrokeKind::Inside,
    );
    let n = 48;
    let amp = rect.width() * 0.157;
    let points: Vec<Pos2> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32;
            Pos2::new(
                rect.left() + rect.width() * (0.2 + 0.6 * t),
                rect.center().y - amp * (std::f32::consts::TAU * 2.0 * t).sin(),
            )
        })
        .collect();
    let w = (rect.width() * 0.065).max(1.2);
    painter.add(egui::Shape::line(
        points.clone(),
        Stroke::new(
            w * 2.8,
            Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 70),
        ),
    ));
    painter.add(egui::Shape::line(
        points,
        Stroke::new(w, Color32::from_rgb(0xF1, 0xF5, 0xFB)),
    ));
}

/// Double-correction detection. While the desktop IPC endpoint is connected
/// its status wins; otherwise the plugin keeps the conservative `active.json`
/// heuristic. The plugin never silently bypasses itself either way.
fn systemwide_active(state: &EditorState, snapshot: &EditorSnapshot) -> bool {
    state
        .ipc
        .snapshot()
        .systemwide_correction_active()
        .unwrap_or(snapshot.status.systemwide_correction)
}

fn current_profile_label(state: &EditorState, snapshot: &EditorSnapshot) -> String {
    match snapshot.status.selection.mode {
        ProfileMode::StoredCorrection => state
            .params
            .correction_file_name()
            .unwrap_or_else(|| "Stored correction".to_string()),
        ProfileMode::FollowActiveDesktop => snapshot
            .status
            .profile_name
            .clone()
            .unwrap_or_else(|| "Desktop active".to_string()),
        ProfileMode::Fixed => snapshot
            .status
            .profile_name
            .clone()
            .or_else(|| snapshot.status.profile_id.clone())
            .unwrap_or_else(|| "Select profile".to_string()),
    }
}

fn draw_notice(
    ui: &mut egui::Ui,
    theme: &Theme,
    kind: NoticeKind,
    title: &str,
    body: &str,
    action: Option<&str>,
) -> bool {
    let (surface, ink) = match kind {
        NoticeKind::Warning => (theme.warning_surface, theme.warning),
        NoticeKind::Danger => (theme.danger_surface, theme.danger),
    };
    let mut clicked = false;
    // Status-tinted glass strip (the desktop popover's room strip).
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = Frame::new()
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(NOTICE_HEIGHT - 12.0);
            ui.horizontal_centered(|ui| {
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().add(glow_shape(
                    Rect::from_center_size(dot_rect.center(), Vec2::splat(7.0)),
                    255.0,
                    ink,
                    theme.glow,
                ));
                ui.painter().circle_filled(dot_rect.center(), 3.5, ink);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(title).size(10.5).strong().color(theme.text));
                    ui.label(RichText::new(body).size(9.0).color(theme.text_secondary));
                });
                if let Some(action) = action {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, theme, action, 9.5).clicked() {
                            clicked = true;
                        }
                    });
                }
            });
        });
    let rect = inner.response.rect;
    let mut shapes = glass_shapes(
        rect,
        14.0,
        crate::theme::mix(surface, ink, 0.07),
        surface,
        theme,
        false,
    );
    // Tinted rim instead of the neutral one.
    shapes.push(egui::Shape::rect_stroke(
        rect,
        CornerRadius::same(14),
        Stroke::new(1.0_f32, crate::theme::mix(surface, ink, 0.32)),
        StrokeKind::Inside,
    ));
    ui.painter().set(background, egui::Shape::Vec(shapes));
    ui.add_space(6.0);
    clicked
}

/// Accent-filled capsule for the one primary action in a view. The label
/// uses `accent_fg`, which the theme keeps at 4.5:1 on the accent.
fn primary_button(ui: &mut egui::Ui, theme: &Theme, label: &str, size: f32) -> Response {
    let glow = ui.painter().add(egui::Shape::Noop);
    let response = ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(size)
                .strong()
                .color(theme.accent_fg),
        )
        .corner_radius(CornerRadius::same(255))
        .fill(theme.accent)
        .stroke(Stroke::new(1.0_f32, theme.accent_hi)),
    );
    ui.painter().set(
        glow,
        glow_shape(response.rect, 255.0, theme.accent, theme.glow),
    );
    response
}

/// Fixed ±18 dB range of the response graph (27-glass-directions drawChart).
const GRAPH_DB: f32 = 18.0;

fn draw_graph(
    ui: &mut egui::Ui,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    height: f32,
    compact: bool,
) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let card_radius = 18.0;
    ui.painter().extend(glass_shapes(
        rect,
        card_radius,
        theme.glass_top,
        theme.glass_bottom,
        theme,
        true,
    ));
    let painter = ui.painter_at(rect);

    let left = if compact { 32.0 } else { 40.0 };
    let plot = Rect::from_min_max(
        Pos2::new(
            rect.left() + left,
            rect.top() + if compact { 24.0 } else { 28.0 },
        ),
        Pos2::new(rect.right() - 16.0, rect.bottom() - 20.0),
    );

    let scale = GraphScale {
        plot,
        y_max: GRAPH_DB,
    };
    let x_for = |frequency: f32| scale.x(frequency);
    let y_for = |db: f32| scale.y(db);
    let label_font = FontId::new(8.5, FontFamily::Proportional);

    // Grid: ±18 dB in 6 dB steps with true-minus labels, decade lines only.
    for db in [18.0_f32, 12.0, 6.0, 0.0, -6.0, -12.0, -18.0] {
        let y = y_for(db);
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(
                1.0_f32,
                if db == 0.0 {
                    theme.axis_line
                } else {
                    theme.grid_minor
                },
            ),
        );
        painter.text(
            Pos2::new(plot.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            db_label(db),
            label_font.clone(),
            theme.axis_label,
        );
    }
    for frequency in [100.0_f32, 1_000.0, 10_000.0] {
        let x = x_for(frequency);
        painter.line_segment(
            [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
            Stroke::new(1.0_f32, theme.grid_minor),
        );
    }
    let frequency_labels: &[(f32, &str)] = if compact {
        &[
            (20.0, "20"),
            (100.0, "100"),
            (1_000.0, "1k"),
            (10_000.0, "10k"),
            (20_000.0, "20k"),
        ]
    } else {
        &[
            (20.0, "20"),
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1_000.0, "1k"),
            (2_000.0, "2k"),
            (5_000.0, "5k"),
            (10_000.0, "10k"),
            (20_000.0, "20k"),
        ]
    };
    for &(frequency, label) in frequency_labels {
        let align = if frequency <= 20.0 {
            Align2::LEFT_TOP
        } else if frequency >= 20_000.0 {
            Align2::RIGHT_TOP
        } else {
            Align2::CENTER_TOP
        };
        painter.text(
            Pos2::new(x_for(frequency), plot.bottom() + 5.0),
            align,
            label,
            label_font.clone(),
            theme.axis_label,
        );
    }

    if !snapshot.has_curve_data() && snapshot.result_db.iter().all(|value| *value == 0.0) {
        let card = Rect::from_center_size(
            plot.center(),
            Vec2::new((plot.width() - 40.0).min(380.0), 76.0),
        );
        painter.extend(glass_shapes(
            card,
            16.0,
            theme.overlay,
            theme.overlay,
            theme,
            true,
        ));
        painter.text(
            Pos2::new(card.left() + 16.0, card.top() + 16.0),
            Align2::LEFT_TOP,
            "No profile selected",
            FontId::new(12.5, FontFamily::Proportional),
            theme.text,
        );
        painter.text(
            Pos2::new(card.left() + 16.0, card.top() + 38.0),
            Align2::LEFT_TOP,
            "Choose a desktop profile above, or keep the stored correction.",
            FontId::new(9.5, FontFamily::Proportional),
            theme.text_secondary,
        );
        return;
    }

    // Target tolerance band: exactly one ±2.4 dB envelope around the target
    // curve. It is drawn as a triangle strip rather than a convex polygon,
    // because the envelope is not convex and `convex_polygon` would fill the
    // area between distant lobes and obscure other shaded regions.
    if snapshot.target_db.iter().any(|value| value.abs() > 0.01) {
        paint_tolerance_band(&painter, snapshot, &scale, theme.series_band);
    }

    let result = curve_points(&snapshot.frequencies, &snapshot.result_db, &scale);
    paint_area(&painter, &result, plot, theme.series_result, theme.glow);
    let correction = curve_points(&snapshot.frequencies, &snapshot.correction_db, &scale);
    if correction.len() > 1 {
        painter.add(egui::Shape::line(
            correction,
            Stroke::new(1.2_f32, theme.series_correction),
        ));
    }
    let target = curve_points(&snapshot.frequencies, &snapshot.target_db, &scale);
    if target.len() > 1 {
        painter.add(egui::Shape::dashed_line(
            &target,
            Stroke::new(1.5_f32, theme.series_target),
            6.0,
            5.0,
        ));
    }
    paint_glow_line(&painter, result, theme.series_result, 2.5, theme.glow);

    // Legend and target label.
    let legend_y = rect.top() + if compact { 12.0 } else { 14.0 };
    let mut legend_x = plot.left();
    let legend_font = FontId::new(9.0, FontFamily::Proportional);
    for (label, color, style) in [
        ("Result", theme.series_result, 0),
        ("Target", theme.series_target, 1),
        ("Correction", theme.series_correction, 2),
    ] {
        let start = Pos2::new(legend_x, legend_y);
        let end = Pos2::new(legend_x + 16.0, legend_y);
        match style {
            0 => paint_glow_line(&painter, vec![start, end], color, 2.5, theme.glow),
            1 => {
                painter.add(egui::Shape::dashed_line(
                    &[start, end],
                    Stroke::new(1.5_f32, color),
                    4.0,
                    3.0,
                ));
            }
            _ => {
                painter.line_segment([start, end], Stroke::new(1.2_f32, color));
            }
        }
        let galley =
            painter.layout_no_wrap(label.to_string(), legend_font.clone(), theme.text_secondary);
        let label_width = galley.size().x;
        painter.galley(
            Pos2::new(legend_x + 21.0, legend_y - galley.size().y / 2.0),
            galley,
            theme.text_secondary,
        );
        legend_x += 21.0 + label_width + 14.0;
    }
    painter.text(
        Pos2::new(rect.right() - 16.0, legend_y),
        Align2::RIGHT_CENTER,
        format!("{} · correction + target", snapshot.target_label),
        FontId::new(8.5, FontFamily::Proportional),
        theme.text_tertiary,
    );
}

/// Axis label with a true minus sign (U+2212), never a hyphen.
fn db_label(db: f32) -> String {
    if db > 0.0 {
        format!("+{db:.0}")
    } else if db < 0.0 {
        format!("\u{2212}{:.0}", -db)
    } else {
        "0".to_string()
    }
}

struct GraphScale {
    plot: Rect,
    y_max: f32,
}

impl GraphScale {
    fn x(&self, frequency: f32) -> f32 {
        let log_min = 20.0_f32.log10();
        let log_max = 20_000.0_f32.log10();
        self.plot.left() + (frequency.log10() - log_min) / (log_max - log_min) * self.plot.width()
    }

    fn y(&self, db: f32) -> f32 {
        self.plot.center().y - (db / self.y_max).clamp(-1.0, 1.0) * self.plot.height() / 2.0
    }
}

fn curve_points(frequencies: &[f32], values: &[f32], scale: &GraphScale) -> Vec<Pos2> {
    if values.len() < 2 || frequencies.len() < values.len() {
        return Vec::new();
    }
    values
        .iter()
        .zip(frequencies)
        .map(|(value, frequency)| Pos2::new(scale.x(*frequency), scale.y(*value)))
        .collect()
}

/// A line with a glow: wide low-alpha strokes under the line itself, since
/// egui has no blur.
fn paint_glow_line(
    painter: &egui::Painter,
    points: Vec<Pos2>,
    color: Color32,
    width: f32,
    glow: f32,
) {
    if points.len() < 2 {
        return;
    }
    for (extra, alpha) in [(10.0, 0.06), (6.0, 0.1), (3.0, 0.18)] {
        painter.add(egui::Shape::line(
            points.clone(),
            Stroke::new(width + extra, color.gamma_multiply(alpha * glow)),
        ));
    }
    painter.add(egui::Shape::line(points, Stroke::new(width, color)));
}

/// Accent light under the result curve, fading toward the plot floor. One
/// gradient for the whole area, measured from the curve's peak, with a fast
/// falloff so it reads as light rather than a slab (the desktop
/// `ResponseCurve`).
fn area_mesh(points: &[Pos2], plot: Rect, color: Color32, glow: f32) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    if points.len() < 2 {
        return mesh;
    }
    let top = points
        .iter()
        .map(|point| point.y)
        .fold(f32::INFINITY, f32::min);
    let span = (plot.bottom() - top).max(1.0);
    let knee = top + 0.45 * span;
    let strength = glow.max(0.65);
    let alpha_at = |y: f32| {
        let t = ((y - top) / span).clamp(0.0, 1.0);
        let alpha = if t < 0.45 {
            0.28 + (0.08 - 0.28) * t / 0.45
        } else {
            0.08 * (1.0 - (t - 0.45) / 0.55)
        };
        color.gamma_multiply(alpha * strength)
    };
    for point in points {
        let y = point.y.min(plot.bottom());
        let mid = knee.max(y);
        mesh.colored_vertex(Pos2::new(point.x, y), alpha_at(y));
        mesh.colored_vertex(Pos2::new(point.x, mid), alpha_at(mid));
        mesh.colored_vertex(Pos2::new(point.x, plot.bottom()), Color32::TRANSPARENT);
    }
    for index in 0..points.len() as u32 - 1 {
        let column = index * 3;
        let next = column + 3;
        mesh.add_triangle(column, column + 1, next);
        mesh.add_triangle(column + 1, next + 1, next);
        mesh.add_triangle(column + 1, column + 2, next + 1);
        mesh.add_triangle(column + 2, next + 2, next + 1);
    }
    mesh
}

fn paint_area(painter: &egui::Painter, points: &[Pos2], plot: Rect, color: Color32, glow: f32) {
    let mesh = area_mesh(points, plot, color, glow);
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Half-height of the target tolerance band in dB.
const TARGET_BAND_DB: f32 = 2.4;

/// Build the band as a triangle strip so the fill follows the target curve.
/// A convex polygon would bridge between lobes and produce a region much wider
/// than ±2.4 dB.
fn tolerance_band_mesh(
    frequencies: &[f32],
    target_db: &[f32],
    scale: &GraphScale,
    color: Color32,
) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    let count = frequencies.len().min(target_db.len());
    if count < 2 {
        return mesh;
    }
    for index in 0..count {
        let x = scale.x(frequencies[index]);
        let value = target_db[index];
        mesh.colored_vertex(Pos2::new(x, scale.y(value + TARGET_BAND_DB)), color);
        mesh.colored_vertex(Pos2::new(x, scale.y(value - TARGET_BAND_DB)), color);
    }
    for index in 0..count - 1 {
        let base = (index * 2) as u32;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    mesh
}

fn paint_tolerance_band(
    painter: &egui::Painter,
    snapshot: &EditorSnapshot,
    scale: &GraphScale,
    color: Color32,
) {
    let mesh = tolerance_band_mesh(&snapshot.frequencies, &snapshot.target_db, scale, color);
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ControlColumns {
    target: f32,
    monitor: f32,
    output: f32,
    gap: f32,
}

/// Three responsive columns across the full panel width:
/// Target | Monitor + Latency | Output trim + Headroom + Clip.
fn control_columns(available: f32, compact: bool) -> ControlColumns {
    let gap = if compact { 10.0 } else { 14.0 };
    let output = (available * 0.27).clamp(150.0, 190.0);
    let flexible = (available - gap * 2.0 - output).max(240.0);
    let target = flexible * 0.54;
    ControlColumns {
        target,
        monitor: flexible - target,
        output,
        gap,
    }
}

fn draw_controls(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
) -> f32 {
    Frame::new()
        .fill(theme.raised)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            let available = ui.available_width();
            // A plain Frame shrinks to its content. Ask for the full slot width
            // so the three columns use the whole editor instead of leaving an
            // empty block on the right.
            ui.set_min_width(available);
            let columns = control_columns(available, compact);
            let mut changed = false;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let height = 0.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(columns.target, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(columns.target);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        changed |= draw_target_column(ui, state, setter, theme);
                        #[cfg(test)]
                        check_column_bounds(ui, columns.target);
                    },
                );
                ui.add_space(columns.gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(columns.monitor, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(columns.monitor);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        draw_monitor_column(ui, state, setter, theme);
                        #[cfg(test)]
                        check_column_bounds(ui, columns.monitor);
                    },
                );
                ui.add_space(columns.gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(columns.output, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(columns.output);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        draw_output_column(ui, state, setter, snapshot, theme, compact);
                        #[cfg(test)]
                        check_column_bounds(ui, columns.output);
                    },
                );
            });
            if changed {
                state.reload_worker();
            }
        })
        .response
        .rect
        .height()
}

#[cfg(test)]
fn check_column_bounds(ui: &egui::Ui, width: f32) {
    if !ui.ctx().data(|data| {
        data.get_temp::<bool>(egui::Id::unique("check-control-bounds"))
            .unwrap_or(false)
    }) || !ui.is_enabled()
    {
        return;
    }
    let controls = ui.min_rect();
    let column = Rect::from_min_size(
        ui.max_rect().min,
        Vec2::new(width, ui.ctx().viewport_rect().height()),
    );
    let window = ui.ctx().viewport_rect();
    assert!(
        controls.left() >= column.left() - 0.1 && controls.right() <= column.right() + 0.1,
        "controls {controls:?} exceed column {column:?}"
    );
    assert!(
        window.contains_rect(controls),
        "controls {controls:?} exceed window {window:?}"
    );
}

/// Sync the visible target picker with the host parameter. Host automation
/// writes the parameter while the editor is open, so the picker cannot keep
/// its own copy forever.
fn sync_target_mode(state: &mut EditorState) {
    let current = state.params.target_mode.value();
    if current != state.target_mode_ui {
        state.target_mode_ui = current;
    }
}

fn draw_target_column(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    theme: &Theme,
) -> bool {
    sync_target_mode(state);
    let mut changed = false;
    let current_mode = state.target_mode_ui;

    ui.horizontal(|ui| {
        overline(ui, "TARGET", theme);
        ui.add_space(4.0);
        let mut selected = current_mode;
        egui::ComboBox::from_id_salt("nf-target-picker")
            .width((ui.available_width() - 46.0).clamp(84.0, 132.0))
            .selected_text(RichText::new(selected.label()).size(10.0))
            .show_ui(ui, |ui| {
                for mode in [
                    TargetMode::Profile,
                    TargetMode::Preference,
                    TargetMode::Flat,
                    TargetMode::Custom,
                ] {
                    if ui
                        .selectable_label(selected == mode, mode.label())
                        .clicked()
                    {
                        selected = mode;
                    }
                }
            });
        if selected != current_mode {
            state.target_mode_ui = selected;
            setter.begin_set_parameter(&state.params.target_mode);
            setter.set_parameter(&state.params.target_mode, selected);
            setter.end_set_parameter(&state.params.target_mode);
            changed = true;
        }
    });

    if current_mode.uses_bass_tilt() {
        changed |= param_slider(
            ui,
            setter,
            &state.params.target_bass_db,
            "Bass",
            -6.0..=12.0,
            " dB",
        );
        changed |= param_slider(
            ui,
            setter,
            &state.params.target_tilt_db,
            "Tilt",
            -12.0..=6.0,
            " dB",
        );
    }
    if current_mode.uses_treble() {
        changed |= param_slider(
            ui,
            setter,
            &state.params.target_treble_db,
            "Treble",
            -6.0..=6.0,
            " dB",
        );
    }
    if current_mode == TargetMode::Profile {
        ui.label(
            RichText::new(
                "Using the target stored in the desktop profile. Choose Preference, Flat or Custom to override it.",
            )
            .size(8.5)
            .color(theme.text_tertiary),
        );
    }
    changed
}

fn draw_monitor_column(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    theme: &Theme,
) {
    overline(ui, "MONITOR", theme);
    param_slider(
        ui,
        setter,
        &state.params.dry_wet,
        "Strength",
        0.0..=100.0,
        " %",
    );
    ui.add_space(3.0);
    overline(ui, "LATENCY", theme);
    ui.horizontal(|ui| {
        let mut mode = state.params.latency_mode.value();
        egui::ComboBox::from_id_salt("nf-latency-picker")
            .width((ui.available_width() - 6.0).clamp(96.0, 150.0))
            .selected_text(RichText::new(latency_label(mode)).size(10.0))
            .show_ui(ui, |ui| {
                for candidate in [
                    LatencyMode::ZeroLatency,
                    LatencyMode::Balanced,
                    LatencyMode::LinearPhase,
                ] {
                    if ui
                        .selectable_label(mode == candidate, latency_label(candidate))
                        .clicked()
                    {
                        mode = candidate;
                    }
                }
            });
        if mode != state.params.latency_mode.value() {
            setter.begin_set_parameter(&state.params.latency_mode);
            setter.set_parameter(&state.params.latency_mode, mode);
            setter.end_set_parameter(&state.params.latency_mode);
        }
    });
    let mode = state.params.latency_mode.value();
    if !mode.is_implemented() {
        ui.label(
            RichText::new("reserved · zero-latency engine")
                .size(8.0)
                .color(theme.warning),
        );
    }
}

fn draw_output_column(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
) {
    overline(ui, "OUTPUT TRIM", theme);
    ui.horizontal(|ui| {
        output_knob(ui, state, setter, theme, compact);
        ui.vertical(|ui| {
            let mut trim = state.params.output_trim_db.value();
            if ui
                .add(
                    egui::DragValue::new(&mut trim)
                        .range(-24.0..=12.0)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .suffix(" dB"),
                )
                .changed()
            {
                setter.begin_set_parameter(&state.params.output_trim_db);
                setter.set_parameter(&state.params.output_trim_db, trim);
                setter.end_set_parameter(&state.params.output_trim_db);
            }
            draw_meter(ui, state, theme, if compact { 18.0 } else { 22.0 });
        });
    });

    ui.add_space(3.0);
    ui.horizontal(|ui| {
        overline(ui, "HEADROOM", theme);
    });
    ui.horizontal(|ui| {
        let mut preamp = state.params.preamp_db.value();
        if ui
            .add(
                egui::DragValue::new(&mut preamp)
                    .range(-24.0..=12.0)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(" dB"),
            )
            .changed()
        {
            setter.begin_set_parameter(&state.params.preamp_db);
            setter.set_parameter(&state.params.preamp_db, preamp);
            setter.end_set_parameter(&state.params.preamp_db);
        }
        if ui
            .add(
                egui::Button::new(RichText::new("Auto").size(9.0))
                    .fill(theme.sunken)
                    .stroke(Stroke::new(1.0_f32, theme.border)),
            )
            .on_hover_text("Set headroom to cancel the largest correction boost")
            .clicked()
        {
            let auto = (-snapshot.max_boost_db).clamp(-24.0, 12.0);
            setter.begin_set_parameter(&state.params.preamp_db);
            setter.set_parameter(&state.params.preamp_db, auto);
            setter.end_set_parameter(&state.params.preamp_db);
        }
    });

    ui.add_space(3.0);
    ui.horizontal(|ui| {
        overline(ui, "CLIP", theme);
        ui.add_space(4.0);
        let clipped = state.meter.is_clipped();
        let (clip_rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
        ui.painter().circle_filled(
            clip_rect.center(),
            4.5,
            if clipped { theme.danger } else { theme.sunken },
        );
        ui.label(
            RichText::new(if clipped { "CLIP" } else { "OK" })
                .monospace()
                .size(9.0)
                .color(if clipped {
                    theme.danger
                } else {
                    theme.text_secondary
                }),
        );
        if clipped
            && ui
                .add(
                    egui::Button::new(RichText::new("Reset").size(9.0))
                        .fill(theme.sunken)
                        .stroke(Stroke::new(1.0_f32, theme.border)),
                )
                .clicked()
        {
            state.meter.clear_clip();
        }
    });
}

fn draw_footer(
    ui: &mut egui::Ui,
    state: &EditorState,
    snapshot: &EditorSnapshot,
    systemwide_active: bool,
    theme: &Theme,
) {
    let bypassed = state.held_bypass || state.params.bypass.value();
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
                                .size(8.0)
                                .strong()
                                .color(theme.text_secondary),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{:.1} kHz · AGPL-3.0 · local only",
                                snapshot.sample_rate as f32 / 1000.0
                            ))
                            .monospace()
                            .size(8.0)
                            .color(theme.text_tertiary),
                        );
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), FOOTER_HEIGHT - 4.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (status, tone) = footer_status(snapshot, systemwide_active, bypassed);
                        ui.label(
                            RichText::new(status)
                                .monospace()
                                .size(8.0)
                                .color(status_color(tone, theme)),
                        );
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                        ui.painter().circle_filled(
                            dot.center(),
                            3.5,
                            status_dot_color(tone, theme),
                        );
                        ui.label(
                            RichText::new(latency_text(
                                snapshot.latency_samples,
                                snapshot.sample_rate,
                            ))
                            .monospace()
                            .size(8.0)
                            .color(theme.text_tertiary),
                        );
                    },
                );
            });
        });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FooterTone {
    Active,
    Warning,
    Danger,
    Idle,
}

fn footer_status(
    snapshot: &EditorSnapshot,
    systemwide_active: bool,
    bypassed: bool,
) -> (&'static str, FooterTone) {
    if bypassed {
        ("Bypassed", FooterTone::Warning)
    } else if systemwide_active {
        ("Double correction · warning", FooterTone::Warning)
    } else if snapshot.status.sample_rate_mismatch {
        (
            "Rate mismatch · coefficients recomputed",
            FooterTone::Warning,
        )
    } else if snapshot.status.state == ProfileRuntimeState::Error {
        ("Profile error · last good kept", FooterTone::Danger)
    } else if snapshot.status.state == ProfileRuntimeState::Loading {
        ("Loading profile…", FooterTone::Idle)
    } else if snapshot.status.state == ProfileRuntimeState::StoredCorrection {
        ("Stored correction · local only", FooterTone::Active)
    } else {
        ("Correction active · local only", FooterTone::Active)
    }
}

fn status_color(tone: FooterTone, theme: &Theme) -> Color32 {
    match tone {
        FooterTone::Active => theme.text_secondary,
        FooterTone::Warning => theme.warning,
        FooterTone::Danger => theme.danger,
        FooterTone::Idle => theme.text_tertiary,
    }
}

fn status_dot_color(tone: FooterTone, theme: &Theme) -> Color32 {
    match tone {
        FooterTone::Active => theme.live,
        FooterTone::Warning => theme.warning,
        FooterTone::Danger => theme.danger,
        FooterTone::Idle => theme.text.gamma_multiply(0.5),
    }
}

/// The latency shown in the header badge and footer is the active correction
/// bank's latency, the value the plugin reports to the host.
fn latency_text(latency_samples: u32, sample_rate: u32) -> String {
    let sample_rate = sample_rate.max(1);
    let latency_ms = latency_samples as f32 / sample_rate as f32 * 1000.0;
    format!(
        "{:.1} ms · {:.1} k",
        latency_ms,
        sample_rate as f32 / 1000.0
    )
}

fn draw_switch(ui: &mut egui::Ui, checked: bool, theme: &Theme) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::click());
    let painter = ui.painter();
    let fill = if checked { theme.accent } else { theme.sunken };
    painter.rect_filled(rect, CornerRadius::same(10), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(
            1.0_f32,
            if checked {
                theme.accent
            } else {
                theme.border_strong
            },
        ),
        StrokeKind::Inside,
    );
    let knob_x = if checked {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    painter.circle_filled(
        Pos2::new(knob_x, rect.center().y),
        6.0,
        if checked {
            theme.accent_fg
        } else {
            theme.text_tertiary
        },
    );
    response
}

fn draw_meter(ui: &mut egui::Ui, state: &mut EditorState, theme: &Theme, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(18.0, height), Sense::hover());
    let (left, right) = state.meter.peaks();
    if ui.is_enabled() {
        state.meter_l = decay(state.meter_l, left);
        state.meter_r = decay(state.meter_r, right);
    }
    let painter = ui.painter();
    for (index, peak) in [state.meter_l, state.meter_r].iter().enumerate() {
        let bar = Rect::from_min_size(
            Pos2::new(rect.left() + index as f32 * 10.0, rect.top()),
            Vec2::new(7.0, rect.height()),
        );
        painter.rect_filled(bar, CornerRadius::same(2), theme.sunken);
        let db = if *peak > 0.0 {
            20.0 * peak.log10()
        } else {
            -60.0
        };
        let normalized = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        if normalized > 0.0 {
            let fill = Rect::from_min_max(
                Pos2::new(
                    bar.left() + 1.0,
                    bar.bottom() - (bar.height() - 2.0) * normalized,
                ),
                Pos2::new(bar.right() - 1.0, bar.bottom() - 1.0),
            );
            painter.rect_filled(
                fill,
                CornerRadius::same(1),
                if *peak > 1.0 {
                    theme.danger
                } else if db > -6.0 {
                    theme.warning
                } else {
                    theme.live
                },
            );
        }
    }
}

fn decay(held: f32, current: f32) -> f32 {
    if current >= held {
        current
    } else {
        held * 0.90
    }
}

fn output_knob(
    ui: &mut egui::Ui,
    state: &EditorState,
    setter: &ParamSetter,
    theme: &Theme,
    compact: bool,
) -> bool {
    let size = if compact { 46.0 } else { 54.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    let value = state.params.output_trim_db.value();
    let mut changed = false;
    if response.dragged() {
        let delta = ui.input(|input| input.pointer.delta().y);
        if delta.abs() > 0.0 {
            let next = (value - delta * 0.2).clamp(-24.0, 12.0);
            setter.begin_set_parameter(&state.params.output_trim_db);
            setter.set_parameter(&state.params.output_trim_db, next);
            setter.end_set_parameter(&state.params.output_trim_db);
            changed = true;
        }
    }
    if response.double_clicked() {
        setter.begin_set_parameter(&state.params.output_trim_db);
        setter.set_parameter(&state.params.output_trim_db, 0.0);
        setter.end_set_parameter(&state.params.output_trim_db);
        changed = true;
    }

    let painter = ui.painter();
    let center = rect.center();
    let radius = size / 2.0 - 3.0;
    painter.circle_filled(center, radius, theme.sunken);
    painter.circle_stroke(center, radius, Stroke::new(1.0_f32, theme.border_strong));
    let normalized = ((value + 24.0) / 36.0).clamp(0.0, 1.0);
    let angle = (-135.0 + normalized * 270.0).to_radians();
    let pointer_end = center + Vec2::angled(angle) * (radius - 4.0);
    painter.line_segment([center, pointer_end], Stroke::new(2.0_f32, theme.accent));
    let mut arc = Vec::new();
    for step in 0..=24 {
        let angle = (-135.0 + (normalized * 270.0) * step as f32 / 24.0).to_radians();
        arc.push(center + Vec2::angled(angle) * (radius + 2.0));
    }
    if arc.len() > 1 {
        painter.add(egui::Shape::line(
            arc,
            Stroke::new(2.0_f32, theme.accent_focus),
        ));
    }
    changed
}

fn latency_label(mode: LatencyMode) -> &'static str {
    match mode {
        LatencyMode::ZeroLatency => "Zero latency",
        LatencyMode::Balanced => "Balanced",
        LatencyMode::LinearPhase => "Linear phase",
    }
}

const SLIDER_LABEL_WIDTH: f32 = 42.0;
const SLIDER_VALUE_WIDTH: f32 = 70.0;

/// Add a slider with a rail radius of its own. egui draws the fill past the
/// handle by the corner radius, so the capsule radius of the other widgets
/// would run it across the panel.
fn slider(ui: &mut egui::Ui, slider: egui::Slider<'_>) -> egui::Response {
    ui.scope(|ui| {
        ui.visuals_mut().selection.bg_fill = ui.visuals().hyperlink_color;
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            state.corner_radius = CornerRadius::same(4);
        }
        ui.add(slider)
    })
    .inner
}

fn param_slider(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &FloatParam,
    label: &str,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> bool {
    let value = param.value();
    let mut edited = value;
    let mut touched = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let name = ui
            .allocate_ui_with_layout(
                Vec2::new(SLIDER_LABEL_WIDTH, ui.spacing().interact_size.y),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(SLIDER_LABEL_WIDTH);
                    ui.label(RichText::new(label).size(10.0))
                },
            )
            .inner;
        // Leave room for the value, so the row stays inside its column.
        ui.spacing_mut().slider_width =
            (ui.available_width() - SLIDER_VALUE_WIDTH).clamp(40.0, 140.0);
        touched |= slider(
            ui,
            egui::Slider::new(&mut edited, range.clone()).show_value(false),
        )
        .labelled_by(name.id)
        .changed();
        touched |= ui
            .add(
                egui::DragValue::new(&mut edited)
                    .range(range)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(suffix),
            )
            .labelled_by(name.id)
            .changed();
    });
    let changed = touched && (edited - value).abs() > 0.0001;
    if changed {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, edited);
        setter.end_set_parameter(param);
    }
    changed
}

fn badge(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    Frame::new()
        .fill(theme.sunken)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            // A row of its own: in the header row the label would take the
            // full header height.
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(text)
                        .monospace()
                        .size(8.0)
                        .color(theme.text_secondary),
                );
            });
        });
}

fn overline(ui: &mut egui::Ui, text: &str, theme: &Theme) {
    ui.label(
        RichText::new(text)
            .monospace()
            .size(8.0)
            .strong()
            .color(theme.text_tertiary),
    );
}

fn draw_appearance_window(ctx: &egui::Context, state: &mut EditorState) {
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

fn draw_systemwide_help(ctx: &egui::Context, state: &mut EditorState) {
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
                        "Neutrafi is connected on this machine. Disabling systemwide correction here performs the same action as turning the desktop Correction switch off; the plugin stays active and is never silently bypassed.",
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
                        "Open Neutrafi → Home and turn off Systemwide correction, or switch the desktop to a profile without it. The plugin never silently bypasses itself.",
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

/// A rounded rectangle filled with a vertical gradient (triangle fan).
fn gradient_mesh(rect: Rect, radius: f32, top: Color32, bottom: Color32) -> egui::Mesh {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return egui::Mesh::default();
    }
    let r = radius.clamp(0.0, rect.width().min(rect.height()) / 2.0);
    let mut points = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(
        &mut points,
        egui::epaint::RoundedRect::new(rect, egui::epaint::CornerRadiusF32::same(r)),
    );
    let color_at = |y: f32| {
        crate::theme::mix(
            top,
            bottom,
            ((y - rect.top()) / rect.height()).clamp(0.0, 1.0),
        )
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), color_at(rect.center().y));
    for point in &points {
        mesh.colored_vertex(*point, color_at(point.y));
    }
    let n = points.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    mesh
}

/// A soft accent glow around a rounded rect.
fn glow_shape(rect: Rect, radius: f32, color: Color32, strength: f32) -> egui::Shape {
    egui::Shape::from(
        egui::epaint::Shadow {
            offset: [0, 0],
            blur: 14,
            spread: 1,
            color: color.gamma_multiply(0.45 * strength),
        }
        .as_shape(rect, CornerRadius::same(radius.clamp(0.0, 255.0) as u8)),
    )
}

/// The glass card look: shadow, gradient fill, rim stroke, top highlight.
fn glass_shapes(
    rect: Rect,
    radius: f32,
    top: Color32,
    bottom: Color32,
    theme: &Theme,
    shadow: bool,
) -> Vec<egui::Shape> {
    let cr = CornerRadius::same(radius.clamp(0.0, 255.0) as u8);
    let r = radius.clamp(0.0, rect.width().min(rect.height()) / 2.0);
    let mut shapes = Vec::new();
    if shadow {
        shapes.push(egui::Shape::from(
            egui::epaint::Shadow {
                offset: [0, 6],
                blur: 18,
                spread: 0,
                color: theme.shadow,
            }
            .as_shape(rect, cr),
        ));
    }
    shapes.push(egui::Shape::mesh(gradient_mesh(rect, radius, top, bottom)));
    shapes.push(egui::Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, theme.border),
        StrokeKind::Inside,
    ));
    if rect.width() > 2.0 * r {
        shapes.push(egui::Shape::line_segment(
            [
                Pos2::new(rect.left() + r, rect.top() + 1.0),
                Pos2::new(rect.right() - r, rect.top() + 1.0),
            ],
            Stroke::new(1.0_f32, theme.highlight),
        ));
    }
    shapes
}

/// A glass panel that paints its background behind the framed contents.
fn glass_frame<R>(
    ui: &mut egui::Ui,
    theme: &Theme,
    radius: f32,
    margin: Margin,
    shadow: bool,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = Frame::new().inner_margin(margin).show(ui, add_contents);
    ui.painter().set(
        background,
        egui::Shape::Vec(glass_shapes(
            inner.response.rect,
            radius,
            theme.glass_top,
            theme.glass_bottom,
            theme,
            shadow,
        )),
    );
    inner
}

#[cfg(test)]
mod glass_tests {
    use super::*;

    #[test]
    fn gradient_mesh_fills_vertical_gradient() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 40.0));
        let mesh = gradient_mesh(rect, 10.0, Color32::WHITE, Color32::BLACK);
        assert!(mesh.vertices.len() > 4);
        assert_eq!(mesh.indices.len() % 3, 0);
        let top = mesh
            .vertices
            .iter()
            .min_by(|a, b| a.pos.y.total_cmp(&b.pos.y))
            .expect("top vertex");
        let bottom = mesh
            .vertices
            .iter()
            .max_by(|a, b| a.pos.y.total_cmp(&b.pos.y))
            .expect("bottom vertex");
        assert_eq!(top.color, Color32::WHITE);
        assert_eq!(bottom.color, Color32::BLACK);
    }

    #[test]
    fn gradient_mesh_empty_rect_has_no_vertices() {
        let mesh = gradient_mesh(
            Rect::from_min_size(Pos2::ZERO, Vec2::ZERO),
            10.0,
            Color32::WHITE,
            Color32::BLACK,
        );
        assert!(mesh.vertices.is_empty());
    }

    #[test]
    fn glass_shapes_counts_shadow_and_highlight() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 40.0));
        let theme = Theme::resolve(Default::default());
        let with_shadow = glass_shapes(
            rect,
            10.0,
            theme.glass_top,
            theme.glass_bottom,
            &theme,
            true,
        );
        assert_eq!(with_shadow.len(), 4);
        let without_shadow = glass_shapes(
            rect,
            10.0,
            theme.glass_top,
            theme.glass_bottom,
            &theme,
            false,
        );
        assert_eq!(without_shadow.len(), 3);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use nice_plug::context::PluginApi;
    use nice_plug::prelude::{GuiContextInner, ParamPtr, PluginState};

    use super::*;
    use crate::ipc::{IpcSnapshot, IpcStatus};
    use crate::profile::{profile_worker_channel, ProfileCommandReceiver};

    struct DummyGui;

    impl GuiContextInner for DummyGui {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Clap
        }

        unsafe fn raw_begin_set_parameter(&self, _param: ParamPtr) {}

        unsafe fn raw_set_parameter_normalized(&self, _param: ParamPtr, _normalized: f32) {}

        unsafe fn raw_end_set_parameter(&self, _param: ParamPtr) {}

        fn get_state(&self) -> PluginState {
            PluginState {
                version: String::new(),
                params: BTreeMap::new(),
                fields: BTreeMap::new(),
            }
        }

        fn set_state(&self, _state: PluginState) {}

        fn request_restart(&self) {}
    }

    fn test_state() -> (EditorState, ProfileCommandReceiver) {
        let params = Arc::new(PluginParams::default());
        let appearance = params.appearance();
        let appearance_target_mode = params.target_mode.value();
        let (control, commands) = profile_worker_channel();
        (
            EditorState {
                params,
                snapshot: Arc::new(Mutex::new(EditorSnapshot::default())),
                control,
                meter: Arc::new(MeterState::new()),
                gui_context: None,
                restore_size_pending: false,
                sample_rate: 48_000,
                applied_appearance: appearance,
                appearance,
                meter_l: 0.0,
                meter_r: 0.0,
                held_bypass: false,
                previous_bypass: false,
                show_appearance: false,
                show_systemwide_help: false,
                target_mode_ui: appearance_target_mode,
                ipc: IpcClient::disabled(),
            },
            commands,
        )
    }

    #[test]
    fn editor_fonts_cover_drawn_symbols_with_builtin_fallbacks() {
        let fonts = font_definitions();
        let proportional = fonts
            .families
            .get(&FontFamily::Proportional)
            .expect("proportional family");
        let monospace = fonts
            .families
            .get(&FontFamily::Monospace)
            .expect("monospace family");
        assert_eq!(
            proportional.first().map(String::as_str),
            Some("Inter Regular")
        );
        assert_eq!(
            monospace.first().map(String::as_str),
            Some("JetBrains Mono Regular")
        );
        assert!(proportional.iter().any(|name| name == "Ubuntu-Light"));
        assert!(monospace.iter().any(|name| name == "Hack"));

        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let symbols = "\u{2192}\u{00B7}\u{2212}\u{2026}\u{00B1}\u{00D7}\u{2713}";
        let output = ctx.run_pass(egui::RawInput::default(), |ctx| {
            ctx.fonts_mut(|fonts| {
                for family in [FontFamily::Proportional, FontFamily::Monospace] {
                    let font_id = FontId::new(12.0, family.clone());
                    assert!(
                        fonts.has_glyphs(&font_id, symbols),
                        "missing glyph in {family:?}"
                    );
                }
            });
        });
        output.drop_without_applying_deltas();
    }

    #[test]
    fn editor_restores_saved_size_only_once_when_it_differs() {
        let (mut state, _commands) = test_state();
        state.params.editor_state.set_size((900, 600));
        state.restore_size_pending = true;
        // The opening size reported before the first frame keeps the saved size.
        state.record_resize((760, 480));
        assert_eq!(state.params.editor_state.size(), (900, 600));

        assert_eq!(rounded_logical_size(899.6, 600.4), (900, 600));
        assert_eq!(
            state.take_initial_resize((760, 480)),
            Some(Vec2::new(900.0, 600.0))
        );
        assert_eq!(state.take_initial_resize((760, 480)), None);
        // After the restore, resizes are saved again.
        state.record_resize((900, 600));
        state.record_resize((820, 540));
        assert_eq!(state.params.editor_state.size(), (820, 540));
        state.params.editor_state.set_size((900, 600));

        state.restore_size_pending = true;
        assert_eq!(state.take_initial_resize((900, 600)), None);
        assert_eq!(state.take_initial_resize((760, 480)), None);
    }

    #[test]
    fn single_panel_renders_at_default_and_minimum_sizes() {
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        for (width, height) in [(760.0, 480.0), (600.0, 360.0), (1200.0, 720.0)] {
            for mode in [
                TargetMode::Profile,
                TargetMode::Preference,
                TargetMode::Flat,
                TargetMode::Custom,
            ] {
                let (mut state, _commands) = test_state();
                Arc::get_mut(&mut state.params)
                    .expect("unique params")
                    .target_mode = EnumParam::new("Target", mode);
                let snapshot = state.snapshot.lock().expect("snapshot").clone();
                let ctx = egui::Context::default();
                ctx.data_mut(|data| {
                    data.insert_temp(egui::Id::unique("check-control-bounds"), true)
                });
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        draw_panel(ui, &mut state, &setter, &snapshot);
                    });
                });
                assert!(
                    !output.shapes.is_empty(),
                    "editor produced no shapes at {width}x{height}"
                );
                output.drop_without_applying_deltas();
            }
        }
    }

    #[test]
    fn footer_shows_bypassed_in_amber_while_bypass_is_active() {
        let mut snapshot = EditorSnapshot::default();
        snapshot.status.state = ProfileRuntimeState::Loaded;
        let theme = Theme::resolve(AppearanceSettings::default());

        let (text, tone) = footer_status(&snapshot, false, true);
        assert_eq!(text, "Bypassed");
        assert_eq!(tone, FooterTone::Warning);
        assert_eq!(status_color(tone, &theme), theme.warning);
        assert_eq!(status_dot_color(tone, &theme), theme.warning);

        let (text, tone) = footer_status(&snapshot, false, false);
        assert_eq!(text, "Correction active · local only");
        assert_eq!(tone, FooterTone::Active);
        assert_eq!(status_dot_color(tone, &theme), theme.live);
    }

    #[test]
    fn latency_text_shows_the_active_bank_latency() {
        assert_eq!(latency_text(0, 48_000), "0.0 ms · 48.0 k");
        assert_eq!(
            latency_text(
                nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES as u32,
                48_000
            ),
            "0.5 ms · 48.0 k"
        );
    }

    #[test]
    fn stored_correction_header_shows_the_loaded_file_name() {
        let (state, _commands) = test_state();
        let mut snapshot = EditorSnapshot::default();
        assert_eq!(
            current_profile_label(&state, &snapshot),
            "Stored correction"
        );

        state
            .params
            .set_loaded_correction(r#"{"enabled":true}"#, "studio-fix.json");
        assert_eq!(current_profile_label(&state, &snapshot), "studio-fix.json");

        snapshot.status.selection.mode = ProfileMode::FollowActiveDesktop;
        snapshot.status.profile_name = Some("Desktop active".to_string());
        assert_eq!(current_profile_label(&state, &snapshot), "Desktop active");
    }

    #[test]
    fn target_picker_resyncs_from_host_automation() {
        let (mut state, _commands) = test_state();
        // The host parameter is Profile; the visible picker still shows a
        // stale value from before the host automation would have arrived.
        state.target_mode_ui = TargetMode::Custom;
        sync_target_mode(&mut state);
        assert_eq!(state.target_mode_ui, TargetMode::Profile);
        // The picker column reads the synced value, so a host change is
        // visible on the next frame without reopening the editor.
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        let theme = Theme::resolve(state.appearance);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 480.0))),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                draw_target_column(ui, &mut state, &setter, &theme);
            });
        });
        output.drop_without_applying_deltas();
        assert_eq!(state.target_mode_ui, TargetMode::Profile);
    }

    #[test]
    fn systemwide_warning_prefers_connected_ipc_status() {
        let (mut state, _commands) = test_state();
        let mut snapshot = EditorSnapshot::default();
        snapshot.status.systemwide_correction = true;

        // Not connected: the conservative file-polling flag is used.
        assert!(systemwide_active(&state, &snapshot));

        state.ipc = IpcClient::for_test(IpcSnapshot {
            connected: true,
            status: Some(IpcStatus {
                systemwide_correction_active: false,
                active_profile_id: Some("studio-room".to_string()),
            }),
            last_error: None,
        });
        // Connected and authoritative: the stale file flag is ignored.
        assert!(!systemwide_active(&state, &snapshot));

        state.ipc = IpcClient::for_test(IpcSnapshot {
            connected: true,
            status: Some(IpcStatus {
                systemwide_correction_active: true,
                active_profile_id: Some("studio-room".to_string()),
            }),
            last_error: None,
        });
        assert!(systemwide_active(&state, &snapshot));
    }

    #[test]
    fn tolerance_band_is_one_bounded_strip_without_long_triangles() {
        let frequencies = vec![20.0, 100.0, 1_000.0, 10_000.0, 20_000.0];
        let target = vec![0.0, 4.0, -3.0, -6.0, -6.0];
        let plot = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(200.0, 100.0));
        let scale = GraphScale { plot, y_max: 12.0 };
        let color = Color32::from_rgba_unmultiplied(1, 2, 3, 20);
        let mesh = tolerance_band_mesh(&frequencies, &target, &scale, color);

        assert_eq!(mesh.vertices.len(), frequencies.len() * 2);
        assert_eq!(mesh.indices.len(), (frequencies.len() - 1) * 6);
        for (index, target_db) in target.iter().enumerate() {
            let high = mesh.vertices[index * 2].pos;
            let low = mesh.vertices[index * 2 + 1].pos;
            assert!((high.x - low.x).abs() < 0.001);
            assert!((high.y - scale.y(target_db + TARGET_BAND_DB)).abs() < 0.001);
            assert!((low.y - scale.y(target_db - TARGET_BAND_DB)).abs() < 0.001);
            // Exactly one band: 2.4 dB tall, not a multi-octave fill.
            let dy = (low.y - high.y).abs();
            let expected =
                scale.y(target_db - TARGET_BAND_DB) - scale.y(target_db + TARGET_BAND_DB);
            assert!((dy - expected).abs() < 0.001);
        }
        // Each triangle only connects adjacent samples. The old convex-polygon
        // path created long triangles across the whole graph.
        for triangle in mesh.indices.chunks(3) {
            let min = triangle.iter().min().copied().unwrap();
            let max = triangle.iter().max().copied().unwrap();
            assert!(
                max - min <= 3,
                "band triangle spans non-adjacent samples: {triangle:?}"
            );
        }
    }

    #[test]
    fn control_columns_fill_the_available_panel_width() {
        for (available, compact) in [(552.0_f32, true), (712.0, false), (1100.0, false)] {
            let columns = control_columns(available, compact);
            let total = columns.target + columns.monitor + columns.output + columns.gap * 2.0;
            assert!(
                (total - available).abs() < 0.01,
                "{available}px panel left {}px unused",
                available - total
            );
            assert!(columns.target >= 120.0);
            assert!(columns.monitor >= 110.0);
            assert!(columns.output >= 140.0);
        }
    }

    #[test]
    fn appearance_changes_apply_on_the_next_frame() {
        let (mut state, _commands) = test_state();
        let ctx = egui::Context::default();
        state.apply_style(&ctx);
        // Plugins open dark by default.
        assert!(ctx.style_of(egui::Theme::Dark).visuals.dark_mode);

        state.set_appearance(AppearanceSettings {
            theme: ThemeMode::Light,
            accent: crate::theme::AccentPreset::Teal,
            contrast: 80.0,
        });
        state.apply_style_if_needed(&ctx);
        assert!(!ctx.style_of(egui::Theme::Dark).visuals.dark_mode);
        assert_eq!(state.appearance.accent, crate::theme::AccentPreset::Teal);
        assert_eq!(state.appearance.contrast, 80.0);
    }

    #[test]
    fn minimum_size_with_every_warning_still_renders() {
        let (mut state, _commands) = test_state();
        let mut snapshot = state.snapshot.lock().expect("snapshot").clone();
        snapshot.status.systemwide_correction = true;
        snapshot.status.sample_rate_mismatch = true;
        snapshot.status.state = ProfileRuntimeState::Error;
        snapshot.status.detail = "test error".to_string();
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(MIN_WIDTH, MIN_HEIGHT),
            )),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                draw_panel(ui, &mut state, &setter, &snapshot);
            });
        });
        assert!(!output.shapes.is_empty());
        output.drop_without_applying_deltas();
    }

    #[test]
    fn double_correction_warning_and_appearance_window_render() {
        let (mut state, _commands) = test_state();
        let mut snapshot = state.snapshot.lock().expect("snapshot").clone();
        snapshot.status.systemwide_correction = true;
        snapshot.status.sample_rate_mismatch = true;
        snapshot.status.detail = "test".to_string();
        state.show_appearance = true;
        state.show_systemwide_help = true;
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 480.0))),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                draw_panel(ui, &mut state, &setter, &snapshot);
            });
            draw_appearance_window(&ctx, &mut state);
            draw_systemwide_help(&ctx, &mut state);
        });
        assert!(!output.shapes.is_empty());
        output.drop_without_applying_deltas();
    }

    #[derive(Clone)]
    struct RasterTexture {
        width: usize,
        height: usize,
        pixels: Vec<Color32>,
    }

    fn collect_textures(
        textures_delta: &egui::TexturesDelta,
        textures: &mut std::collections::HashMap<egui::TextureId, RasterTexture>,
    ) {
        for (id, deltas) in &textures_delta.set {
            for delta in deltas {
                let egui::ImageData::Color(image) = &delta.image;
                let (pixels, width, height) = (image.pixels.clone(), image.size[0], image.size[1]);
                if let Some(pos) = delta.pos {
                    if let Some(existing) = textures.get_mut(id) {
                        for row in 0..height {
                            for column in 0..width {
                                let x = pos[0] + column;
                                let y = pos[1] + row;
                                if x < existing.width && y < existing.height {
                                    existing.pixels[y * existing.width + x] =
                                        pixels[row * width + column];
                                }
                            }
                        }
                    }
                } else {
                    textures.insert(
                        *id,
                        RasterTexture {
                            width,
                            height,
                            pixels,
                        },
                    );
                }
            }
        }
    }

    fn rasterize(
        primitives: &[egui::ClippedPrimitive],
        textures: &std::collections::HashMap<egui::TextureId, RasterTexture>,
        width: usize,
        height: usize,
        background: Color32,
    ) -> Vec<u8> {
        let mut framebuffer = vec![background; width * height];
        let white = RasterTexture {
            width: 1,
            height: 1,
            pixels: vec![Color32::WHITE],
        };

        for clipped in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
                continue;
            };
            let texture = textures.get(&mesh.texture_id).unwrap_or(&white);
            let clip = clipped.clip_rect;
            let clip_min_x = (clip.min.x.round() as i32).max(0) as usize;
            let clip_min_y = (clip.min.y.round() as i32).max(0) as usize;
            let clip_max_x = (clip.max.x.round() as i32).max(0) as usize;
            let clip_max_y = (clip.max.y.round() as i32).max(0) as usize;
            let clip_max_x = clip_max_x.min(width);
            let clip_max_y = clip_max_y.min(height);

            for triangle in mesh.indices.as_chunks::<3>().0 {
                let v0 = mesh.vertices[triangle[0] as usize];
                let v1 = mesh.vertices[triangle[1] as usize];
                let v2 = mesh.vertices[triangle[2] as usize];
                let x0 = v0.pos.x;
                let y0 = v0.pos.y;
                let x1 = v1.pos.x;
                let y1 = v1.pos.y;
                let x2 = v2.pos.x;
                let y2 = v2.pos.y;
                let denominator = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
                if denominator.abs() < 1e-6 {
                    continue;
                }
                let min_x = x0.min(x1).min(x2).floor().max(clip_min_x as f32) as usize;
                let max_x = x0.max(x1).max(x2).ceil().min(clip_max_x as f32) as usize;
                let min_y = y0.min(y1).min(y2).floor().max(clip_min_y as f32) as usize;
                let max_y = y0.max(y1).max(y2).ceil().min(clip_max_y as f32) as usize;

                for py in min_y..max_y {
                    for px in min_x..max_x {
                        let sample_x = px as f32 + 0.5;
                        let sample_y = py as f32 + 0.5;
                        let w0 = ((y1 - y2) * (sample_x - x2) + (x2 - x1) * (sample_y - y2))
                            / denominator;
                        let w1 = ((y2 - y0) * (sample_x - x2) + (x0 - x2) * (sample_y - y2))
                            / denominator;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                            continue;
                        }
                        let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                        let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                        let tex_x = ((u * texture.width as f32) as isize)
                            .clamp(0, texture.width as isize - 1)
                            as usize;
                        let tex_y = ((v * texture.height as f32) as isize)
                            .clamp(0, texture.height as isize - 1)
                            as usize;
                        let texel = texture.pixels[tex_y * texture.width + tex_x];
                        let color = interpolate_color(v0.color, v1.color, v2.color, w0, w1, w2);
                        let alpha = (u32::from(color.a()) * u32::from(texel.a()) / 255) as u8;
                        if alpha == 0 {
                            continue;
                        }
                        // egui colours and font textures are premultiplied.
                        // Multiplying them and then compositing with
                        // `src + dst * (1 - a)` matches epaint's shader; using
                        // straight-alpha blending here would darken small text
                        // by an extra coverage factor and make the screenshots
                        // lie about the real editor contrast.
                        let source = Color32::from_rgba_premultiplied(
                            (u32::from(color.r()) * u32::from(texel.r()) / 255) as u8,
                            (u32::from(color.g()) * u32::from(texel.g()) / 255) as u8,
                            (u32::from(color.b()) * u32::from(texel.b()) / 255) as u8,
                            alpha,
                        );
                        let destination = framebuffer[py * width + px];
                        framebuffer[py * width + px] = blend(destination, source);
                    }
                }
            }
        }

        let mut rgba = Vec::with_capacity(width * height * 4);
        for pixel in framebuffer {
            rgba.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b(), 255]);
        }
        rgba
    }

    fn interpolate_color(a: Color32, b: Color32, c: Color32, wa: f32, wb: f32, wc: f32) -> Color32 {
        let channel = |x: u8, y: u8, z: u8| {
            (wa * f32::from(x) + wb * f32::from(y) + wc * f32::from(z))
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Color32::from_rgba_unmultiplied(
            channel(a.r(), b.r(), c.r()),
            channel(a.g(), b.g(), c.g()),
            channel(a.b(), b.b(), c.b()),
            channel(a.a(), b.a(), c.a()),
        )
    }

    fn blend(destination: Color32, source: Color32) -> Color32 {
        // Premultiplied-alpha over: src + dst * (1 - src.a).
        let inverse = 1.0 - f32::from(source.a()) / 255.0;
        let channel = |dst: u8, src: u8| {
            (f32::from(src) + f32::from(dst) * inverse)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Color32::from_rgb(
            channel(destination.r(), source.r()),
            channel(destination.g(), source.g()),
            channel(destination.b(), source.b()),
        )
    }

    fn write_png(path: &std::path::Path, width: usize, height: usize, rgba: &[u8]) {
        let file = std::fs::File::create(path).expect("create screenshot");
        let mut encoder =
            png::Encoder::new(std::io::BufWriter::new(file), width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(rgba).expect("png data");
    }

    fn realistic_snapshot() -> EditorSnapshot {
        let frequencies = crate::snapshot::graph_frequencies();
        let mut snapshot = EditorSnapshot::for_sample_rate(48_000);
        snapshot.status.state = ProfileRuntimeState::Loaded;
        snapshot.status.selection = ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        };
        snapshot.status.profile_id = Some("studio-room".to_string());
        snapshot.status.profile_name = Some("Studio room".to_string());
        snapshot.status.designed_sample_rate = Some(48_000);
        snapshot.latency_samples = nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES as u32;
        snapshot.target_mode = TargetMode::Preference;
        snapshot.target_label = "Preference".to_string();
        snapshot.profiles = vec![
            crate::profile::ProfileListEntry {
                id: "studio-room".to_string(),
                name: "Studio room".to_string(),
            },
            crate::profile::ProfileListEntry {
                id: "headphones".to_string(),
                name: "Open-back headphones".to_string(),
            },
        ];
        snapshot.frequencies = frequencies.clone();
        snapshot.correction_db = frequencies
            .iter()
            .map(|frequency| {
                let log = frequency.log10();
                2.4 * (-((log - 2.9) / 0.5).powi(2)).exp()
                    - 2.6 * (-((log - 1.75) / 0.35).powi(2)).exp()
                    - 1.2 * (-((log - 4.0) / 0.6).powi(2)).exp()
            })
            .collect();
        snapshot.target_db = frequencies
            .iter()
            .map(|frequency| {
                let log = frequency.log10();
                5.8 * (-((log - 2.02) / 0.28).powi(2)).exp() - 2.2 * ((log - 3.0) / 1.3).max(0.0)
            })
            .collect();
        snapshot.result_db = snapshot
            .correction_db
            .iter()
            .zip(snapshot.target_db.iter())
            .map(|(correction, target)| correction + target)
            .collect();
        snapshot.max_boost_db = snapshot.result_db.iter().copied().fold(0.0_f32, f32::max);
        snapshot
    }

    #[test]
    fn slider_fill_stays_inside_the_slider() {
        let (state, _commands) = test_state();
        let ctx = egui::Context::default();
        state.apply_style(&ctx);
        let mut rect = Rect::NOTHING;
        let mut value = 100.0_f32;
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    rect = slider(
                        ui,
                        egui::Slider::new(&mut value, 0.0..=100.0).show_value(false),
                    )
                    .rect;
                });
        });
        assert!(rect.is_positive());
        for clipped in &output.shapes {
            let right = clipped.shape.visual_bounding_rect().right();
            assert!(right <= rect.right() + 4.0, "{right} past {rect:?}");
        }
        output.drop_without_applying_deltas();
    }

    #[test]
    #[ignore = "writes a PNG artifact for visual review"]
    fn render_headless_screenshot() {
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        for (name, appearance) in [
            (
                "nf-plugin-editor-light",
                AppearanceSettings {
                    accent: crate::theme::AccentPreset::Blue,
                    contrast: 12.0,
                    theme: ThemeMode::Light,
                },
            ),
            (
                "nf-plugin-editor-dark",
                AppearanceSettings {
                    accent: crate::theme::AccentPreset::Blue,
                    contrast: 12.0,
                    theme: ThemeMode::Dark,
                },
            ),
        ] {
            for (suffix, width, height) in [("", 760.0_f32, 480.0_f32), ("-600x360", 600.0, 360.0)]
            {
                let (mut state, _commands) = test_state();
                state.params.set_appearance(appearance);
                state.appearance = appearance;
                state.applied_appearance = appearance;
                state.target_mode_ui = TargetMode::Preference;
                state.snapshot = Arc::new(Mutex::new(realistic_snapshot()));
                let snapshot = state.snapshot.lock().expect("snapshot").clone();
                let ctx = egui::Context::default();
                ctx.set_fonts(font_definitions());
                state.apply_style(&ctx);
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            draw_panel(ui, &mut state, &setter, &snapshot);
                        });
                });
                let pixels_per_point = output.pixels_per_point;
                let primitives = ctx.tessellate(output.shapes, pixels_per_point);
                let mut textures = std::collections::HashMap::new();
                collect_textures(&output.textures_delta, &mut textures);
                let pixel_width = (width * pixels_per_point).round() as usize;
                let pixel_height = (height * pixels_per_point).round() as usize;
                let theme = Theme::resolve(appearance);
                let rgba = rasterize(
                    &primitives,
                    &textures,
                    pixel_width,
                    pixel_height,
                    theme.base,
                );
                let path = std::env::temp_dir().join(format!("{name}{suffix}.png"));
                write_png(&path, pixel_width, pixel_height, &rgba);
                assert!(path.is_file());
                eprintln!("wrote {}", path.display());
                output.textures_delta.clear();
            }
        }
    }
}
