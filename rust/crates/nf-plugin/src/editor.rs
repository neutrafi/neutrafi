//! The single-panel plugin editor.
//!
//! Layout (decision 12, single panel): header with profile, main switch and hold-to-bypass; the response
//! graph as the hero; one metadata/control panel; and a footer that names the
//! formats. The window is resizable with a 600×360 minimum.
//!
//! Threading contract: the editor reads host parameters and the worker-built
//! [`EditorSnapshot`], and writes parameters through `ParamSetter`. It never
//! touches the audio bank. The audio thread only reads parameter atomics and
//! the triple buffer; the editor's profile/target changes go through the
//! worker's lock-free command channel.
#![allow(clippy::wildcard_imports)]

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
    /// Informational, not a fault: how to get the feature working.
    Neutral,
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
        bypass_hold: HoldBypass::default(),
        open_hold: Arc::default(),
        picker_open: false,
        show_appearance: false,
        show_systemwide_help: false,
        target_mode_ui: params_target_mode,
        // `build` starts it, so an instance without an editor has no thread.
        ipc: IpcClient::disabled(),
        action_notice: Arc::new(Mutex::new(None)),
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
mod appearance;
mod bypass;
mod controls;
mod footer;
mod graph;
mod panel;
mod state;
mod widgets;

use appearance::*;
use bypass::*;
use controls::*;
use footer::*;
use graph::*;
use panel::*;
pub(crate) use state::EditorState;
use widgets::*;

#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;
