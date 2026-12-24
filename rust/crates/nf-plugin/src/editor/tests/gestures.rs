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

    /// Press at `from`, move to `to` over ten frames, and let go.
    fn drag(&mut self, from: Pos2, to: Pos2, mut draw: impl FnMut(&mut egui::Ui)) {
        self.frame(vec![egui::Event::PointerMoved(from)], &mut draw);
        self.frame(vec![button(from, true)], &mut draw);
        for step in 1..=10 {
            let position = from + (to - from) * (step as f32 / 10.0);
            self.frame(vec![egui::Event::PointerMoved(position)], &mut draw);
        }
        self.frame(vec![button(to, false)], &mut draw);
        self.frame(Vec::new(), &mut draw);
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

fn assert_one_gesture(edits: &[HostEdit], what: &str) {
    let begins = edits.iter().filter(|e| **e == HostEdit::Begin).count();
    let ends = edits.iter().filter(|e| **e == HostEdit::End).count();
    assert_eq!((begins, ends), (1, 1), "{what}: {edits:?}");
    assert_eq!(edits.first(), Some(&HostEdit::Begin), "{what}");
    assert_eq!(edits.last(), Some(&HostEdit::End), "{what}");
    assert!(edits.len() > 4, "{what} moved the value: {edits:?}");
}

#[test]
fn the_target_picker_does_nothing_for_a_room_profile() {
    let picker = Pos2::new(90.0, 10.0);
    let option = Pos2::new(90.0, 55.0);
    for room in [false, true] {
        let (mut state, _commands) = test_state();
        let host = RecordingGui::default();
        let setter = ParamSetter::new(&host);
        let theme = Theme::resolve(state.appearance);
        let snapshot = EditorSnapshot {
            room,
            ..EditorSnapshot::default()
        };
        let mut pointer = Pointer::new();
        for click in [picker, option] {
            pointer.drag(click, click, |ui| {
                draw_target_column(ui, &mut state, &setter, &snapshot, &theme);
            });
        }
        let edits = host.edits();
        assert_eq!(edits.is_empty(), room, "room {room}: {edits:?}");
    }
}

#[test]
fn dragging_a_slider_is_one_host_gesture() {
    let (state, _commands) = test_state();
    let host = RecordingGui::default();
    let setter = ParamSetter::new(&host);
    // Label, then the rail: 42 pt label, 6 pt gap.
    Pointer::new().drag(Pos2::new(60.0, 10.0), Pos2::new(140.0, 10.0), |ui| {
        param_slider(
            ui,
            &setter,
            &state.params.dry_wet,
            "Strength",
            0.0..=100.0,
            " %",
        );
    });
    assert_one_gesture(&host.edits(), "slider");
}

#[test]
fn dragging_the_output_knob_is_one_host_gesture() {
    let (state, _commands) = test_state();
    let theme = Theme::resolve(state.appearance);
    let host = RecordingGui::default();
    let setter = ParamSetter::new(&host);
    Pointer::new().drag(Pos2::new(20.0, 20.0), Pos2::new(20.0, 90.0), |ui| {
        output_knob(ui, &state, &setter, &theme, false);
    });
    assert_one_gesture(&host.edits(), "knob");
}

#[test]
fn closing_the_window_ends_a_hold_that_is_still_open() {
    use HostEdit::{Begin, End, Set};

    let engage = [Begin, Set(1.0), End];
    let release = [Begin, Set(0.0), End];
    let on = Pos2::new(20.0, 10.0);
    // A short hold ends with the window. One past 600 ms has latched and stays.
    let cases: [(usize, &[HostEdit]); 2] = [(5, &release), (60, &[])];
    for (frames, at_close) in cases {
        let (mut state, _commands) = test_state();
        let host = RecordingGui::default();
        let gui = GuiContext::new(Arc::new(host.clone()));
        let setter = gui.param_setter();
        let mut window = Pointer::new();
        open_hold_control(&mut state, &window.ctx, gui.clone());
        let mut draw = |ui: &mut egui::Ui| {
            let hold = ui.button("Hold to bypass");
            drive_hold_bypass(ui, &mut state, &setter, &hold);
        };
        window.frame(vec![egui::Event::PointerMoved(on)], &mut draw);
        window.frame(vec![button(on, true)], &mut draw);
        for _ in 0..frames {
            window.frame(Vec::new(), &mut draw);
        }
        assert_eq!(host.edits(), engage, "{frames} frames");

        drop(window);
        assert_eq!(host.edits()[engage.len()..], *at_close, "{frames} frames");
        // The next window does not find the button pressed.
        open_hold_control(&mut state, &egui::Context::default(), gui.clone());
        assert_eq!(state.held_bypass, at_close.is_empty(), "{frames} frames");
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
