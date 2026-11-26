use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::*;

async fn protocol_pair() -> (ClaudeProtocol, tokio::io::DuplexStream) {
    let (client, server) = tokio::io::duplex(16 * 1024);
    let (reader, writer) = tokio::io::split(client);
    (ClaudeProtocol::from_io(reader, writer), server)
}

#[tokio::test]
async fn frames_round_trip_over_ndjson() {
    let (protocol, server) = protocol_pair().await;
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        let line = lines.next_line().await.expect("line").expect("frame");
        let frame: Value = serde_json::from_str(&line).expect("json");
        assert_eq!(frame["type"], "user");
        writer
            .write_all(b"{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s-1\"}\n")
            .await
            .expect("write");
        writer.flush().await.expect("flush");
        // Keep the pipe open until the client has read the frame.
        let _ = lines.next_line().await;
    });

    protocol
        .send(json!({ "type": "user", "message": { "role": "user", "content": [] } }))
        .expect("send");
    match protocol.next_frame().await.expect("frame") {
        ClaudeIncoming::Frame(frame) => {
            assert_eq!(frame["type"], "system");
            assert_eq!(frame["session_id"], "s-1");
        }
        other => panic!("unexpected incoming: {other:?}"),
    }

    drop(protocol);
    server_task.await.expect("server task");
}

#[tokio::test]
async fn malformed_lines_surface_as_parse_errors() {
    let (protocol, server) = protocol_pair().await;
    let server_task = tokio::spawn(async move {
        let (_reader, mut writer) = tokio::io::split(server);
        writer
            .write_all(b"this is not json\n{\"type\":\"result\",\"subtype\":\"success\"}\n")
            .await
            .expect("write");
        writer.flush().await.expect("flush");
        // Hold the pipe open long enough for both frames to be read.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    });

    match protocol.next_frame().await.expect("parse error") {
        ClaudeIncoming::Frame(frame) => assert_eq!(frame["type"], "provider_parse_error"),
        other => panic!("unexpected incoming: {other:?}"),
    }
    match protocol.next_frame().await.expect("result") {
        ClaudeIncoming::Frame(frame) => assert_eq!(frame["type"], "result"),
        other => panic!("unexpected incoming: {other:?}"),
    }
    server_task.await.expect("server task");
}

#[tokio::test]
async fn closed_transport_reports_closed() {
    let (protocol, server) = protocol_pair().await;
    drop(server);

    match protocol.next_frame().await.expect("incoming") {
        ClaudeIncoming::Closed { .. } => {}
        other => panic!("unexpected incoming: {other:?}"),
    }
}
