use super::{Profile, ProfileError, SCHEMA_VERSION};
use serde_json::{json, Value};

/// Migration hook for older documents.
///
/// This build only knows schema version 1, so any older version has no path
/// yet. When the schema is bumped, add an arm that rewrites `value` to the next
/// version and increments the loop variable; [`Profile::from_value`] calls this
/// before deserialising.
pub fn migrate_value(value: &mut Value, from_version: u32) -> Result<(), ProfileError> {
    if from_version > SCHEMA_VERSION {
        return Err(ProfileError::UnsupportedSchemaVersion {
            found: from_version,
            supported: SCHEMA_VERSION,
        });
    }
    let mut version = from_version;
    while version < SCHEMA_VERSION {
        version = migrate_one_step(version, value)?;
    }
    let object = value
        .as_object_mut()
        .ok_or_else(|| ProfileError::InvalidKind("(not an object)".to_string()))?;
    object.insert("schemaVersion".to_string(), json!(SCHEMA_VERSION));
    Ok(())
}

/// Apply one version-to-version migration.
///
/// This is the single place to add a schema bump. It currently has no older
/// published formats to interpret, so every step returns an error instead of
/// guessing. A future version would rewrite `value` and return `version + 1`.
fn migrate_one_step(version: u32, _value: &mut Value) -> Result<u32, ProfileError> {
    Err(ProfileError::NoMigrationPath(version))
}

/// Migrate a JSON document to the current schema and return canonical JSON.
///
/// This is the public migration entry point used by import/export tooling. It
/// also validates the migrated document.
pub fn migrate_json(text: &str) -> Result<String, ProfileError> {
    let value: Value = serde_json::from_str(text)?;
    let version = value
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .ok_or(ProfileError::MissingSchemaVersion)?;
    let version = u32::try_from(version).unwrap_or(u32::MAX);
    let mut value = value;
    migrate_value(&mut value, version)?;
    let profile: Profile = serde_json::from_value(value)?;
    profile.to_json_pretty()
}
