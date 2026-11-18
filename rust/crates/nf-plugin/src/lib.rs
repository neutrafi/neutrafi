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
mod triple;

use std::sync::Arc;

use nih_plug::prelude::*;

use correction::compile_correction_json;
use params::PluginParams;
use processor::{CorrectionBank, MonitorProcessor, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};
use triple::{triple_buffer, Consumer, Producer};

/// The nih-plug plugin instance.
///
/// Real-time discipline: `process()` performs no allocation, deallocation,
/// locking, logging or I/O. A new correction is compiled by the control thread
/// and handed over through a lock-free triple buffer; the audio thread adopts
/// it with a fixed-size copy and clears its fixed-size state array.
pub struct MonitorCorrection {
    params: Arc<PluginParams>,
    processor: MonitorProcessor,
    producer: Producer<CorrectionBank>,
    consumer: Consumer<CorrectionBank>,
    sample_rate: u32,
}

impl Default for MonitorCorrection {
    fn default() -> Self {
        let params = Arc::new(PluginParams::default());
        let sample_rate = 48_000;
        let (producer, consumer) = triple_buffer(CorrectionBank::flat(sample_rate));

        Self {
            params,
            processor: MonitorProcessor::new(sample_rate),
            producer,
            consumer,
            sample_rate,
        }
    }
}

impl MonitorCorrection {
    /// Read the persisted correction JSON, compile it for the current sample
    /// rate and publish it to the audio thread. Runs on the control thread.
    fn publish_stored_correction(&mut self) {
        let json = match self.params.correction_json.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };

        match compile_correction_json(self.sample_rate, &json) {
            Ok(bank) => {
                let _recycled = self.producer.write(bank);
            }
            Err(error) => {
                nih_plug::log::error!(
                    "Neutrafi Monitor Correction: stored correction is invalid ({error}); \
                     falling back to a flat correction"
                );
                let _recycled = self.producer.write(CorrectionBank::flat(self.sample_rate));
            }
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
        self.publish_stored_correction();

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
    fn product_name_does_not_contain_the_vst_trademark() {
        assert!(!MonitorCorrection::NAME.to_ascii_lowercase().contains("vst"));
        assert!(!MonitorCorrection::CLAP_ID.contains("vst"));
    }
}
