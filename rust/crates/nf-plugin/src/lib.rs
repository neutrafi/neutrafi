//! Neutrafi Monitor Correction.
//!
//! A stereo CLAP plugin built on [`nih_plug`]. It reuses the `nf-eq` filter
//! model and RBJ coefficients but keeps its own allocation-free filter state so
//! the audio thread can reset state, flush denormals and survive non-finite
//! input without touching the heap.
//!
//! # Why this crate exports CLAP only
//!
//! The plugin deliberately does **not** implement [`Vst3Plugin`] and does not
//! call `nih_export_vst3!`. nih-plug's native VST3 wrapper depends on
//! `vst3-sys` (GPL-3.0) and would add a second, separately tested VST3 surface.
//! Per `the licence policy` §C the shipping path is:
//!
//! ```text
//! nf-plugin (CLAP, nih-plug ISC) -> clap-wrapper (MIT) -> VST3 SDK >= 3.8.0 (MIT) / AudioUnitSDK (Apache-2.0)
//! ```
//!
//! The `nih_plug` dependency therefore disables default features (which would
//! otherwise enable its VST3 wrapper and pull in `vst3-sys`). The VST3 and AU
//! bundles are built from `rust/plugin-wrapper/CMakeLists.txt`, which wraps the
//! produced `.clap`.

mod correction;
mod params;
mod processor;
mod profile;
mod triple;

use std::sync::{Arc, Mutex};

use nih_plug::prelude::*;

use params::PluginParams;
use processor::{CorrectionBank, MonitorProcessor, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};
use profile::{ProfileWorker, WorkerRequest};
use triple::{triple_buffer, Consumer, Producer};

pub use profile::{
    ProfileLoadError, ProfileMode, ProfileRuntimeState, ProfileSelection, ProfileStatus,
};

/// The nih-plug plugin instance.
///
/// Real-time discipline: `process()` performs no allocation, deallocation,
/// locking, logging or I/O. Profile files are read and converted to a
/// [`CorrectionBank`] by a background worker thread; the audio thread adopts a
/// published bank with a fixed-size copy and clears its fixed-size state array.
pub struct MonitorCorrection {
    params: Arc<PluginParams>,
    processor: MonitorProcessor,
    /// Kept until `initialize()` starts the profile worker, which owns it.
    producer: Option<Producer<CorrectionBank>>,
    consumer: Consumer<CorrectionBank>,
    /// Background profile loader. Owns the triple buffer's producer after
    /// `initialize()`; the control thread only sends it requests.
    worker: Option<ProfileWorker>,
    status: Arc<Mutex<ProfileStatus>>,
    sample_rate: u32,
}

impl Default for MonitorCorrection {
    fn default() -> Self {
        let params = Arc::new(PluginParams::default());
        let sample_rate = 48_000;
        let (producer, consumer) = triple_buffer(CorrectionBank::flat(sample_rate));
        let status = Arc::new(Mutex::new(ProfileStatus::initial(
            params.profile_selection(),
        )));

        Self {
            params,
            processor: MonitorProcessor::new(sample_rate),
            producer: Some(producer),
            consumer,
            worker: None,
            status,
            sample_rate,
        }
    }
}

impl MonitorCorrection {
    /// Read-only profile status for the future editor (or diagnostics).
    ///
    /// nih-plug does not expose arbitrary host-visible text parameters, so the
    /// profile name and warnings are published through this accessor for the
    /// future editor instead of a parameter.
    pub fn profile_status(&self) -> ProfileStatus {
        match self.status.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn profile_request(&self) -> WorkerRequest {
        WorkerRequest {
            sample_rate: self.sample_rate,
            selection: self.params.profile_selection(),
            fallback_correction_json: self.params.correction_json_string(),
            profiles_dir: None,
        }
    }

    /// Ask the background worker to reload, starting it on first use.
    ///
    /// This runs on the control thread during `initialize()` (including the
    /// re-initialize nih-plug performs after a state load). It never blocks on
    /// file I/O: the worker does the loading and publishes the bank when it is
    /// ready.
    fn refresh_profile(&mut self) {
        let request = self.profile_request();

        if let Some(worker) = &self.worker {
            if worker.update(request) {
                return;
            }
            nih_plug::log::error!(
                "Neutrafi Monitor Correction: the profile loader stopped; keeping the last \
                 published correction"
            );
            return;
        }

        if let Some(producer) = self.producer.take() {
            let worker = ProfileWorker::start(request, producer);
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

impl Plugin for MonitorCorrection {
    const NAME: &'static str = "Neutrafi Monitor Correction";
    const VENDOR: &'static str = "Neutrafi";
    const URL: &'static str = "https://github.com/neutrafi/neutrafi";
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

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        self.sample_rate =
            (buffer_config.sample_rate.round() as u32).clamp(MIN_SAMPLE_RATE, MAX_SAMPLE_RATE);
        self.refresh_profile();

        // Only the zero-latency mode is implemented; `LatencyMode` reserves
        // the other choices and still maps to this path, so every mode reports
        // 0 samples of latency.
        let latency_mode = self.params.latency_mode.value();
        if !latency_mode.is_implemented() {
            nih_plug::log::warn!(
                "Neutrafi Monitor Correction: {latency_mode:?} is reserved; using the zero-latency engine"
            );
        }
        context.set_latency_samples(latency_mode.latency_samples());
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
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let settings = self.params.monitor_settings();
        if settings.bypass || !settings.correction_enabled {
            // Bit-exact pass-through. Returning before touching the host
            // buffers is what makes bypass and "correction disabled" equal.
            return ProcessStatus::Normal;
        }

        // Adopt a correction published by the control thread, if any. This is
        // two atomic operations plus a fixed-size copy, never a lock.
        let published = *self.consumer.read();
        if published.build_id() != self.processor.bank().build_id() {
            self.processor.set_bank(published);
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
        self.processor.process_block(left, right, &settings);

        ProcessStatus::Normal
    }

    fn deactivate(&mut self) {
        self.processor.reset();
    }
}

impl ClapPlugin for MonitorCorrection {
    const CLAP_ID: &'static str = "org.neutrafi.monitor-correction";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Monitor and headphone correction with dry/wet, mono check and L/R solo");
    const CLAP_MANUAL_URL: Option<&'static str> =
        Some("https://github.com/neutrafi/neutrafi/tree/main/rust/crates/nf-plugin");
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
        ClapFeature::Equalizer,
        ClapFeature::Mono,
        ClapFeature::Utility,
    ];
}

nih_export_clap!(MonitorCorrection);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_instance_has_a_flat_bank() {
        let plugin = MonitorCorrection::default();
        assert!(plugin.processor.bank().is_flat());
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
    fn product_name_does_not_contain_the_vst_trademark() {
        assert!(!MonitorCorrection::NAME.to_ascii_lowercase().contains("vst"));
        assert!(!MonitorCorrection::CLAP_ID.contains("vst"));
    }
}
