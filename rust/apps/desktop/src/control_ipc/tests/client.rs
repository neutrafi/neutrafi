use super::super::*;
use super::TestRig;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::AtomicBool;

/// What the scripted server does after it answers the hello.
#[derive(Clone)]
enum Script {
    /// Close after the hello, before the client sends a request.
    HelloOnly,
    /// Read the request and answer with this line.
    Reply(String),
    /// Read the request and close without answering.
    Silent,
}

fn hello_ok() -> String {
    format!(r#"{{"type":"hello","version":{PROTOCOL_VERSION},"protocol":"{PROTOCOL_NAME}"}}"#)
}

fn scripted(rig: &TestRig, hello: String, script: Script) -> local_ipc::LocalServer {
    let handler: Arc<dyn Fn(local_ipc::Connection, Arc<AtomicBool>) + Send + Sync> =
        Arc::new(move |connection, _| {
            let mut writer = connection.try_clone().expect("clone");
            let mut reader = BufReader::new(connection);
            let mut line = String::new();
            reader.read_line(&mut line).expect("hello request");
            writer
                .write_all(format!("{hello}\n").as_bytes())
                .expect("hello reply");
            if matches!(script, Script::HelloOnly) {
                return;
            }
            line.clear();
            reader.read_line(&mut line).expect("request");
            if let Script::Reply(reply) = &script {
                writer
                    .write_all(format!("{reply}\n").as_bytes())
                    .expect("reply");
            }
        });
    local_ipc::serve_at(rig.path.clone(), "nf-client-test", handler).expect("serve")
}

#[test]
fn client_messages_serialize_as_one_json_line() {
    let mut buffer = Vec::new();
    write_message(
        &mut buffer,
        &ClientMessage::Query {
            id: "7".to_string(),
            query: Query::Status,
        },
    )
    .expect("write");
    assert_eq!(
        String::from_utf8(buffer).unwrap(),
        "{\"type\":\"query\",\"id\":\"7\",\"query\":\"status\"}\n"
    );
}

#[test]
fn client_errors_display_their_message() {
    assert_eq!(
        ClientError::Protocol("bad line".to_string()).to_string(),
        "bad line"
    );
    assert_eq!(
        ClientError::Remote {
            code: "busy".to_string(),
            message: "try later".to_string(),
        }
        .to_string(),
        "try later (busy)"
    );
    let io = std::io::Error::other("socket gone");
    assert_eq!(ClientError::Io(io).to_string(), "socket gone");
}

#[test]
fn exchange_returns_the_data_of_a_matching_result() {
    let rig = TestRig::new("client-ok");
    let reply = r#"{"type":"result","id":"1","ok":true,"data":{"action":"output.next"}}"#;
    let _server = scripted(&rig, hello_ok(), Script::Reply(reply.to_string()));
    let data = action_at(&rig.path, Action::OutputNext).expect("result");
    assert_eq!(data, serde_json::json!({"action": "output.next"}));
}

#[test]
fn exchange_rejects_a_mismatched_hello() {
    let cases = [
        (
            format!(r#"{{"type":"hello","version":2,"protocol":"{PROTOCOL_NAME}"}}"#),
            "desktop speaks control IPC v2; this client speaks v1",
        ),
        (
            r#"{"type":"hello","version":1,"protocol":"other.protocol"}"#.to_string(),
            "unexpected control protocol `other.protocol`",
        ),
    ];
    for (index, (hello, message)) in cases.into_iter().enumerate() {
        let rig = TestRig::new(&format!("client-hello-{index}"));
        let _server = scripted(&rig, hello, Script::HelloOnly);
        let error = query_at(&rig.path, Query::Status).expect_err("mismatch");
        assert!(
            matches!(&error, ClientError::Protocol(text) if text == message),
            "{error:?}"
        );
    }
}

#[test]
fn a_busy_hello_is_a_remote_error() {
    let rig = TestRig::new("client-busy-hello");
    let busy = r#"{"type":"error","code":"busy","message":"try later"}"#;
    let _server = scripted(&rig, busy.to_string(), Script::HelloOnly);
    let error = query_at(&rig.path, Query::Status).expect_err("busy");
    assert_eq!(error.to_string(), "try later (busy)");
    assert!(matches!(error, ClientError::Remote { .. }), "{error:?}");
}

#[test]
fn a_request_error_without_an_id_is_a_remote_error() {
    let rig = TestRig::new("client-no-id");
    let error_reply = r#"{"type":"error","code":"bad.request","message":"nope"}"#;
    let _server = scripted(&rig, hello_ok(), Script::Reply(error_reply.to_string()));
    let error = action_at(&rig.path, Action::MuteOn).expect_err("remote");
    assert_eq!(error.to_string(), "nope (bad.request)");
}

#[test]
fn exchange_checks_the_reply_id_and_success_flag() {
    let cases = [
        (
            r#"{"type":"result","id":"9","ok":true,"data":{}}"#,
            "reply id `9` does not match request id `1`",
        ),
        (
            r#"{"type":"result","id":"1","ok":false,"data":{}}"#,
            "desktop returned an unsuccessful result",
        ),
        (
            r#"{"type":"error","id":"9","code":"x","message":"y"}"#,
            "error id `9` does not match request id `1`",
        ),
    ];
    for (index, (reply, message)) in cases.into_iter().enumerate() {
        let rig = TestRig::new(&format!("client-reply-{index}"));
        let _server = scripted(&rig, hello_ok(), Script::Reply(reply.to_string()));
        let error = query_at(&rig.path, Query::OutputList).expect_err("bad reply");
        assert_eq!(error.to_string(), message, "{reply}");
    }
}

#[test]
fn a_closed_endpoint_or_a_garbled_reply_is_a_protocol_error() {
    let rig = TestRig::new("client-silent");
    let _server = scripted(&rig, hello_ok(), Script::Silent);
    let error = query_at(&rig.path, Query::AppList).expect_err("closed");
    assert_eq!(
        error.to_string(),
        "desktop closed the control endpoint before replying"
    );
    drop(_server);

    let rig = TestRig::new("client-garbled");
    let _server = scripted(&rig, hello_ok(), Script::Reply("{not json".to_string()));
    let error = query_at(&rig.path, Query::AppList).expect_err("garbled");
    assert!(matches!(error, ClientError::Protocol(_)), "{error:?}");
}

#[test]
fn an_unexpected_reply_type_is_a_protocol_error() {
    let rig = TestRig::new("client-wrong-type");
    let _server = scripted(&rig, hello_ok(), Script::Reply(hello_ok()));
    let error = query_at(&rig.path, Query::ProfileList).expect_err("wrong type");
    let text = error.to_string();
    assert!(text.starts_with("unexpected reply: Hello"), "{text}");
}

#[test]
fn a_missing_endpoint_is_unavailable() {
    let rig = TestRig::new("client-none");
    let error = action_at(&rig.path, Action::AppQuit).expect_err("missing");
    assert!(matches!(error, ClientError::Unavailable(_)), "{error:?}");
}

#[test]
fn only_one_copy_claims_the_start() {
    let rig = TestRig::new("claim");
    let claim = |running: bool, wait| claim_start_at(&rig.path, || running, wait).expect("claim");
    let long = Duration::from_secs(60);
    let first = claim(false, long).expect("the first copy starts");
    // The first copy answers: the second leaves at once.
    assert!(claim(true, long).is_none());
    // It still starts and never answers: the second gives up, and does not start beside it.
    assert!(claim(false, Duration::from_millis(60)).is_none());
    // It ended while the second waited: the second starts.
    std::thread::scope(|scope| {
        let second = scope.spawn(|| claim(false, long).is_some());
        drop(first);
        assert!(second.join().expect("second copy"));
    });
}
