use agent_client_protocol::schema::v1::ReadTextFileRequest;
use agent_client_protocol::schema::v1::SessionId;

use super::{read_text_file, request_error};

#[tokio::test]
async fn reads_full_text_file() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("note.txt");
    tokio::fs::write(&path, "one\ntwo\nthree")
        .await
        .expect("write");
    let request = ReadTextFileRequest::new(SessionId::new("session-1"), path);
    assert_eq!(
        read_text_file(&request).await.expect("read"),
        "one\ntwo\nthree"
    );
}

#[tokio::test]
async fn reads_line_window() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("note.txt");
    tokio::fs::write(&path, "one\ntwo\nthree\nfour")
        .await
        .expect("write");
    let mut request = ReadTextFileRequest::new(SessionId::new("session-1"), path);
    request.line = Some(2);
    request.limit = Some(2);
    assert_eq!(read_text_file(&request).await.expect("read"), "two\nthree");
}

#[tokio::test]
async fn missing_file_is_reported() {
    let request = ReadTextFileRequest::new(
        SessionId::new("session-1"),
        std::path::Path::new("/definitely/missing/file.txt"),
    );
    assert!(read_text_file(&request).await.is_err());
}

#[test]
fn request_error_recognizes_usage_limit() {
    let error = request_error(
        "session/prompt",
        agent_client_protocol::util::internal_error("quota exceeded"),
    );
    assert!(error.is_usage_limit());
}

#[test]
fn request_error_defaults_to_protocol() {
    let error = request_error(
        "session/prompt",
        agent_client_protocol::util::internal_error("bad frame"),
    );
    assert!(matches!(
        error,
        agent_contracts::ProviderError::Protocol { .. }
    ));
}
