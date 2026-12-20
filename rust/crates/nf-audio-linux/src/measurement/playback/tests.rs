use super::*;

fn timeline(looping: bool) -> Timeline {
    let timeline = Timeline::new(vec![1.0, 2.0, 3.0], 3, vec![1, 1], 2, Counters::default());
    if looping {
        timeline.looped(Some(Second {
            samples: vec![4.0, 5.0, 6.0],
            channel: 1,
        }))
    } else {
        timeline
    }
}

#[test]
fn a_loop_wraps_at_its_period_and_puts_the_second_timeline_on_its_channel() {
    let mut timeline = timeline(true);
    let mut out = [0.0_f32; 8];
    timeline.render(&mut out);
    // Frames 0..4 of a three-frame loop: the first timeline on channel 0,
    // the second on channel 1, the first again after the wrap.
    assert_eq!(out, [1.0, 4.0, 2.0, 5.0, 3.0, 6.0, 1.0, 4.0]);
    let before = loop_periods();
    timeline.advance(4);
    assert_eq!(timeline.position, 1);
    assert!(loop_periods() > before, "a wrap was not counted");
}

#[test]
fn a_one_shot_timeline_plays_silence_past_its_end() {
    let mut timeline = timeline(false);
    let mut out = [9.0_f32; 8];
    timeline.render(&mut out);
    assert_eq!(out, [1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 0.0, 0.0]);
    timeline.advance(4);
    assert_eq!(timeline.position, 4);
}
