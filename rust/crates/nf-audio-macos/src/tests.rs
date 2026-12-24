use super::*;

#[test]
fn exclusion_list_is_normalised_and_sorted() {
    let _turn = shim::double::turn();
    set_excluded_bundles(vec![
        "  COM.Cockos.REAPER ".to_string(),
        String::new(),
        "com.ableton.live".to_string(),
        "com.cockos.reaper".to_string(),
    ]);
    assert_eq!(
        excluded_bundles(),
        vec!["com.ableton.live", "com.cockos.reaper"]
    );
    set_excluded_bundles(Vec::<String>::new());
    assert!(excluded_bundles().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn tap_description_accepts_excluded_process_objects_without_starting_a_tap() {
    if !exclusions_supported() {
        eprintln!("skipping: process taps need macOS 14.4");
        return;
    }
    probe_tap_description(&[1, 2, 3]).expect("tap description probe");
}

#[cfg(target_os = "macos")]
#[test]
fn process_listing_and_exclusion_capability_agree() {
    assert_eq!(
        exclusions_supported(),
        nf_devices::platform_backend()
            .process_capability()
            .exclusions
    );
}
