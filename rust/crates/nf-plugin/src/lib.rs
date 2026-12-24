//! Neutrafi Monitor Correction.
//!
//! A stereo CLAP plugin built on [`nice_plug`]. It reuses the `nf-eq` filter
//! model and RBJ coefficients but keeps its own allocation-free filter state so
//! the audio thread can reset state, flush denormals and survive non-finite
//! input without touching the heap.
//!
//! # Why this crate exports CLAP only
//!
//! The plugin deliberately does **not** implement [`Vst3Plugin`] and does not
//! call `nice_export_vst3!`. The shipping path keeps CLAP only and wraps it
//! with clap-wrapper by choice, so VST3 and AUv2 stay one tested wrapper layer
//! instead of a second native wrapper:
//!
//! ```text
//! nf-plugin (CLAP, nice-plug ISC) -> clap-wrapper (MIT) -> VST3 SDK >= 3.8.0 (MIT) / AudioUnitSDK (Apache-2.0)
//! ```
//!
//! The `nice-plug` dependency therefore disables default features (which
//! would otherwise enable its VST3 feature and pull in `vst3-sys`) and enables
//! only the editor and logging features it uses. The VST3 and AU bundles are
//! built from `rust/plugin-wrapper/CMakeLists.txt`, which wraps the produced
//! `.clap`.

mod correction;
mod editor;
pub mod ipc;
mod params;
mod processor;
mod profile;
mod snapshot;
mod target;
#[cfg(test)]
mod test_alloc;
#[cfg(test)]
mod test_support;
mod theme;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use nice_plug::editor::dpi::LogicalSize;
use nice_plug::prelude::*;
use nice_plug_egui::{EguiEditor, EguiEditorState, RepaintNotifier};

use nf_correction::{triple_buffer, Consumer, Producer};
use params::PluginParams;
use processor::{BankSet, MonitorProcessor, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};
use profile::{
    profile_worker_channel, ProfileCommandReceiver, ProfileUpdateHandle, ProfileWorker,
    WorkerRequest,
};
use snapshot::EditorSnapshot;
use target::TargetSettings;

pub use profile::{
    ProfileLoadError, ProfileMode, ProfileRuntimeState, ProfileSelection, ProfileStatus,
};

/// How long an activation or an offline render waits for the profile worker.
const LOAD_TIMEOUT: Duration = Duration::from_secs(1);

/// The nice-plug plugin instance.
///
/// Real-time discipline: `process()` performs no allocation, deallocation,
/// locking, logging or I/O. Profile files are read and converted to a
/// [`BankSet`] (dedicated `nf-correction` bank plus the plugin's EQ bank) by
/// a background worker thread; the audio thread adopts a published set with a
/// fixed-size copy and clears only the changed fixed-size state arrays. The one
/// exception is [`Self::follow_target_offline`], where nothing plays.
pub struct MonitorCorrection {
    params: Arc<PluginParams>,
    processor: MonitorProcessor,
    /// Kept until `activate()` starts the profile worker, which owns it.
    producer: Option<Producer<BankSet>>,
    consumer: Consumer<BankSet>,
    /// Background profile loader. Owns the triple buffer's producer after
    /// `activate()`; the control thread only sends it requests.
    worker: Option<ProfileWorker>,
    status: Arc<Mutex<ProfileStatus>>,
    /// Worker-to-editor snapshot. Never touched by the audio thread.
    snapshot: Arc<Mutex<EditorSnapshot>>,
    /// Cloneable command handle shared with the editor. The channel is created
    /// here, before `activate()`, so an editor opened early can queue work.
    profile_control: ProfileUpdateHandle,
    /// Receiver half of the command channel, moved into the worker on start.
    profile_commands: Option<ProfileCommandReceiver>,
    sample_rate: u32,
    /// While the host renders offline: the target the worker built last.
    offline_target: Option<TargetSettings>,
    /// Last latency reported to the host, so process() only calls
    /// set_latency_samples when the active bank changes it.
    reported_latency_samples: u32,
    /// Shared editor size and state, created once per plugin instance.
    egui_state: Arc<EguiEditorState>,
    /// Realtime-safe repaint wake-up for the editor meter.
    repaint_notifier: RepaintNotifier,
}

impl Default for MonitorCorrection {
    fn default() -> Self {
        let params = Arc::new(PluginParams::default());
        let sample_rate = 48_000;
        let (producer, consumer) = triple_buffer(BankSet::flat(sample_rate));
        let status = Arc::new(Mutex::new(ProfileStatus::initial(
            params.profile_selection(),
        )));
        let (profile_control, profile_commands) = profile_worker_channel();
        let snapshot = Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(sample_rate)));
        let editor_size = params.editor_state.size();
        let egui_state = EguiEditorState::from_size(
            LogicalSize::new(editor_size.0 as f32, editor_size.1 as f32),
            1.0,
        );

        Self {
            params,
            processor: MonitorProcessor::new(sample_rate),
            producer: Some(producer),
            consumer,
            worker: None,
            status,
            snapshot,
            profile_control,
            profile_commands: Some(profile_commands),
            sample_rate,
            offline_target: None,
            reported_latency_samples: 0,
            egui_state,
            repaint_notifier: RepaintNotifier::new(),
        }
    }
}

impl MonitorCorrection {
    /// Read-only profile status for the future editor (or diagnostics).
    ///
    /// nice-plug does not expose arbitrary host-visible text parameters, so the
    /// profile name and warnings are published through this accessor for the
    /// future editor instead of a parameter.
    pub fn profile_status(&self) -> ProfileStatus {
        match self.status.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// Latency in samples the host should be told about for the current bank.
    fn current_latency_samples(&self) -> u32 {
        self.params
            .latency_mode
            .value()
            .latency_samples(self.processor.latency_samples())
    }

    /// Adopt the banks the worker published last, if they are new, and return
    /// the latency to report. Two atomic operations plus a fixed-size copy,
    /// never a lock, so the audio thread may call it.
    fn adopt_published_banks(&mut self) -> u32 {
        let published = *self.consumer.read();
        if published.build_id() != self.processor.banks_build_id() {
            self.processor.set_banks(published);
        }
        self.current_latency_samples()
    }

    /// Play an automated target from this block on while the host renders
    /// offline. Such a render runs faster than the worker's poll, which would
    /// find the change seconds late. No sound card waits for this block, so it
    /// may wait for the worker, and only when the target changed.
    fn follow_target_offline(&mut self) {
        let target = self.params.target_settings();
        if self.offline_target.is_some_and(|built| built != target) {
            self.offline_target = Some(target);
            self.profile_control.reload();
            self.profile_control.wait_until_loaded(LOAD_TIMEOUT);
        }
    }

    fn profile_request(&self) -> WorkerRequest {
        WorkerRequest::from_params(&self.params, self.sample_rate, None)
    }

    /// Ask the background worker to reload, starting it on first use.
    ///
    /// This runs on the control thread during `activate()`. The worker does the
    /// file I/O and publishes the bank when it is ready. It also follows later
    /// parameter changes by itself, because nice-plug activates nothing after a
    /// state load or an automated target.
    fn refresh_profile(&mut self) {
        if let Err(error) = self.params.parse_profile_selection() {
            nice_plug::nice_error!(
                "Neutrafi Monitor Correction: persisted profile settings are invalid \
                 ({error}); using the stored correction instead"
            );
        }
        let request = self.profile_request();

        if let Some(worker) = &self.worker {
            if worker.update(request) {
                return;
            }
            nice_plug::nice_error!(
                "Neutrafi Monitor Correction: the profile loader stopped; keeping the last \
                 published correction"
            );
            return;
        }

        if let Some(producer) = self.producer.take() {
            let Some(commands) = self.profile_commands.take() else {
                return;
            };
            let worker = ProfileWorker::start(
                request,
                producer,
                self.profile_control.clone(),
                commands,
                Arc::clone(&self.snapshot),
                Arc::clone(&self.params),
            );
            self.status = worker.status();
            self.worker = Some(worker);
        }
    }
}

impl Drop for MonitorCorrection {
    fn drop(&mut self) {
        if let Some(mut worker) = self.worker.take() {
            worker.stop();
        }
    }
}

use nf_profile::SOURCE_URL;

impl Plugin for MonitorCorrection {
    const NAME: &'static str = "Neutrafi Monitor Correction";
    const VENDOR: &'static str = "Neutrafi";
    const URL: &'static str = SOURCE_URL;
    const EMAIL: &'static str = "maintainers@neutrafi.app";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // The plugin is stereo-only. There is no mono layout, no sidechain and no
    // MIDI; this keeps the processing core single-purpose and bit-exact.
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::None;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::None;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;
    const HARD_REALTIME_ONLY: bool = false;

    type Editor = EguiEditor<editor::EditorState>;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        crate::editor::create_editor(
            Arc::clone(&self.params),
            Arc::clone(&self.snapshot),
            self.profile_control.clone(),
            self.sample_rate,
            self.processor.meter(),
            Arc::clone(&self.egui_state),
            self.repaint_notifier.clone(),
        )
    }

    fn activate(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.sample_rate =
            (buffer_config.sample_rate.round() as u32).clamp(MIN_SAMPLE_RATE, MAX_SAMPLE_RATE);
        // nice-plug activates again when the host changes the process mode.
        self.offline_target = (buffer_config.process_mode == ProcessMode::Offline)
            .then(|| self.params.target_settings());
        self.refresh_profile();
        // The first block must already sound right and the latency must be known
        // before it: a bounce starts at once and a host may ask only here. A
        // load takes milliseconds; a stuck disk must not hang the host.
        if !self.profile_control.wait_until_loaded(LOAD_TIMEOUT) {
            nice_plug::nice_warn!(
                "Neutrafi Monitor Correction: the profile is still loading; \
                 it fades in when it is ready"
            );
        }

        // Only the zero-latency mode is implemented; `LatencyMode` reserves
        // the other choices and still maps to this path. The reported latency
        // follows the active correction bank: zero without speaker delay.
        let latency_mode = self.params.latency_mode.value();
        if !latency_mode.is_implemented() {
            nice_plug::nice_warn!(
                "Neutrafi Monitor Correction: {latency_mode:?} is reserved; using the zero-latency engine"
            );
        }
        let latency_samples = self.adopt_published_banks();
        context.set_latency_samples(latency_samples);
        self.reported_latency_samples = latency_samples;
        true
    }

    fn reset(&mut self) {
        // Called from the audio thread and must not allocate: zero the
        // fixed-size state array only.
        self.processor.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let settings = self.params.monitor_settings();

        self.follow_target_offline();
        let latency_samples = self.adopt_published_banks();
        if latency_samples != self.reported_latency_samples {
            context.set_latency_samples(latency_samples);
            self.reported_latency_samples = latency_samples;
        }

        let slices = buffer.as_slice();
        if slices.len() < 2 {
            // The stereo layout should always provide two channels; a broken
            // host configuration must not panic in the audio callback.
            return ProcessStatus::Normal;
        }

        let (first, rest) = slices.split_at_mut(1);
        let left: &mut [f32] = &mut *first[0];
        let right: &mut [f32] = &mut *rest[0];
        // `process_block` owns the bypass policy: bypassed or switched off, the
        // output is the input delayed by the reported latency.
        self.processor.process_block(left, right, &settings);
        self.repaint_notifier.request_repaint();

        ProcessStatus::Normal
    }

    fn deactivate(&mut self) {
        self.processor.reset();
    }
}

impl ClapPlugin for MonitorCorrection {
    const CLAP_ID: &'static str = "com.neutrafi.monitor-correction";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Monitor and headphone correction with dry/wet, mono check and L/R solo");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(SOURCE_URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
        ClapFeature::Equalizer,
        ClapFeature::Mono,
        ClapFeature::Utility,
    ];
}

nice_export_clap!(MonitorCorrection);

#[cfg(test)]
#[path = "tests/plugin.rs"]
mod plugin_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_instance_has_a_flat_bank() {
        let plugin = MonitorCorrection::default();
        assert!(plugin.processor.eq_bank().is_flat());
        assert_eq!(plugin.processor.correction_bank().stage_count(), 0);
        assert_eq!(plugin.processor.sample_rate(), 48_000);
        assert_eq!(plugin.sample_rate, 48_000);
    }

    #[test]
    fn default_profile_status_is_serialisable_before_the_first_load() {
        let plugin = MonitorCorrection::default();
        let status = plugin.profile_status();
        assert_eq!(status.state, profile::ProfileRuntimeState::Loading);
        assert_eq!(
            status.selection.mode,
            profile::ProfileMode::StoredCorrection
        );
        let json = status.to_json();
        assert!(json.contains("\"state\":\"loading\""));
    }

    #[test]
    fn current_latency_follows_the_active_bank() {
        let plugin = MonitorCorrection::default();
        assert_eq!(plugin.current_latency_samples(), 0);
    }

    #[test]
    fn product_name_does_not_contain_the_vst_trademark() {
        assert!(!MonitorCorrection::NAME.to_ascii_lowercase().contains("vst"));
        assert!(!MonitorCorrection::CLAP_ID.contains("vst"));
    }
}
