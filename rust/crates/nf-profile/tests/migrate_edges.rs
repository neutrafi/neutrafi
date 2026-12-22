//! The version gates of JSON documents through the public API.

use nf_profile::{migrate_json, migrate_value, ProfileError, SCHEMA_VERSION};
use serde_json::json;

#[test]
fn documents_from_a_newer_build_are_refused() {
    let mut value = json!({"schemaVersion": SCHEMA_VERSION + 1});
    assert!(matches!(
        migrate_value(&mut value, SCHEMA_VERSION + 1),
        Err(ProfileError::UnsupportedSchemaVersion { found, supported })
            if found == SCHEMA_VERSION + 1 && supported == SCHEMA_VERSION
    ));
}

#[test]
fn versions_without_a_migration_step_are_refused() {
    let mut value = json!({"schemaVersion": 0});
    assert!(matches!(
        migrate_value(&mut value, 0),
        Err(ProfileError::NoMigrationPath(0))
    ));
}

#[test]
fn a_non_object_document_cannot_be_stamped_with_a_version() {
    let mut value = json!([1, 2, 3]);
    assert!(matches!(
        migrate_value(&mut value, SCHEMA_VERSION),
        Err(ProfileError::InvalidKind(_))
    ));
}

#[test]
fn json_entry_point_needs_a_version_and_valid_json() {
    assert!(matches!(
        migrate_json("{}"),
        Err(ProfileError::MissingSchemaVersion)
    ));
    assert!(matches!(
        migrate_json("{not json"),
        Err(ProfileError::Json(_))
    ));
}
