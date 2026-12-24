use super::*;

#[test]
fn a_pinned_pcm_stream_moves_once() {
    assert_eq!(step(Some(Kind::Pcm), true, false), Step::Move);
    assert_eq!(step(Some(Kind::Pcm), true, true), Step::Keep);
}

#[test]
fn a_stream_that_follows_the_default_is_left_alone() {
    assert_eq!(step(Some(Kind::Pcm), false, false), Step::Keep);
    assert_eq!(step(Some(Kind::Pcm), false, true), Step::Keep);
}

#[test]
fn an_encoded_stream_is_never_moved_and_comes_back_if_it_was() {
    assert_eq!(step(Some(Kind::Encoded), true, false), Step::Keep);
    assert_eq!(step(Some(Kind::Encoded), true, true), Step::Restore);
    assert_eq!(step(Some(Kind::Encoded), false, true), Step::Restore);
}

#[test]
fn a_stream_whose_format_is_not_known_yet_is_left_alone() {
    assert_eq!(step(None, true, false), Step::Keep);
    assert_eq!(step(None, true, true), Step::Keep);
}

#[test]
fn a_pin_goes_back_to_the_serial_that_its_sink_has_now() {
    let sink = SinkEntry {
        id: 31,
        name: "headset.1".into(),
        description: String::new(),
        priority: 0,
        rate: None,
        channels: 2,
        bluetooth: true,
        card: None,
        serial: Some(90),
        volume: None,
    };
    let target = |value: &str| ("Spa:Id".to_string(), value.to_string());
    assert_eq!(target_on(&sink, Some(&target("57"))), Some(target("90")));
    let by_name = target("headset");
    assert_eq!(target_on(&sink, Some(&by_name)), Some(by_name.clone()));
    assert_eq!(target_on(&sink, None), None);
}
