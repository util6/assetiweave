use std::sync::{Arc, Mutex};

use futures::channel::mpsc;
use futures::{SinkExt, StreamExt};

use super::{exit_error, AcpProcessHandle, LineSink, LineStream};

#[tokio::test]
async fn line_sink_and_stream_round_trip_frames() {
    let (tx, rx) = mpsc::unbounded::<String>();
    let mut sink = LineSink::new(tx);
    let mut stream = LineStream::new({
        let (in_tx, in_rx) = mpsc::unbounded::<std::io::Result<String>>();
        in_tx
            .unbounded_send(Ok(r#"{"id":1}"#.to_string()))
            .expect("send");
        in_rx
    });
    sink.send(r#"{"method":"initialize"}"#.to_string())
        .await
        .expect("send");
    drop(sink);

    let mut lines = Vec::new();
    let mut rx = rx;
    while let Some(line) = rx.next().await {
        lines.push(line);
    }
    assert_eq!(lines, vec![r#"{"method":"initialize"}"#.to_string()]);

    let received = stream.next().await.expect("frame").expect("ok");
    assert_eq!(received, r#"{"id":1}"#);
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn exit_error_without_stderr_reports_process_exit() {
    let (exit_tx, exit_rx) = tokio::sync::watch::channel(None);
    exit_tx
        .send(Some(super::ProcessExitInfo {
            code: Some(9),
            signal: None,
        }))
        .expect("send");
    let task = tokio::spawn(std::future::pending::<()>());
    let handle = AcpProcessHandle {
        pid: 1,
        abort: task.abort_handle(),
        exit: exit_rx,
        stderr_tail: Arc::new(Mutex::new(Vec::new())),
    };
    let error = exit_error(&handle);
    assert!(matches!(
        error,
        agent_contracts::ProviderError::ProcessExited { code: Some(9), .. }
    ));
    task.abort();
}

#[tokio::test]
async fn exit_error_classifies_stderr_usage_limit() {
    let (_exit_tx, exit_rx) = tokio::sync::watch::channel(None);
    let task = tokio::spawn(std::future::pending::<()>());
    let handle = AcpProcessHandle {
        pid: 1,
        abort: task.abort_handle(),
        exit: exit_rx,
        stderr_tail: Arc::new(Mutex::new(b"rate limit exceeded".to_vec())),
    };
    assert!(exit_error(&handle).is_usage_limit());
    task.abort();
}
