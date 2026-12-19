//! Dedicated Correction-stage control and Tauri commands.
//!
//! The desktop shell used to mirror `nf-room` designs into the user EQ because
//! `get_state`/`set_settings` only understood `GlobalEq`. The Correction stage
//! now has its own control surface:
//!
//! ```text
//! get_correction          -> source, bands, preamp/headroom, bypass state
//! set_correction          -> publish a new immutable CorrectionBank
//! correction_set_bypass   -> atomic hold-to-bypass, no recompile
//! correction_apply_profile-> load a profile's correction into the stage
//! ```
//!
//! Parameter updates use the lock-free triple buffer from `nf-correction`: the
//! UI/control thread compiles the new bank, the audio thread adopts it with a
//! fixed-size copy. Bypass is a single atomic load per block, so holding the
//! A/B key never blocks the audio callback.

use crate::check_commands::{CheckControl, CheckPacket};
use crate::profile_store::ProfileStore;
use crate::{AppState, CommandError};
use nf_correction::{
    chain_headroom, triple_buffer, ChainHeadroom, Consumer, CorrectionBank, CorrectionSettings,
    CorrectionStage, Producer,
};
use nf_eq::{EqEngine, GlobalEq};
use nf_profile::Profile;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

/// Tauri event emitted whenever the live Correction stage changes.
///
/// The desktop UI and the remote phone both drive the same
/// [`CorrectionControl`]; this event is the single refresh signal for the
/// desktop window.
pub const CORRECTION_EVENT: &str = "correction://changed";

/// Publish a snapshot to any listening desktop window.
pub fn emit_correction(app: &AppHandle, snapshot: &CorrectionSnapshot) {
    let _ = app.emit(CORRECTION_EVENT, snapshot);
    crate::tray::sync(app, snapshot);
}

/// Control-thread state for the Correction stage.
pub struct CorrectionControl {
    settings: CorrectionSettings,
    delay_ms: [f32; 2],
    bank: CorrectionBank,
    bypassed: Arc<AtomicBool>,
    producer: Option<Producer<CorrectionBank>>,
    sample_rate: u32,
    /// The tone (user EQ) the live engine plays, used for the whole-chain
    /// headroom search. Set from the app's settings via [`set_tone`](Self::set_tone).
    tone: GlobalEq,
    /// `safety.autoGain` of the active profile. On by default, as in the profile.
    auto_headroom: bool,
    /// Applied whole-chain headroom per branch (<= 0 dB each), the values the
    /// audio thread ramps to. Each branch has its own gain.
    applied_headroom: ChainHeadroom,
    /// Listen-step loudness offset in dB, folded into one branch gain so the
    /// corrected and uncorrected sound play at matched loudness. 0 when closed.
    compare_offset_db: f32,
    /// Control side of the tone hand-off, present while a session is attached.
    tone_producer: Option<Producer<TonePacket>>,
    /// Sequence number of the last published [`TonePacket`].
    tone_seq: u64,
    /// Rate the audio thread actually runs at (0 until `prepare`), reported
    /// by the live chain so later bank and tone builds match it.
    live_rate: Arc<AtomicU32>,
    /// Software volume level `0.0..=1.0` as f32 bits, read by the live chain.
    software_volume: Arc<AtomicU32>,
    /// Software mute, read by the live chain. Not persisted: a restart is never silent.
    software_muted: Arc<AtomicBool>,
    /// True while the active output's own volume is writable: the live chain
    /// then leaves the level to the device and applies no software level.
    hardware_volume: Arc<AtomicBool>,
    /// True while the active output's own mute is writable: the live chain
    /// then ignores the software mute.
    hardware_mute: Arc<AtomicBool>,
    /// Active profile limiter ceiling (`safety.limiterCeilingDbfs`) as f32
    /// bits, read by the live chain once per block.
    limiter_ceiling_dbfs: Arc<AtomicU32>,
    /// Count of output blocks that reached 0 dBFS, bumped by the live chain.
    /// Shared across sessions so one watcher serves every session.
    clip_blocks: Arc<AtomicU32>,
    /// Temporary Check-tab override, published to the stage after Tone. It
    /// shares the session's lifetime and is never saved.
    pub(crate) check: CheckControl,
    /// Night strength 0..=1 from the active room profile's target.
    night_amount: f32,
    /// Last known listening volume 0..=1, which scales the Night add-on.
    night_volume: f32,
}

impl Default for CorrectionControl {
    fn default() -> Self {
        let sample_rate = 48_000;
        Self {
            software_volume: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            limiter_ceiling_dbfs: Arc::new(AtomicU32::new(
                crate::live_chain::DEFAULT_LIMITER_CEILING_DBFS.to_bits(),
            )),
            software_muted: Arc::new(AtomicBool::new(false)),
            hardware_volume: Arc::new(AtomicBool::new(false)),
            hardware_mute: Arc::new(AtomicBool::new(false)),
            clip_blocks: Arc::new(AtomicU32::new(0)),
            settings: CorrectionSettings::none(),
            delay_ms: [0.0; 2],
            bank: CorrectionBank::flat(sample_rate),
            bypassed: Arc::new(AtomicBool::new(false)),
            producer: None,
            sample_rate,
            tone: GlobalEq::default(),
            auto_headroom: true,
            applied_headroom: ChainHeadroom::default(),
            compare_offset_db: 0.0,
            tone_producer: None,
            tone_seq: 0,
            live_rate: Arc::new(AtomicU32::new(0)),
            check: CheckControl::default(),
            night_amount: 0.0,
            night_volume: 1.0,
        }
    }
}

/// Fold the Listen-step compare offset into one branch gain. `offset_db` is
/// the gain the bypass (uncorrected) branch needs to play as loud as the
/// active (corrected) one. Both branch gains must stay <= 0 dB, so the louder
/// branch is turned down instead of boosting the quieter one.
fn with_compare_offset(headroom: ChainHeadroom, offset_db: f32) -> ChainHeadroom {
    if offset_db < 0.0 {
        ChainHeadroom {
            bypass_db: headroom.bypass_db + offset_db,
            ..headroom
        }
    } else if offset_db > 0.0 {
        ChainHeadroom {
            active_db: headroom.active_db - offset_db,
            ..headroom
        }
    } else {
        headroom
    }
}

impl CorrectionControl {
    /// Shared bypass flag read by the audio thread.
    // macOS live sessions call this; the unit tests drive it on every platform.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn bypassed_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.bypassed)
    }

    /// Processing latency of the active correction bank in samples: 0 without
    /// speaker delay, the fixed windowed-sinc bulk latency with a delay.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn latency_samples(&self) -> usize {
        self.bank.latency_samples()
    }

    /// Clipped-block counter the live chain bumps; the tray watches it.
    pub fn clip_counter(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.clip_blocks)
    }

    /// Active limiter ceiling in dBFS, from the active profile's safety block.
    #[cfg(test)]
    pub fn limiter_ceiling_dbfs(&self) -> f32 {
        f32::from_bits(self.limiter_ceiling_dbfs.load(Ordering::Relaxed))
    }

    /// Shared limiter ceiling flag read by the live chain.
    #[cfg(test)]
    pub fn limiter_ceiling_flag(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.limiter_ceiling_dbfs)
    }

    /// Software volume level `0.0..=1.0`, the last value accepted by [`set_software_volume`](Self::set_software_volume).
    pub fn software_volume(&self) -> f32 {
        f32::from_bits(self.software_volume.load(Ordering::Relaxed))
    }

    /// Set the software volume level. Rejects anything outside `0.0..=1.0`.
    pub fn set_software_volume(&self, level: f32) -> Result<(), String> {
        if !level.is_finite() || !(0.0..=1.0).contains(&level) {
            return Err("Software volume must be between 0 and 1.".to_string());
        }
        self.software_volume
            .store(level.to_bits(), Ordering::Relaxed);
        Ok(())
    }

    pub fn software_muted(&self) -> bool {
        self.software_muted.load(Ordering::Relaxed)
    }

    pub fn set_software_muted(&self, muted: bool) {
        self.software_muted.store(muted, Ordering::Relaxed);
    }

    /// Record which controls the active output owns, so the live chain applies
    /// the software level and mute only where the device has none.
    pub fn set_hardware_controls(&self, volume: bool, mute: bool) {
        self.hardware_volume.store(volume, Ordering::Relaxed);
        self.hardware_mute.store(mute, Ordering::Relaxed);
    }

    /// `(volume, mute)`: whether the active output owns each control.
    #[cfg(test)]
    pub fn hardware_controls(&self) -> (bool, bool) {
        (
            self.hardware_volume.load(Ordering::Relaxed),
            self.hardware_mute.load(Ordering::Relaxed),
        )
    }

    /// Current snapshot for the UI and tests.
    pub fn snapshot(&self) -> CorrectionSnapshot {
        CorrectionSnapshot {
            settings: self.settings.clone(),
            bypassed: self.bypassed.load(Ordering::Relaxed),
            compare_offset_db: self.compare_offset_db,
            headroom_db: self.reported_headroom_db(self.branch_is_bypass()),
            active_headroom_db: self.reported_headroom_db(false),
            bypass_headroom_db: self.reported_headroom_db(true),
            preamp_db: self.bank.preamp_db(),
            peak_gain_db: self.bank.peak_gain_db(),
            peak_frequency_hz: self.bank.peak_frequency_hz(),
            stage_count: self.bank.stage_count(),
            sample_rate: self.sample_rate,
            channel_delay_ms: self.delay_ms,
        }
    }

    /// Set the "Align arrival times" delay (left, right) in milliseconds and
    /// republish the bank. The bank validates that at most one channel is
    /// delayed and that each value is within 0..=20 ms.
    pub fn set_channel_delay(&mut self, delay: [f32; 2]) -> Result<CorrectionSnapshot, String> {
        self.sync_live_rate();
        let bank = self
            .bank
            .with_channel_delay_ms(delay)
            .map_err(str::to_string)?;
        self.delay_ms = delay;
        self.bank = bank;
        self.publish();
        self.refresh_headroom();
        Ok(self.snapshot())
    }

    /// Record the tone (user EQ) the app plays and recompute the whole-chain
    /// headroom against it. Called whenever the app's EQ settings change.
    pub fn set_tone(&mut self, tone: GlobalEq) {
        self.sync_live_rate();
        self.tone = tone;
        self.refresh_headroom();
    }

    /// Whether the branch currently heard is the bypass one: the correction is
    /// off or Compare is held.
    fn branch_is_bypass(&self) -> bool {
        !self.bank.enabled() || self.bypassed.load(Ordering::Relaxed)
    }

    /// The total automatic attenuation one branch plays, for the Safety meter.
    /// With `safety.autoGain` on, a branch carries the correction preamp and its
    /// own whole-chain headroom gain, so the total is their sum (<= 0). The two
    /// branches differ, so the level may change when Compare is held. With it
    /// off, this is the pre-existing cascade-only value for both.
    fn reported_headroom_db(&self, bypass_branch: bool) -> f32 {
        if self.auto_headroom {
            (self.bank.preamp_db() + self.applied_headroom.heard_db(bypass_branch)).min(0.0)
        } else {
            self.bank.headroom_db()
        }
    }

    /// If the audio thread reported a rate other than the one the bank and
    /// tone were built for (Core Audio started at a different rate than the
    /// probe), adopt it and republish the bank at that rate. Control thread only.
    fn sync_live_rate(&mut self) {
        let live = self.live_rate.load(Ordering::Acquire);
        if live == 0 || live == self.sample_rate {
            return;
        }
        self.sample_rate = live;
        if let Ok(bank) = self
            .compile_bank(live, &self.settings, self.night_amount)
            .and_then(|b| {
                b.with_channel_delay_ms(self.delay_ms)
                    .map_err(str::to_string)
            })
        {
            self.bank = bank;
            self.publish();
        }
    }

    /// Call once the live session has started: picks up the rate the audio
    /// thread settled on and republishes bank, tone and headroom at it.
    #[cfg(target_os = "macos")]
    pub fn refresh_after_start(&mut self) {
        self.sync_live_rate();
        self.refresh_headroom();
    }

    /// Recompute the whole-chain automatic headroom for the current correction
    /// and tone, store it for the snapshot, and publish tone and headroom to
    /// the audio thread as one [`TonePacket`]. The headroom is zero when
    /// `safety.autoGain` is off. Control thread only.
    fn refresh_headroom(&mut self) {
        let engine = EqEngine::new(self.sample_rate, 2, self.tone.clone()).ok();
        let applied = match (&engine, self.auto_headroom) {
            (Some(engine), true) => chain_headroom(&self.bank, engine),
            _ => ChainHeadroom::default(),
        };
        let applied = with_compare_offset(applied, self.compare_offset_db);
        self.applied_headroom = applied;
        self.publish_tone(engine, applied);
    }

    /// Hand a freshly built tone engine and its headroom to the audio thread.
    /// The value the triple buffer returns is the engine the audio thread
    /// swapped out earlier (or an unread one); it is dropped here, never on the
    /// audio thread.
    fn publish_tone(&mut self, engine: Option<EqEngine>, headroom: ChainHeadroom) {
        if let Some(producer) = self.tone_producer.as_mut() {
            self.tone_seq += 1;
            let retired = producer.write(TonePacket {
                seq: self.tone_seq,
                engine: engine.map(Box::new),
                headroom,
            });
            drop(retired);
        }
    }

    /// Offline self-test of the bypass crossfade on the live stage code.
    ///
    /// Runs a 1 kHz tone through a copy of the current bank: 100 ms wet, then
    /// 100 ms with bypass held. The bypass path must settle onto the
    /// level-matched, delay-aligned reference within the crossfade ramp.
    pub(crate) fn bypass_crossfade_selftest(&self) -> CrossfadeSelfTest {
        let sample_rate = self.sample_rate as usize;
        let phase = sample_rate / 10;
        let total = phase * 2;
        let amplitude = 0.1_f32;
        let omega = 2.0 * std::f32::consts::PI * 1_000.0 / self.sample_rate as f32;
        let mut interleaved = vec![0.0_f32; total * 2];
        for frame in 0..total {
            let value = amplitude * (omega * frame as f32).sin();
            interleaved[frame * 2] = value;
            interleaved[frame * 2 + 1] = value;
        }
        let input = interleaved.clone();

        let mut stage = CorrectionStage::with_bank(self.bank);
        let (wet, dry) = interleaved.split_at_mut(phase * 2);
        if stage.process_interleaved(wet, false).is_err()
            || stage.process_interleaved(dry, true).is_err()
        {
            return CrossfadeSelfTest {
                completed: false,
                settle_ms: f64::NAN,
                max_error: f64::NAN,
            };
        }

        // Expected bypass output: the input, delayed per channel, at the
        // designed preamp level. Delays are whole samples in this check.
        let preamp = self.bank.preamp_linear();
        let delays = self
            .delay_ms
            .map(|ms| ms * self.sample_rate as f32 / 1_000.0);
        let bank_latency = self.bank.latency_samples();
        let reference = |frame: usize, channel: usize| -> f32 {
            let delay = bank_latency + delays[channel].round() as usize;
            if frame < delay {
                0.0
            } else {
                input[(frame - delay) * 2 + channel] * preamp
            }
        };
        let mut last_bad: Option<usize> = None;
        let mut max_error = 0.0_f64;
        for frame in phase..total {
            for channel in 0..2 {
                let error =
                    f64::from((interleaved[frame * 2 + channel] - reference(frame, channel)).abs());
                max_error = max_error.max(error);
                if error > CROSSFADE_TOLERANCE {
                    last_bad = Some(frame);
                }
            }
        }
        let settle_frames = match last_bad {
            Some(frame) => frame - phase + 1,
            None => 0,
        };
        let settle_ms = settle_frames as f64 / sample_rate as f64 * 1_000.0;
        CrossfadeSelfTest {
            completed: settle_ms <= f64::from(nf_correction::BYPASS_CROSSFADE_MS) + 2.0
                && max_error.is_finite(),
            settle_ms,
            max_error,
        }
    }

    /// Compile `settings` with the Night shelves for a room correction.
    fn compile_bank(
        &self,
        sample_rate: u32,
        settings: &CorrectionSettings,
        night_amount: f32,
    ) -> Result<CorrectionBank, String> {
        let night = if settings.source == nf_correction::CorrectionSource::Room {
            nf_correction::night_bands(night_amount, self.night_volume)
        } else {
            None
        };
        CorrectionBank::from_settings_with_night(sample_rate, settings, night)
            .map_err(|error| error.to_string())
    }

    /// Follow the listening volume for the Night add-on. Rebuilds and publishes
    /// the bank only when Night is on and its strength step changes.
    pub fn set_night_volume(&mut self, level: f32) {
        let before = nf_correction::night_strength(self.night_volume);
        self.night_volume = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let after = nf_correction::night_strength(self.night_volume);
        if self.night_amount <= 0.0 || (after - before).abs() < 1e-6 {
            return;
        }
        self.sync_live_rate();
        let rebuilt = self
            .compile_bank(self.sample_rate, &self.settings, self.night_amount)
            .and_then(|bank| {
                bank.with_channel_delay_ms(self.delay_ms)
                    .map_err(str::to_string)
            });
        if let Ok(bank) = rebuilt {
            self.bank = bank;
            self.publish();
            self.refresh_headroom();
        }
    }

    /// Validate and publish new settings.
    ///
    /// If the audio session is running, the new bank is handed to the audio
    /// thread without restarting Core Audio.
    pub fn set_settings(
        &mut self,
        settings: CorrectionSettings,
    ) -> Result<CorrectionSnapshot, String> {
        self.sync_live_rate();
        settings.validate().map_err(|error| error.to_string())?;
        let delay = if settings.source == self.settings.source {
            self.delay_ms
        } else {
            [0.0; 2]
        };
        let bank = self
            .compile_bank(self.sample_rate, &settings, self.night_amount)?
            .with_channel_delay_ms(delay)
            .map_err(str::to_string)?;
        self.delay_ms = delay;
        self.settings = settings;
        self.bank = bank;
        self.publish();
        self.refresh_headroom();
        Ok(self.snapshot())
    }

    /// Whether the Correction switch is on (independent of A/B bypass).
    pub fn is_enabled(&self) -> bool {
        self.settings.enabled
    }

    /// Whether the level-matched A/B hold is currently bypassing the stage.
    pub fn is_bypassed(&self) -> bool {
        self.bypassed.load(Ordering::Relaxed)
    }

    /// Turn the Correction stage on or off. This is the same state change the
    /// UI Correction switch makes: the bands are kept, but the stage is
    /// bypassed while disabled. Bypass is cleared when disabling so a stale
    /// A/B hold cannot mask the switch state.
    pub fn set_enabled(&mut self, enabled: bool) -> Result<CorrectionSnapshot, String> {
        let mut settings = self.settings.clone();
        settings.enabled = enabled;
        let snapshot = self.set_settings(settings)?;
        if !enabled {
            self.bypassed.store(false, Ordering::Release);
        }
        Ok(CorrectionSnapshot {
            bypassed: self.bypassed.load(Ordering::Relaxed),
            ..snapshot
        })
    }

    /// Toggle the level-matched A/B bypass. This only sets an atomic; it never
    /// recompiles coefficients or touches the user EQ.
    pub fn set_bypass(&mut self, bypassed: bool) -> CorrectionSnapshot {
        self.bypassed.store(bypassed, Ordering::Release);
        self.snapshot()
    }

    /// Set the loudness offset that level-matches the two Compare branches
    /// while the Listen step is open, or clear it with `None`. The offset is
    /// folded into one branch gain of the headroom the control publishes.
    pub fn set_compare_offset(
        &mut self,
        offset_db: Option<f32>,
    ) -> Result<CorrectionSnapshot, String> {
        let offset_db = offset_db.unwrap_or(0.0);
        if !offset_db.is_finite() || !(-12.0..=12.0).contains(&offset_db) {
            return Err("compare offset must be finite and within ±12 dB".to_string());
        }
        self.compare_offset_db = offset_db;
        self.refresh_headroom();
        Ok(self.snapshot())
    }

    /// Load a profile's correction into the stage. A profile with no
    /// correction disables the stage rather than leaving a stale design.
    pub fn apply_profile(&mut self, profile: &Profile) -> Result<CorrectionSnapshot, String> {
        self.sync_live_rate();
        let settings =
            CorrectionSettings::from_profile(profile).map_err(|error| error.to_string())?;
        let delay_ms = match &profile.correction {
            nf_profile::Correction::Room(room) => {
                [room.channel_delay_ms.left, room.channel_delay_ms.right]
            }
            _ => [0.0; 2],
        };
        let night_amount = match &profile.correction {
            nf_profile::Correction::Room(room) => room
                .target
                .as_ref()
                .map_or(0.0, |target| target.night_amount as f32),
            _ => 0.0,
        };
        let bank = self
            .compile_bank(self.sample_rate, &settings, night_amount)?
            .with_channel_delay_ms(delay_ms)
            .map_err(str::to_string)?;
        self.delay_ms = delay_ms;
        self.night_amount = night_amount;
        self.settings = settings;
        self.bank = bank;
        self.auto_headroom = profile.safety.auto_gain;
        let ceiling =
            crate::live_chain::sanitize_limiter_ceiling_dbfs(profile.safety.limiter_ceiling_dbfs);
        self.limiter_ceiling_dbfs
            .store(ceiling.to_bits(), Ordering::Relaxed);
        self.publish();
        self.refresh_headroom();
        Ok(self.snapshot())
    }

    /// Build the audio-thread runtime at the session sample rate.
    ///
    /// This creates the triple buffer and keeps the producer on the control
    /// side. The returned consumer belongs to the live processor.
    // macOS live sessions call this; the unit tests drive it on every platform.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn prepare_session(&mut self, sample_rate: u32) -> Result<CorrectionRuntime, String> {
        self.sample_rate = sample_rate;
        self.live_rate.store(0, Ordering::Release);
        let bank = self
            .compile_bank(sample_rate, &self.settings, self.night_amount)?
            .with_channel_delay_ms(self.delay_ms)
            .map_err(str::to_string)?;
        self.bank = bank;
        self.refresh_headroom();
        let tone = EqEngine::new(sample_rate, 2, self.tone.clone()).map_err(|e| e.to_string())?;
        let (producer, consumer) = triple_buffer(bank);
        self.producer = Some(producer);
        let initial = TonePacket {
            seq: 0,
            engine: None,
            headroom: self.applied_headroom,
        };
        let (tone_producer, tone_consumer) = triple_buffer(initial);
        self.tone_producer = Some(tone_producer);
        self.tone_seq = 0;
        Ok(CorrectionRuntime {
            stage: CorrectionStage::with_bank(bank),
            consumer,
            bypassed: self.bypassed_flag(),
            tone: Box::new(tone),
            headroom: self.applied_headroom,
            tone_consumer,
            live_rate: Arc::clone(&self.live_rate),
            software_volume: Arc::clone(&self.software_volume),
            software_muted: Arc::clone(&self.software_muted),
            hardware_volume: Arc::clone(&self.hardware_volume),
            hardware_mute: Arc::clone(&self.hardware_mute),
            limiter_ceiling_dbfs: Arc::clone(&self.limiter_ceiling_dbfs),
            clip_blocks: self.clip_counter(),
            check: self.check.attach(sample_rate, Arc::clone(&self.live_rate)),
        })
    }

    /// Drop the audio-thread handoff when the session stops. Any Check
    /// override ends with the session.
    // macOS live sessions call this; the unit tests drive it on every platform.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn clear_session(&mut self) {
        self.producer = None;
        self.tone_producer = None;
        self.check.detach();
        self.live_rate.store(0, Ordering::Release);
    }

    /// Publish the current bank if a session is attached.
    fn publish(&mut self) {
        if let Some(producer) = self.producer.as_mut() {
            producer.write(self.bank);
        }
    }
}

/// Audio-thread handles created by [`CorrectionControl::prepare_session`].
pub struct CorrectionRuntime {
    pub stage: CorrectionStage,
    pub consumer: Consumer<CorrectionBank>,
    pub bypassed: Arc<AtomicBool>,
    /// The tone engine at the session rate, owned by the audio thread.
    pub tone: Box<EqEngine>,
    /// Whole-chain headroom of both branches that goes with `tone`.
    pub headroom: ChainHeadroom,
    /// Later tone and headroom updates, adopted together.
    pub tone_consumer: Consumer<TonePacket>,
    /// The audio thread stores its actual sample rate here in `prepare`.
    pub live_rate: Arc<AtomicU32>,
    /// Software volume level shared with the control side.
    pub software_volume: Arc<AtomicU32>,
    /// Software mute shared with the control side.
    pub software_muted: Arc<AtomicBool>,
    /// Whether the active output owns its volume, shared with the control side.
    pub hardware_volume: Arc<AtomicBool>,
    /// Whether the active output owns its mute, shared with the control side.
    pub hardware_mute: Arc<AtomicBool>,
    /// Active profile limiter ceiling in dBFS as f32 bits.
    pub limiter_ceiling_dbfs: Arc<AtomicU32>,
    /// Bumped once per output block with a sample at or past 0 dBFS.
    pub clip_blocks: Arc<AtomicU32>,
    /// Check-stage packets (mix, gain, emulation), adopted after the tone.
    pub check: Consumer<CheckPacket>,
}

/// A tone engine and the whole-chain headroom of both branches computed for it,
/// published as one unit so the audio thread can never apply one without the
/// other.
///
/// `engine` is `None` only in the initial buffer contents and when the engine
/// could not be built (the audio thread then keeps what it has).
#[derive(Clone)]
pub struct TonePacket {
    pub seq: u64,
    pub engine: Option<Box<EqEngine>>,
    pub headroom: ChainHeadroom,
}

/// UI/diagnostics view of the Correction stage.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionSnapshot {
    pub settings: CorrectionSettings,
    pub bypassed: bool,
    /// Listen-step loudness offset in dB, folded into one branch gain so both
    /// Compare branches play at matched loudness. 0 when the step is closed.
    pub compare_offset_db: f32,
    /// Total automatic attenuation of the branch currently heard, in dB (<= 0):
    /// the active branch when correction is on and not bypassed, else the bypass
    /// branch. Each is the correction preamp plus that branch's own whole-chain
    /// headroom (correction, target and user boosts together), so the level may
    /// change when Compare is held. With `safety.autoGain` off it is the
    /// cascade-only value, as before.
    pub headroom_db: f32,
    /// Total automatic attenuation of the active (correction on) branch, in dB.
    pub active_headroom_db: f32,
    /// Total automatic attenuation of the bypass (correction off) branch, in dB.
    pub bypass_headroom_db: f32,
    pub preamp_db: f32,
    pub peak_gain_db: f32,
    pub peak_frequency_hz: f32,
    pub stage_count: usize,
    pub sample_rate: u32,
    /// Applied "Align arrival times" delay, (left, right) in milliseconds.
    pub channel_delay_ms: [f32; 2],
}

/// Result of [`CorrectionControl::bypass_crossfade_selftest`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossfadeSelfTest {
    /// True when the bypass path settled inside the crossfade window.
    pub completed: bool,
    /// Time from the bypass switch until the output stayed on the reference.
    pub settle_ms: f64,
    /// Largest absolute error after the switch, in full-scale units.
    pub max_error: f64,
}

/// Absolute tolerance used to decide the bypass path has settled.
pub(crate) const CROSSFADE_TOLERANCE: f64 = 1e-4;

#[tauri::command]
pub fn get_correction(state: State<'_, AppState>) -> Result<CorrectionSnapshot, CommandError> {
    let control = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
    Ok(control.snapshot())
}

#[tauri::command]
pub fn set_correction(
    settings: CorrectionSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        control
            .set_settings(settings)
            .map_err(|message| CommandError::new("correction.invalid", message))?
    };
    emit_correction(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub fn correction_set_bypass(
    bypassed: bool,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        control.set_bypass(bypassed)
    };
    emit_correction(&app, &snapshot);
    Ok(snapshot)
}

/// Set the loudness offset that level-matches the two Compare branches while
/// the Listen step is open, or clear it with `None`, and republish the stage.
#[tauri::command]
pub fn correction_set_compare_offset(
    offset_db: Option<f32>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        control
            .set_compare_offset(offset_db)
            .map_err(|message| CommandError::new("correction.compare_offset", message))?
    };
    emit_correction(&app, &snapshot);
    Ok(snapshot)
}

/// Gain in dB to add to the uncorrected "before" response so it plays as loud
/// as the corrected "after" one, from their pink-noise loudness.
#[tauri::command]
pub fn correction_compare_offset_db(
    frequencies_hz: Vec<f64>,
    before_db: Vec<f64>,
    after_db: Vec<f64>,
) -> Result<f64, CommandError> {
    if frequencies_hz.len() != before_db.len() || frequencies_hz.len() != after_db.len() {
        return Err(CommandError::new(
            "correction.compare_offset",
            "frequency and response lengths differ",
        ));
    }
    nf_room::loudness_offset_db(&frequencies_hz, &before_db, &after_db)
        .map_err(|error| CommandError::new("correction.compare_offset", error.to_string()))
}

/// Apply a Profile document to the live Correction stage and notify listeners.
pub fn apply_profile_document(
    app: &AppHandle,
    profile: &Profile,
) -> Result<CorrectionSnapshot, CommandError> {
    let state = app.state::<AppState>();
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        control
            .apply_profile(profile)
            .map_err(|message| CommandError::new("correction.invalid", message))?
    };
    emit_correction(app, &snapshot);
    Ok(snapshot)
}

/// Turn the Correction stage on or off and notify listeners, the same state
/// change as the tray's Correction item and the plugin IPC disable action.
pub fn set_correction_enabled(
    app: &AppHandle,
    enabled: bool,
) -> Result<CorrectionSnapshot, String> {
    let state = app.state::<AppState>();
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| "correction state lock poisoned".to_string())?;
        control.set_enabled(enabled)?
    };
    emit_correction(app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn correction_apply_profile(
    id: String,
    store: State<'_, ProfileStore>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    let store = store.inner().clone();
    let profile = tauri::async_runtime::spawn_blocking(move || store.get(&id))
        .await
        .map_err(|error| CommandError::internal(format!("profile worker failed: {error}")))?
        .map_err(CommandError::from)?;
    apply_profile_document(&app, &profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_correction::CorrectionSource;
    use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand};
    use nf_profile::{
        Correction, LatencyMode, OutputBinding, Profile, RoomRef, Safety, TargetRef, Tone,
        PROFILE_KIND, SCHEMA_VERSION,
    };

    fn room_profile(name: &str) -> Profile {
        Profile {
            schema_version: SCHEMA_VERSION,
            kind: PROFILE_KIND.to_string(),
            id: "room-test".to_string(),
            name: name.to_string(),
            output: OutputBinding::portable(48_000),
            correction: Correction::Room(RoomRef {
                channel_delay_ms: Default::default(),
                profile_id: "rm_test".to_string(),
                path: "room/rm_test/profile.json".to_string(),
                sha256: "a".repeat(64),
                bands: vec![
                    ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 80.0,
                        gain_db: -5.0,
                        q: 3.0,
                        channel: Channel::Both,
                    },
                    ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 200.0,
                        gain_db: 3.0,
                        q: 2.0,
                        channel: Channel::Both,
                    },
                ],
                preamp_db: -3.0,
                target: None,
                saved_targets: Vec::new(),
            }),
            tone: Tone {
                target: TargetRef::default(),
                user_eq: nf_eq::GlobalEq::default(),
            },
            safety: Safety::default(),
            latency_mode: LatencyMode::ZeroLatency,
            provenance: Vec::new(),
            extra: Default::default(),
        }
    }

    #[test]
    fn compare_offset_length_error_serializes_as_code_and_message() {
        let error = correction_compare_offset_db(vec![1.0], vec![], vec![]).unwrap_err();
        let value = serde_json::to_value(&error).expect("serialize");
        assert_eq!(
            value,
            serde_json::json!({
                "code": "correction.compare_offset",
                "message": "frequency and response lengths differ"
            })
        );
    }

    #[test]
    fn applying_a_room_profile_publishes_its_bands_and_keeps_user_eq_flat() {
        let profile = room_profile("Room");
        let mut control = CorrectionControl::default();
        control.apply_profile(&profile).expect("apply profile");
        let snapshot = control.snapshot();
        assert_eq!(snapshot.settings.source, CorrectionSource::Room);
        assert_eq!(snapshot.settings.bands.len(), 2);
        assert_eq!(snapshot.stage_count, 2);
        assert!(snapshot.settings.enabled);
        assert!(snapshot.headroom_db <= 0.0);
        assert!(snapshot.preamp_db <= 0.0);
        assert!(profile.tone.user_eq.parametric.bands.is_empty());
    }

    #[test]
    fn room_alignment_survives_session_setup_and_bypass() {
        let mut profile = room_profile("Room");
        let Correction::Room(room) = &mut profile.correction else {
            panic!("room")
        };
        room.channel_delay_ms.left = 1.0;
        let mut control = CorrectionControl::default();
        control.apply_profile(&profile).unwrap();
        control.set_enabled(false).unwrap();
        let mut runtime = control.prepare_session(48_000).unwrap();
        let mut left = [0.0; 100];
        let mut right = [0.0; 100];
        left[0] = 1.0;
        right[0] = 1.0;
        let latency = runtime.stage.bank().latency_samples();
        assert_eq!(latency, nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES);
        runtime.stage.process_stereo(&mut left, &mut right, true);
        assert_eq!(left[0], 0.0);
        assert_eq!(right[0], 0.0);
        assert!(left.iter().any(|sample| *sample > 0.0));
        assert!(right[latency] > 0.0);
    }

    #[test]
    fn reported_latency_follows_the_active_bank_delay() {
        let mut control = CorrectionControl::default();
        assert_eq!(control.latency_samples(), 0);
        let mut profile = room_profile("Room");
        control.apply_profile(&profile).expect("apply");
        assert_eq!(control.latency_samples(), 0);
        let runtime = control.prepare_session(48_000).expect("session");
        assert_eq!(runtime.stage.bank().latency_samples(), 0);
        control.clear_session();

        let Correction::Room(room) = &mut profile.correction else {
            panic!("room")
        };
        room.channel_delay_ms.left = 1.0;
        control.apply_profile(&profile).expect("apply");
        assert_eq!(
            control.latency_samples(),
            nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES
        );
        control.set_channel_delay([0.0, 0.0]).expect("clear delay");
        assert_eq!(control.latency_samples(), 0);
    }

    #[test]
    fn bypass_only_changes_the_correction_stage() {
        let mut control = CorrectionControl::default();
        control.apply_profile(&room_profile("Room")).expect("apply");
        let before = control.snapshot();
        assert!(!before.bypassed);
        let after = control.set_bypass(true);
        assert!(after.bypassed);
        assert_eq!(after.stage_count, before.stage_count);
        assert_eq!(after.settings, before.settings);
        assert_eq!(after.preamp_db, before.preamp_db);
        assert!(!control.set_bypass(false).bypassed);
    }

    #[test]
    fn preparing_a_session_publishes_the_actual_sample_rate() {
        let mut control = CorrectionControl::default();
        control.apply_profile(&room_profile("Room")).expect("apply");
        let mut runtime = control.prepare_session(44_100).expect("session");
        assert_eq!(runtime.stage.bank().sample_rate(), 44_100);
        assert_eq!(control.snapshot().sample_rate, 44_100);
        let published = *runtime.consumer.read();
        assert_eq!(published.sample_rate(), 44_100);
        // Bypass is shared with the audio thread.
        control.set_bypass(true);
        assert!(runtime.bypassed.load(Ordering::Relaxed));
        control.clear_session();
    }

    #[test]
    fn setting_correction_recompiles_and_validates() {
        let mut control = CorrectionControl::default();
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Headphone,
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db: 6.0,
                q: 1.0,
                channel: Channel::Both,
            }],
            preamp_db: 0.0,
        };
        let snapshot = control.set_settings(settings).expect("settings");
        assert_eq!(snapshot.settings.source, CorrectionSource::Headphone);
        assert!(snapshot.headroom_db < 0.0);

        let invalid = CorrectionSettings {
            bands: vec![ParametricBand {
                gain_db: 9.0,
                ..snapshot.settings.bands[0].clone()
            }],
            ..snapshot.settings.clone()
        };
        assert!(control.set_settings(invalid).is_err());
        assert_eq!(
            control.snapshot().settings.source,
            CorrectionSource::Headphone
        );
    }
    #[test]
    fn profile_limiter_ceiling_reaches_the_session_runtime() {
        let mut control = CorrectionControl::default();
        assert_eq!(
            control.limiter_ceiling_dbfs(),
            crate::live_chain::DEFAULT_LIMITER_CEILING_DBFS
        );
        let runtime = control.prepare_session(48_000).expect("session");
        assert_eq!(
            f32::from_bits(runtime.limiter_ceiling_dbfs.load(Ordering::Relaxed)),
            crate::live_chain::DEFAULT_LIMITER_CEILING_DBFS
        );
        control.clear_session();

        let mut profile = room_profile("Room");
        profile.safety.limiter_ceiling_dbfs = -2.5;
        control.apply_profile(&profile).expect("apply");
        assert_eq!(control.limiter_ceiling_dbfs(), -2.5);
        let runtime = control.prepare_session(48_000).expect("session");
        assert_eq!(
            f32::from_bits(runtime.limiter_ceiling_dbfs.load(Ordering::Relaxed)),
            -2.5
        );

        profile.safety.limiter_ceiling_dbfs = -20.0;
        control.apply_profile(&profile).expect("apply");
        assert_eq!(control.limiter_ceiling_dbfs(), -12.0);
        assert_eq!(
            f32::from_bits(runtime.limiter_ceiling_dbfs.load(Ordering::Relaxed)),
            -12.0
        );
        profile.safety.limiter_ceiling_dbfs = f32::NAN;
        control.apply_profile(&profile).expect("apply");
        assert_eq!(
            control.limiter_ceiling_dbfs(),
            crate::live_chain::DEFAULT_LIMITER_CEILING_DBFS
        );
        profile.safety.limiter_ceiling_dbfs = 2.0;
        control.apply_profile(&profile).expect("apply");
        assert_eq!(control.limiter_ceiling_dbfs(), 0.0);
        control.clear_session();
    }

    #[test]
    fn reported_headroom_is_the_whole_chain_value_and_follows_auto_gain() {
        // A tone boost alone overshoots; the reported headroom must cover it,
        // and turning safety.autoGain off must report and apply zero.
        let mut control = CorrectionControl::default();
        let mut tone = GlobalEq::default();
        tone.graphic.bands_db = vec![12.0; nf_eq::GRAPHIC_BAND_COUNT];
        control.set_tone(tone);
        let snapshot = control.set_enabled(false).expect("snapshot");
        assert!(
            snapshot.headroom_db < -6.0,
            "headroom {}",
            snapshot.headroom_db
        );
        // Correction is off, so the bypass branch is the one heard.
        assert_eq!(
            control.applied_headroom.bypass_db + control.bank.preamp_db(),
            snapshot.headroom_db
        );
        assert_eq!(snapshot.headroom_db, snapshot.bypass_headroom_db);

        let mut profile = room_profile("Room");
        profile.safety.auto_gain = false;
        let off = control.apply_profile(&profile).expect("apply");
        // Off reports the cascade-only value as before and publishes no shared gain.
        assert_eq!(off.headroom_db, control.bank.headroom_db());
        assert_eq!(control.applied_headroom, ChainHeadroom::default());

        profile.safety.auto_gain = true;
        let on = control.apply_profile(&profile).expect("apply");
        assert!(on.headroom_db < 0.0);
    }

    #[test]
    fn session_start_publishes_the_headroom_for_the_audio_thread() {
        let mut control = CorrectionControl::default();
        let mut tone = GlobalEq::default();
        tone.graphic.bands_db = vec![12.0; nf_eq::GRAPHIC_BAND_COUNT];
        control.set_tone(tone);
        let runtime = control.prepare_session(48_000).expect("session");
        assert!(control.applied_headroom.active_db < -6.0);
        assert!(control.applied_headroom.bypass_db < -6.0);
        assert_eq!(runtime.headroom, control.applied_headroom);
        control.clear_session();
    }

    #[test]
    fn compare_offset_turns_down_the_louder_branch() {
        let mut control = CorrectionControl::default();
        let mut tone = GlobalEq::default();
        tone.graphic.bands_db = vec![12.0; nf_eq::GRAPHIC_BAND_COUNT];
        control.set_tone(tone);
        let base = control.applied_headroom;

        // Negative offset: the uncorrected branch is louder, so only its gain drops.
        control.set_compare_offset(Some(-3.0)).expect("offset");
        assert_eq!(control.applied_headroom.bypass_db, base.bypass_db - 3.0);
        assert_eq!(control.applied_headroom.active_db, base.active_db);

        // Positive offset: the corrected branch is louder, so only its gain drops.
        control.set_compare_offset(Some(2.0)).expect("offset");
        assert_eq!(control.applied_headroom.active_db, base.active_db - 2.0);
        assert_eq!(control.applied_headroom.bypass_db, base.bypass_db);

        // None clears the offset and restores both gains.
        let restored = control.set_compare_offset(None).expect("clear");
        assert_eq!(control.applied_headroom, base);
        assert_eq!(restored.compare_offset_db, 0.0);
    }

    #[test]
    fn compare_offset_rejects_out_of_range_and_non_finite() {
        let mut control = CorrectionControl::default();
        assert!(control.set_compare_offset(Some(13.0)).is_err());
        assert!(control.set_compare_offset(Some(f32::NAN)).is_err());
        assert_eq!(control.snapshot().compare_offset_db, 0.0);
    }

    #[test]
    fn snapshot_reports_the_compare_offset() {
        let mut control = CorrectionControl::default();
        assert_eq!(control.snapshot().compare_offset_db, 0.0);
        control.set_compare_offset(Some(-3.0)).expect("offset");
        assert_eq!(control.snapshot().compare_offset_db, -3.0);
    }

    #[test]
    fn compare_offset_db_is_the_pink_loudness_difference() {
        // Log grid 20 Hz-20 kHz. A flat -3 dB "after" plays 3 dB quieter than
        // a flat "before", so the gain to add to "before" is -3 dB.
        let frequencies_hz: Vec<f64> = (0..64)
            .map(|index| 20.0 * 1_000f64.powf(index as f64 / 63.0))
            .collect();
        let before_db = vec![0.0; frequencies_hz.len()];
        let after_db = vec![-3.0; frequencies_hz.len()];
        let offset =
            correction_compare_offset_db(frequencies_hz.clone(), before_db.clone(), after_db)
                .expect("offset");
        assert!((offset + 3.0).abs() < 0.05, "offset {offset}");
        assert!(
            correction_compare_offset_db(frequencies_hz, before_db, vec![-3.0; 2]).is_err(),
            "mismatched lengths must be rejected"
        );
    }

    fn night_room_profile(night_amount: f64) -> Profile {
        let mut profile = room_profile("Night");
        if let Correction::Room(room) = &mut profile.correction {
            room.target = Some(nf_target::room::RoomTarget {
                night_amount,
                ..nf_target::room::RoomTarget::default()
            });
        }
        profile
    }

    #[test]
    fn night_follows_the_listening_volume() {
        let mut control = CorrectionControl::default();
        control
            .apply_profile(&night_room_profile(1.0))
            .expect("apply");
        let loud_stages = control.bank.stage_count();
        let loud_bass = control.bank.filter_response_db(30.0);
        control.set_night_volume(0.1);
        assert_eq!(control.bank.stage_count(), loud_stages + 2);
        let quiet_bass = control.bank.filter_response_db(30.0);
        assert!(quiet_bass - loud_bass > 4.0, "{loud_bass} -> {quiet_bass}");
        control.set_night_volume(1.0);
        assert_eq!(control.bank.stage_count(), loud_stages);
    }

    #[test]
    fn night_off_ignores_the_volume() {
        let mut control = CorrectionControl::default();
        control
            .apply_profile(&night_room_profile(0.0))
            .expect("apply");
        let before = control.bank.build_id();
        control.set_night_volume(0.1);
        assert_eq!(control.bank.build_id(), before);
    }

    #[test]
    fn night_applies_at_the_current_volume_when_a_profile_loads() {
        let mut control = CorrectionControl::default();
        control.set_night_volume(0.1);
        control
            .apply_profile(&night_room_profile(1.0))
            .expect("apply");
        let with_night = control.bank.stage_count();
        control
            .apply_profile(&room_profile("Plain"))
            .expect("apply");
        assert_eq!(control.bank.stage_count() + 2, with_night);
    }
}
