use super::manager::manager;
use super::types::{PhoneLevelDto, PhoneLevelRequest};
use super::{Duration, PhoneCaptureDone, RemoteError, RemoteManager, SurveyError};
use crate::measure_commands::LevelJob;
use nf_measure::{CancelToken, MeasureError};
use std::time::Instant;
use tauri::AppHandle;

/// How long a phone capture may take from the request to the stored IR: the
/// recording itself is about 10 s, an older phone waits for a tap.
pub(super) const PHONE_CAPTURE_TIMEOUT: Duration = Duration::from_secs(60);

pub(super) fn no_phone() -> RemoteError {
    RemoteError::new(
        "remote.capture.no_phone",
        "No phone is connected to this measurement. Open Calibrate on the phone and join.",
    )
}

/// Stop waiting for the requested capture and tell the phone.
pub(super) fn cancel_phone_capture(manager: &RemoteManager, error: SurveyError) {
    if let Some((survey_id, point_id)) = manager.surveys.cancel_capture(error) {
        if let Some(server) = manager.current() {
            server.cancel_capture(&survey_id, &point_id);
        }
    }
}

/// The stored phone capture in the `measure://done` shape.
pub(super) fn phone_done(done: PhoneCaptureDone) -> crate::measure_commands::DoneDto {
    use crate::measure_commands::{BandSnrDto, DoneDto, WarningDto};
    DoneDto {
        job_id: format!("phone-{}", done.summary.handle),
        sample_rate: done.summary.sample_rate,
        takes: Vec::new(),
        drift_ppm: done.drift_ppm,
        drift_samples: done
            .drift_ms
            .map(|ms| ms * f64::from(done.summary.sample_rate) / 1_000.0),
        drift_span_seconds: None,
        noise_floor_dbfs: None,
        peak_dbfs: done.peak_dbfs as f32,
        clipped: done.clipped,
        too_quiet: done.too_quiet,
        warnings: done
            .warning
            .map(|message| WarningDto {
                code: "measure.drift".to_string(),
                message,
            })
            .into_iter()
            .collect(),
        band_snr: done.band_snr.map(|snr| BandSnrDto {
            low_db: snr.low_db,
            mid_db: snr.mid_db,
            high_db: snr.high_db,
            passes: snr.passes(),
            bass_fails: snr.bass_fails(),
        }),
        capture: Some(done.summary),
    }
}

/// Wait for `duration`, or until the check is cancelled.
fn pause(cancel: &CancelToken, duration: Duration) -> Result<(), MeasureError> {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        if cancel.is_cancelled() {
            return Err(MeasureError::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// The page tells a cancelled check from a failed one by its code.
fn play_error(error: MeasureError) -> RemoteError {
    let code = match error {
        MeasureError::Cancelled => error.code(),
        _ => "remote.level.play",
    };
    RemoteError::new(code, error.to_string())
}

pub(super) fn phone_level_check_blocking(
    app: &AppHandle,
    request: &PhoneLevelRequest,
) -> Result<PhoneLevelDto, RemoteError> {
    use neutrafi_desktop::phone_level;
    use nf_measure::{play_noise_burst, NoiseBurstConfig, OutputRoute, PlaybackOptions};
    let manager = manager(app)?;
    let job = LevelJob::begin().map_err(|error| RemoteError::new(error.code, error.message))?;
    let stream = manager.pause_clicks().ok_or_else(|| {
        RemoteError::new(
            "remote.level.no_stream",
            "Live locating must run to check the level with the phone.",
        )
    })?;
    let result = (|| {
        // Let the last click die away before the noise floor.
        pause(&job.cancel, Duration::from_millis(300)).map_err(play_error)?;
        manager.level_tap.start();
        pause(&job.cancel, Duration::from_secs(1)).map_err(play_error)?;
        let noise = manager.level_tap.take();
        let output_uid = nf_measure::default_output_uid()
            .map_err(|error| RemoteError::new("remote.level.output", error.to_string()))?;
        let hook = crate::measure_commands::build_hook(app, true)
            .map_err(|error| RemoteError::new("remote.level.output", error.message.clone()))?;
        let mut options = PlaybackOptions::new()
            .with_hook(hook)
            .with_cancel(job.cancel.clone());
        if let Some(channel) = request.output_channel {
            options = options.with_output_route(OutputRoute::Channels(vec![channel]));
        }
        play_noise_burst(
            &NoiseBurstConfig {
                output_uid,
                sample_rate: request.sample_rate,
                level_dbfs: request.level_dbfs,
                burst_s: 2.0,
                pad_s: 0.25,
            },
            options,
        )
        .map_err(play_error)?;
        // The stream arrives late over the network.
        pause(&job.cancel, Duration::from_secs(1)).map_err(play_error)?;
        let heard = manager.level_tap.take();
        phone_level::reading(&noise, &heard, phone_level::SAMPLE_RATE_HZ * 3 / 2).ok_or_else(|| {
            RemoteError::new(
                "remote.level.no_burst",
                "The phone did not hear the test sound.",
            )
        })
    })();
    manager.level_tap.stop();
    manager.resume_clicks(app, stream);
    result.map(|level| PhoneLevelDto {
        rms_dbfs: level.rms_dbfs,
        peak_dbfs: level.peak_dbfs,
        noise_floor_dbfs: level.noise_floor_dbfs,
        snr_db: level.snr_db,
        clipped: level.clipped,
        processed: level.processed,
        bands: level.bands,
    })
}
