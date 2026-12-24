//! Desktop Tauri commands for the Neutrafi Remote phone companion.
//!
//! Remote is **off by default**. Nothing binds, advertises or generates a
//! certificate until the user calls [`remote_enable`]. The server core lives in
//! the AGPL-3.0 `nf-remote-server` crate; this module only supplies the desktop
//! state seam and Tauri command shapes.

use crate::correction_commands::{CorrectionControl, CorrectionSnapshot};
use crate::profile_store::{ProfileList, ProfileStore, StoreError};
use crate::volume_control::{self, VolumeChange};
use crate::AppState;
use neutrafi_desktop::capture_store::CaptureChannel;
use neutrafi_desktop::capture_store::RestoreFailure;
use neutrafi_desktop::live_tracking::{
    self, KeptTracking, NoticeSink, TrackingNotice, TrackingSetup, TrackingWorker, TRACKING_EVENT,
};
use neutrafi_desktop::survey_link::{self, LinkError};
use neutrafi_desktop::survey_session::{
    CaptureAsk, PhoneCaptureDone, SurveyError, SurveyEvent, SurveyHub, SurveySnapshot,
};
use nf_devices::{DeviceBackend, DeviceError};
use nf_remote_proto::{
    OutputInfo, ProfileKind, ProfileSummary as RemoteProfileSummary, RemoteActionId, RemoteView,
    RemoteViewId, State as RemoteState, SurveyEndReason, SurveyRole, SurveyStatus,
    MAX_STATE_OUTPUTS, MAX_STATE_PROFILES,
};
use nf_remote_server::{
    profile_not_available, BackendError, CaptureOutcome, CapturedPoint, MicStreamChunk,
    PairedDevice, RemoteBackend, RemoteServer, RemoteServerConfig, ServerError, SurveySession,
};
use phone::phone_level_check_blocking;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Listener, Manager, State};

mod listener;
pub use listener::*;

mod manager;
pub use manager::*;

mod types;
pub use types::*;

mod backend;
use backend::{
    CorrectionEventSink, DesktopRemoteBackend, ProfileEventSink, StatusEventSink, VolumeEventSink,
};

#[tauri::command]
pub async fn remote_enable(
    app: AppHandle,
    remember: Option<bool>,
) -> Result<RemoteStatus, RemoteError> {
    if remember.unwrap_or(false) {
        set_remote_preference(&app, true)?;
    }
    sync_remote_config(&app, true).await?;
    let manager = manager(&app)?;
    status_for(manager.current(), &manager, &app)
}

#[tauri::command]
pub fn remote_disable(app: AppHandle, remember: Option<bool>) -> Result<RemoteStatus, RemoteError> {
    if remember.unwrap_or(false) {
        set_remote_preference(&app, false)?;
    }
    let manager = manager(&app)?;
    stop_remote(&app, &manager);
    status_for(None, &manager, &app)
}

#[tauri::command]
pub fn remote_status(app: AppHandle) -> Result<RemoteStatus, RemoteError> {
    let manager = manager(&app)?;
    status_for(manager.current(), &manager, &app)
}

#[tauri::command]
pub fn remote_pairing_start(app: AppHandle) -> Result<RemotePairing, RemoteError> {
    let manager = manager(&app)?;
    let server = manager
        .listener
        .running("Turn on Remote before pairing a phone.")?;
    let ticket = server.start_pairing()?;
    Ok(pairing_view(&server, ticket))
}

/// Answer whether to let in the phone of `RemoteStatus::pairing_question`. An
/// answer to a question that has ended does nothing.
#[tauri::command]
pub fn remote_pairing_answer(app: AppHandle, id: u64, allow: bool) -> Result<(), RemoteError> {
    if let Some(server) = manager(&app)?.current() {
        server.answer_pairing(id, allow);
    }
    Ok(())
}

/// Start a room survey that accepts the phone as a measurement microphone.
///
/// The remote listener must already be on. This opens no pairing window: a
/// paired phone needs no code, and the pairing sheet opens its own. `draft_id`
/// ties the saved phone association to the wizard draft so it can be resumed.
#[tauri::command]
pub fn remote_survey_start(
    app: AppHandle,
    name: Option<String>,
    point_count: Option<usize>,
    output_route: Option<Vec<u16>>,
    draft_id: Option<String>,
) -> Result<RemoteSurveyStatus, RemoteError> {
    let manager = manager(&app)?;
    let server = manager
        .listener
        .running("Turn on Remote before starting a phone survey.")?;
    start_survey(
        &server,
        &manager.surveys,
        name,
        point_count,
        output_route,
        draft_id,
    )?;
    publish_state();
    crate::device_commands::measuring_changed();
    survey_status_for(&manager, &app)
}

fn start_survey(
    server: &RemoteServer,
    surveys: &SurveyHub,
    name: Option<String>,
    point_count: Option<usize>,
    output_route: Option<Vec<u16>>,
    draft_id: Option<String>,
) -> Result<(), RemoteError> {
    let sweep = neutrafi_desktop::survey_session::SweepSettings {
        output_route,
        ..Default::default()
    };
    surveys.start_linked(name, point_count, sweep, draft_id, Some(server.pin()))?;
    Ok(())
}

/// Reattach the phone survey saved for `draft_id` after a desktop restart.
///
/// Reloads the survey's recordings and re-arms the survey under its original
/// id. A phone that was paired to it then rejoins with its existing pairing
/// token: the `auth_ok` resume hint tells it where to continue, and the desktop
/// accepts the join only from a phone paired to this survey. Expired or
/// re-keyed pairings fail here with a reason the UI shows.
#[tauri::command]
pub fn remote_survey_resume(
    app: AppHandle,
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<RemoteSurveyResume, RemoteError> {
    let manager = manager(&app)?;
    if manager.surveys.active_draft_id().as_deref() == Some(draft_id.as_str()) {
        let status = survey_status_for(&manager, &app)?;
        let restored_positions = status
            .survey
            .as_ref()
            .map_or(0, |survey| survey.captures.len());
        return Ok(RemoteSurveyResume {
            status,
            restored_positions,
            restore_failures: Vec::new(),
        });
    }
    // No saved link means this survey never had a phone: report that first, so
    // the resume screen stays quiet instead of asking the user to enable Remote.
    let link = survey_link::find_for_draft(manager.surveys.data_dir(), &draft_id).ok_or_else(|| {
        RemoteError::new(
            "remote.survey.link_unknown",
            "No phone pairing was saved for this measurement on this desktop. Pair a phone in Remote first.",
        )
    })?;
    let server = manager
        .listener
        .running("Turn on Remote to reconnect your phone.")?;
    let pin = server.pin();
    link.check_resumable(survey_link::now_ms(), &pin)
        .map_err(|error| RemoteError::from(SurveyError::from(error)))?;
    let restored =
        neutrafi_desktop::survey_session::restore_linked_captures(&state.captures, &link)
            .map_err(|error| RemoteError::new(error.code(), error.to_string()))?;
    manager.surveys.resume(link, &restored.restored, &pin)?;
    publish_state();
    crate::device_commands::measuring_changed();
    let status = survey_status_for(&manager, &app)?;
    let restored_positions = status.survey.as_ref().map_or(0, |survey| {
        survey.points.iter().filter(|point| point.captured).count()
    });
    Ok(RemoteSurveyResume {
        status,
        restored_positions,
        restore_failures: restored.failures,
    })
}

/// End the phone survey. `resumable` says whether its draft was kept; without
/// a draft the phone must not be told of an unfinished measurement.
#[tauri::command]
pub fn remote_survey_stop(
    app: AppHandle,
    resumable: bool,
) -> Result<RemoteSurveyStatus, RemoteError> {
    let manager = manager(&app)?;
    manager.stop_tracking();
    let draft_id = manager.surveys.active_draft_id();
    let survey_id = manager.surveys.snapshot().map(|survey| survey.survey_id);
    manager.listener.show(None)?;
    if let (Some(server), Some(survey_id)) = (manager.current(), survey_id.as_deref()) {
        server.end_survey(survey_id, SurveyEndReason::DesktopEnded);
    }
    manager.surveys.stop(SurveyEndReason::DesktopEnded)?;
    if let Some(draft_id) = draft_id.filter(|_| !resumable) {
        survey_link::remove_for_draft(manager.surveys.data_dir(), &draft_id)
            .map_err(|error| RemoteError::new("io", error.to_string()))?;
    }
    publish_state();
    crate::device_commands::measuring_changed();
    survey_status_for(&manager, &app)
}

#[tauri::command]
pub fn remote_survey_status(app: AppHandle) -> Result<RemoteSurveyStatus, RemoteError> {
    let manager = manager(&app)?;
    survey_status_for(&manager, &app)
}

mod phone;
use phone::{cancel_phone_capture, no_phone, phone_done, PHONE_CAPTURE_TIMEOUT};

/// Record one capture on the joined phone and store it like a wired capture.
///
/// Sends the phone a single `capture_request`, waits for its upload and
/// resolves with the same payload as `measure://done`, so the survey screen
/// maps both microphones the same way. Fails with a clear error when no phone
/// has joined, the phone leaves, the capture is cancelled or nothing arrives
/// within [`PHONE_CAPTURE_TIMEOUT`].
#[tauri::command]
pub async fn remote_survey_capture(
    app: AppHandle,
    request: PhoneCaptureRequest,
) -> Result<crate::measure_commands::DoneDto, RemoteError> {
    let manager = manager(&app)?;
    let server = manager
        .listener
        .running("Turn on Remote to measure with the phone.")?;
    if server.joined_phones() == 0 {
        return Err(no_phone());
    }
    let channel = CaptureChannel::parse(&request.channel).ok_or_else(|| {
        RemoteError::new(
            "remote.capture.channel",
            "Pick the left, right or both speakers.",
        )
    })?;
    let (wire, reply) = manager.surveys.request_capture(CaptureAsk {
        draft_id: request.draft_id,
        point_id: request.point_id,
        channel,
        label: request.label,
        output_uid: request.output_uid,
        output_route: request.output_route,
        level_dbfs: request.level_dbfs,
        keep_live_processing: request.keep_live_processing,
    })?;
    if server.request_capture(wire).is_err() {
        manager.surveys.cancel_capture(SurveyError::PhoneLeft);
        return Err(no_phone());
    }
    let waited =
        tauri::async_runtime::spawn_blocking(move || reply.recv_timeout(PHONE_CAPTURE_TIMEOUT))
            .await
            .map_err(|error| RemoteError::new("remote.capture", error.to_string()))?;
    match waited {
        Ok(Ok(done)) => Ok(phone_done(done)),
        Ok(Err(error)) => Err(error.into()),
        Err(RecvTimeoutError::Timeout) => {
            cancel_phone_capture(&manager, SurveyError::CaptureTimeout);
            Err(SurveyError::CaptureTimeout.into())
        }
        Err(RecvTimeoutError::Disconnected) => Err(RemoteError::new(
            "remote.survey.not_active",
            "The phone measurement ended before the recording arrived.",
        )),
    }
}

/// Cancel the phone capture the survey screen is waiting for, if any.
#[tauri::command]
pub fn remote_survey_capture_cancel(app: AppHandle) -> Result<(), RemoteError> {
    let manager = manager(&app)?;
    cancel_phone_capture(&manager, SurveyError::CaptureCancelled);
    Ok(())
}

/// Start live locating for the active phone survey: play the click train on
/// the survey's two speakers, no louder than the checked `level_dbfs`, and ask
/// the phone to stream its mic. Progress arrives as `room://tracking` events;
/// positions only guide the user.
#[tauri::command]
pub fn room_tracking_start(
    app: AppHandle,
    output_uid: String,
    level_dbfs: f32,
    speaker_height_m: Option<f64>,
    ear_height_m: Option<f64>,
    swapped: Option<bool>,
    output_pair: Option<u16>,
) -> Result<(), RemoteError> {
    let heights = [
        speaker_height_m.unwrap_or(live_tracking::DEFAULT_SPEAKER_HEIGHT_M),
        ear_height_m.unwrap_or(live_tracking::DEFAULT_EAR_HEIGHT_M),
    ];
    if heights
        .iter()
        .any(|height| !height.is_finite() || !(0.2..=3.0).contains(height))
    {
        return Err(RemoteError::new(
            "remote.tracking.height",
            "Speaker and ear heights must be between 0.2 and 3 m.",
        ));
    }
    let manager = manager(&app)?;
    let server = manager
        .listener
        .running("Turn on Remote before locating the phone.")?;
    let survey = manager
        .surveys
        .snapshot()
        .ok_or_else(|| RemoteError::from(SurveyError::NotActive))?;
    // The person may pick another pair after the phone survey started.
    let pair = output_pair.map(|first| [first, first.saturating_add(1)]);
    let route = pair
        .as_ref()
        .map(|pair| pair.as_slice())
        .or(survey.sweep.output_route.as_deref());
    let mut channels = match route {
        None => [0, 1],
        Some([left, right, ..]) => [*left, *right],
        Some(_) => {
            return Err(RemoteError::new(
                "remote.tracking.channels",
                "Locating needs two speakers on separate channels.",
            ))
        }
    };
    // The person swapped the channels after the grille found them reversed.
    if swapped == Some(true) {
        channels.swap(0, 1);
    }
    let train = nf_measure::ClickTrainConfig {
        output_uid,
        left_channel: channels[0],
        right_channel: channels[1],
        sample_rate: nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ,
        level_dbfs: click_level(level_dbfs),
    };
    let kept = manager.take_kept(&survey.survey_id, &train);
    manager.stop_tracking();
    let mut slot = manager
        .tracking
        .lock()
        .map_err(|_| RemoteError::new("remote.tracking", "The tracking state is unavailable."))?;
    let setup = TrackingSetup {
        sample_rate: nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ,
        speaker_height_m: heights[0],
        ear_height_m: heights[1],
    };
    let sink = tracking_sink(&app, &server, &survey.survey_id);
    // After a reconnect the kept grille carries on: no new speaker check.
    let worker = match kept {
        Some(kept) => TrackingWorker::start_kept(setup, sink, kept)?,
        None => TrackingWorker::start(setup, sink)?,
    };
    let stream_no = server
        .request_mic_stream(
            &survey.survey_id,
            nf_remote_proto::StreamPurpose::Locate,
            960,
            nf_remote_proto::MAX_MIC_STREAM_SECONDS,
        )
        .map_err(|error| RemoteError::new("remote.tracking.stream", error.to_string()))?;
    let clicks = start_clicks(&app, &train).inspect_err(|_| {
        server.stop_mic_stream(&survey.survey_id, stream_no);
    })?;
    *slot = Some(TrackingSession {
        survey_id: survey.survey_id,
        stream_no,
        worker,
        server: Arc::downgrade(&server),
        clicks: Some(clicks),
        train,
    });
    Ok(())
}

/// Record a hold at a speaker's grille: 0 left, 1 right.
#[tauri::command]
pub fn room_tracking_hold(app: AppHandle, speaker: usize) -> Result<(), RemoteError> {
    if speaker > 1 {
        return Err(RemoteError::new(
            "remote.tracking.speaker",
            "Hold the left (0) or right (1) speaker.",
        ));
    }
    // A wired mic's session takes the hold when one runs.
    if crate::wired_tracking::hold(&app, speaker) {
        return Ok(());
    }
    let manager = manager(&app)?;
    let slot = manager
        .tracking
        .lock()
        .map_err(|_| RemoteError::new("remote.tracking", "The tracking state is unavailable."))?;
    let session = slot
        .as_ref()
        .ok_or_else(|| RemoteError::new("remote.tracking.not_active", "Start locating first."))?;
    session.worker.hold(speaker);
    Ok(())
}

/// Stop live locating: the clicks, the mic stream and the phone's dot.
#[tauri::command]
pub fn room_tracking_stop(app: AppHandle) -> Result<(), RemoteError> {
    crate::wired_tracking::stop(&app);
    manager(&app)?.stop_tracking();
    Ok(())
}

/// Check the level with the phone's mic stream. Needs live locating, whose
/// stream it borrows; the clicks pause around the burst.
#[tauri::command]
pub async fn room_phone_level_check(
    app: AppHandle,
    request: PhoneLevelRequest,
) -> Result<PhoneLevelDto, RemoteError> {
    tauri::async_runtime::spawn_blocking(move || phone_level_check_blocking(&app, &request))
        .await
        .map_err(|error| {
            RemoteError::new("remote.level", format!("level worker failed: {error}"))
        })?
}

/// Show the survey step on the phone (protocol v1.3 `remote_view`). A no-op
/// while Remote is off or no phone survey is open, so the survey screen can
/// publish every step without checking.
#[tauri::command]
pub fn remote_view_publish(
    app: AppHandle,
    view: RemoteViewId,
    actions: Vec<RemoteActionId>,
    data: Option<Value>,
) -> Result<(), RemoteError> {
    let manager = manager(&app)?;
    let Some(survey) = manager.surveys.snapshot() else {
        return Ok(());
    };
    if view == RemoteViewId::Done {
        manager.surveys.forget_link()?;
    }
    let revision = manager.view_revision.fetch_add(1, Ordering::Relaxed) + 1;
    manager
        .listener
        .show(Some(RemoteView {
            survey_id: survey.survey_id,
            revision,
            view,
            actions,
            data: data.unwrap_or(Value::Object(Default::default())),
        }))
        .map_err(|error| RemoteError::new("remote.view", error.to_string()))
}

/// Stop showing a survey step on the phone.
#[tauri::command]
pub fn remote_view_clear(app: AppHandle) -> Result<(), RemoteError> {
    manager(&app)?.listener.show(None)?;
    Ok(())
}

#[tauri::command]
pub fn remote_devices_list(app: AppHandle) -> Result<RemoteDevices, RemoteError> {
    let manager = manager(&app)?;
    paired_devices(manager.current().as_deref(), &manager.data_dir)
}

#[tauri::command]
pub fn remote_devices_revoke(app: AppHandle, id: String) -> Result<RemoteDevices, RemoteError> {
    let manager = manager(&app)?;
    forget_device(manager.current().as_deref(), &manager.data_dir, &id)?;
    remote_devices_list(app)
}

mod status;
pub(crate) use status::*;

#[cfg(test)]
mod tests;
