//! A duplicated room profile has room files of its own.

use super::restore::{folder_content, refined_room};
use super::*;
use crate::profile_commands::{create_profile_blocking, delete_profile_blocking};

const FLAT: RoomTargetPreset = RoomTargetPreset::StudioFlat;
const SMALL: RoomTargetPreset = RoomTargetPreset::CinemaSmall;

/// `profile` under another id, as Duplicate makes it.
fn duplicate_of(profile: &Profile, id: &str) -> Profile {
    Profile {
        id: id.to_string(),
        name: format!("{id} name"),
        ..profile.clone()
    }
}

fn duplicate(temp: &TempDir, store: &ProfileStore, profile: &Profile, id: &str) -> Profile {
    create_profile_blocking(store, Some(&temp.path), &duplicate_of(profile, id)).expect("duplicate")
}

fn apply(temp: &TempDir, store: &ProfileStore, id: &str, preset: RoomTargetPreset) {
    let target = RoomTargetSpec {
        preset,
        ..RoomTargetSpec::default()
    };
    apply_target_blocking(&temp.path, store, id, target).expect("apply target");
}

/// The document and the room files of a profile.
fn all_of(
    temp: &TempDir,
    store: &ProfileStore,
    id: &str,
) -> (Profile, std::collections::BTreeMap<PathBuf, Vec<u8>>) {
    let files = folder_content(&temp.path.join("room").join(id));
    (store.get(id).expect("profile"), files)
}

/// The profile opens from its own folder, and the file is the one it names.
fn assert_own_room(temp: &TempDir, store: &ProfileStore, id: &str) {
    let profile = store.get(id).expect("profile");
    let room = room_ref_of(&profile).expect("room");
    assert_eq!(room.profile_id, id);
    assert_eq!(room.path, format!("room/{id}/profile.json"));
    assert_eq!(profile.provenance[0].source, room.path);
    let bytes = fs::read(temp.path.join(&room.path)).expect("room file");
    assert_eq!(room.sha256, sha256_hex(&bytes));
    let room_profile = RoomProfile::load(temp.path.join(&room.path)).expect("room profile");
    assert_eq!(room_profile.id, id);
    let ir = temp.path.join("room").join(id);
    let ir = ir.join(&room_profile.measurements[0].ir.path);
    assert!(ir.is_file(), "the recordings are copied");
    load_design_input(&temp.path, &profile).expect("opens");
}

#[test]
fn a_change_to_a_duplicate_or_its_original_never_reaches_the_other() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let (refined, _) = refined_room(&temp, &store);
    let id = refined.profile.id.as_str();
    let original = all_of(&temp, &store, id);
    duplicate(&temp, &store, &refined.profile, "copy");
    assert_own_room(&temp, &store, "copy");

    // A target, a refine and "Keep previous filter" on the copy.
    apply(&temp, &store, "copy", SMALL);
    save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        save_request("Den", Some("copy")),
    )
    .expect("refine the copy");
    restore_profile_blocking(&temp.path, &store, "copy", "previous").expect("keep previous");
    assert_own_room(&temp, &store, "copy");
    assert!(
        all_of(&temp, &store, id) == original,
        "the original changed"
    );

    // The same on the original.
    let copy = all_of(&temp, &store, "copy");
    apply(&temp, &store, id, SMALL);
    restore_profile_blocking(&temp.path, &store, id, "previous").expect("keep previous");
    assert_own_room(&temp, &store, id);
    assert!(all_of(&temp, &store, "copy") == copy, "the copy changed");
}

#[test]
fn deleting_the_original_or_the_duplicate_keeps_the_other() {
    for (deleted, kept) in [("room-den", "copy"), ("copy", "room-den")] {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        let (refined, _) = refined_room(&temp, &store);
        duplicate(&temp, &store, &refined.profile, "copy");
        delete_profile_blocking(&store, Some(&temp.path), deleted).expect("delete");
        assert!(!temp.path.join("room").join(deleted).exists(), "{deleted}");
        assert_own_room(&temp, &store, kept);
        apply(&temp, &store, kept, FLAT);
        assert_own_room(&temp, &store, kept);
    }
}

#[test]
fn a_room_folder_stays_while_another_profile_names_it() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let (refined, live) = refined_room(&temp, &store);
    let id = refined.profile.id.as_str();
    // An imported document keeps the path it came with.
    let reader = duplicate_of(&refined.profile, "imported");
    store.save(&reader).expect("save");
    let files = folder_content(&live);

    delete_profile_blocking(&store, Some(&temp.path), id).expect("delete");
    assert!(folder_content(&live) == files, "the shared folder changed");
    load_design_input(&temp.path, &reader).expect("still opens");
    let versions = temp.path.join("room").join(format!("{id}.previous"));
    assert!(!versions.exists(), "only the deleted profile had versions");
}

#[test]
fn deleting_a_damaged_profile_never_leaves_the_room_folder() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let (refined, live) = refined_room(&temp, &store);
    let id = refined.profile.id.as_str();
    duplicate(&temp, &store, &refined.profile, "copy");
    let files = folder_content(&temp.path);
    let version = format!("{id}.previous");
    let absolute = live.to_string_lossy();
    for wrong in [
        "",
        ".",
        "..",
        "../profiles",
        "copy/../copy",
        &version,
        &absolute,
    ] {
        delete_profile_blocking(&store, Some(&temp.path), wrong).expect_err(wrong);
        assert!(
            folder_content(&temp.path) == files,
            "`{wrong}` removed files"
        );
    }

    fs::write(temp.path.join("profiles").join(format!("{id}.json")), b"{").expect("damage");
    delete_profile_blocking(&store, Some(&temp.path), id).expect("delete");
    assert!(!live.exists());
    assert_own_room(&temp, &store, "copy");
}

#[test]
fn a_delete_waits_for_a_save_of_the_same_room() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let (refined, live) = refined_room(&temp, &store);
    let id = refined.profile.id.clone();
    let staged = StagedRoom::new(&temp.path, &id).expect("staging");
    copy_dir_all(&live, &staged.dir).expect("next version");
    let delete = {
        let (store, app_data, id) = (store.clone(), temp.path.clone(), id.clone());
        std::thread::spawn(move || delete_profile_blocking(&store, Some(&app_data), &id))
    };
    std::thread::sleep(std::time::Duration::from_millis(100));
    store.get(&id).expect("not deleted during the save");
    staged
        .install(&store, &refined.profile, |error| {
            RoomCommandError::internal(error.to_string())
        })
        .expect("install");
    delete.join().expect("thread").expect("delete");
    assert!(store.get(&id).is_err(), "the save brought the profile back");
    assert!(!live.exists());
}

#[test]
fn a_duplicate_without_its_own_files_is_not_kept() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let (refined, _) = refined_room(&temp, &store);
    fs::write(temp.path.join("room/copy.staging"), b"not a folder").expect("block staging");
    let copy = duplicate_of(&refined.profile, "copy");
    let error = create_profile_blocking(&store, Some(&temp.path), &copy).expect_err("blocked");
    assert_eq!(error.code, "io");
    assert!(store.get("copy").is_err());
    assert_own_room(&temp, &store, &refined.profile.id);
}

#[test]
fn a_document_that_names_no_room_folder_copies_nothing() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let (refined, _) = refined_room(&temp, &store);
    for (other, path) in [
        (".", "room/./profile.json"),
        ("gone", "room/gone/profile.json"),
        ("room-den", "sound/profile.json"),
    ] {
        let mut imported = duplicate_of(&refined.profile, "imported");
        let Correction::Room(room) = &mut imported.correction else {
            panic!("expected room correction");
        };
        room.profile_id = other.to_string();
        room.path = path.to_string();
        let created = create_profile_blocking(&store, Some(&temp.path), &imported).expect("import");
        assert_eq!(created, imported, "{path}");
        assert!(!temp.path.join("room/imported").exists(), "{path}");
        store.delete("imported").expect("delete");
    }
}
