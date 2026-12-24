//! Live locating with a wired mic. The mic streams through the measurement
//! engine into the same tracking worker the phone uses, while the click train
//! plays on the survey's speakers. Positions only guide the person; nothing
//! here weights or selects captures.

use crate::remote_commands::{click_level, RemoteError};
use neutrafi_desktop::live_tracking::{NoticeSink, TrackingSetup, TRACKING_EVENT};
use neutrafi_desktop::live_tracking::{
    TrackingWorker, DEFAULT_EAR_HEIGHT_M, DEFAULT_SPEAKER_HEIGHT_M,
};
use nf_measure::{
    ClickTrainConfig, ClickTrainPlayer, LiveInput, LiveInputConfig, LiveInputSink, MeasureError,
};
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use tauri::Emitter;
use tauri::{AppHandle, Manager};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WiredTrackingRequest {
    pub output_uid: String,
    pub input_uid: String,
    #[serde(default)]
    pub input_channel: u32,
    pub sample_rate: u32,
    /// The checked level, which the clicks stay below, dBFS.
    pub level_dbfs: f32,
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
    /// The mic stream and the click train; `None` while a wired sweep plays,
    /// which needs the measurement engine for itself.
    running: Option<(LiveInput, ClickTrainPlayer)>,
    source: Source,
    /// Dropped last, after the mic stream has stopped.
    _rates: crate::measure_commands::RatesInUse,
}

/// What it takes to start the mic stream and the clicks, also after a sweep.
#[derive(Clone)]
struct Source {
    mic: LiveInputConfig,
    train: ClickTrainConfig,
    /// Index the tracker gives the next sample, across all mic streams.
    next_sample: Arc<AtomicU64>,
    /// Set when the mic stream ended by itself.
    lost: Arc<AtomicBool>,
}

impl Source {
    fn start(
        &self,
        app: &AppHandle,
        chunks: impl FnMut(u64, Vec<f32>) + Send + 'static,
    ) -> Result<(LiveInput, ClickTrainPlayer), RemoteError> {
        let sink = numbered(Arc::clone(&self.next_sample), self.mic.sample_rate, chunks);
        let (lost, owner) = (Arc::clone(&self.lost), app.clone());
        let on_lost = Box::new(move |error: &MeasureError| {
            tracing::warn!("wired live input was lost: {error}");
            lost.store(true, Ordering::Release);
            // Ending the session waits for the thread this runs on.
            std::thread::spawn(move || end_lost_session(&owner));
        });
        let input = nf_measure::start_live_input(&self.mic, None, sink, on_lost)
            .map_err(|error| RemoteError::new("remote.tracking.input", error.to_string()))?;
        // On failure `input` drops here, which stops the stream.
        let clicks = crate::remote_commands::start_clicks(app, &self.train)?;
        Ok((input, clicks))
    }
}

/// Number the samples of a mic stream on after those of the one before it,
/// one second later, as the tracker reads one stream.
fn numbered(
    next: Arc<AtomicU64>,
    sample_rate: u32,
    mut chunks: impl FnMut(u64, Vec<f32>) + Send + 'static,
) -> LiveInputSink {
    let offset = match next.load(Ordering::Acquire) {
        0 => 0,
        heard => heard + u64::from(sample_rate),
    };
    Box::new(move |first, samples| {
        let first = offset + first;
        next.store(first + samples.len() as u64, Ordering::Release);
        chunks(first, samples);
    })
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
    if let Some(running) = session.running {
        silence(running);
    }
    session.worker.end(reason);
}

/// End the wired session when its mic stream is lost, so the clicks do not
/// play on for a microphone that hears nothing.
fn end_lost_session(app: &AppHandle) {
    let session = app.try_state::<WiredTracking>().and_then(|state| {
        let mut slot = state.0.lock().ok()?;
        slot.take_if(|session| session.source.lost.load(Ordering::Acquire))
    });
    if let Some(session) = session {
        end_session(session, "the microphone stopped sending sound");
    }
}

/// Stop the clicks and the mic stream, and wait for both.
fn silence((input, clicks): (LiveInput, ClickTrainPlayer)) {
    crate::remote_commands::stop_clicks(clicks);
    if let Err(error) = input.stop() {
        tracing::warn!("wired live input ended with an error: {error}");
    }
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

/// Locating stopped for a wired sweep or level check; dropping it goes on.
pub struct SweepPause {
    app: Option<AppHandle>,
}

/// Stop the clicks and the mic stream, and pause locating, while the
/// measurement engine plays at `level_dbfs`. The clicks come back at that level
/// at most. A no-op guard when no wired session runs.
pub fn pause_for_sweep(app: &AppHandle, level_dbfs: f32) -> SweepPause {
    let running = app.try_state::<WiredTracking>().and_then(|state| {
        let mut slot = state.0.lock().ok()?;
        let session = slot.as_mut()?;
        session.worker.pause();
        session.source.train.level_dbfs = click_level(level_dbfs);
        Some(session.running.take())
    });
    if let Some(running) = running {
        // Stopping joins their threads; keep it outside the lock.
        if let Some(running) = running {
            silence(running);
        }
        return SweepPause {
            app: Some(app.clone()),
        };
    }
    SweepPause { app: None }
}

impl Drop for SweepPause {
    fn drop(&mut self) {
        if let Some(app) = self.app.take() {
            resume(&app);
        }
    }
}

/// Restart the mic stream and the clicks after a sweep and resume locating.
/// Ends the session when they cannot restart.
fn resume(app: &AppHandle) {
    let Some(state) = app.try_state::<WiredTracking>() else {
        return;
    };
    let Some((source, chunks)) = state.0.lock().ok().and_then(|slot| {
        slot.as_ref()
            .filter(|session| session.running.is_none())
            .map(|session| (session.source.clone(), session.worker.chunk_sender()))
    }) else {
        return;
    };
    let started = source.start(app, chunks);
    let Ok(mut slot) = state.0.lock() else {
        return;
    };
    match (
        slot.as_mut().filter(|session| session.running.is_none()),
        started,
    ) {
        (Some(session), Ok(running)) => {
            session.running = Some(running);
            session.worker.resume();
        }
        (Some(_), Err(error)) => {
            if let Some(session) = slot.take() {
                drop(slot);
                end_session(session, &format!("locating failed: {}", error.message));
            }
        }
        (None, Ok(running)) => {
            drop(slot);
            silence(running);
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
    let [left_channel, right_channel] = channels_for(request.output_pair, request.swapped);
    let source = Source {
        train: ClickTrainConfig {
            output_uid: request.output_uid.clone(),
            left_channel,
            right_channel,
            sample_rate: request.sample_rate,
            level_dbfs: click_level(request.level_dbfs),
        },
        next_sample: Arc::default(),
        lost: Arc::default(),
        mic: LiveInputConfig {
            output_uid: request.output_uid,
            input_uid: request.input_uid,
            input_channel: request.input_channel,
            sample_rate: request.sample_rate,
        },
    };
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
    let rates = crate::measure_commands::RatesInUse::new();
    let running = source.start(&app, worker.chunk_sender())?;
    let state = app.state::<WiredTracking>();
    let mut slot = state
        .0
        .lock()
        .map_err(|_| RemoteError::new("remote.tracking", "The tracking state is unavailable."))?;
    *slot = Some(WiredSession {
        worker,
        running: Some(running),
        source,
        _rates: rates,
    });
    drop(slot);
    // The mic may have gone while the clicks started.
    end_lost_session(&app);
    Ok(())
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

    #[test]
    fn a_new_mic_stream_is_numbered_on_after_the_one_before() {
        let next = Arc::new(AtomicU64::new(0));
        let heard = Arc::new(Mutex::new(Vec::new()));
        for _ in 0..2 {
            let heard = Arc::clone(&heard);
            let mut stream = numbered(Arc::clone(&next), 48_000, move |first, samples| {
                heard.lock().unwrap().push((first, samples.len()));
            });
            stream(0, vec![0.0; 960]);
            stream(960, vec![0.0; 40]);
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [(0, 960), (960, 40), (49_000, 960), (49_960, 40)]
        );
    }
}
