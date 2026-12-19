use super::super::{CancelToken, HookGuard, MeasureError, OutputRoute};
use super::default_backend;
use super::{PlaybackOptions, PlaybackPlan};
use nf_room::live::ClickSchedule;
use nf_room::locate::{click, ClickBand};
use std::time::{SystemTime, UNIX_EPOCH};
/// A looping two-channel click train for live locating.
#[derive(Clone, Debug)]
pub struct ClickTrainConfig {
    pub output_uid: String,
    /// Device channel of the left speaker.
    pub left_channel: u16,
    /// Device channel of the right speaker.
    pub right_channel: u16,
    pub sample_rate: u32,
    /// Peak level of each click.
    pub level_dbfs: f32,
}

impl ClickTrainConfig {
    fn validate(&self) -> Result<(), MeasureError> {
        if self.output_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "output device UID is empty".to_string(),
            ));
        }
        if self.left_channel == self.right_channel {
            return Err(MeasureError::InvalidConfig(
                "left and right click channels must differ".to_string(),
            ));
        }
        if !(8_000..=192_000).contains(&self.sample_rate) {
            return Err(MeasureError::InvalidConfig(format!(
                "click sample rate {} Hz is outside 8–192 kHz",
                self.sample_rate
            )));
        }
        if !self.level_dbfs.is_finite() || !(-60.0..=0.0).contains(&self.level_dbfs) {
            return Err(MeasureError::InvalidConfig(
                "click level must be between −60 and 0 dBFS".to_string(),
            ));
        }
        Ok(())
    }
}

/// One loop period of the click schedule with band B clicks: left on the
/// first timeline, right on the second.
pub(super) fn click_train_plan(config: &ClickTrainConfig) -> PlaybackPlan {
    let schedule = ClickSchedule::new(config.sample_rate);
    let period = schedule.period_samples as usize;
    // `click` peaks at 0.5.
    let gain = 2.0 * 10.0_f32.powf(config.level_dbfs / 20.0);
    let [left, right] = schedule.render(&click(ClickBand::B, config.sample_rate), 1);
    let scale = |channel: &[f64]| -> Vec<f32> {
        channel[..period]
            .iter()
            .map(|sample| *sample as f32 * gain)
            .collect()
    };
    PlaybackPlan {
        output_uid: config.output_uid.clone(),
        output_channel: u32::from(config.left_channel),
        output_route: OutputRoute::Channel(config.left_channel),
        sample_rate: config.sample_rate,
        total_frames: period,
        pre_roll_frames: 0,
        sweep_frames: period,
        tail_frames: 0,
        playback: scale(&left),
        second_playback: Some(scale(&right)),
        second_channel: config.right_channel,
        looping: true,
    }
}

/// A click train playing on a worker thread until [`ClickTrainPlayer::stop`].
/// Live processing stays suspended while it plays.
pub struct ClickTrainPlayer {
    cancel: CancelToken,
    worker: Option<std::thread::JoinHandle<Result<Option<u64>, MeasureError>>>,
}

impl ClickTrainPlayer {
    /// Stop the clicks, restore live processing and report how playback ended.
    pub fn stop(mut self) -> Result<(), MeasureError> {
        self.finish()
    }

    fn finish(&mut self) -> Result<(), MeasureError> {
        self.cancel.cancel();
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        match worker.join() {
            Ok(Ok(_)) | Ok(Err(MeasureError::Cancelled)) => Ok(()),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(MeasureError::Backend(
                "click playback thread panicked".to_string(),
            )),
        }
    }
}

impl Drop for ClickTrainPlayer {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// Start the looping click train for live locating on a worker thread. The
/// output route option is ignored: the config names both channels. Device
/// errors are reported by [`ClickTrainPlayer::stop`].
pub fn start_click_train(
    config: &ClickTrainConfig,
    mut options: PlaybackOptions,
) -> Result<ClickTrainPlayer, MeasureError> {
    config.validate()?;
    let plan = click_train_plan(config);
    let hook = options.hook.take();
    let mut backend = options.backend.take().unwrap_or_else(default_backend);
    let cancel = options.cancel.take().unwrap_or_default();
    let worker_cancel = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("nf-click-train".to_string())
        .spawn(move || {
            let mut guard = HookGuard::suspend(hook)?;
            let outcome = backend.play(&plan, &worker_cancel);
            backend.stop();
            guard.restore();
            outcome
        })
        .map_err(|error| MeasureError::Backend(format!("cannot start click playback: {error}")))?;
    Ok(ClickTrainPlayer {
        cancel,
        worker: Some(worker),
    })
}

pub(super) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}
