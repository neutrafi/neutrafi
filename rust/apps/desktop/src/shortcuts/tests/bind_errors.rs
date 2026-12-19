use super::super::portal::bind_error_text;
use ashpd::desktop::ResponseError;

#[test]
pub(super) fn a_refused_bind_says_how_to_retry() {
    for error in [
        ashpd::Error::Response(ResponseError::Cancelled),
        ashpd::Error::Response(ResponseError::Other),
    ] {
        assert_eq!(
            bind_error_text(error),
            "The desktop did not allow the shortcut. Change it to try again."
        );
    }
}

#[test]
pub(super) fn a_failed_request_is_not_called_a_refusal() {
    assert_eq!(
        bind_error_text(ashpd::Error::NoResponse),
        "The desktop shortcut service failed. Try again."
    );
}
