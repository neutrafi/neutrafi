use super::*;
use nf_remote_server::ServerError;

#[test]
pub(super) fn only_a_missing_local_network_is_retried_while_waiting() {
    let no_network: RemoteError = ServerError::NoLocalNetwork.into();
    let other: RemoteError = ServerError::PairingUnavailable.into();
    assert_eq!(no_network.code, NO_NETWORK_CODE);
    assert_eq!(other.code, "remote");

    let retry = super::listener::should_retry_start;
    assert!(retry(&no_network, true));
    // Switched off or replaced during the wait: stop.
    assert!(!retry(&no_network, false));
    // Any other start failure is shown, not retried.
    assert!(!retry(&other, true));
}
