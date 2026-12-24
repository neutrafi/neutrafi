use super::{ImportError, Serialize, StoreError};

/// Shown on a card when its audio callback hit an internal error. The Neutrafi
/// card in the UI carries the same sentence.
#[cfg(target_os = "macos")]
pub(crate) const FAULT_NOTICE: &str = "Neutrafi stopped after an internal error. You hear the original sound. Restart Neutrafi to try again.";

/// Structured command error. The UI shows `message` and, for import failures,
/// the offending `line` next to the file picker.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommandError {
    pub(super) code: String,
    pub(super) message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) line: Option<usize>,
}

impl CommandError {
    pub(super) fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            line: None,
        }
    }

    pub(super) fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }
}

impl From<StoreError> for CommandError {
    fn from(error: StoreError) -> Self {
        let code = match &error {
            StoreError::InvalidId(_) | StoreError::ReservedId(_) => "profile.invalid_id",
            StoreError::NotFound(_) => "profile.not_found",
            StoreError::Profile(_) => "profile.invalid",
            StoreError::Io(_) => "io",
            StoreError::Json(_) => "profile.active_pointer",
            StoreError::Exists(_) => "profile.exists",
            StoreError::InUse => "profile.in_use",
            StoreError::Import(_) => "profile.import.invalid",
        };
        Self::new(code, error.to_string())
    }
}

impl From<ImportError> for CommandError {
    fn from(error: ImportError) -> Self {
        match error {
            ImportError::Line { line, message } => Self {
                code: "headphone.import.line".to_string(),
                message,
                line: Some(line),
            },
            ImportError::Apo(nf_apo::ApoError::Line { line, message }) => Self {
                code: "headphone.import.line".to_string(),
                message,
                line: Some(line),
            },
            ImportError::Apo(other) => Self::new("headphone.import", other.to_string()),
            ImportError::Profile(other) => Self::new("profile.invalid", other.to_string()),
            ImportError::Message(message) => Self::new("headphone.import", message),
            ImportError::Io(other) => Self::new("io", other.to_string()),
            ImportError::Utf8(other) => Self::new("headphone.import.encoding", other.to_string()),
        }
    }
}
