//! The `row` constructor that fills the device table, called at run time so
//! its fields are checked directly.

use super::*;

#[test]
fn row_stores_vendor_product_and_family_unchanged() {
    let audient = row(AUDIENT, 0x0002, Family::AudientId { confirmed: true });
    assert_eq!(audient.vendor_id, 0x2708);
    assert_eq!(audient.product_id, 0x0002);
    assert_eq!(audient.family, Family::AudientId { confirmed: true });

    let scarlett = row(FOCUSRITE, 0x8001, Family::Scarlett1);
    assert_eq!(scarlett.vendor_id, FOCUSRITE);
    assert_eq!(scarlett.family, Family::Scarlett1);
}

#[test]
fn vendor_constants_match_their_usb_ids() {
    assert_eq!(AUDIENT, 0x2708);
    assert_eq!(FOCUSRITE, 0x1235);
    assert_eq!(PRESONUS, 0x194f);
}
