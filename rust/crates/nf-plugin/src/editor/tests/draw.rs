//! Headless drawing helpers for the editor tests: run one egui frame and
//! read back the text it painted.

use super::*;

/// Run one frame of `draw` inside a `width` x `height` viewport and return the
/// text labels it painted, in paint order.
pub(super) fn drawn_texts(
    width: f32,
    height: f32,
    draw: impl FnOnce(&mut egui::Ui),
) -> Vec<String> {
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
        ..Default::default()
    };
    let mut draw = Some(draw);
    let output = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if let Some(draw) = draw.take() {
                    draw(ui);
                }
            });
    });
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_texts(&clipped.shape, &mut texts);
    }
    output.drop_without_applying_deltas();
    texts
}

/// Like [`drawn_texts`], but runs two frames and reads the second. egui lays
/// out a new window on its first frame and shows its contents from the next.
pub(super) fn settled_texts(
    width: f32,
    height: f32,
    mut draw: impl FnMut(&mut egui::Ui),
) -> Vec<String> {
    let ctx = egui::Context::default();
    let mut texts = Vec::new();
    for _ in 0..2 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| draw(ui));
        });
        texts.clear();
        for clipped in &output.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        output.drop_without_applying_deltas();
    }
    texts
}

fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_texts(shape, out);
            }
        }
        _ => {}
    }
}
