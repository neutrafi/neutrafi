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

    // Same-version compatibility migration: early room saves mirrored the
    // designed bands into `eq.userEq`. Bands explicitly tagged as room /
    // headphone correction are moved to the dedicated `correction` field.
    // Untagged user EQ is never touched.
    migrate_tagged_correction_bands(value);
    Ok(())
}

/// Move correction-tagged bands out of `eq.userEq` into `correction.bands`.
///
/// This is intentionally conservative: only bands carrying an explicit
/// `source`/`origin`/`tag` of `room`, `headphone` or `correction` (or a
/// `"correction": true` marker) move. Old mirrors written before tagging was
/// introduced are indistinguishable from user edits, so they stay in
/// `eq.userEq`, which a profile no longer reads.
fn migrate_tagged_correction_bands(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };

    // Read-only phase: identify the correction mode and snapshot the user EQ
    // metadata we need before mutating either object.
    let (mode, kind) = {
        let Some(correction) = object.get("correction").and_then(Value::as_object) else {
            return;
        };
        (
            correction
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            correction
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("parametric")
                .to_string(),
        )
    };
    if mode != "room" && mode != "headphone" {
        return;
    }
    if mode == "headphone" && kind != "parametric" {
        // Graphic/response imports keep their response points; adding biquad
        // bands would violate the document's consistency rules.
        return;
    }

    let (bands, user_preamp, graphic_flat) = {
        let Some(eq) = object.get("eq") else {
            return;
        };
        let Some(user_eq) = eq.get("userEq").and_then(Value::as_object) else {
            return;
        };
        let Some(bands) = user_eq
            .get("parametric")
            .and_then(|parametric| parametric.get("bands"))
            .and_then(Value::as_array)
        else {
            return;
        };
        let user_preamp = user_eq
            .get("preampDb")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let graphic_flat = user_eq
            .get("graphic")
            .and_then(|graphic| graphic.get("bandsDb"))
            .and_then(Value::as_array)
            .map(|gains| {
                gains
                    .iter()
                    .all(|gain| gain.as_f64().map(f64::abs).unwrap_or(0.0) < 0.001)
            })
            .unwrap_or(true);
        (bands.clone(), user_preamp, graphic_flat)
    };

    let mut kept = Vec::with_capacity(bands.len());
    let mut moved = Vec::new();
    for mut band in bands {
        if band_is_correction_tagged(&band) {
            strip_correction_tag(&mut band);
            moved.push(band);
        } else {
            kept.push(band);
        }
    }
    if moved.is_empty() {
        return;
    }
    let move_preamp = graphic_flat && kept.is_empty() && user_preamp < -0.0001;

    // Write phase 1: append the tagged bands to the dedicated correction field.
    {
        let Some(correction) = object.get_mut("correction").and_then(Value::as_object_mut) else {
            return;
        };
        let destination = correction
            .entry("bands")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(destination_bands) = destination.as_array_mut() {
            destination_bands.extend(moved);
        }
        if move_preamp {
            let current = correction
                .get("preampDb")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            correction.insert("preampDb".to_string(), json!(current.min(user_preamp)));
        }
    }

    // Write phase 2: remove the moved bands from the user EQ (and move the
    // mirrored preamp only when the whole user EQ was the mirror).
    {
        let Some(eq) = object.get_mut("eq") else {
            return;
        };
        let Some(user_eq) = eq.get_mut("userEq").and_then(Value::as_object_mut) else {
            return;
        };
        if let Some(parametric) = user_eq.get_mut("parametric").and_then(Value::as_object_mut) {
            parametric.insert("bands".to_string(), Value::Array(kept));
        }
        if move_preamp {
            user_eq.insert("preampDb".to_string(), json!(0.0));
        }
    }
}

fn band_is_correction_tagged(band: &Value) -> bool {
    let Some(object) = band.as_object() else {
        return false;
    };
    if object
        .get("correction")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return true;
    }
    for key in ["source", "origin", "tag", "correctionSource"] {
        if let Some(value) = object.get(key).and_then(Value::as_str) {
            let value = value.trim().to_ascii_lowercase();
            if matches!(
                value.as_str(),
                "room" | "headphone" | "correction" | "correction.stage"
            ) {
                return true;
            }
        }
    }
    false
}

fn strip_correction_tag(band: &mut Value) {
    if let Some(object) = band.as_object_mut() {
        for key in ["source", "origin", "tag", "correctionSource", "correction"] {
            object.remove(key);
        }
    }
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
