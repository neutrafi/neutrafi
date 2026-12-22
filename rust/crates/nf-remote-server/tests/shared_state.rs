//! The snapshot every phone shares: its order, who owns a bypass, and a
//! snapshot the protocol cannot carry.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

#[allow(
    dead_code,
    reason = "each test binary uses only part of the shared helpers"
)]
mod common;

use common::*;
use nf_remote_proto::{
    BypassHold, Capability, MessageBody, SetMute, State, SurveyRole, SurveyStatus,
};
use nf_remote_server::{BackendError, RemoteBackend};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// `TestBackend` whose next `state()` can be held after it was read.
struct Gated {
    inner: Arc<TestBackend>,
    gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl RemoteBackend for Gated {
    fn state(&self) -> State {
        let state = self.inner.state();
        let gate = self.gate.lock().unwrap().take();
        if let Some((read, resume)) = gate {
            read.send(()).unwrap();
            resume.recv().unwrap();
        }
        state
    }
    fn set_volume(&self, volume: f64) -> Result<(), BackendError> {
        self.inner.set_volume(volume)
    }
    fn set_mute(&self, mute: bool) -> Result<(), BackendError> {
        self.inner.set_mute(mute)
    }
    fn set_correction(&self, enabled: bool) -> Result<(), BackendError> {
        self.inner.set_correction(enabled)
    }
    fn bypass_hold(&self) -> Result<bool, BackendError> {
        self.inner.bypass_hold()
    }
    fn bypass_release(&self) -> Result<(), BackendError> {
        self.inner.bypass_release()
    }
    fn switch_profile(&self, profile_id: &str) -> Result<(), BackendError> {
        self.inner.switch_profile(profile_id)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_highest_seq_never_carries_an_older_snapshot() {
    let backend = Arc::new(Gated {
        inner: TestBackend::new(),
        gate: Mutex::new(None),
    });
    let (server, dir) = start_with("state-order", backend.clone(), |_| {}).await;
    let ticket = server.start_pairing().unwrap();
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Phone", vec![Capability::Control]).await;

    // One publisher reads volume 50 and is overtaken before it sends.
    let (read_tx, read_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    *backend.gate.lock().unwrap() = Some((read_tx, resume_rx));
    let slow = std::thread::spawn({
        let server = server.clone();
        move || server.publish_state()
    });
    read_rx.recv().unwrap();
    backend.set_volume(80.0).unwrap();
    server.publish_state();
    resume_tx.send(()).unwrap();
    slow.join().unwrap();

    let mut newest: Option<State> = None;
    for _ in 0..2 {
        if let MessageBody::State(state) = receive_type(&mut socket, "state").await.body {
            if newest.as_ref().is_none_or(|kept| state.seq > kept.seq) {
                newest = Some(state);
            }
        }
    }
    assert_eq!(newest.unwrap().volume, 80.0);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_phone_that_leaves_does_not_end_a_bypass_it_did_not_start() {
    let (server, backend, dir) = start_server("bypass-owner").await;
    let ticket = server.start_pairing().unwrap();
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Phone", vec![Capability::Control]).await;

    // With Correction off there is nothing to bypass, so this holds nothing.
    backend.state.lock().unwrap().correction_enabled = false;
    send(&mut socket, "b-1", MessageBody::BypassHold(BypassHold {})).await;
    receive_ack(&mut socket, "bypass_hold").await;
    assert!(!backend.state.lock().unwrap().bypassed);

    // The desktop then turns Correction on and starts its own bypass, and a
    // hold on top of it does not make the bypass this phone's.
    {
        let mut state = backend.state.lock().unwrap();
        state.correction_enabled = true;
        state.bypassed = true;
    }
    send(&mut socket, "b-2", MessageBody::BypassHold(BypassHold {})).await;
    receive_ack(&mut socket, "bypass_hold").await;
    drop(socket);
    wait_for_live(&server, 0).await;
    // `wait_for_live` returns while the connection task still cleans up.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        backend.state.lock().unwrap().bypassed,
        "the desktop's own bypass stays"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_snapshot_the_protocol_cannot_carry_does_not_end_the_connection() {
    let (server, backend, dir) = start_server("state-invalid").await;
    let ticket = server.start_pairing().unwrap();
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Phone", vec![Capability::Control]).await;

    backend.state.lock().unwrap().headroom_db = -40.0;
    server.publish_state();
    // Two requests: the first is answered before its own snapshot is sent.
    for id in ["m-1", "m-2"] {
        send(
            &mut socket,
            id,
            MessageBody::SetMute(SetMute { mute: true }),
        )
        .await;
        receive_ack(&mut socket, "set_mute").await;
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_connected_phone_learns_that_a_survey_opened_and_closed() {
    let (server, backend, dir) = start_server("survey-open").await;
    let ticket = server.start_pairing().unwrap();
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Phone", vec![Capability::SurveyMic]).await;

    let open = SurveyStatus {
        survey_id: "srv_test".to_string(),
        point_index: 1,
        point_count: 9,
        role: SurveyRole::PhoneMic,
    };
    for expected in [Some(open), None] {
        *backend.open_survey.lock().unwrap() = expected.clone();
        server.publish_state();
        match receive_type(&mut socket, "state").await.body {
            MessageBody::State(state) => assert_eq!(state.survey, expected),
            other => panic!("expected state, got {other:?}"),
        }
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
