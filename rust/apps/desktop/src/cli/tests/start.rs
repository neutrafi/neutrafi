use super::super::*;

#[test]
fn a_failed_launcher_is_reported_without_retrying() {
    let path = std::env::temp_dir().join(format!("nf-cli-nolaunch-{}", std::process::id()));
    let error = send_with_start(
        Request::Query(Query::Status),
        path,
        true,
        Duration::from_millis(30),
        &|| Err("launcher refused".to_string()),
    )
    .expect_err("launcher failed");
    assert_eq!(error.message, "launcher refused");
}

#[test]
fn print_helpers_return_their_exit_codes() {
    assert_eq!(fail("bad input"), 1);
    assert_eq!(print_lines(Vec::new()), 0);
    assert_eq!(print_json(&serde_json::json!({"ok": true})), 0);
}
