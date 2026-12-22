use super::*;

#[test]
fn a_phone_is_listed_and_forgotten_while_remote_is_off() {
    let (root, _) = temp_store();
    let dir = root.join("remote");
    let store = nf_remote_server::store::DeviceStore::open(&dir).unwrap();
    let phone = store.add("Pixel 8", "token-of-the-pixel").unwrap();
    store.add("Tablet", "token-of-the-tablet").unwrap();

    let labels = || {
        let paired = paired_devices(None, &dir).unwrap().devices;
        assert!(paired.iter().all(|entry| !entry.connected));
        paired
            .into_iter()
            .map(|entry| entry.device.label)
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(), ["Pixel 8", "Tablet"]);
    forget_device(None, &dir, &phone.id).unwrap();
    assert_eq!(labels(), ["Tablet"]);
    let _ = fs::remove_dir_all(root);
}
