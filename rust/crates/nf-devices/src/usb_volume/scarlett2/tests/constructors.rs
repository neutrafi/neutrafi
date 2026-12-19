//! Runtime checks of the const model constructors that build the Scarlett 2
//! table, so their field values are asserted rather than only baked in.

use super::*;

#[test]
fn plain_model_keeps_its_fields_and_defaults_the_flags_off() {
    let model = model(0x8203, "Scarlett 6i6 Gen2", 4, false);
    assert_eq!(model.product_id, 0x8203);
    assert_eq!(model.name, "Scarlett 6i6 Gen2");
    assert_eq!(model.outputs, 4);
    assert!(!model.sw_hw_switch);
    assert!(!model.read_only);
    assert!(!model.speaker_switching);
}

#[test]
fn speaker_switching_wrapper_only_changes_that_flag() {
    let plain = model(0x8215, "Scarlett 18i20 Gen3", 10, true);
    let locked = with_speaker_switching(model(0x8215, "Scarlett 18i20 Gen3", 10, true));
    assert!(locked.speaker_switching);
    assert_eq!(locked.product_id, plain.product_id);
    assert_eq!(locked.name, plain.name);
    assert_eq!(locked.outputs, plain.outputs);
    assert_eq!(locked.sw_hw_switch, plain.sw_hw_switch);
    assert_eq!(locked.read_only, plain.read_only);
}

#[test]
fn table_entries_carry_the_speaker_switching_flag_they_need() {
    let locked: Vec<&str> = MODELS
        .iter()
        .filter(|model| model.speaker_switching)
        .map(|model| model.name)
        .collect();
    assert_eq!(locked, vec!["Scarlett 18i8 Gen3", "Scarlett 18i20 Gen3"]);
}
