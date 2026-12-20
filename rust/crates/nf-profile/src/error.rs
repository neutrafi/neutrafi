use super::{
    MAX_CORRECTION_BANDS, MAX_CORRECTION_POINTS, MAX_CORRECTION_PREAMP_DB, MAX_OUTPUT_CHANNELS,
    MAX_PROVENANCE_ENTRIES, MAX_RESPONSE_FREQ_HZ, MAX_ROOM_CORRECTION_BOOST_DB,
    MAX_SAVED_ROOM_TARGETS, MAX_SAVED_ROOM_TARGET_NAME_CHARS, MIN_CORRECTION_PREAMP_DB,
    MIN_RESPONSE_FREQ_HZ, MIN_ROOM_CORRECTION_GAIN_DB, PROFILE_KIND,
};
use nf_eq::EqError;
use nf_target::TargetError;

/// Errors from profile validation, loading, migration, or saving.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("unsupported schema version {found}; this build supports {supported}")]
    UnsupportedSchemaVersion { found: u32, supported: u32 },
    #[error("missing `schemaVersion` field")]
    MissingSchemaVersion,
    #[error("no migration path from schema version {0}")]
    NoMigrationPath(u32),
    #[error("invalid document kind `{0}`; expected `{PROFILE_KIND}`")]
    InvalidKind(String),
    #[error("profile id must not be empty")]
    EmptyId,
    #[error("profile name must not be empty")]
    EmptyName,
    #[error("output platform must not be empty")]
    EmptyPlatform,
    #[error("output platform must be any, macos, windows or linux (got {0})")]
    UnknownPlatform(String),
    #[error("output deviceUid must not be empty")]
    EmptyDeviceUid,
    #[error("sample rate must be between 8000 and 384000 Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("channelMap must contain between 1 and {MAX_OUTPUT_CHANNELS} channels (got {0})")]
    InvalidChannelCount(usize),
    #[error("channelMap contains an empty label")]
    EmptyChannelLabel,
    #[error("channelMap contains duplicate label `{0}`")]
    DuplicateChannelLabel(String),
    #[error("correction has {0} parametric bands; maximum is {MAX_CORRECTION_BANDS}")]
    TooManyCorrectionBands(usize),
    #[error("correction band {index}: {source}")]
    InvalidCorrectionBand { index: usize, source: EqError },
    #[error(
        "correction band {index}: gain {value} dB is outside the correction range \
         {MIN_ROOM_CORRECTION_GAIN_DB}..+{MAX_ROOM_CORRECTION_BOOST_DB} dB"
    )]
    CorrectionBandGainOutOfRange { index: usize, value: f32 },
    #[error(
        "correction preamp {0} dB is outside \
         {MIN_CORRECTION_PREAMP_DB}..{MAX_CORRECTION_PREAMP_DB} dB"
    )]
    CorrectionPreampOutOfRange(f32),
    #[error("invalid channel delay")]
    InvalidChannelDelay,
    #[error("a room correction may save at most {MAX_SAVED_ROOM_TARGETS} targets (got {0})")]
    TooManySavedRoomTargets(usize),
    #[error("saved room target name must be 1-{MAX_SAVED_ROOM_TARGET_NAME_CHARS} characters (got {0:?})")]
    InvalidSavedRoomTargetName(String),
    #[error("saved room target name {0:?} is used twice")]
    DuplicateSavedRoomTargetName(String),
    #[error("headphone model name must not be empty")]
    EmptyModelName,
    #[error("headphone source must not be empty")]
    EmptySource,
    #[error("`{field}` must be a 64-character SHA-256 hex digest (got `{value}`)")]
    InvalidSha256 { field: &'static str, value: String },
    #[error("headphone correction kind `{kind}` requires {expected}")]
    InconsistentCorrection {
        kind: &'static str,
        expected: &'static str,
    },
    #[error("response table must contain between 2 and {MAX_CORRECTION_POINTS} points (got {0})")]
    InvalidPointCount(usize),
    #[error("response point {index}: frequency {value} Hz is outside {MIN_RESPONSE_FREQ_HZ}..{MAX_RESPONSE_FREQ_HZ} Hz")]
    InvalidPointFrequency { index: usize, value: f32 },
    #[error(
        "response point {index}: frequencies must be strictly increasing \
         (previous {previous} Hz, got {value} Hz)"
    )]
    NonMonotonicPoints {
        index: usize,
        previous: f32,
        value: f32,
    },
    #[error(
        "response point {index}: gain {value} dB is outside the correction range \
         {MIN_ROOM_CORRECTION_GAIN_DB}..+{MAX_ROOM_CORRECTION_BOOST_DB} dB"
    )]
    PointGainOutOfRange { index: usize, value: f32 },
    #[error("room profile id must not be empty")]
    EmptyRoomProfileId,
    #[error("room profile path must be relative (got `{0}`)")]
    AbsoluteRoomPath(String),
    #[error("room profile path must not contain `..` (got `{0}`)")]
    EscapingRoomPath(String),
    #[error("safety headroom {0} dB is outside 0..24 dB")]
    HeadroomOutOfRange(f32),
    #[error("limiter ceiling {0} dBFS is outside -12..0 dBFS")]
    LimiterCeilingOutOfRange(f32),
    #[error("provenance has {0} entries; maximum is {MAX_PROVENANCE_ENTRIES}")]
    TooManyProvenanceEntries(usize),
    #[error("provenance entry {0}: source must not be empty")]
    EmptyProvenanceSource(usize),
    #[error("provenance entry {0}: licence must not be empty")]
    EmptyProvenanceLicence(usize),
    #[error("provenance entry {0}: retrievedAt must not be empty")]
    EmptyProvenanceTimestamp(usize),
    #[error("target: {0}")]
    Target(#[from] TargetError),
    #[error("user EQ: {0}")]
    UserEq(#[from] EqError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
