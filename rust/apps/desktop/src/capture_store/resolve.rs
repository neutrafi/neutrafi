//! Resolving capture handles.

#[allow(clippy::wildcard_imports)]
use super::*;

impl CaptureStore {
    /// Resolve handles for one survey, preserving the caller's order.
    ///
    /// Every handle must exist and belong to `survey_id`; duplicates and
    /// foreign handles are rejected before any analysis work happens. A survey
    /// that left the memory for another one is read from its files again.
    pub fn resolve(
        &self,
        survey_id: &str,
        handles: &[String],
    ) -> Result<Vec<ResolvedCapture>, CaptureStoreError> {
        if survey_id.trim().is_empty() {
            return Err(CaptureStoreError::EmptyId("survey id"));
        }
        if handles.is_empty() {
            return Err(CaptureStoreError::Invalid(
                survey_id.to_string(),
                "no capture handles were provided".to_string(),
            ));
        }
        let missing = |inner: &Inner| handles.iter().any(|handle| inner.find(handle).is_none());
        if self.root.is_some() && self.inner.lock().is_ok_and(|inner| missing(&inner)) {
            self.restore_draft(survey_id)?;
        }
        let inner = self.inner.lock().map_err(|_| {
            CaptureStoreError::Invalid(survey_id.to_string(), "store lock poisoned".into())
        })?;
        let mut seen = std::collections::HashSet::new();
        let mut resolved = Vec::with_capacity(handles.len());
        for handle in handles {
            if !seen.insert(handle.clone()) {
                return Err(CaptureStoreError::Duplicate(handle.clone()));
            }
            let Some((stored, actual)) = inner.find(handle) else {
                return Err(CaptureStoreError::Unknown(handle.clone()));
            };
            if actual != survey_id {
                return Err(CaptureStoreError::Foreign {
                    handle: handle.clone(),
                    actual: actual.clone(),
                    expected: survey_id.to_string(),
                });
            }
            resolved.push(ResolvedCapture {
                summary: stored.summary.clone(),
                samples: stored.samples.clone(),
            });
        }
        Ok(resolved)
    }
}
