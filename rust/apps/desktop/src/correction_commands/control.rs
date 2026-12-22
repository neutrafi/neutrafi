use super::{
    triple_buffer, Arc, AtomicBool, AtomicU32, ChainHeadroom, CheckControl, CorrectionBank,
    CorrectionRuntime, CorrectionSettings, CorrectionSnapshot, CorrectionStage, CrossfadeSelfTest,
    EqEngine, EqPacket, GlobalEq, Ordering, Producer, Profile, SoundStore, CROSSFADE_TOLERANCE,
};

#[cfg(test)]
thread_local! {
    /// What `publish_live_params` sent last, in place of the Windows writer.
    pub(super) static PUBLISHED: std::cell::Cell<Option<nf_live::LiveParams>> =
        const { std::cell::Cell::new(None) };
}

/// Control-thread state for the Correction stage.
pub struct CorrectionControl {
    /// The active profile's correction. Its `enabled` is the main switch, which
    /// belongs to the app: only the user changes it, never a profile.
    pub(super) settings: CorrectionSettings,
    /// An unsaved design the Listen step plays in place of the profile's.
    pub(super) preview: Option<CorrectionSettings>,
    pub(super) delay_ms: [f32; 2],
    pub(super) bank: CorrectionBank,
    pub(super) bypassed: Arc<AtomicBool>,
    /// While set, a bypass takes out the correction only and the EQ stays.
    pub(super) compare: Arc<AtomicBool>,
    pub(super) producer: Option<Producer<CorrectionBank>>,
    pub(super) sample_rate: u32,
    /// The user's EQ. This is its only owner; see `saved.rs`.
    pub(super) eq: GlobalEq,
    /// Library entry the EQ was loaded from or last saved to.
    pub(super) eq_entry: Option<String>,
    /// Another EQ the editor's A/B plays in place of the user's, never saved.
    pub(super) audition: Option<GlobalEq>,
    /// Whether the EQ that plays has a filter or a preamp to apply.
    pub(super) eq_active: bool,
    /// Where the switch and the EQ are kept over restarts.
    pub(super) store: Option<SoundStore>,
    /// `safety.autoGain` of the active profile. On by default, as in the profile.
    pub(super) auto_headroom: bool,
    /// Applied whole-chain headroom per branch (<= 0 dB each), the values the
    /// audio thread ramps to. Each branch has its own gain.
    pub(super) applied_headroom: ChainHeadroom,
    /// Listen-step loudness offset in dB, folded into one branch gain so the
    /// corrected and uncorrected sound play at matched loudness. 0 when closed.
    pub(super) compare_offset_db: f32,
    /// Control side of the EQ hand-off, present while a session is attached.
    pub(super) eq_producer: Option<Producer<EqPacket>>,
    /// Sequence number of the last published [`EqPacket`].
    pub(super) eq_seq: u64,
    /// Rate the audio thread actually runs at (0 until `prepare`), reported
    /// by the live chain so later bank and EQ builds match it.
    pub(super) live_rate: Arc<AtomicU32>,
    /// Software volume level `0.0..=1.0` as f32 bits, read by the live chain.
    pub(super) software_volume: Arc<AtomicU32>,
    /// Software mute, read by the live chain. Not persisted: a restart is never silent.
    pub(super) software_muted: Arc<AtomicBool>,
    /// True while the active output's own volume is writable: the live chain
    /// then leaves the level to the device and applies no software level.
    pub(super) hardware_volume: Arc<AtomicBool>,
    /// True while the active output's own mute is writable: the live chain
    /// then ignores the software mute.
    pub(super) hardware_mute: Arc<AtomicBool>,
    /// Active profile limiter ceiling (`safety.limiterCeilingDbfs`) as f32
    /// bits, read by the live chain once per block.
    pub(super) limiter_ceiling_dbfs: Arc<AtomicU32>,
    /// Count of output blocks that reached 0 dBFS, bumped by the live chain.
    /// Shared across sessions so one watcher serves every session.
    pub(super) clip_blocks: Arc<AtomicU32>,
    /// Temporary Check-tab override, published to the stage after EQ. It
    /// shares the session's lifetime and is never saved.
    pub(crate) check: CheckControl,
    /// Night strength 0..=1 from the active room profile's target.
    pub(super) night_amount: f32,
    /// Last known listening volume 0..=1, which scales the Night add-on.
    pub(super) night_volume: f32,
}

/// The correction the stage plays, with what belongs to it.
struct Played {
    settings: CorrectionSettings,
    delay_ms: [f32; 2],
    night_amount: f32,
}

impl Default for CorrectionControl {
    fn default() -> Self {
        let sample_rate = 48_000;
        Self {
            software_volume: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            limiter_ceiling_dbfs: Arc::new(AtomicU32::new(
                nf_live::DEFAULT_LIMITER_CEILING_DBFS.to_bits(),
            )),
            software_muted: Arc::new(AtomicBool::new(false)),
            hardware_volume: Arc::new(AtomicBool::new(false)),
            hardware_mute: Arc::new(AtomicBool::new(false)),
            clip_blocks: Arc::new(AtomicU32::new(0)),
            settings: CorrectionSettings::default(),
            preview: None,
            delay_ms: [0.0; 2],
            bank: CorrectionBank::flat(sample_rate),
            bypassed: Arc::new(AtomicBool::new(false)),
            compare: Arc::new(AtomicBool::new(false)),
            producer: None,
            sample_rate,
            eq: GlobalEq::default(),
            eq_entry: None,
            audition: None,
            eq_active: false,
            store: None,
            auto_headroom: true,
            applied_headroom: ChainHeadroom::default(),
            compare_offset_db: 0.0,
            eq_producer: None,
            eq_seq: 0,
            live_rate: Arc::new(AtomicU32::new(0)),
            check: CheckControl::default(),
            night_amount: 0.0,
            night_volume: 1.0,
        }
    }
}

impl CorrectionControl {
    /// Shared bypass flag read by the audio thread.
    pub fn bypassed_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.bypassed)
    }

    /// Processing latency of the active correction bank in samples: 0 without
    /// speaker delay or with Correction off, the fixed windowed-sinc bulk
    /// latency with a delay.
    pub fn latency_samples(&self) -> usize {
        if self.is_enabled() {
            self.bank.latency_samples()
        } else {
            0
        }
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

    /// Everything the live chain plays, as plain params the engine rebuilds
    /// the chain from.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn live_params(&self) -> nf_live::LiveParams {
        let played = self.played();
        nf_live::LiveParams {
            version: nf_live::LIVE_PARAMS_VERSION,
            process: true,
            night: nf_live::night_bands_for(
                &played.settings,
                played.night_amount,
                self.night_volume,
            ),
            correction: played.settings,
            channel_delay_ms: played.delay_ms,
            bypassed: self.is_bypassed(),
            compare: self.compare.load(Ordering::Relaxed),
            auto_headroom: self.auto_headroom,
            eq: self.played_eq().clone(),
            compare_offset_db: self.compare_offset_db,
            check: self.check.live_params(),
            limiter_ceiling_dbfs: f32::from_bits(self.limiter_ceiling_dbfs.load(Ordering::Relaxed)),
        }
    }

    /// Current snapshot for the UI and tests.
    pub fn snapshot(&self) -> CorrectionSnapshot {
        let played = self.played();
        CorrectionSnapshot {
            settings: played.settings,
            bypassed: self.is_bypassed(),
            eq_heard: self.eq_heard(),
            eq_active: self.eq_active,
            compare_offset_db: self.compare_offset_db,
            headroom_db: self.heard_headroom_db(),
            preamp_db: self.bank.preamp_db(),
            peak_gain_db: self.bank.peak_gain_db(),
            peak_frequency_hz: self.bank.peak_frequency_hz(),
            stage_count: self.bank.stage_count(),
            sample_rate: self.sample_rate,
            channel_delay_ms: played.delay_ms,
        }
    }

    /// What the stage plays: the Listen step's preview, else the active
    /// profile's correction. The main switch rules both. A preview is a new
    /// design, so the profile's Night add-on and delay are not part of it.
    fn played(&self) -> Played {
        match &self.preview {
            Some(preview) => Played {
                settings: CorrectionSettings {
                    enabled: self.settings.enabled,
                    ..preview.clone()
                },
                delay_ms: [0.0; 2],
                night_amount: 0.0,
            },
            None => Played {
                settings: self.settings.clone(),
                delay_ms: self.delay_ms,
                night_amount: self.night_amount,
            },
        }
    }

    /// Compile what the stage plays at `sample_rate`.
    fn compile(&self, sample_rate: u32) -> Result<CorrectionBank, String> {
        let played = self.played();
        let night =
            nf_live::night_bands_for(&played.settings, played.night_amount, self.night_volume);
        nf_live::build_bank(sample_rate, &played.settings, night)?
            .with_channel_delay_ms(played.delay_ms)
            .map_err(str::to_string)
    }

    /// Compile and publish what the stage plays now. On an error the stage
    /// keeps the bank it has; [`change`](Self::change) restores the settings.
    fn rebuild(&mut self) -> Result<(), String> {
        self.bank = self.compile(self.sample_rate)?;
        self.publish();
        self.refresh_headroom();
        Ok(())
    }

    /// Change the design and publish it. A design the stage refuses leaves
    /// everything as it was.
    fn change(&mut self, edit: impl FnOnce(&mut Self)) -> Result<CorrectionSnapshot, String> {
        self.sync_live_rate();
        let kept = (
            self.settings.clone(),
            self.preview.clone(),
            self.delay_ms,
            self.night_amount,
        );
        edit(self);
        if let Err(error) = self.rebuild() {
            (
                self.settings,
                self.preview,
                self.delay_ms,
                self.night_amount,
            ) = kept;
            return Err(error);
        }
        Ok(self.snapshot())
    }

    /// Set the "Align arrival times" delay (left, right) in milliseconds and
    /// republish the bank. The bank validates that at most one channel is
    /// delayed and that each value is within 0..=20 ms.
    pub fn set_channel_delay(&mut self, delay: [f32; 2]) -> Result<CorrectionSnapshot, String> {
        self.change(|control| control.delay_ms = delay)
    }

    /// Whether the user's EQ is in the sound: Correction is on, and either
    /// nothing is bypassed or a comparison takes out the correction only.
    fn eq_heard(&self) -> bool {
        self.is_enabled() && (!self.is_bypassed() || self.compare.load(Ordering::Relaxed))
    }

    /// The automatic attenuation of the sound heard now (<= 0), for the Safety
    /// meter. Correction off attenuates nothing. A bypass keeps the correction
    /// preamp only, and every other state adds the headroom of its branch.
    fn heard_headroom_db(&self) -> f32 {
        if !self.is_enabled() {
            return 0.0;
        }
        let branch = if self.eq_heard() {
            self.applied_headroom.heard_db(self.is_bypassed())
        } else {
            0.0
        };
        (self.bank.preamp_db() + branch).min(0.0)
    }

    /// If the audio thread reported a rate other than the one the bank and
    /// EQ were built for (Core Audio started at a different rate than the
    /// probe), adopt it and republish the bank at that rate. Control thread only.
    pub(super) fn sync_live_rate(&mut self) {
        let live = self.live_rate.load(Ordering::Acquire);
        if live == 0 || live == self.sample_rate {
            return;
        }
        self.sample_rate = live;
        if let Ok(bank) = self.compile(live) {
            self.bank = bank;
            self.publish();
        }
    }

    /// Call once the live session has started: picks up the rate the audio
    /// thread settled on and republishes bank, EQ and headroom at it.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    pub fn refresh_after_start(&mut self) {
        self.sync_live_rate();
        self.refresh_headroom();
    }

    /// Recompute the whole-chain automatic headroom for the current correction
    /// and EQ, store it for the snapshot, and publish EQ and headroom to
    /// the audio thread as one [`EqPacket`]. The headroom is zero when
    /// `safety.autoGain` is off. Control thread only.
    pub(super) fn refresh_headroom(&mut self) {
        let engine = EqEngine::new(self.sample_rate, 2, self.played_eq().clone()).ok();
        self.eq_active = engine
            .as_ref()
            .is_some_and(|engine| !engine.is_transparent());
        let applied = nf_live::applied_headroom(
            &self.bank,
            engine.as_ref(),
            self.auto_headroom,
            self.compare_offset_db,
        );
        self.applied_headroom = applied;
        self.publish_eq(engine, applied);
    }

    /// Hand a freshly built EQ engine and its headroom to the audio thread.
    /// The value the triple buffer returns is the engine the audio thread
    /// swapped out earlier (or an unread one); it is dropped here, never on the
    /// audio thread.
    pub(super) fn publish_eq(&mut self, engine: Option<EqEngine>, headroom: ChainHeadroom) {
        if let Some(producer) = self.eq_producer.as_mut() {
            self.eq_seq += 1;
            let retired = producer.write(EqPacket {
                seq: self.eq_seq,
                engine: engine.map(Box::new),
                headroom,
            });
            drop(retired);
        }
        self.publish_live_params();
    }

    /// Hands the latest plain settings to the Windows settings writer. On
    /// other platforms the chain publishes directly and this does nothing.
    pub(crate) fn publish_live_params(&self) {
        #[cfg(all(target_os = "windows", not(test)))]
        crate::windows_audio::publish_live(self.live_params());
        #[cfg(test)]
        PUBLISHED.set(Some(self.live_params()));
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

    /// Follow the listening volume for the Night add-on. Rebuilds and publishes
    /// the bank only when Night is on and its strength step changes.
    pub fn set_night_volume(&mut self, level: f32) -> bool {
        let before = nf_correction::night_strength(self.night_volume);
        self.night_volume = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let after = nf_correction::night_strength(self.night_volume);
        if self.played().night_amount <= 0.0 || (after - before).abs() < 1e-6 {
            return false;
        }
        self.sync_live_rate();
        self.rebuild().is_ok()
    }

    /// Load a correction that belongs to no profile, switch included. Only the
    /// self-check and the tests drive a private control this way.
    pub fn set_settings(
        &mut self,
        settings: CorrectionSettings,
    ) -> Result<CorrectionSnapshot, String> {
        self.change(|control| control.settings = settings)
    }

    /// Play an unsaved design in place of the active profile's, or go back to
    /// the profile with `None`. The switch and the profile stay as they are.
    pub fn set_preview(
        &mut self,
        preview: Option<CorrectionSettings>,
    ) -> Result<CorrectionSnapshot, String> {
        self.change(|control| control.preview = preview)
    }

    /// Whether the main switch is on (independent of A/B bypass).
    pub fn is_enabled(&self) -> bool {
        self.settings.enabled
    }

    /// Whether a correction is in the sound: the switch is on with nothing
    /// bypassed, and what plays has at least one filter.
    pub fn corrects(&self) -> bool {
        self.is_enabled() && !self.is_bypassed() && self.bank.stage_count() > 0
    }

    /// Whether the level-matched A/B hold is currently bypassing the stage.
    pub fn is_bypassed(&self) -> bool {
        self.bypassed.load(Ordering::Relaxed)
    }

    /// Turn the main switch on or off. It rules the correction, the target and
    /// the EQ on every profile; their settings are kept while it is off. A held
    /// bypass stays, as the phone protocol asks.
    pub fn switch(&mut self, enabled: bool) -> Result<CorrectionSnapshot, String> {
        let snapshot = self.change(|control| control.settings.enabled = enabled)?;
        self.remember();
        Ok(snapshot)
    }

    /// As [`switch`](Self::switch), and end a bypass when turning it off, so a
    /// stale A/B hold cannot mask the switch state.
    pub fn set_enabled(&mut self, enabled: bool) -> Result<CorrectionSnapshot, String> {
        let snapshot = self.switch(enabled)?;
        if enabled {
            return Ok(snapshot);
        }
        Ok(self.set_bypass(false))
    }

    /// Hold or release the bypass, which takes out the correction and the EQ
    /// together. This only sets atomics; it never recompiles coefficients or
    /// changes the EQ.
    pub fn set_bypass(&mut self, bypassed: bool) -> CorrectionSnapshot {
        self.hold(bypassed, false)
    }

    /// Hold or release a comparison, which takes out the correction only: the
    /// EQ is the same on both sides, so the correction is judged alone.
    pub fn set_compare(&mut self, uncorrected: bool) -> CorrectionSnapshot {
        self.hold(uncorrected, true)
    }

    /// The audio thread reads `bypassed` first, so `compare` is written before
    /// it. A release leaves `compare` alone, or the EQ would dip on the way.
    fn hold(&mut self, held: bool, compare: bool) -> CorrectionSnapshot {
        if held {
            self.compare.store(compare, Ordering::Relaxed);
        }
        self.bypassed.store(held, Ordering::Release);
        self.publish_live_params();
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

    /// Load a profile's correction into the stage. The main switch stays as the
    /// user left it: with a profile that has no correction and the switch on,
    /// the EQ still plays.
    pub fn apply_profile(&mut self, profile: &Profile) -> Result<CorrectionSnapshot, String> {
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
        let auto_headroom = std::mem::replace(&mut self.auto_headroom, profile.safety.auto_gain);
        let applied = self.change(|control| {
            control.settings = CorrectionSettings {
                enabled: control.settings.enabled,
                ..settings
            };
            control.delay_ms = delay_ms;
            control.night_amount = night_amount;
        });
        if applied.is_err() {
            self.auto_headroom = auto_headroom;
            return applied;
        }
        let ceiling = nf_live::sanitize_limiter_ceiling_dbfs(profile.safety.limiter_ceiling_dbfs);
        self.limiter_ceiling_dbfs
            .store(ceiling.to_bits(), Ordering::Relaxed);
        self.publish_live_params();
        applied
    }

    /// Build the audio-thread runtime at the session sample rate.
    ///
    /// This creates the triple buffer and keeps the producer on the control
    /// side. The returned consumer belongs to the live processor.
    // Live sessions call this; the unit tests drive it on every platform.
    pub fn prepare_session(&mut self, sample_rate: u32) -> Result<CorrectionRuntime, String> {
        self.sample_rate = sample_rate;
        self.live_rate.store(0, Ordering::Release);
        let bank = self.compile(sample_rate)?;
        self.bank = bank;
        self.refresh_headroom();
        let eq =
            EqEngine::new(sample_rate, 2, self.played_eq().clone()).map_err(|e| e.to_string())?;
        let (producer, consumer) = triple_buffer(bank);
        self.producer = Some(producer);
        let initial = EqPacket {
            seq: 0,
            engine: None,
            headroom: self.applied_headroom,
        };
        let (eq_producer, eq_consumer) = triple_buffer(initial);
        self.eq_producer = Some(eq_producer);
        self.eq_seq = 0;
        Ok(CorrectionRuntime {
            stage: CorrectionStage::with_bank(bank),
            consumer,
            bypassed: self.bypassed_flag(),
            compare: Arc::clone(&self.compare),
            eq: Box::new(eq),
            headroom: self.applied_headroom,
            eq_consumer,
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
    // Live sessions call this; the unit tests drive it on every platform.
    pub fn clear_session(&mut self) {
        self.producer = None;
        self.eq_producer = None;
        self.check.detach();
        self.live_rate.store(0, Ordering::Release);
    }

    /// Publish the current bank if a session is attached.
    pub(super) fn publish(&mut self) {
        if let Some(producer) = self.producer.as_mut() {
            producer.write(self.bank);
        }
        self.publish_live_params();
    }
}
