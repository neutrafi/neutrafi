//! What each output plays: its correction, its target and its EQ. The app has
//! one main switch, and one output that plays at a time (or a group, which
//! counts as an output). Everything here is keyed by the device uid, or by the
//! group id.

use super::{
    CorrectionControl, CorrectionSettings, CorrectionSnapshot, CorrectionSource, GlobalEq, Ordering,
};
use nf_eq::ParametricBand;
use nf_profile::{Correction, Profile, TargetRef};
use nf_target::TargetPreset;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The sound of one output. The default is a new output: no correction, a flat
/// target and a flat EQ.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSound {
    /// What the output was called when it was last connected, for lists.
    pub name: String,
    /// The profile that holds its correction, or none.
    pub correction: Option<String>,
    /// The preference target.
    pub target: TargetRef,
    pub eq: GlobalEq,
    /// Library entry the EQ was loaded from or last saved to.
    pub eq_entry: Option<String>,
}

impl Default for OutputSound {
    fn default() -> Self {
        Self {
            name: String::new(),
            correction: None,
            target: TargetRef::from_preset(TargetPreset::Flat),
            eq: GlobalEq::default(),
            eq_entry: None,
        }
    }
}

impl OutputSound {
    /// Whether nothing was ever set for this output, so there is nothing to keep.
    pub(super) fn is_new(&self) -> bool {
        *self
            == Self {
                name: self.name.clone(),
                ..Self::default()
            }
    }
}

/// What a profile gives the chain, apart from the main switch.
struct Design {
    /// What the profile is called.
    name: Option<String>,
    settings: CorrectionSettings,
    delay_ms: [f32; 2],
    night_amount: f32,
    auto_headroom: bool,
    limiter_ceiling_dbfs: f32,
}

impl Default for Design {
    /// An output without a correction.
    fn default() -> Self {
        Self {
            name: None,
            settings: CorrectionSettings::default(),
            delay_ms: [0.0; 2],
            night_amount: 0.0,
            auto_headroom: true,
            limiter_ceiling_dbfs: nf_live::DEFAULT_LIMITER_CEILING_DBFS,
        }
    }
}

impl Design {
    fn of(profile: &Profile) -> Result<Self, String> {
        let settings =
            CorrectionSettings::from_profile(profile).map_err(|error| error.to_string())?;
        let (delay_ms, night_amount) = match &profile.correction {
            Correction::Room(room) => (
                [room.channel_delay_ms.left, room.channel_delay_ms.right],
                room.target
                    .as_ref()
                    .map_or(0.0, |target| target.night_amount as f32),
            ),
            _ => ([0.0; 2], 0.0),
        };
        Ok(Self {
            name: Some(profile.name.clone()),
            settings,
            delay_ms,
            night_amount,
            auto_headroom: profile.safety.auto_gain,
            limiter_ceiling_dbfs: nf_live::sanitize_limiter_ceiling_dbfs(
                profile.safety.limiter_ceiling_dbfs,
            ),
        })
    }
}

/// The filters of `target` that play with a correction of this source. A room
/// correction is designed to a target of its own, and a second one would count
/// twice.
pub(super) fn target_layer(source: CorrectionSource, target: &TargetRef) -> Vec<ParametricBand> {
    if source == CorrectionSource::Room {
        Vec::new()
    } else {
        target.filters().to_vec()
    }
}

impl CorrectionControl {
    /// The output whose sound is loaded, or `None` before the first one.
    pub fn output(&self) -> Option<&str> {
        (!self.output.is_empty()).then_some(self.output.as_str())
    }

    /// The sound of any output, whether it plays, waits or was never used.
    pub fn sound_of(&self, output: &str) -> OutputSound {
        if output == self.output {
            return self.sound.clone();
        }
        self.others.get(output).cloned().unwrap_or_default()
    }

    /// Every output with a sound of its own, and the one that plays.
    pub fn sounds(&self) -> BTreeMap<String, OutputSound> {
        let mut sounds = self.others.clone();
        sounds.retain(|_, sound| !sound.is_new());
        if !self.output.is_empty() || !self.sound.is_new() {
            sounds.insert(self.output.clone(), self.sound.clone());
        }
        sounds
    }

    /// Load the sound of `output`, which plays from here on. Returns whether
    /// anything changed. The caller makes sure that no block with the old
    /// sound can still reach the new output: the engine is stopped, or it has
    /// left the old output and has not reached the new one.
    ///
    /// A preview, an A/B and a comparison belong to the output they were
    /// started on, so they end here.
    pub fn play_on(&mut self, output: &str) -> bool {
        if output == self.output {
            return false;
        }
        let next = self.others.remove(output).unwrap_or_else(|| {
            // Set while no output was known: it belongs to the first that plays.
            if self.output.is_empty() {
                std::mem::take(&mut self.sound)
            } else {
                OutputSound::default()
            }
        });
        let left = std::mem::replace(&mut self.output, output.to_string());
        let before = std::mem::replace(&mut self.sound, next);
        if !left.is_empty() {
            self.others.insert(left, before);
        }
        self.preview = None;
        self.audition = None;
        self.compare_offset_db = 0.0;
        if self.compare.load(Ordering::Relaxed) {
            self.set_bypass(false);
        }
        self.play_route();
        self.load_correction();
        self.new_output.store(true, Ordering::Release);
        // Also the output that was left: what ended here ends there.
        self.sound_changed(None);
        self.remember();
        true
    }

    /// Load the correction of the output that plays from its profile. One that
    /// cannot be used is left out, and the snapshot says why.
    pub(super) fn load_correction(&mut self) {
        let loaded = self
            .design_of(&self.sound)
            .and_then(|design| self.play_design(design));
        self.correction_error = loaded.err();
        if let Some(error) = &self.correction_error {
            tracing::warn!("The correction of this output cannot be used: {error}");
            let _ = self.play_design(Design::default());
        }
        self.tell_plugin();
    }

    fn design_of(&self, sound: &OutputSound) -> Result<Design, String> {
        match (&sound.correction, &self.profiles) {
            (Some(id), Some(profiles)) => profiles
                .get(id)
                .map_err(|error| error.to_string())
                .and_then(|profile| Design::of(&profile)),
            _ => Ok(Design::default()),
        }
    }

    fn play_design(&mut self, design: Design) -> Result<CorrectionSnapshot, String> {
        let auto_headroom = std::mem::replace(&mut self.auto_headroom, design.auto_headroom);
        let name = std::mem::replace(&mut self.correction_name, design.name);
        let applied = self.change(|control| {
            control.settings = CorrectionSettings {
                enabled: control.settings.enabled,
                ..design.settings
            };
            control.delay_ms = design.delay_ms;
            control.night_amount = design.night_amount;
        });
        if applied.is_err() {
            self.auto_headroom = auto_headroom;
            self.correction_name = name;
            return applied;
        }
        self.limiter_ceiling_dbfs
            .store(design.limiter_ceiling_dbfs.to_bits(), Ordering::Relaxed);
        self.publish_live_params();
        applied
    }

    /// Play a profile's correction. The main switch stays as the user left it:
    /// with a profile that has no correction and the switch on, the EQ still
    /// plays.
    pub fn apply_profile(&mut self, profile: &Profile) -> Result<CorrectionSnapshot, String> {
        self.play_design(Design::of(profile)?)
    }

    /// Give `output` the correction of `profile`. It is heard now if that
    /// output plays. A correction the chain refuses changes nothing.
    pub fn set_correction(&mut self, output: &str, profile: &Profile) -> Result<(), String> {
        let (correction, design) = match profile.correction {
            Correction::None => (None, Design::default()),
            _ => (Some(profile.id.clone()), Design::of(profile)?),
        };
        if output == self.output {
            self.play_design(design)?;
            self.correction_error = None;
            self.sound.correction = correction;
            self.tell_plugin();
        } else {
            self.stored(output).correction = correction;
            self.sound_changed(Some(output));
        }
        self.remember();
        Ok(())
    }

    /// The document of a profile changed: play it again if it plays now.
    /// Returns whether it does.
    pub fn profile_changed(&mut self, profile: &Profile) -> Result<bool, String> {
        // Any other output can use it too.
        self.sound_changed(None);
        if self.sound.correction.as_deref() != Some(profile.id.as_str()) {
            return Ok(false);
        }
        self.apply_profile(profile)?;
        self.correction_error = None;
        Ok(true)
    }

    /// A profile was deleted. The outputs that used it have no correction from
    /// now on; returns their names, or their ids where no name is known.
    pub fn forget_profile(&mut self, id: &str) -> Vec<String> {
        let playing = self.sound.correction.as_deref() == Some(id);
        let mut names = Vec::new();
        for (output, sound) in self
            .others
            .iter_mut()
            .chain(std::iter::once((&self.output, &mut self.sound)))
        {
            if sound.correction.as_deref() == Some(id) {
                sound.correction = None;
                names.push(if sound.name.is_empty() {
                    output.clone()
                } else {
                    sound.name.clone()
                });
            }
        }
        if playing {
            self.load_correction();
        }
        if !names.is_empty() {
            self.sound_changed(None);
            self.remember();
        }
        names
    }

    /// Change the EQ of any output. The caller has validated it. On the output
    /// that plays it is heard at once and ends an A/B; on another one it is
    /// only saved.
    pub fn set_eq_of(&mut self, output: &str, eq: GlobalEq) {
        if output == self.output {
            self.set_eq(eq);
        } else {
            self.stored(output).eq = eq;
            self.sound_changed(Some(output));
            self.remember();
        }
    }

    /// Record which library entry the EQ of `output` belongs to, if any.
    pub fn set_eq_entry_of(&mut self, output: &str, entry: Option<String>) {
        self.stored(output).eq_entry = entry;
        self.remember();
    }

    /// Change the target of any output. The caller has validated it. On the
    /// output that plays it is heard at once.
    pub fn set_target_of(&mut self, output: &str, target: TargetRef) {
        self.stored(output).target = target;
        if output == self.output {
            self.play_eq();
            self.tell_plugin();
        } else {
            self.sound_changed(Some(output));
        }
        self.remember();
    }

    /// The EQ preamp that keeps `output` at full scale at full volume, from the
    /// real peak of all it plays: its saved correction, target and EQ, not a
    /// preview or an A/B. 0 when nothing goes over.
    pub fn suggested_preamp_db(&self, output: &str) -> f32 {
        let mut params = self.live_params_of(output);
        if output == self.output {
            params.correction = self.settings.clone();
            params.target = target_layer(self.settings.source, &self.sound.target);
            params.eq = self.sound.eq.clone();
        }
        params.night = None;
        // Only settings that cannot play fail, and those are never stored.
        nf_live::suggested_preamp_db(&params, self.sample_rate).unwrap_or(0.0)
    }

    /// Give `to` the target and the EQ of `from`. A correction is made for one
    /// output, so it stays where it is.
    pub fn copy_sound(&mut self, from: &str, to: &str) {
        let source = self.sound_of(from);
        self.set_target_of(to, source.target);
        self.set_eq_of(to, source.eq);
        self.set_eq_entry_of(to, source.eq_entry);
    }

    /// Forget what was set for `output`: from now on it plays like a new one,
    /// at once if it plays now. Also for a deleted group, whose id a new one
    /// can get.
    pub fn forget_output(&mut self, output: &str) {
        if output == self.output {
            self.sound = OutputSound {
                name: std::mem::take(&mut self.sound.name),
                ..OutputSound::default()
            };
            self.audition = None;
            self.load_correction();
            self.play_eq();
            self.remember();
        } else if self.others.remove(output).is_some() {
            self.remember();
            self.sound_changed(Some(output));
        }
    }

    /// Keep the names of the connected outputs, given as `(uid, name)`, so a
    /// list can still name one after it is unplugged.
    pub fn name_outputs<'a>(&mut self, connected: impl Iterator<Item = (&'a str, &'a str)>) {
        let mut renamed = false;
        for (output, name) in connected {
            let sound = if output == self.output {
                Some(&mut self.sound)
            } else {
                self.others.get_mut(output)
            };
            if let Some(sound) = sound.filter(|sound| sound.name != name) {
                sound.name = name.to_string();
                renamed = true;
            }
        }
        if renamed {
            self.remember();
        }
    }

    fn stored(&mut self, output: &str) -> &mut OutputSound {
        if output == self.output {
            &mut self.sound
        } else {
            self.others.entry(output.to_string()).or_default()
        }
    }

    /// The plug-in follows the correction and the target that play through a file.
    fn tell_plugin(&self) {
        let Some(profiles) = &self.profiles else {
            return;
        };
        let playing = self
            .sound
            .correction
            .as_deref()
            .filter(|_| self.correction_error.is_none());
        if let Err(error) = profiles.publish_active(playing, &self.sound.target) {
            tracing::warn!("Could not tell the plug-in what plays: {error}");
        }
    }

    /// What [`snapshot`](Self::snapshot) would say if `output` played now, for
    /// a view of an output that does not.
    pub fn snapshot_of(&self, output: &str) -> CorrectionSnapshot {
        if output == self.output {
            return self.snapshot();
        }
        let mut other = Self {
            settings: CorrectionSettings {
                enabled: self.is_enabled(),
                ..CorrectionSettings::default()
            },
            sample_rate: self.sample_rate,
            output: output.to_string(),
            sound: self.sound_of(output),
            ..Self::default()
        };
        let loaded = self
            .design_of(&other.sound)
            .and_then(|design| other.play_design(design));
        if let Err(error) = loaded {
            other.correction_error = Some(error);
            let _ = other.play_design(Design::default());
        }
        other.snapshot()
    }

    /// Everything a chain of its own needs to play what `output` should sound
    /// like, for an engine that runs one chain per output. The output that
    /// plays also gets what the listener is doing right now: a preview, an A/B,
    /// a bypass, a comparison and the Check stage. Night follows the volume of
    /// the output that plays, so another one gets it for full volume.
    pub fn live_params_of(&self, output: &str) -> nf_live::LiveParams {
        if output == self.output {
            return self.live_params();
        }
        let sound = self.sound_of(output);
        let design = self.design_of(&sound).unwrap_or_else(|error| {
            tracing::warn!("The correction of {output} cannot be used: {error}");
            Design::default()
        });
        let route = self.route_of(output);
        nf_live::LiveParams {
            version: nf_live::LIVE_PARAMS_VERSION,
            // Nothing to play: the sound passes untouched, also by the limiter.
            process: !route.is_plain() || (self.is_enabled() && !sound.is_new()),
            night: nf_live::night_bands_for(&design.settings, design.night_amount, 1.0),
            target: target_layer(design.settings.source, &sound.target),
            correction: CorrectionSettings {
                enabled: self.is_enabled(),
                ..design.settings
            },
            channel_delay_ms: design.delay_ms,
            bypassed: false,
            compare: false,
            auto_headroom: design.auto_headroom,
            eq: sound.eq,
            compare_offset_db: 0.0,
            check: None,
            limiter_ceiling_dbfs: design.limiter_ceiling_dbfs,
            route,
        }
    }
}

#[cfg(test)]
mod tests;
