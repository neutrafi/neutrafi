//! Correction state: the JSON document stored in the plugin state.
//!
//! The plugin deliberately has no "load from path" parameter. A correction is
//! a portable JSON value stored with the host state, so a session reopens on
//! another machine without sidecar files. Two shapes are accepted:
//!
//! * the Neutrafi document written by this plugin
//!   (`{"schemaVersion":1,"kind":"neutrafi.correction","eq":{...}}`), and
//! * a bare `nf_eq::GlobalEq` JSON object, for hand-edited or imported files.
//!
//! Everything in this module runs on the control thread. The audio thread only
//! ever sees a fully compiled [`CorrectionBank`].

use serde::{Deserialize, Serialize};

use crate::processor::CorrectionBank;
use nf_eq::GlobalEq;

/// `kind` marker for the versioned correction document.
pub const CORRECTION_KIND: &str = "neutrafi.correction";
/// Current correction document schema version.
pub const CORRECTION_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum CorrectionError {
    #[error("correction JSON is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("correction filter set is invalid: {0}")]
    Eq(#[from] nf_eq::EqError),
    #[error("unsupported correction kind '{0}' (expected '{CORRECTION_KIND}')")]
    UnsupportedKind(String),
    #[error("unsupported correction schema version {0} (expected {CORRECTION_SCHEMA_VERSION})")]
    UnsupportedSchema(u32),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CorrectionDocument {
    schema_version: u32,
    kind: String,
    eq: GlobalEq,
}

/// The state stored for a new instance: a flat, valid `nf-eq` configuration.
pub fn default_correction_json() -> String {
    let document = CorrectionDocument {
        schema_version: CORRECTION_SCHEMA_VERSION,
        kind: CORRECTION_KIND.to_owned(),
        eq: GlobalEq::default(),
    };
    serde_json::to_string(&document).expect("the default correction document serialises")
}

/// Parse a stored correction document into an `nf-eq` configuration.
pub fn parse_correction_json(json: &str) -> Result<GlobalEq, CorrectionError> {
    let value: serde_json::Value = serde_json::from_str(json)?;

    if value.get("kind").is_some() || value.get("eq").is_some() {
        let document: CorrectionDocument = serde_json::from_value(value)?;
        if document.kind != CORRECTION_KIND {
            return Err(CorrectionError::UnsupportedKind(document.kind));
        }
        if document.schema_version != CORRECTION_SCHEMA_VERSION {
            return Err(CorrectionError::UnsupportedSchema(document.schema_version));
        }
        document.eq.validate()?;
        Ok(document.eq)
    } else {
        // Bare `GlobalEq` documents are accepted for hand-edited files and for
        // files exported by other parts of Neutrafi.
        let eq: GlobalEq = serde_json::from_value(value)?;
        eq.validate()?;
        Ok(eq)
    }
}

/// Parse and compile a correction for a sample rate.
pub fn compile_correction_json(
    sample_rate: u32,
    json: &str,
) -> Result<CorrectionBank, CorrectionError> {
    let settings = parse_correction_json(json)?;
    Ok(CorrectionBank::from_settings(sample_rate, &settings)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_document_is_flat_and_round_trips() {
        let json = default_correction_json();
        let eq = parse_correction_json(&json).expect("default document parses");
        assert!(eq.is_flat());
        assert!(eq.validate().is_ok());

        let bank = compile_correction_json(48_000, &json).expect("default compiles");
        assert!(bank.is_flat());
        assert_eq!(bank.stage_count(), 0);
    }

    #[test]
    fn bare_global_eq_is_accepted() {
        let eq = GlobalEq {
            preamp_db: -6.0,
            ..GlobalEq::default()
        };
        let json = serde_json::to_string(&eq).expect("serialises");
        let parsed = parse_correction_json(&json).expect("bare GlobalEq parses");
        assert_eq!(parsed, eq);
    }

    #[test]
    fn wrong_kind_and_schema_are_rejected() {
        let json = r#"{"schemaVersion":1,"kind":"something.else","eq":{"enabled":true,"preampDb":0,"graphic":{"enabled":true,"bandsDb":[0,0,0,0,0,0,0,0,0,0]},"parametric":{"enabled":true,"bands":[]}}}"#;
        assert!(matches!(
            parse_correction_json(json),
            Err(CorrectionError::UnsupportedKind(_))
        ));

        let json = json.replace(
            r#""kind":"something.else""#,
            r#""kind":"neutrafi.correction""#,
        );
        let json = json.replace(r#""schemaVersion":1"#, r#""schemaVersion":99"#);
        assert!(matches!(
            parse_correction_json(&json),
            Err(CorrectionError::UnsupportedSchema(99))
        ));
    }

    #[test]
    fn malformed_json_and_invalid_filters_are_rejected() {
        assert!(matches!(
            parse_correction_json("not json"),
            Err(CorrectionError::Json(_))
        ));

        let json = r#"{"enabled":true,"preampDb":0,"graphic":{"enabled":true,"bandsDb":[0,0,0]},"parametric":{"enabled":true,"bands":[]}}"#;
        assert!(matches!(
            parse_correction_json(json),
            Err(CorrectionError::Eq(
                nf_eq::EqError::InvalidGraphicBandCount(3)
            ))
        ));
    }
}
