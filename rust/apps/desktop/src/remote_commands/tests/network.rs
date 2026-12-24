use super::super::listener::{ListenerSlot, WAITING_FOR_NETWORK};
use super::*;
use nf_remote_server::ServerError;

async fn loopback_server(root: &std::path::Path) -> Arc<RemoteServer> {
    let mut config = RemoteServerConfig::new(root.join("remote"));
    config.port = 0;
    config.bind = nf_remote_server::BindMode::Loopback;
    config.advertise = false;
    config.pairing_window = std::time::Duration::from_secs(1);
    let (backend, _, _) = backend_with_correction(root, ProfileStore::new(root.to_path_buf()));
    RemoteServer::start(config, Arc::new(backend))
        .await
        .expect("listener starts")
}

#[test]
fn only_a_missing_local_network_keeps_remote_on_after_a_failed_start() {
    let no_network: RemoteError = ServerError::NoLocalNetwork.into();
    let other: RemoteError = ServerError::PairingUnavailable.into();
    let slot = ListenerSlot::default();
    slot.switch_on();
    assert_eq!(slot.failed(&no_network), WAITING_FOR_NETWORK);
    assert!(slot.is_on());
    // Any other start failure is shown, not retried.
    assert_eq!(slot.failed(&other), other.message);
    assert!(!slot.is_on());
}

#[test]
fn each_time_remote_goes_on_has_its_own_id() {
    let slot = ListenerSlot::default();
    let first = slot.switch_on().expect("it was off");
    assert_eq!(slot.switch_on(), None);
    slot.switch_off();
    let second = slot.switch_on().expect("it was off");
    assert_ne!(first, second);
}

#[tokio::test]
async fn a_listener_that_finishes_starting_after_remote_went_off_is_shut_down() {
    let (root, _) = temp_store();
    let slot = ListenerSlot::default();
    slot.switch_on();
    let server = loopback_server(&root).await;
    let address = server.local_addr();
    slot.switch_off();
    slot.keep(server);
    assert!(slot.current().is_none());
    // Do not connect to look: a connection would close the listener too.
    let closed = async {
        while std::net::TcpListener::bind(address).is_err() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), closed)
        .await
        .expect("the listener closes");
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_new_start_waits_until_the_old_listener_gave_its_port_back() {
    let (root, _) = temp_store();
    let slot = ListenerSlot::default();
    slot.switch_on();
    let server = loopback_server(&root).await;
    let address = server.local_addr();
    slot.keep(server);
    slot.switch_off();
    slot.port_free().await;
    std::net::TcpListener::bind(address).expect("the port is free at once");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_command_that_needs_remote_names_the_missing_network_while_remote_is_on() {
    let slot = ListenerSlot::default();
    let off = slot.running("Turn on Remote.").unwrap_err();
    assert_eq!(
        (off.code.as_str(), off.message.as_str()),
        ("remote.disabled", "Turn on Remote.")
    );
    slot.switch_on();
    let waiting = slot.running("Turn on Remote.").unwrap_err();
    assert_eq!(waiting.code, NO_NETWORK_CODE);
    assert_eq!(waiting.message, WAITING_FOR_NETWORK);
}

#[tokio::test]
async fn a_phone_survey_starts_without_a_pairing_window() {
    let (root, _) = temp_store();
    let server = loopback_server(&root).await;
    let surveys = SurveyHub::new(root.join("app-data"));
    // As many windows as an hour allows, and the last one has ended.
    while server.start_pairing().is_ok() {}
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    start_survey(&server, &surveys, None, Some(3), None, None).expect("no code is needed");
    assert!(surveys.is_active());
    assert!(!server.pairing_armed());
    server.shutdown();
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_listener_that_starts_anew_gets_the_survey_step_shown_now() {
    let (root, _) = temp_store();
    let slot = ListenerSlot::default();
    slot.switch_on();
    let view = RemoteView {
        survey_id: "srv_test".to_string(),
        revision: 7,
        view: RemoteViewId::Measure,
        actions: Vec::new(),
        data: serde_json::json!({ "title": "Measure" }),
    };
    // Sent while no listener runs, as after a change of network.
    slot.show(Some(view.clone())).unwrap();
    let server = loopback_server(&root).await;
    slot.keep(Arc::clone(&server));
    // The server has this revision already, so it refuses it.
    let again = server.publish_remote_view(view).unwrap_err();
    assert!(
        again.to_string().contains("revision must increase"),
        "{again}"
    );
    slot.switch_off();
    let _ = fs::remove_dir_all(root);
}

#[test]
fn the_dot_takes_its_depth_from_the_rings_on_the_phone() {
    let slot = ListenerSlot::default();
    assert_eq!(slot.map_depth(), None);
    let view = |data| RemoteView {
        survey_id: "srv_test".to_string(),
        revision: 1,
        view: RemoteViewId::Measure,
        actions: Vec::new(),
        data,
    };
    slot.show(Some(view(serde_json::json!({ "mapDepthM": 3.0 }))))
        .unwrap();
    assert_eq!(slot.map_depth(), Some(3.0));
    slot.show(Some(view(serde_json::json!({ "title": "Levels" }))))
        .unwrap();
    assert_eq!(slot.map_depth(), None);
}
