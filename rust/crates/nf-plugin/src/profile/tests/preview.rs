//! What the editor graph shows, against what each speaker plays.

use super::*;

/// The graph of a room profile with `bands`.
fn graph_of(bands: Vec<ParametricBand>) -> EditorSnapshot {
    let temp = TempDir::new();
    let mut room = profile("graph", "Graph");
    room.correction = Correction::Room(nf_profile::RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "graph".to_string(),
        path: "room/graph/profile.json".to_string(),
        sha256: "c".repeat(64),
        bands,
        preamp_db: 0.0,
        target: None,
        saved_targets: Vec::new(),
    });
    write_profile(temp.path(), &room);
    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("graph".to_string()),
    });
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_some());
    runtime.editor_snapshot(48_000, Vec::new(), TargetSettings::default())
}

#[test]
fn one_band_per_speaker_is_drawn_as_each_speaker_plays_it() {
    for gain_db in [5.0, -6.0] {
        let on = |channel| ParametricBand {
            gain_db,
            channel,
            ..parametric_band()
        };
        let per_speaker = graph_of(vec![on(Channel::Left), on(Channel::Right)]);
        let shared = graph_of(vec![on(Channel::Both)]);
        for (index, hz) in shared.frequencies.iter().enumerate() {
            let (drawn, played) = (per_speaker.result_db[index], shared.result_db[index]);
            assert!(
                (drawn - played).abs() < 0.01,
                "{gain_db} dB per speaker: {hz:.0} Hz plays {played:.2} dB, drawn {drawn:.2} dB"
            );
            let (drawn, played) = (
                per_speaker.correction_db[index],
                shared.correction_db[index],
            );
            assert!((drawn - played).abs() < 0.01, "{hz:.0} Hz correction");
        }
        assert!(
            per_speaker.max_boost_db < 0.1,
            "Auto would cut {} dB that nothing needs",
            per_speaker.max_boost_db
        );
    }
}

#[test]
fn a_cut_on_one_speaker_still_counts_as_a_correction() {
    let mut stored = GlobalEq::default();
    stored.parametric.bands.push(ParametricBand {
        gain_db: -6.0,
        channel: Channel::Left,
        ..parametric_band()
    });
    let stored = serde_json::to_string(&stored).expect("stored correction");
    let mut runtime = ProfileRuntime::new(ProfileSelection::default());
    assert!(runtime.refresh(48_000, &stored, None).is_some());

    let snapshot = runtime.editor_snapshot(48_000, Vec::new(), TargetSettings::default());
    assert!(snapshot.changes_the_sound() && snapshot.corrects);
}
