use super::{validate_sha256, ProfileError, TargetRef};
use nf_eq::GlobalEq;
use serde::{Deserialize, Serialize};

/// EQ stage: the preference target plus the user's own EQ.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileEq {
    /// Preference target reference.
    pub target: TargetRef,
    /// User EQ, using the existing `nf-eq` document and its ±24 dB limits.
    pub user_eq: GlobalEq,
}

impl ProfileEq {
    pub(crate) fn validate(&self) -> Result<(), ProfileError> {
        self.target.validate()?;
        self.user_eq.validate()?;
        Ok(())
    }
}

/// Safety stage: static headroom, automatic gain, and limiter ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Safety {
    /// Static attenuation applied before the correction/EQ chain, in dB.
    pub headroom_db: f32,
    /// Recompute headroom from the largest boost when settings change.
    pub auto_gain: bool,
    /// Limiter ceiling in dBFS, at or below 0.
    pub limiter_ceiling_dbfs: f32,
}

impl Default for Safety {
    fn default() -> Self {
        Self {
            headroom_db: 0.0,
            auto_gain: true,
            limiter_ceiling_dbfs: -0.3,
        }
    }
}

impl Safety {
    pub(crate) fn validate(&self) -> Result<(), ProfileError> {
        if !self.headroom_db.is_finite() || !(0.0..=24.0).contains(&self.headroom_db) {
            return Err(ProfileError::HeadroomOutOfRange(self.headroom_db));
        }
        if !self.limiter_ceiling_dbfs.is_finite()
            || !(-12.0..=0.0).contains(&self.limiter_ceiling_dbfs)
        {
            return Err(ProfileError::LimiterCeilingOutOfRange(
                self.limiter_ceiling_dbfs,
            ));
        }
        Ok(())
    }
}

/// Playback latency mode. Changing mode rebuilds the chain at silence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LatencyMode {
    /// IIR only, no added latency.
    #[default]
    ZeroLatency,
    /// Moderate latency with more phase flexibility.
    Balanced,
    /// Linear-phase FIR; highest latency.
    LinearPhase,
}

/// Where a correction or curve came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvenanceEntry {
    /// Source description; for imports this is the user file and model.
    pub source: String,
    /// Licence/terms note, for example "user-supplied; source terms apply".
    pub licence: String,
    /// ISO-8601 retrieval timestamp.
    pub retrieved_at: String,
    /// SHA-256 of the source document.
    pub sha256: String,
}

impl ProvenanceEntry {
    pub(crate) fn validate(&self, index: usize) -> Result<(), ProfileError> {
        if self.source.trim().is_empty() {
            return Err(ProfileError::EmptyProvenanceSource(index));
        }
        if self.licence.trim().is_empty() {
            return Err(ProfileError::EmptyProvenanceLicence(index));
        }
        if self.retrieved_at.trim().is_empty() {
            return Err(ProfileError::EmptyProvenanceTimestamp(index));
        }
        validate_sha256("sha256", &self.sha256)
    }
}
