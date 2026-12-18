//! Phone model compensation (scaffold).
//!
//! A phone used as the measurement mic is compensated by a table entry measured
//! against a calibrated mic at the same position. The shipped table is empty;
//! no approved-phone database is bundled. Without an approved entry a phone is
//! limited to the bass region.

use serde::{Deserialize, Serialize};

/// Version of the compensation table format.
pub const PHONE_COMPENSATION_SCHEMA_VERSION: u32 = 1;
/// Range for a phone without an approved compensation entry.
pub const UNCALIBRATED_PHONE_RANGE_HZ: (f64, f64) = (20.0, 350.0);
/// Range for a calibrated mic or an approved phone.
pub const CALIBRATED_RANGE_HZ: (f64, f64) = (20.0, 10_000.0);
/// Most points one entry may hold.
pub const MAX_PHONE_COMPENSATION_POINTS: usize = 1024;
/// Largest absolute response value accepted, in dB.
pub const MAX_PHONE_RESPONSE_DB: f64 = 40.0;

/// One measured point of a phone mic's response.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneResponsePoint {
    /// Frequency in Hz.
    pub hz: f64,
    /// Measured response in dB (the mic's response, not a correction).
    pub db: f64,
}

/// Compensation for one phone model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneCompensation {
    /// Platform model identifier, e.g. `iPhone15,2` or Android `Build.MODEL`.
    pub model_id: String,
    /// Name shown to the user.
    pub display_name: String,
    /// True once the owner approved this entry for full-range use.
    pub approved: bool,
    /// Measured response at strictly increasing frequencies.
    pub points: Vec<PhoneResponsePoint>,
}

impl PhoneCompensation {
    /// Correction in dB at `frequency_hz` (the negated response, interpolated
    /// linearly on a log-frequency axis). `None` outside the measured range.
    pub fn correction_db(&self, frequency_hz: f64) -> Option<f64> {
        let first = self.points.first()?;
        let last = self.points.last()?;
        if !frequency_hz.is_finite() || frequency_hz < first.hz || frequency_hz > last.hz {
            return None;
        }
        for pair in self.points.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if frequency_hz <= high.hz {
                let span = (high.hz / low.hz).ln();
                let t = if span > 0.0 {
                    (frequency_hz / low.hz).ln() / span
                } else {
                    0.0
                };
                return Some(-(low.db + t * (high.db - low.db)));
            }
        }
        Some(-last.db)
    }

    fn validate(&self) -> Result<(), PhoneCompensationError> {
        if self.model_id.trim().is_empty() {
            return Err(PhoneCompensationError::EmptyModelId);
        }
        if self.points.len() < 2 || self.points.len() > MAX_PHONE_COMPENSATION_POINTS {
            return Err(PhoneCompensationError::PointCount {
                model_id: self.model_id.clone(),
                count: self.points.len(),
            });
        }
        let mut previous_hz = 0.0;
        for point in &self.points {
            let valid = point.hz.is_finite()
                && point.hz > previous_hz
                && point.hz <= 24_000.0
                && point.db.is_finite()
                && point.db.abs() <= MAX_PHONE_RESPONSE_DB;
            if !valid {
                return Err(PhoneCompensationError::InvalidPoint {
                    model_id: self.model_id.clone(),
                    hz: point.hz,
                    db: point.db,
                });
            }
            previous_hz = point.hz;
        }
        Ok(())
    }
}

/// A table of phone compensation entries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneCompensationTable {
    /// Must equal [`PHONE_COMPENSATION_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Entries, one per model id.
    pub entries: Vec<PhoneCompensation>,
}

/// How a phone mic is used for a measurement.
#[derive(Clone, Debug, PartialEq)]
pub struct PhoneMicPlan<'a> {
    /// The approved entry used for compensation, if any.
    pub compensation: Option<&'a PhoneCompensation>,
    /// Design range in Hz.
    pub range_hz: (f64, f64),
}

impl PhoneCompensationTable {
    /// A table with no entries.
    pub fn empty() -> Self {
        Self {
            schema_version: PHONE_COMPENSATION_SCHEMA_VERSION,
            entries: Vec::new(),
        }
    }

    /// Parse and validate a table.
    pub fn from_json(text: &str) -> Result<Self, PhoneCompensationError> {
        let table: Self = serde_json::from_str(text)
            .map_err(|error| PhoneCompensationError::Json(error.to_string()))?;
        table.validate()?;
        Ok(table)
    }

    /// Check the schema version, unique model ids and every entry.
    pub fn validate(&self) -> Result<(), PhoneCompensationError> {
        if self.schema_version != PHONE_COMPENSATION_SCHEMA_VERSION {
            return Err(PhoneCompensationError::SchemaVersion(self.schema_version));
        }
        let mut seen: Vec<&str> = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            entry.validate()?;
            if seen.contains(&entry.model_id.as_str()) {
                return Err(PhoneCompensationError::DuplicateModelId(
                    entry.model_id.clone(),
                ));
            }
            seen.push(entry.model_id.as_str());
        }
        Ok(())
    }

    /// The entry for `model_id`, approved or not.
    pub fn lookup(&self, model_id: &str) -> Option<&PhoneCompensation> {
        self.entries.iter().find(|entry| entry.model_id == model_id)
    }

    /// Compensation and range for a phone. Only an approved entry unlocks the
    /// full range; anything else falls back to the bass region.
    pub fn plan_for(&self, model_id: Option<&str>) -> PhoneMicPlan<'_> {
        match model_id
            .and_then(|id| self.lookup(id))
            .filter(|entry| entry.approved)
        {
            Some(entry) => PhoneMicPlan {
                compensation: Some(entry),
                range_hz: CALIBRATED_RANGE_HZ,
            },
            None => PhoneMicPlan {
                compensation: None,
                range_hz: UNCALIBRATED_PHONE_RANGE_HZ,
            },
        }
    }
}

/// The compensation table built into the app. Currently empty.
pub fn shipped_table() -> PhoneCompensationTable {
    PhoneCompensationTable::empty()
}

/// Errors from parsing or validating a compensation table.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PhoneCompensationError {
    #[error("phone compensation table is not valid JSON: {0}")]
    Json(String),
    #[error("unsupported phone compensation schema version {0}")]
    SchemaVersion(u32),
    #[error("phone model id must not be empty")]
    EmptyModelId,
    #[error("phone model `{0}` appears twice")]
    DuplicateModelId(String),
    #[error("phone model `{model_id}` needs 2 to 1024 points (got {count})")]
    PointCount { model_id: String, count: usize },
    #[error("phone model `{model_id}` has an invalid point ({hz} Hz, {db} dB)")]
    InvalidPoint { model_id: String, hz: f64, db: f64 },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use nf_test_support::env_cases;
    use proptest::prelude::*;

    fn entry(model_id: &str, approved: bool) -> PhoneCompensation {
        PhoneCompensation {
            model_id: model_id.to_string(),
            display_name: "Test phone".to_string(),
            approved,
            points: vec![
                PhoneResponsePoint { hz: 20.0, db: -6.0 },
                PhoneResponsePoint {
                    hz: 1_000.0,
                    db: 0.0,
                },
                PhoneResponsePoint {
                    hz: 10_000.0,
                    db: 4.0,
                },
            ],
        }
    }

    fn table(entries: Vec<PhoneCompensation>) -> PhoneCompensationTable {
        PhoneCompensationTable {
            schema_version: PHONE_COMPENSATION_SCHEMA_VERSION,
            entries,
        }
    }

    #[test]
    fn shipped_table_is_empty() {
        let shipped = shipped_table();
        assert!(shipped.entries.is_empty());
        assert!(shipped.validate().is_ok());
    }

    #[test]
    fn unknown_phone_is_limited_to_the_bass_region() {
        let shipped = shipped_table();
        let plan = shipped.plan_for(Some("iPhone15,2"));
        assert_eq!(plan.compensation, None);
        assert_eq!(plan.range_hz, UNCALIBRATED_PHONE_RANGE_HZ);
        assert_eq!(
            shipped_table().plan_for(None).range_hz,
            UNCALIBRATED_PHONE_RANGE_HZ
        );
    }

    #[test]
    fn approved_phone_gets_full_range_and_compensation() {
        let table = table(vec![entry("iPhone15,2", true)]);
        let plan = table.plan_for(Some("iPhone15,2"));
        assert_eq!(plan.range_hz, CALIBRATED_RANGE_HZ);
        let compensation = plan.compensation.expect("approved entry");
        assert_eq!(compensation.correction_db(1_000.0), Some(0.0));
        assert_eq!(compensation.correction_db(20.0), Some(6.0));
        assert_eq!(compensation.correction_db(10_000.0), Some(-4.0));
        let mid = compensation.correction_db(100.0).expect("inside range");
        // 100 Hz sits ln(5)/ln(50) of the way from 20 Hz to 1 kHz on a log axis.
        let t = (100.0f64 / 20.0).ln() / (1_000.0f64 / 20.0).ln();
        assert!((mid - (6.0 - 6.0 * t)).abs() < 1e-12);
        assert_eq!(compensation.correction_db(19.0), None);
        assert_eq!(compensation.correction_db(12_000.0), None);
    }

    #[test]
    fn unapproved_phone_falls_back_but_can_be_looked_up() {
        let table = table(vec![entry("Pixel 8", false)]);
        assert!(table.lookup("Pixel 8").is_some());
        let plan = table.plan_for(Some("Pixel 8"));
        assert_eq!(plan.compensation, None);
        assert_eq!(plan.range_hz, UNCALIBRATED_PHONE_RANGE_HZ);
    }

    #[test]
    fn json_round_trip_and_validation() {
        let original = table(vec![entry("iPhone15,2", true)]);
        let json = serde_json::to_string(&original).expect("serialize");
        assert!(json.contains("\"schemaVersion\":1"), "{json}");
        assert!(json.contains("\"modelId\""), "{json}");
        assert_eq!(PhoneCompensationTable::from_json(&json), Ok(original));

        assert!(matches!(
            PhoneCompensationTable::from_json("{"),
            Err(PhoneCompensationError::Json(_))
        ));
        let mut wrong_version = table(Vec::new());
        wrong_version.schema_version = 2;
        assert_eq!(
            wrong_version.validate(),
            Err(PhoneCompensationError::SchemaVersion(2))
        );
        assert_eq!(
            table(vec![entry("A", true), entry("A", false)]).validate(),
            Err(PhoneCompensationError::DuplicateModelId("A".to_string()))
        );
        assert_eq!(
            table(vec![entry("  ", true)]).validate(),
            Err(PhoneCompensationError::EmptyModelId)
        );
        let mut one_point = entry("A", true);
        one_point.points.truncate(1);
        assert!(matches!(
            table(vec![one_point]).validate(),
            Err(PhoneCompensationError::PointCount { count: 1, .. })
        ));
        let mut unsorted = entry("A", true);
        unsorted.points.swap(0, 1);
        assert!(matches!(
            table(vec![unsorted]).validate(),
            Err(PhoneCompensationError::InvalidPoint { .. })
        ));
        let mut too_loud = entry("A", true);
        too_loud.points[1].db = 41.0;
        assert!(matches!(
            table(vec![too_loud]).validate(),
            Err(PhoneCompensationError::InvalidPoint { .. })
        ));
    }

    fn valid_table_json() -> String {
        serde_json::to_string(&table(vec![entry("iPhone15,2", true)])).expect("table JSON")
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn from_json_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
            let text = String::from_utf8_lossy(&bytes);
            let _ = PhoneCompensationTable::from_json(&text);
        }

        #[test]
        fn from_json_never_panics_on_random_json(value in json_value(3)) {
            let _ = PhoneCompensationTable::from_json(&value.to_string());
        }

        #[test]
        fn from_json_never_panics_on_mutated_table(text in mutated_text(valid_table_json())) {
            let _ = PhoneCompensationTable::from_json(&text);
        }

        #[test]
        fn from_json_never_panics_on_mutated_table_fields(seed in prop::collection::vec(any::<u8>(), 0..64)) {
            let mut value: serde_json::Value =
                serde_json::from_str(&valid_table_json()).expect("phone table JSON");
            mutate_json_value(&mut value, &seed);
            let _ = PhoneCompensationTable::from_json(&value.to_string());
        }
    }
}
