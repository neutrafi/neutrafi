//! Plug-in glue without a host: the worker request built from the parameters,
//! and `process()` on an in-memory buffer with a fake process context.

use std::cell::Cell;

use nice_plug::context::process::SendEventError;
use nice_plug::context::PluginApi;

use super::*;

/// Process context that records the latency the plug-in reports and returns
/// no events. Nothing here reaches a host or an audio device.
struct FakeProcess {
    transport: Transport,
    latency: Cell<Option<u32>>,
}

impl FakeProcess {
    fn new() -> Self {
        Self {
            transport: Transport::new(48_000.0),
            latency: Cell::new(None),
        }
    }
}

impl ProcessContext<MonitorCorrection> for FakeProcess {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }

    fn execute_background(&self, _task: ()) {}

    fn execute_gui(&self, _task: ()) {}

    fn transport(&self) -> &Transport {
        &self.transport
    }

    fn next_event(&mut self) -> Option<PluginNoteEvent<MonitorCorrection>> {
        None
    }

    fn try_send_event(
        &mut self,
        _event: PluginNoteEvent<MonitorCorrection>,
    ) -> Result<(), (PluginNoteEvent<MonitorCorrection>, SendEventError)> {
        panic!("the plug-in sends no note events");
    }

    fn set_latency_samples(&self, samples: u32) {
        self.latency.set(Some(samples));
    }

    fn request_restart(&self) {}

    fn set_current_voice_capacity(&self, _capacity: u32) {}
}

#[test]
fn worker_request_carries_the_stored_selection_and_target() {
    let plugin = MonitorCorrection::default();
    let request = plugin.profile_request();
    assert_eq!(request.sample_rate, 48_000);
    assert_eq!(request.selection, plugin.params.profile_selection());
    assert_eq!(request.target, plugin.params.target_settings());
    assert_eq!(request.profiles_dir, None);
    assert_eq!(
        request.fallback_correction_json,
        plugin.params.correction_json_string()
    );
}

#[test]
fn worker_request_follows_a_changed_profile_choice() {
    let plugin = MonitorCorrection::default();
    let fixed = ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("studio-room".to_string()),
    };
    plugin
        .params
        .set_profile_selection(&fixed)
        .expect("valid profile id");
    let request = plugin.profile_request();
    assert_eq!(request.selection.mode, ProfileMode::Fixed);
    assert_eq!(request.selection.profile_id.as_deref(), Some("studio-room"));
}

#[test]
fn parameters_are_exposed_to_the_host_by_their_ids() {
    let plugin = MonitorCorrection::default();
    let params = Plugin::params(&plugin);
    let ids: Vec<String> = params
        .param_map()
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    for expected in ["bypass", "neutrafi", "trim", "target"] {
        assert!(
            ids.iter().any(|id| id == expected),
            "{expected} missing from {ids:?}"
        );
    }
}

/// Run one `process()` call over two channels of `samples` frames each.
fn process_stereo(
    plugin: &mut MonitorCorrection,
    left: &mut [f32],
    right: &mut [f32],
) -> ProcessStatus {
    let mut buffer = Buffer::default();
    let num_samples = left.len();
    // SAFETY: both slices live for the whole call and have equal length.
    unsafe {
        buffer.set_slices(num_samples, |slices| {
            slices.push(left);
            slices.push(right);
        });
    }
    let mut aux = AuxiliaryBuffers {
        inputs: &mut [],
        outputs: &mut [],
    };
    let mut context = FakeProcess::new();
    plugin.process(&mut buffer, &mut aux, &mut context)
}

#[test]
fn stored_correction_passes_audio_through_bit_exact() {
    let mut plugin = MonitorCorrection::default();
    let mut left: Vec<f32> = (0..64)
        .map(|index| (index as f32 * 0.1).sin() * 0.5)
        .collect();
    let mut right: Vec<f32> = left.iter().map(|sample| -sample * 0.25).collect();
    let (expected_left, expected_right) = (left.clone(), right.clone());

    let status = process_stereo(&mut plugin, &mut left, &mut right);
    assert_eq!(status, ProcessStatus::Normal);
    assert_eq!(left, expected_left);
    assert_eq!(right, expected_right);
}

#[test]
fn a_buffer_with_one_channel_is_left_untouched_instead_of_panicking() {
    let mut plugin = MonitorCorrection::default();
    let mut samples = vec![0.25_f32; 16];
    let mut buffer = Buffer::default();
    // SAFETY: the single slice lives for the whole call.
    unsafe {
        buffer.set_slices(samples.len(), |slices| slices.push(&mut samples));
    }
    let mut aux = AuxiliaryBuffers {
        inputs: &mut [],
        outputs: &mut [],
    };
    let mut context = FakeProcess::new();
    let status = plugin.process(&mut buffer, &mut aux, &mut context);
    assert_eq!(status, ProcessStatus::Normal);
    assert!(samples.iter().all(|sample| *sample == 0.25));
}

#[test]
fn a_change_that_waits_for_a_fade_survives_a_host_reset() {
    let mut plugin = MonitorCorrection::default();
    let mut producer = plugin.producer.take().expect("no worker yet");
    let mut left = [0.5_f32; 64];
    let mut right = left;
    // Each block is shorter than a fade, so the last change is still waiting
    // when the host stops.
    for preamp_db in [-1.0, -2.0, -6.0] {
        let eq = nf_eq::GlobalEq {
            preamp_db,
            ..nf_eq::GlobalEq::default()
        };
        let _recycled = producer.write(BankSet::new(
            nf_correction::CorrectionBank::flat(48_000),
            crate::processor::EqBank::from_settings(48_000, &eq).expect("EQ bank"),
        ));
        process_stereo(&mut plugin, &mut left, &mut right);
    }

    plugin.reset();
    left.fill(0.5);
    right.fill(0.5);
    process_stereo(&mut plugin, &mut left, &mut right);
    assert!(
        (left[0] - 0.2506).abs() < 1e-3,
        "the earlier setting still plays: {}",
        left[0]
    );
}

#[test]
fn empty_block_is_a_no_op() {
    let mut plugin = MonitorCorrection::default();
    let mut left: Vec<f32> = Vec::new();
    let mut right: Vec<f32> = Vec::new();
    let status = process_stereo(&mut plugin, &mut left, &mut right);
    assert_eq!(status, ProcessStatus::Normal);
    assert!(left.is_empty() && right.is_empty());
}

/// Activation context that records the reported latency.
struct FakeActivate {
    latency: Cell<Option<u32>>,
}

impl ActivateContext<MonitorCorrection> for FakeActivate {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }

    fn execute(&self, _task: ()) {}

    fn set_latency_samples(&self, samples: u32) {
        self.latency.set(Some(samples));
    }

    fn set_current_voice_capacity(&self, _capacity: u32) {}
}

/// Activate the plug-in as a host does before playback or a bounce, and
/// return the latency it reported.
fn activate(
    plugin: &mut MonitorCorrection,
    sample_rate: f32,
    process_mode: ProcessMode,
) -> Option<u32> {
    let mut context = FakeActivate {
        latency: Cell::new(None),
    };
    assert!(plugin.activate(
        &MonitorCorrection::AUDIO_IO_LAYOUTS[0],
        &BufferConfig {
            sample_rate,
            min_buffer_size: None,
            max_buffer_size: 512,
            process_mode,
        },
        &mut context,
    ));
    plugin.reset();
    context.latency.get()
}

#[test]
fn the_first_block_after_activation_is_already_corrected() {
    let mut plugin = MonitorCorrection::default();
    let stored = nf_eq::GlobalEq {
        preamp_db: -6.0,
        ..nf_eq::GlobalEq::default()
    };
    plugin.params.set_loaded_correction(
        &serde_json::to_string(&stored).expect("stored correction"),
        "studio.json",
    );

    for sample_rate in [48_000.0, 96_000.0] {
        let latency = activate(&mut plugin, sample_rate, ProcessMode::Offline);
        assert_eq!(latency, Some(0));
        let mut left = vec![0.5_f32; 64];
        let mut right = left.clone();
        process_stereo(&mut plugin, &mut left, &mut right);
        assert!(
            (left[0] - 0.2506).abs() < 1e-3,
            "{sample_rate} Hz: the bounce starts at {} instead of 0.25",
            left[0]
        );
        assert_eq!(plugin.processor.sample_rate(), sample_rate as u32);
    }
}

/// Turn the target to Preference as host automation does.
fn automate_preference(plugin: &MonitorCorrection) {
    let target = &plugin.params.target_mode;
    let preference = target.preview_normalized(crate::target::TargetMode::Preference);
    // SAFETY: the parameter lives in `plugin`. The host wrapper does the same,
    // and there is no wrapper here.
    unsafe { target.as_ptr()._internal_set_normalized_value(preference) };
}

#[test]
fn an_offline_bounce_plays_an_automated_target_from_the_next_block() {
    let mut plugin = MonitorCorrection::default();
    activate(&mut plugin, 48_000.0, ProcessMode::Offline);
    let (mut left, mut right) = ([0.25_f32; 512], [0.25_f32; 512]);
    process_stereo(&mut plugin, &mut left, &mut right);
    let before = plugin.processor.banks_build_id();

    automate_preference(&plugin);
    process_stereo(&mut plugin, &mut left, &mut right);
    assert_ne!(
        plugin.processor.banks_build_id(),
        before,
        "the block after the change still plays the old target"
    );
    // The bass shelf of the target needs headroom; the flat sound needs none.
    let playing = *plugin.consumer.read();
    assert!(playing.applied_headroom_db() < -3.0);
    assert_eq!(playing.build_id(), plugin.processor.banks_build_id());
}

#[test]
fn playback_never_waits_for_an_automated_target() {
    use crate::test_alloc::assert_no_alloc;

    let mut plugin = MonitorCorrection::default();
    activate(&mut plugin, 48_000.0, ProcessMode::Realtime);
    automate_preference(&plugin);
    let (mut left, mut right) = ([0.25_f32; 512], [0.25_f32; 512]);
    let mut buffer = Buffer::default();
    // SAFETY: both slices live for the whole test and have equal length.
    unsafe {
        buffer.set_slices(512, |slices| {
            slices.push(&mut left);
            slices.push(&mut right);
        });
    }
    let mut aux = AuxiliaryBuffers {
        inputs: &mut [],
        outputs: &mut [],
    };
    let mut context = FakeProcess::new();
    // Asking the worker allocates, so this also shows that nobody asked.
    let status = assert_no_alloc(|| plugin.process(&mut buffer, &mut aux, &mut context));
    assert_eq!(status, ProcessStatus::Normal);
}
