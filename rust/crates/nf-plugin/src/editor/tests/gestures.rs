//! Clicks and drags in the editor, and what they send.

use super::*;

/// Runs frames against one egui context with a simulated pointer.
struct Pointer {
    ctx: egui::Context,
    time: f64,
}

impl Pointer {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            time: 0.0,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>, mut draw: impl FnMut(&mut egui::Ui)) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 480.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        self.ctx
            .run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| draw(ui));
            })
            .drop_without_applying_deltas();
    }
}

fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn opening_the_profile_picker_asks_for_a_fresh_profile_list() {
    let (mut state, commands) = test_state();
    let snapshot = EditorSnapshot::for_sample_rate(48_000);
    let theme = Theme::resolve(state.appearance);
    let dummy = DummyGui;
    let setter = ParamSetter::new(&dummy);
    let mut pointer = Pointer::new();
    // Compact header: the brand mark, then the picker.
    let picker = Pos2::new(90.0, 18.0);
    let mut draw = |ui: &mut egui::Ui| {
        draw_header(ui, &mut state, &setter, &snapshot, &theme, true, 36.0);
    };
    pointer.frame(vec![egui::Event::PointerMoved(picker)], &mut draw);
    assert!(!commands.has_pending(), "nothing is open yet");
    pointer.frame(vec![button(picker, true)], &mut draw);
    pointer.frame(vec![button(picker, false)], &mut draw);
    pointer.frame(Vec::new(), &mut draw);
    assert!(commands.has_pending());
    assert!(!commands.has_pending(), "asked more than once");
}
