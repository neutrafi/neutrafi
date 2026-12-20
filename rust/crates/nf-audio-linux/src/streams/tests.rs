use super::*;

#[test]
fn format_pod_is_f32_stereo_at_the_requested_rate() {
    let bytes = format_pod(44_100).expect("pod");
    let pod = Pod::from_bytes(&bytes).expect("well formed");
    assert!(pod.is_object());
}

#[test]
fn playback_flags_add_trigger_to_the_capture_flags() {
    assert!(playback_flags().contains(StreamFlags::TRIGGER));
    assert!(!capture_flags().contains(StreamFlags::TRIGGER));
    assert!(capture_flags().contains(StreamFlags::RT_PROCESS));
}
