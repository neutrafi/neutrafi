use super::sounds::target_layer;
use super::{
    triple_buffer, Arc, AtomicBool, AtomicU32, BTreeMap, ChainHeadroom, CheckControl,
    CorrectionBank, CorrectionRuntime, CorrectionSettings, CorrectionSnapshot, CorrectionSource,
    CorrectionStage, EqEngine, EqPacket, GlobalEq, Ordering, OutputSound, Producer, ProfileStore,
    SoundStore,
};
use nf_eq::ParametricBand;

#[cfg(test)]
thread_local! {
    /// What played when `publish_live_params` was called last.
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
    /// Uid of the output that plays, or group id. Empty before the first one.
    pub(super) output: String,
    /// The sound of that output. This is its only owner; see `sounds.rs`.
    pub(super) sound: OutputSound,
    /// The sound of every other output that has one.
    pub(super) others: BTreeMap<String, OutputSound>,
    /// Where the corrections of the outputs are read from.
    pub(super) profiles: Option<ProfileStore>,
    /// Name of the profile whose correction is loaded, if it has one.
    pub(super) correction_name: Option<String>,
    /// Why the correction of the output that plays is left out.
    pub(super) correction_error: Option<String>,
    /// Tells the live chain that the sound published last is another output's.
    pub(super) new_output: Arc<AtomicBool>,
    /// Another EQ the editor's A/B plays in place of the user's, never saved.
    pub(super) audition: Option<GlobalEq>,
    /// Whether the EQ that plays has a filter or a preamp to apply.
    pub(super) eq_active: bool,
    /// Where the switch and the sounds are kept over restarts.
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
    /// The route in use of every output that has one, by device uid.
    pub(super) routes: BTreeMap<String, nf_live::Route>,
    /// The route that plays, read by the live chain once per block.
    pub(super) route: Arc<nf_live::SharedRoute>,
    /// A sweep checks the Correction now, see `routes.rs`.
    pub(super) checking: bool,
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
            output: String::new(),
            sound: OutputSound::default(),
            others: BTreeMap::new(),
            profiles: None,
            correction_name: None,
            correction_error: None,
            new_output: Arc::new(AtomicBool::new(false)),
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
            routes: BTreeMap::new(),
            route: Arc::default(),
            checking: false,
        }
    }
}

impl CorrectionControl {
    /// Shared bypass flag read by the audio thread.
    pub fn bypassed_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.bypassed)
    }

    /// Processing latency of the active correction bank in samples: 0 without
    /// speaker delay or with the main switch off, the fixed windowed-sinc bulk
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

    /// Whether the software volume or mute lowers the sound now. It cannot while
    /// the output has a control of its own for it.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn software_volume_lowers(&self) -> bool {
        nf_live::SoftwareVolume::new(
            Arc::clone(&self.software_volume),
            Arc::clone(&self.software_muted),
            Arc::clone(&self.hardware_volume),
            Arc::clone(&self.hardware_mute),
        )
        .target()
            < 1.0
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
            target: self.played_target(),
            eq: self.played_eq().clone(),
            compare_offset_db: self.compare_offset_db,
            check: self.check.live_params(),
            limiter_ceiling_dbfs: f32::from_bits(self.limiter_ceiling_dbfs.load(Ordering::Relaxed)),
            route: self.route.get(),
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
            target_active: self.target_active(),
            compare_offset_db: self.compare_offset_db,
            headroom_db: self.heard_headroom_db(),
            preamp_db: self.bank.preamp_db(),
            peak_gain_db: self.bank.peak_gain_db(),
            peak_frequency_hz: self.bank.peak_frequency_hz(),
            stage_count: self.bank.stage_count(),
            sample_rate: self.sample_rate,
            channel_delay_ms: played.delay_ms,
            output: self.output().map(str::to_string),
            plays: self.plays(),
            correction_error: self.correction_error.clone(),
        }
    }

    /// What the correction that plays is called. A preview belongs to no
    /// profile yet, so it goes by the name of its layer.
    fn played_name(&self) -> Option<String> {
        let layer = match self.played().settings.source {
            CorrectionSource::None => return None,
            CorrectionSource::Room => "Room correction",
            CorrectionSource::Headphone => "Headphone correction",
        };
        let saved = self.correction_name.as_deref();
        let name = saved.filter(|_| self.preview.is_none()).unwrap_or(layer);
        Some(name.to_string())
    }

    /// The words for what is in the sound now, see [`CorrectionSnapshot::plays`].
    fn plays(&self) -> String {
        let on = self.is_enabled() && !self.is_bypassed();
        if let Some(name) = self.played_name().filter(|_| on) {
            return name;
        }
        let heard = self.eq_heard();
        match (heard && self.eq_active, heard && self.target_active()) {
            (true, true) => "EQ and Target",
            (true, false) => "EQ only",
            (false, true) => "Target only",
            (false, false) if on => "Nothing to change",
            (false, false) => "Original sound",
        }
        .to_string()
    }

    /// Whether the target that plays has a filter to apply.
    fn target_active(&self) -> bool {
        self.played_target().iter().any(|band| band.gain_db != 0.0)
    }

    /// The filters of the preference target that plays with this correction.
    fn played_target(&self) -> Vec<ParametricBand> {
        target_layer(self.played().settings.source, &self.sound.target)
    }

    /// The target and the EQ that play, built for `sample_rate`.
    fn eq_engine(&self, sample_rate: u32) -> Result<EqEngine, String> {
        EqEngine::with_target(
            sample_rate,
            2,
            self.played_eq().clone(),
            self.played_target(),
        )
        .map_err(|error| error.to_string())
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
    pub(super) fn change(
        &mut self,
        edit: impl FnOnce(&mut Self),
    ) -> Result<CorrectionSnapshot, String> {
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

    /// Whether the target and the EQ are in the sound: the main switch is on, and
    /// either nothing is bypassed or a comparison takes out the correction only.
    fn eq_heard(&self) -> bool {
        self.is_enabled() && (!self.is_bypassed() || self.compare.load(Ordering::Relaxed))
    }

    /// The automatic attenuation of the sound heard now (<= 0), for the Safety
    /// meter. The main switch off attenuates nothing. A bypass keeps the correction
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
        let engine = self.eq_engine(self.sample_rate).ok();
        self.eq_active = EqEngine::new(self.sample_rate, 2, self.played_eq().clone())
            .is_ok_and(|eq| !eq.is_transparent());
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

    /// Says that the output that plays sounds different now, see
    /// [`sound_changed`](Self::sound_changed).
    pub(crate) fn publish_live_params(&self) {
        self.sound_changed(Some(&self.output));
        #[cfg(test)]
        PUBLISHED.set(Some(self.live_params()));
    }

    /// Says that `output`, or every output with `None`, sounds different now. On
    /// Windows each output has a chain of its own, which then gets its new
    /// [`live_params_of`](Self::live_params_of). The other engines have one
    /// chain, and changes reach it directly.
    #[cfg_attr(not(any(target_os = "windows", test)), allow(unused_variables))]
    pub(super) fn sound_changed(&self, output: Option<&str>) {
        #[cfg(any(target_os = "windows", test))]
        crate::windows_audio::sound_changed(output);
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
        self.sound_changed(None);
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

    /// Build the audio-thread runtime at the session sample rate.
    ///
    /// This creates the triple buffer and keeps the producer on the control
    /// side. The returned consumer belongs to the live processor.
    // Live sessions call this; the unit tests drive it on every platform.
    pub fn prepare_session(&mut self, sample_rate: u32) -> Result<CorrectionRuntime, String> {
        self.sample_rate = sample_rate;
        self.live_rate.store(0, Ordering::Release);
        // A chain of its own starts with nothing to fade from.
        self.new_output.store(false, Ordering::Release);
        let bank = self.compile(sample_rate)?;
        self.bank = bank;
        self.refresh_headroom();
        let eq = self.eq_engine(sample_rate)?;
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
            new_output: Arc::clone(&self.new_output),
            check: self.check.attach(sample_rate, Arc::clone(&self.live_rate)),
            route: Arc::clone(&self.route),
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
