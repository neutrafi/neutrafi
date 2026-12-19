//! Persisted editor size and state.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Persisted editor window size, stored as `{"size":[width,height]}` in the
/// `editor-state` plugin-state field. The JSON shape matches the old
/// old `EguiState` serialization so existing DAW projects load and
/// save the same state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EditorStateSize {
    pub(super) size: (u32, u32),
}

impl Default for EditorStateSize {
    fn default() -> Self {
        Self { size: (760, 480) }
    }
}

/// Thread-safe persisted editor size with the old `EguiState` JSON shape.
#[derive(Debug)]
pub struct PersistedEditorState {
    pub(super) size: Mutex<(u32, u32)>,
}

impl Default for PersistedEditorState {
    fn default() -> Self {
        Self {
            size: Mutex::new(EditorStateSize::default().size),
        }
    }
}

impl PersistedEditorState {
    pub fn size(&self) -> (u32, u32) {
        match self.size.lock() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    pub fn set_size(&self, size: (u32, u32)) {
        match self.size.lock() {
            Ok(mut guard) => *guard = size,
            Err(poisoned) => *poisoned.into_inner() = size,
        }
    }
}

impl<'a> PersistentField<'a, EditorStateSize> for PersistedEditorState {
    fn set(&self, new_value: EditorStateSize) {
        self.set_size(new_value.size);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&EditorStateSize) -> R,
    {
        f(&EditorStateSize { size: self.size() })
    }
}
