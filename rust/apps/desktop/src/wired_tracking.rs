//! Live locating with a wired mic. The mic streams through the measurement
//! engine into the same tracking worker the phone uses, while the click train
//! plays on the survey's speakers. Positions only guide the person; nothing
//! here weights or selects captures.

use crate::remote_commands::RemoteError;
#[cfg(target_os = "macos")]
use neutrafi_desktop::live_tracking::{NoticeSink, TrackingSetup, TRACKING_EVENT};
use neutrafi_desktop::live_tracking::{
    TrackingWorker, DEFAULT_EAR_HEIGHT_M, DEFAULT_SPEAKER_HEIGHT_M,
};
use serde::Deserialize;
#[cfg(target_os = "macos")]
use std::sync::Arc;
use std::sync::Mutex;
#[cfg(target_os = "macos")]
use tauri::Emitter;
use tauri::{AppHandle, Manager};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct WiredTrackingRequest {
    pub output_uid: String,
    pub input_uid: String,
    #[serde(default)]
    pub input_channel: u32,
    pub sample_rate: u32,
    #[serde(default)]
    pub speaker_height_m: Option<f64>,
    #[serde(default)]
    pub ear_height_m: Option<f64>,
    #[serde(default)]
    pub swapped: bool,
    #[serde(default)]
    pub output_pair: u16,
}

struct WiredSession {
    worker: TrackingWorker,
    #[cfg(target_os = "macos")]
    input: nf_audio_macos::LiveInput,
    /// The click train; `None` while a wired sweep plays.
    #[cfg(target_os = "macos")]
    clicks: Option<nf_audio_macos::measurement::ClickTrainPlayer>,
    #[cfg(target_os = "macos")]
    channels: [u16; 2],
    #[cfg(target_os = "macos")]
    sample_rate: u32,
}

/// The running wired session, if any. Managed as Tauri state.
#[derive(Default)]
pub struct WiredTracking(Mutex<Option<WiredSession>>);

/// Left and right output channels of the speaker pair starting at `pair`.
fn channels_for(pair: u16, swapped: bool) -> [u16; 2] {
    let channels = [pair, pair.saturating_add(1)];
    if swapped {
        [channels[1], channels[0]]
    } else {
        channels
    }
}

fn take_session(app: &AppHandle) -> Option<WiredSession> {
    app.try_state::<WiredTracking>()?.0.lock().ok()?.take()
}

fn end_session(session: WiredSession, reason: &str) {
    #[cfg(target_os = "macos")]
    {
        if let Some(clicks) = session.clicks {
            crate::remote_commands::stop_clicks(clicks);
        }
        if let Err(error) = session.input.stop() {
            tracing::warn!("wired live input ended with an error: {error}");
        }
    }
    session.worker.end(reason);
}

/// End the wired session, if one runs. Returns whether one did.
pub fn stop(app: &AppHandle) -> bool {
    match take_session(app) {
        Some(session) => {
            end_session(session, "stopped");
            true
        }
        None => false,
    }
}

/// Record a hold on the wired session. Returns false when none runs.
pub fn hold(app: &AppHandle, speaker: usize) -> bool {
    let Some(state) = app.try_state::<WiredTracking>() else {
        return false;
    };
    let Ok(slot) = state.0.lock() else {
        return false;
    };
    match slot.as_ref() {
        Some(session) => {
            session.worker.hold(speaker);
            true
        }
        None => false,
    }
}

/// Clicks stopped for a wired sweep or level check; dropping it restarts them.
#[cfg(target_os = "macos")]
pub struct SweepPause {
    app: Option<AppHandle>,
}

/// Stop the clicks and pause locating while the measurement engine plays.
/// A no-op guard when no wired session runs.
#[cfg(target_os = "macos")]
pub fn pause_for_sweep(app: &AppHandle) -> SweepPause {
    let clicks = app.try_state::<WiredTracking>().and_then(|state| {
        let mut slot = state.0.lock().ok()?;
        let session = slot.as_mut()?;
        session.worker.pause();
        Some(session.clicks.take())
    });
    if let Some(clicks) = clicks {
        // Stopping joins the click thread; keep it outside the lock.
        if let Some(clicks) = clicks {
            crate::remote_commands::stop_clicks(clicks);
        }
        return SweepPause {
            app: Some(app.clone()),
        };
    }
    SweepPause { app: None }
}

#[cfg(target_os = "macos")]
impl Drop for SweepPause {
    fn drop(&mut self) {
        if let Some(app) = self.app.take() {
            resume(&app);
        }
    }
}

/// Restart the clicks after a sweep and resume locating. Ends the session
/// when the clicks cannot restart.
#[cfg(target_os = "macos")]
fn resume(app: &AppHandle) {
    let Some(state) = app.try_state::<WiredTracking>() else {
        return;
    };
    let Some((channels, rate)) = state.0.lock().ok().and_then(|slot| {
        slot.as_ref()
            .filter(|session| session.clicks.is_none())
            .map(|session| (session.channels, session.sample_rate))
    }) else {
        return;
    };
    let started = crate::remote_commands::start_clicks(app, channels, rate);
    let Ok(mut slot) = state.0.lock() else {
        return;
    };
    match (
        slot.as_mut().filter(|session| session.clicks.is_none()),
        started,
    ) {
        (Some(session), Ok(clicks)) => {
            session.clicks = Some(clicks);
            session.worker.resume();
        }
        (Some(_), Err(error)) => {
            if let Some(session) = slot.take() {
                drop(slot);
                end_session(session, &format!("clicks failed: {}", error.message));
            }
        }
        (None, Ok(clicks)) => {
            drop(slot);
            crate::remote_commands::stop_clicks(clicks);
        }
        (None, Err(_)) => {}
    }
}

/// Start live locating with the wired mic: stream it into a tracking worker
/// and play the click train on the speaker pair. Progress arrives as
/// `room://tracking` events, as for the phone.
#[tauri::command]
pub fn room_tracking_start_wired(
    app: AppHandle,
    request: WiredTrackingRequest,
) -> Result<(), RemoteError> {
    let heights = [
        request.speaker_height_m.unwrap_or(DEFAULT_SPEAKER_HEIGHT_M),
        request.ear_height_m.unwrap_or(DEFAULT_EAR_HEIGHT_M),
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
    stop(&app);
    #[cfg(target_os = "macos")]
    {
        let channels = channels_for(request.output_pair, request.swapped);
        let setup = TrackingSetup {
            sample_rate: request.sample_rate,
            speaker_height_m: heights[0],
            ear_height_m: heights[1],
        };
        let events = app.clone();
        let sink: NoticeSink = Arc::new(move |notice| {
            let _ = events.emit(TRACKING_EVENT, notice);
        });
        let worker = TrackingWorker::start(setup, sink)?;
        let input = nf_audio_macos::start_live_input(
            &nf_audio_macos::LiveInputConfig {
                output_uid: request.output_uid,
                input_uid: request.input_uid,
                input_channel: request.input_channel,
                sample_rate: request.sample_rate,
            },
            None,
            Box::new(worker.chunk_sender()),
        )
        .map_err(|error| RemoteError::new("remote.tracking.input", error.to_string()))?;
        // On failure `input` drops here, which stops the stream.
        let clicks = crate::remote_commands::start_clicks(&app, channels, request.sample_rate)?;
        let state = app.state::<WiredTracking>();
        let mut slot = state.0.lock().map_err(|_| {
            RemoteError::new("remote.tracking", "The tracking state is unavailable.")
        })?;
        *slot = Some(WiredSession {
            worker,
            input,
            clicks: Some(clicks),
            channels,
            sample_rate: request.sample_rate,
        });
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (channels_for, request);
        Err(RemoteError::new(
            "remote.tracking.unsupported",
            "Live locating with a wired mic needs the macOS measurement engine.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_follow_the_pair_and_the_swap() {
        assert_eq!(channels_for(0, false), [0, 1]);
        assert_eq!(channels_for(2, true), [3, 2]);
        assert_eq!(channels_for(u16::MAX, false), [u16::MAX, u16::MAX]);
    }
}
