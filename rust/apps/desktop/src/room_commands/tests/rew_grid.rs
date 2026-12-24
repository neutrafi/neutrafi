use super::*;

/// The room of `impulse` as REW exports it unsmoothed: one point for each bin of
/// its spectrum, up to 20 kHz.
pub(super) fn rew_export(impulse: &[f64]) -> String {
    let spectrum = nf_room::magnitude_spectrum(impulse, DEFAULT_SAMPLE_RATE).expect("spectrum");
    (1..spectrum.len())
        .filter_map(|bin| Some((spectrum.bin_frequency(bin)?, spectrum.bin_db(bin)?)))
        .take_while(|(hz, _)| *hz <= 20_000.0)
        .map(|(hz, db)| format!("{hz:.6} {db:.4}\n"))
        .collect()
}

fn design(analysis: &RoomAnalysis) -> RoomDesignResult {
    design_blocking(
        None,
        Some(analysis.magnitude.clone()),
        TargetParams::default(),
        Some(normal_caps()),
        false,
        None,
        Some(RoomTargetSpec::default()),
    )
    .expect("design")
}

#[test]
fn a_room_from_rew_gets_the_bass_correction_of_its_wav() {
    let temp = TempDir::new();
    let path = temp.path.join("room.wav");
    let mut impulse = synthetic_ir(0.0, 0.5);
    impulse.resize(131_072, 0.0);
    write_ir_sidecar(&path, &impulse, DEFAULT_SAMPLE_RATE).expect("wav");
    let path = Some(path.to_string_lossy().into_owned());
    let wav = import_ir_blocking(path, None, "wav".to_string(), None).expect("wav");
    let text = rew_export(&impulse);
    assert!(text.lines().count() > 50_000);
    let rew = analyze_rew_text(&text, "room.txt".to_string()).expect("rew");
    let (from_wav, from_rew) = (design(&wav), design(&rew));
    // The largest difference from 20 to 300 Hz.
    let apart = |left: &[RoomPoint], right: &[RoomPoint]| {
        nf_room::log_frequencies(20.5, 300.0, 200)
            .into_iter()
            .map(|hz| {
                let at = |curve| interpolate_curve(curve, hz).expect("in range");
                (at(left) - at(right)).abs()
            })
            .fold(0.0, f64::max)
    };
    let measured = apart(&wav.magnitude, &rew.magnitude);
    let correction = apart(&from_wav.correction, &from_rew.correction);
    let bass =
        |design: &RoomDesignResult| (design.bands.iter()).filter(|band| band.hz < 300.0).count();
    let report = format!(
        "{} points, the measurements are up to {measured:.2} dB apart and the corrections \
         {correction:.2} dB, with {} and {} bands below 300 Hz",
        rew.magnitude.len(),
        bass(&from_wav),
        bass(&from_rew),
    );
    println!("{report}");
    assert_eq!(rew.magnitude.len(), MAGNITUDE_POINTS);
    assert!(measured < 0.1 && correction < 0.5, "{report}");
}
