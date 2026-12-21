use crate::CommandError;
use nf_measure::{MeasureError, SessionControl};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub(super) static JOB_COUNTER: AtomicU64 = AtomicU64::new(1);

pub(super) static ACTIVE_JOB: Mutex<Option<ActiveJob>> = Mutex::new(None);

pub(super) fn next_job_id() -> String {
    let counter = JOB_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("measure-{}-{counter}", std::process::id())
}

pub(super) struct ActiveJob {
    pub(super) id: String,
    pub(super) control: Arc<SessionControl>,
}

// ---------------------------------------------------------------------------
// Request / response DTOs
// ---------------------------------------------------------------------------

pub(super) fn measure_error(error: MeasureError) -> CommandError {
    CommandError::new(error.code(), error.to_string())
}

pub(super) fn clear_active(job_id: &str) {
    if let Ok(mut active) = ACTIVE_JOB.lock() {
        if active.as_ref().is_some_and(|job| job.id == job_id) {
            *active = None;
        }
    }
}
