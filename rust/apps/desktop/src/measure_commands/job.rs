use crate::CommandError;
use nf_measure::{CancelToken, MeasureError};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub(super) static JOB_COUNTER: AtomicU64 = AtomicU64::new(1);

pub(super) static ACTIVE_JOB: Mutex<Option<ActiveJob>> = Mutex::new(None);

/// Tests that begin a job take turns, because the app has one at a time.
#[cfg(test)]
pub(crate) static TEST_TURN: Mutex<()> = Mutex::new(());

pub(super) fn next_job_id() -> String {
    let counter = JOB_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("measure-{}-{counter}", std::process::id())
}

pub(super) struct ActiveJob {
    pub(super) id: String,
    pub(super) cancel: CancelToken,
}

pub(super) fn busy() -> CommandError {
    CommandError::new("measure.busy", "A measurement is already running")
}

/// A sweep or a level check in progress, wired or on the phone. It counts as the
/// active job, so [`super::measure_cancel`] stops it. Dropping it ends the job.
pub(crate) struct LevelJob {
    pub(super) id: String,
    pub(crate) cancel: CancelToken,
}

impl LevelJob {
    pub(crate) fn begin() -> Result<Self, CommandError> {
        let mut active = ACTIVE_JOB
            .lock()
            .map_err(|_| CommandError::internal("measurement lock poisoned"))?;
        if active.is_some() {
            return Err(busy());
        }
        let job = Self {
            id: next_job_id(),
            cancel: CancelToken::new(),
        };
        *active = Some(ActiveJob {
            id: job.id.clone(),
            cancel: job.cancel.clone(),
        });
        drop(active);
        crate::device_commands::measuring_changed();
        Ok(job)
    }
}

impl Drop for LevelJob {
    fn drop(&mut self) {
        clear_active(&self.id);
    }
}

// ---------------------------------------------------------------------------
// Request / response DTOs
// ---------------------------------------------------------------------------

pub(super) fn measure_error(error: MeasureError) -> CommandError {
    CommandError::new(error.code(), error.to_string())
}

pub(super) fn clear_active(job_id: &str) {
    let ended = ACTIVE_JOB
        .lock()
        .is_ok_and(|mut active| active.take_if(|job| job.id == job_id).is_some());
    if ended {
        crate::device_commands::measuring_changed();
    }
}
