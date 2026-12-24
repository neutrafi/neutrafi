//! Releasing, deleting and pruning captures and reporting storage use.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Bytes of every file below `path`; 0 when it does not exist.
fn size(path: &Path) -> Result<u64, std::io::Error> {
    let entries = match std::fs::read_dir(path) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut total = 0;
    for entry in entries {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            total += size(&entry.path())?;
        } else if ty.is_file() {
            total += entry.metadata()?.len();
        }
    }
    Ok(total)
}

impl CaptureStore {
    /// Free every capture for a survey. Returns the number of released captures.
    pub fn release_survey(&self, survey_id: &str) -> usize {
        let Ok(mut inner) = self.inner.lock() else {
            return 0;
        };
        let Some(captures) = inner.surveys.remove(survey_id) else {
            return 0;
        };
        let released = captures.len();
        inner.total_samples = inner
            .total_samples
            .saturating_sub(captures.iter().map(|capture| capture.samples.len()).sum());
        released
    }

    /// Free and delete only the recordings `handles` name in one survey, and
    /// keep the rest. Returns the number released.
    pub fn release_handles(
        &self,
        survey_id: &str,
        handles: &[String],
    ) -> Result<usize, std::io::Error> {
        if !valid_id(survey_id) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid survey id",
            ));
        }
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| std::io::Error::other("store lock poisoned"))?;
        let Some(captures) = inner.surveys.get_mut(survey_id) else {
            return Ok(0);
        };
        let chosen = |capture: &StoredCapture| handles.contains(&capture.summary.handle);
        // Files go first: a failed delete keeps the recording in memory too.
        if let Some(dir) = self.capture_dir(survey_id) {
            for capture in captures.iter().filter(|capture| chosen(capture)) {
                let name = format!(
                    "{}-{}",
                    capture.summary.point_id,
                    capture.summary.channel.as_str()
                );
                for extension in ["wav", "json"] {
                    match std::fs::remove_file(dir.join(format!("{name}.{extension}"))) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error),
                    }
                }
            }
        }
        let freed: usize = captures
            .iter()
            .filter(|capture| chosen(capture))
            .map(|capture| capture.samples.len())
            .sum();
        let released = captures.iter().filter(|capture| chosen(capture)).count();
        captures.retain(|capture| !chosen(capture));
        if captures.is_empty() {
            inner.surveys.remove(survey_id);
        }
        inner.total_samples = inner.total_samples.saturating_sub(freed);
        Ok(released)
    }

    /// Delete a survey's persisted files and release its in-memory recordings.
    pub fn delete_survey(&self, survey_id: &str) -> Result<usize, std::io::Error> {
        if !valid_id(survey_id) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid survey id",
            ));
        }
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| std::io::Error::other("store lock poisoned"))?;
        if let Some(root) = &self.root {
            if survey_id.starts_with("srv_") {
                remove_directory(&root.join("room").join(survey_id).join("ir"))?;
            }
            remove_directory(&root.join("surveys").join(survey_id))?;
            survey_link::remove_for_draft(root, survey_id)?;
        }
        let captures = inner.surveys.remove(survey_id).unwrap_or_default();
        inner.total_samples = inner
            .total_samples
            .saturating_sub(captures.iter().map(|capture| capture.samples.len()).sum());
        Ok(captures.len())
    }

    /// Remove saved surveys untouched for thirty days, using the supplied clock.
    pub fn retain_recent(&self, now: std::time::SystemTime) -> Result<(), std::io::Error> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        let entries = match std::fs::read_dir(root.join("surveys")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let captures = entry.path().join("captures");
            let modified = match std::fs::metadata(&captures) {
                Ok(meta) => meta.modified()?,
                // Only a phone link is left in it.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    entry.metadata()?.modified()?
                }
                Err(error) => return Err(error),
            };
            if now
                .duration_since(modified)
                .is_ok_and(|age| age > std::time::Duration::from_secs(30 * 24 * 60 * 60))
            {
                if let Some(id) = entry.file_name().to_str().filter(|id| valid_id(id)) {
                    self.delete_survey(id)?;
                }
            }
        }
        Ok(())
    }

    /// Bytes used by the saved recordings of one survey; 0 once they are deleted.
    pub fn survey_usage(&self, survey_id: &str) -> Result<u64, std::io::Error> {
        if !valid_id(survey_id) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid survey id",
            ));
        }
        self.capture_dir(survey_id).map_or(Ok(0), |dir| size(&dir))
    }

    /// Total bytes used by saved survey recordings.
    pub fn storage_usage(&self) -> Result<u64, std::io::Error> {
        match &self.root {
            Some(root) => {
                let surveys = root.join("surveys");
                let mut total = size(&surveys)?;
                match std::fs::read_dir(&surveys) {
                    Ok(entries) => {
                        for entry in entries {
                            let entry = entry?;
                            if entry.file_type()?.is_dir() {
                                let id = entry.file_name();
                                if id
                                    .to_str()
                                    .is_some_and(|id| id.starts_with("srv_") && valid_id(id))
                                {
                                    total += size(&root.join("room").join(id).join("ir"))?;
                                }
                            }
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                Ok(total)
            }
            None => Ok(0),
        }
    }

    /// Delete all saved survey recordings and clear their in-memory copies.
    pub fn clear_all(&self) -> Result<(), std::io::Error> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| std::io::Error::other("store lock poisoned"))?;
        if let Some(root) = &self.root {
            let surveys = root.join("surveys");
            match std::fs::read_dir(&surveys) {
                Ok(entries) => {
                    for entry in entries {
                        let entry = entry?;
                        let id = entry.file_name();
                        if entry.file_type()?.is_dir()
                            && id
                                .to_str()
                                .is_some_and(|id| id.starts_with("srv_") && valid_id(id))
                        {
                            remove_directory(&root.join("room").join(id).join("ir"))?;
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            remove_directory(&surveys)?;
        }
        *inner = Inner::default();
        Ok(())
    }

    /// Current capture/sample/survey counts.
    #[allow(dead_code)]
    pub fn stats(&self) -> CaptureStoreStats {
        let Ok(inner) = self.inner.lock() else {
            return CaptureStoreStats::default();
        };
        CaptureStoreStats {
            captures: inner.total_captures(),
            samples: inner.total_samples,
            surveys: inner.surveys.len(),
        }
    }

    /// Number of captures stored for one survey.
    #[allow(dead_code)]
    pub fn survey_len(&self, survey_id: &str) -> usize {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| inner.surveys.get(survey_id).map(Vec::len))
            .unwrap_or(0)
    }
}
