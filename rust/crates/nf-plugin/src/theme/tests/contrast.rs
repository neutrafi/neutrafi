//! Contrast nudging: a colour that already meets the minimum is returned as
//! it is, a colour that does not is moved away from the reference, and a
//! minimum no colour can reach gives up after a bounded number of steps.

use egui::Color32;

use crate::theme::color::{contrast, ensure_contrast, luminance};

#[test]
fn a_colour_that_already_meets_the_minimum_is_unchanged() {
    let text = Color32::from_gray(10);
    let background = Color32::WHITE;

    assert_eq!(ensure_contrast(text, background, 4.5), text);
}

#[test]
fn a_light_reference_darkens_a_colour_until_it_has_enough_contrast() {
    let start = Color32::from_gray(200);
    let background = Color32::WHITE;
    assert!(
        contrast(start, background) < 3.0,
        "test setup: start must be too low"
    );

    let result = ensure_contrast(start, background, 3.0);

    assert!(contrast(result, background) >= 3.0);
    assert!(
        luminance(result) < luminance(start),
        "darker, away from white"
    );
}

#[test]
fn a_dark_reference_lightens_a_colour_until_it_has_enough_contrast() {
    let start = Color32::from_gray(50);
    let background = Color32::BLACK;
    assert!(
        contrast(start, background) < 3.0,
        "test setup: start must be too low"
    );

    let result = ensure_contrast(start, background, 3.0);

    assert!(contrast(result, background) >= 3.0);
    assert!(
        luminance(result) > luminance(start),
        "lighter, away from black"
    );
}

#[test]
fn an_unreachable_minimum_gives_up_after_bounded_steps_and_moves_away() {
    // The largest possible WCAG contrast is 21:1, so 30:1 can never be met.
    let start = Color32::from_gray(200);
    let background = Color32::WHITE;

    let result = ensure_contrast(start, background, 30.0);

    assert!(contrast(result, background) < 30.0);
    assert!(luminance(result) < luminance(start));
    assert!(
        result.r() < start.r(),
        "stopped after a bounded number of steps"
    );
}
