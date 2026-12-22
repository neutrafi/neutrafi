use super::*;

#[test]
fn format_pod_is_well_formed_for_every_channel_count() {
    for channels in 1..=spa::param::audio::MAX_CHANNELS as u32 {
        let bytes = format_pod(44_100, &positions(channels)).expect("pod");
        let pod = Pod::from_bytes(&bytes).expect("well formed");
        assert!(pod.is_object());
    }
}

#[test]
fn the_output_stream_has_the_channels_of_the_device() {
    assert_eq!(playback_channels(0), 2, "the device has not said yet");
    for channels in [1, 2, 6, 8] {
        assert_eq!(playback_channels(channels), channels);
        assert_eq!(positions(channels).len(), channels as usize);
    }
    let most = spa::param::audio::MAX_CHANNELS as u32;
    assert_eq!(playback_channels(most + 1), most);
}

#[test]
fn playback_flags_add_trigger_to_the_capture_flags() {
    assert!(playback_flags().contains(StreamFlags::TRIGGER));
    assert!(!capture_flags().contains(StreamFlags::TRIGGER));
    assert!(capture_flags().contains(StreamFlags::RT_PROCESS));
    assert_eq!(
        capture_flags().bits() & pipewire::sys::pw_stream_flags_PW_STREAM_FLAG_ASYNC,
        pipewire::sys::pw_stream_flags_PW_STREAM_FLAG_ASYNC
    );
}
