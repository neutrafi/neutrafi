//! Profile runtime: the state a worker keeps between loads.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Shown when the desktop app has no profile store or no active profile.
pub(crate) const NO_PROFILE_HINT: &str = "Open Neutrafi to use its profiles.";

/// Synchronous loader state, separated from the thread so it can be tested
/// deterministically without sleeping or racing a worker.
pub struct ProfileRuntime {
    pub(super) selection: ProfileSelection,
    pub(super) status: ProfileStatus,
    /// The profile that plays now, and the host rate its bank was built for.
    pub(super) last_good: Option<LoadedProfile>,
    pub(super) last_good_rate: u32,
    /// Whether the stored correction plays now instead of a profile.
    pub(super) stored_plays: bool,
    pub(super) preview: CurvePreview,
    pub(super) revision: u64,
    pub(super) file_load_error: Option<String>,
    /// Latency of the bank currently published to the audio thread, kept on a
    /// profile load failure so the editor still shows the last good bank.
    pub(super) latency_samples: u32,
}

impl ProfileRuntime {
    /// Create a runtime for one selection.
    pub fn new(selection: ProfileSelection) -> Self {
        Self {
            status: ProfileStatus::initial(selection.clone()),
            selection,
            last_good: None,
            last_good_rate: 0,
            stored_plays: false,
            preview: CurvePreview::flat(),
            revision: 0,
            file_load_error: None,
            latency_samples: 0,
        }
    }

    /// Replace the selection (for example after a plugin state load).
    pub fn set_selection(&mut self, selection: ProfileSelection) {
        self.selection = selection;
    }

    /// Current status.
    pub fn status(&self) -> ProfileStatus {
        let mut status = self.status.clone();
        if let Some(detail) = &self.file_load_error {
            status.state = ProfileRuntimeState::Error;
            status.detail = detail.clone();
            status.revision = self.revision;
        }
        status
    }

    /// Show the last Load file… failure as the current error. The last good
    /// bank stays published, and polling keeps the notice until a command
    /// clears it.
    pub fn report_file_error(&mut self, detail: String) {
        self.revision += 1;
        self.file_load_error = Some(detail);
    }

    /// Clear a latched file-load error after a new load or profile change.
    pub fn clear_file_error(&mut self) {
        self.file_load_error = None;
    }

    /// Build the editor snapshot from the last completed refresh.
    pub fn editor_snapshot(
        &self,
        sample_rate: u32,
        profiles: Vec<ProfileListEntry>,
        target: TargetSettings,
    ) -> EditorSnapshot {
        let mut snapshot = EditorSnapshot::for_sample_rate(sample_rate);
        snapshot.revision = self.revision;
        snapshot.status = self.status();
        snapshot.profiles = profiles;
        snapshot.target_mode = target.mode;
        snapshot.target_label = target.label().to_string();
        snapshot.correction_db = self.preview.correction_db.clone();
        snapshot.target_db = self.preview.target_db.clone();
        snapshot.result_db = self.preview.result_db.clone();
        snapshot.max_boost_db = self.preview.max_boost_db;
        snapshot.latency_samples = self.latency_samples;
        snapshot
    }

    /// Refresh the loaded bank with the default target (the pre-editor call).
    ///
    /// Returns `Some(banks)` when the new configuration is valid, and `None`
    /// when it is not. On failure the caller must keep publishing the previous
    /// banks; this function never returns a "flat" set on error, so a missing
    /// or corrupt profile cannot silently change the sound.
    #[allow(dead_code)] // tests and embedders; the worker uses refresh_with_target
    pub fn refresh(
        &mut self,
        sample_rate: u32,
        fallback_correction_json: &str,
        profiles_dir: Option<&Path>,
    ) -> Option<BankSet> {
        self.refresh_with_target(
            sample_rate,
            fallback_correction_json,
            profiles_dir,
            TargetSettings::default(),
        )
    }

    /// Refresh with an explicit target override.
    pub fn refresh_with_target(
        &mut self,
        sample_rate: u32,
        fallback_correction_json: &str,
        profiles_dir: Option<&Path>,
        target: TargetSettings,
    ) -> Option<BankSet> {
        self.revision += 1;

        match self.selection.mode {
            ProfileMode::StoredCorrection => {
                let base = match parse_correction_json(fallback_correction_json) {
                    Ok(eq) => without_switched_off(eq),
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!(
                            "The stored correction is invalid ({error}); keeping the last good setting"
                        );
                        return None;
                    }
                };
                let selected_target = target.resolved(None);
                let mut applied = base.clone();
                if let Some(selected) = &selected_target {
                    apply_target_to_eq(&mut applied, selected);
                }
                let applied = match finalize_eq(applied, f64::from(base.preamp_db), Vec::new()) {
                    Ok((eq, _)) => eq,
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!("The selected target is invalid ({error})");
                        return None;
                    }
                };
                let eq_bank = match EqBank::from_settings(sample_rate, &applied) {
                    Ok(bank) => bank,
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!("The stored correction is invalid ({error})");
                        return None;
                    }
                };
                let base_bank = match EqBank::from_settings(sample_rate, &base) {
                    Ok(bank) => bank,
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!("The stored correction is invalid ({error})");
                        return None;
                    }
                };

                self.status = self.base_status(ProfileRuntimeState::StoredCorrection);
                self.status.detail = if selected_target.is_some() {
                    "Using the correction stored in the plugin state with the selected target"
                        .to_string()
                } else {
                    "Using the correction stored in the plugin state".to_string()
                };
                let flat_correction = CorrectionCoreBank::flat(sample_rate);
                // Stored documents have no safety block, so automatic headroom
                // keeps its default (on).
                let banks = BankSet::new(flat_correction, eq_bank);
                self.latency_samples = banks.correction.latency_samples() as u32;
                self.preview = CurvePreview::compute(
                    &flat_correction,
                    &eq_bank,
                    &base_bank,
                    selected_target.as_ref(),
                    banks.applied_headroom().active_db,
                );
                self.last_good = None;
                self.stored_plays = true;
                Some(banks)
            }
            ProfileMode::FollowActiveDesktop | ProfileMode::Fixed => {
                let Some(profiles_dir) = profiles_dir else {
                    return self.fail(ProfileLoadError::StoreMissing);
                };
                let result = match self.selection.mode {
                    ProfileMode::FollowActiveDesktop => {
                        load_active_profile_with_target(profiles_dir, &target)
                    }
                    ProfileMode::Fixed => match self.selection.profile_id.as_deref() {
                        Some(id) => load_profile_by_id_with_target(profiles_dir, id, &target),
                        None => Err(ProfileLoadError::MissingProfileId),
                    },
                    ProfileMode::StoredCorrection => unreachable!("matched above"),
                };

                match result {
                    Ok(mut loaded) => {
                        // The systemwide flag lives in active.json, not in the
                        // fixed profile document. Read it so the double-
                        // correction warning also works in fixed mode.
                        if self.selection.mode == ProfileMode::Fixed {
                            if let Ok(pointer) = read_active_pointer(profiles_dir) {
                                loaded.systemwide_correction = pointer.systemwide_correction();
                                loaded.systemwide_device_uid =
                                    pointer.systemwide_device_uid.clone();
                            }
                        }
                        self.status = self.base_status(ProfileRuntimeState::Loaded);
                        self.status.profile_name = Some(loaded.name.clone());
                        self.status.profile_id = Some(loaded.id.clone());
                        self.status.designed_sample_rate = Some(loaded.designed_sample_rate);
                        self.status.sample_rate_mismatch =
                            loaded.designed_sample_rate != sample_rate;
                        self.status.systemwide_correction = loaded.systemwide_correction;
                        self.status.systemwide_device_uid = loaded.systemwide_device_uid.clone();
                        self.status.detail = if loaded.notes.is_empty() {
                            "Profile loaded".to_string()
                        } else {
                            loaded.notes.join("; ")
                        };
                        // Polling re-reads the same files every 300 ms. Build and
                        // publish banks only when the correction that plays
                        // changes, so a poll costs little and never fades.
                        let unchanged = self.last_good_rate == sample_rate
                            && self.last_good.as_ref().is_some_and(|previous| {
                                previous.id == loaded.id
                                    && previous.designed_sample_rate == loaded.designed_sample_rate
                                    && previous.correction == loaded.correction
                                    && previous.correction_graphic_db
                                        == loaded.correction_graphic_db
                                    && previous.channel_delay_ms == loaded.channel_delay_ms
                                    && previous.auto_headroom == loaded.auto_headroom
                                    && previous.eq == loaded.eq
                                    && previous.eq_without_target == loaded.eq_without_target
                                    && previous.target == loaded.target
                            });
                        if unchanged {
                            self.last_good = Some(loaded);
                            return None;
                        }
                        let correction_bank =
                            match CorrectionCoreBank::from_settings_with_merged_graphic(
                                sample_rate,
                                &loaded.correction,
                                loaded.correction_graphic_db,
                            )
                            .and_then(|bank| {
                                bank.with_channel_delay_ms(loaded.channel_delay_ms).map_err(
                                    |error| {
                                        nf_correction::CorrectionError::Profile(error.to_string())
                                    },
                                )
                            }) {
                                Ok(bank) => bank,
                                Err(error) => {
                                    return self
                                        .fail(ProfileLoadError::Correction(error.to_string()));
                                }
                            };
                        // The EQ graphic stage merges the correction gains into
                        // the same biquad as the target and user gains.
                        let merged_graphic = correction_bank.merged_graphic_db();
                        let eq_bank = match EqBank::from_settings_with_correction(
                            sample_rate,
                            &loaded.eq,
                            &merged_graphic,
                        ) {
                            Ok(bank) => bank,
                            Err(error) => {
                                return self.fail(ProfileLoadError::Eq(error));
                            }
                        };
                        let eq_without_target = match EqBank::from_settings_with_correction(
                            sample_rate,
                            &loaded.eq_without_target,
                            &merged_graphic,
                        ) {
                            Ok(bank) => bank,
                            Err(error) => {
                                return self.fail(ProfileLoadError::Eq(error));
                            }
                        };

                        let banks = BankSet::new(correction_bank, eq_bank)
                            .with_auto_headroom(loaded.auto_headroom);
                        self.latency_samples = banks.correction.latency_samples() as u32;
                        self.preview = CurvePreview::compute(
                            &correction_bank,
                            &eq_bank,
                            &eq_without_target,
                            loaded.target.as_ref(),
                            banks.applied_headroom().active_db,
                        );
                        self.last_good = Some(loaded);
                        self.last_good_rate = sample_rate;
                        self.stored_plays = false;
                        Some(banks)
                    }
                    Err(error) => self.fail(error),
                }
            }
        }
    }

    pub(super) fn fail(&mut self, error: ProfileLoadError) -> Option<BankSet> {
        // No desktop app or no active profile is a normal state, not a load
        // error: say how to fix it instead of showing a raw error.
        let no_profile = matches!(
            error,
            ProfileLoadError::ActiveMissing | ProfileLoadError::StoreMissing
        );
        let state = if no_profile {
            ProfileRuntimeState::NoProfile
        } else {
            ProfileRuntimeState::Error
        };
        self.status = self.base_status(state);
        if let Some(last_good) = &self.last_good {
            self.status.profile_name = Some(last_good.name.clone());
            self.status.profile_id = Some(last_good.id.clone());
            self.status.designed_sample_rate = Some(last_good.designed_sample_rate);
            self.status.systemwide_correction = last_good.systemwide_correction;
            self.status.systemwide_device_uid = last_good.systemwide_device_uid.clone();
        }
        self.status.detail = match &self.last_good {
            _ if no_profile => NO_PROFILE_HINT.to_string(),
            Some(last_good) => format!(
                "{error}; keeping the last good profile \"{}\"",
                last_good.name
            ),
            None if self.stored_plays => format!("{error}; keeping the stored correction"),
            None => format!("{error}; no previous profile, staying flat"),
        };
        None
    }

    pub(super) fn base_status(&self, state: ProfileRuntimeState) -> ProfileStatus {
        ProfileStatus {
            selection: self.selection.clone(),
            state,
            profile_name: None,
            profile_id: None,
            designed_sample_rate: None,
            sample_rate_mismatch: false,
            systemwide_correction: false,
            systemwide_device_uid: None,
            detail: String::new(),
            revision: self.revision,
        }
    }
}
