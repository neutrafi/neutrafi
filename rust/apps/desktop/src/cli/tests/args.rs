use super::super::args::*;
use std::ffi::OsString;

#[test]
fn percent_and_step_arguments_accept_only_their_ranges() {
    type Parser = fn(&str) -> Result<u8, String>;
    let cases: [(Parser, &str, Option<u8>); 9] = [
        (parse_percent, "0", Some(0)),
        (parse_percent, "100", Some(100)),
        (parse_percent, "101", None),
        (parse_percent, "256", None),
        (parse_app_percent, "200", Some(200)),
        (parse_app_percent, "201", None),
        (parse_step, "1", Some(1)),
        (parse_step, "0", None),
        (parse_step, "100", Some(100)),
    ];
    for (parse, input, expected) in cases {
        match expected {
            Some(value) => assert_eq!(parse(input), Ok(value), "{input}"),
            None => assert!(parse(input).is_err(), "{input}"),
        }
    }
    for bad in ["", "-1", "1.5", "ten"] {
        assert!(parse_percent(bad).is_err(), "{bad}");
        assert!(parse_app_percent(bad).is_err(), "{bad}");
        assert!(parse_step(bad).is_err(), "{bad}");
    }
    assert_eq!(
        parse_step("101").unwrap_err(),
        "expected a whole number from 1 to 100"
    );
}

#[test]
fn platform_filter_keeps_the_program_and_real_arguments() {
    assert!(filter_platform_args(Vec::new()).is_empty());
    let filtered = filter_platform_args(vec![
        OsString::from("neutrafi"),
        OsString::from("-psn_0_4242"),
        OsString::from("--hidden"),
    ]);
    assert_eq!(
        filtered,
        vec![OsString::from("neutrafi"), OsString::from("--hidden")]
    );
    let only_program = filter_platform_args(vec![OsString::from("-psn_1")]);
    assert_eq!(only_program, vec![OsString::from("-psn_1")]);
}
