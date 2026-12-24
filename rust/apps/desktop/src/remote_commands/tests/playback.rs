use super::*;
use neutrafi_desktop::survey_session::SweepSettings;

fn ask(keep_live_processing: bool) -> CaptureAsk {
    CaptureAsk {
        draft_id: "draft".into(),
        point_id: "p1".into(),
        channel: CaptureChannel::Left,
        label: "Spot 1".into(),
        output_uid: "survey-output".into(),
        output_route: vec![0],
        level_dbfs: -32.0,
        keep_live_processing,
    }
}

#[test]
fn a_phone_sweep_plays_on_the_survey_output_at_the_checked_level() {
    let settings = SweepSettings::default();
    let config = sweep_config(&settings, &ask(false));
    assert_eq!(config.output_uid, "survey-output");
    assert_eq!(config.level_dbfs, -32.0);
    config.validate().unwrap();

    // The seat check goes through live audio, as a wired one does.
    let check = sweep_config(&settings, &ask(true));
    assert_eq!(
        check.output_uid,
        crate::measure_commands::check_output("survey-output".into())
    );
    assert_eq!(check.level_dbfs, -32.0);

    let too_loud = CaptureAsk {
        level_dbfs: 6.0,
        ..ask(false)
    };
    assert_eq!(
        sweep_config(&settings, &too_loud)
            .validate()
            .unwrap_err()
            .code(),
        "measure.invalid_config"
    );
}

#[test]
fn the_clicks_stay_at_or_below_the_checked_level() {
    assert_eq!(click_level(-32.0), -32.0);
    assert_eq!(click_level(-6.0), nf_measure::DEFAULT_CLICK_LEVEL_DBFS);
}
