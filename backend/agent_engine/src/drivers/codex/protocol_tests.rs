use agent_contracts::ProviderError;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::*;

async fn protocol_pair() -> (CodexProtocol, tokio::io::DuplexStream) {
    let (client, server) = tokio::io::duplex(16 * 1024);
    let (reader, writer) = tokio::io::split(client);
    (CodexProtocol::from_io(reader, writer), server)
}

#[tokio::test]
async fn request_round_trip_routes_notifications() {
    let (protocol, server) = protocol_pair().await;
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        let line = lines.next_line().await.expect("line").expect("frame");
        let frame: Value = serde_json::from_str(&line).expect("json");
        assert_eq!(frame["method"], "initialize");
        let id = frame["id"].clone();
        let response = format!("{{\"id\":{id},\"result\":{{\"userAgent\":\"codex/0.155.0\"}}}}\n");
        writer.write_all(response.as_bytes()).await.expect("write");
        writer
            .write_all(b"{\"method\":\"turn/started\",\"params\":{\"turn\":{\"id\":\"t1\"}}}\n")
            .await
            .expect("notify");
        writer.flush().await.expect("flush");
        // Keep the pipe open until the client has read the notification.
        let _ = lines.next_line().await;
    });

    let result = protocol
        .request("initialize", json!({ "clientInfo": {} }))
        .await
        .expect("initialize");
    assert_eq!(result["userAgent"], "codex/0.155.0");

    match protocol.next_incoming().await.expect("incoming") {
        CodexIncoming::Notification { method, params } => {
            assert_eq!(method, "turn/started");
            assert_eq!(params["turn"]["id"], "t1");
        }
        other => panic!("unexpected incoming: {other:?}"),
    }

    drop(protocol);
    server_task.await.expect("server task");
}

#[tokio::test]
async fn server_requests_are_surfaced_and_answerable() {
    let (protocol, server) = protocol_pair().await;
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        writer
            .write_all(
                b"{\"id\":\"req-1\",\"method\":\"item/commandExecution/requestApproval\",\"params\":{}}\n",
            )
            .await
            .expect("request");
        writer.flush().await.expect("flush");
        let mut lines = BufReader::new(reader).lines();
        let line = lines.next_line().await.expect("line").expect("response");
        serde_json::from_str::<Value>(&line).expect("json")
    });

    match protocol.next_incoming().await.expect("incoming") {
        CodexIncoming::ServerRequest { id, method, .. } => {
            assert_eq!(id, json!("req-1"));
            assert_eq!(method, "item/commandExecution/requestApproval");
            protocol
                .respond(&id, json!({ "decision": "accept" }))
                .expect("respond");
        }
        other => panic!("unexpected incoming: {other:?}"),
    }

    let response = server_task.await.expect("server");
    assert_eq!(response["id"], "req-1");
    assert_eq!(response["result"]["decision"], "accept");
}

#[tokio::test]
async fn closed_transport_fails_pending_requests() {
    let (protocol, server) = protocol_pair().await;
    drop(server);

    let error = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        protocol.request("initialize", Value::Null),
    )
    .await
    .expect("timely failure")
    .expect_err("closed transport must fail");
    assert!(matches!(error, ProviderError::SessionStopped { .. }));
}
