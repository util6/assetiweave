use std::fs;

use serde_json::Value;

use super::{redact_text, redact_value, Direction, NdjsonProtocolLogger, ProtocolLogSink};

#[test]
fn redacts_nested_credential_fields() {
    let mut payload = serde_json::json!({
        "method": "session/new",
        "params": {
            "apiKey": "sk-live-123",
            "nested": [{"accessToken": "abc"}],
            "headers": {"Authorization": "Bearer xyz"},
            "safe": "visible"
        }
    });
    redact_value(&mut payload);
    let encoded = payload.to_string();
    assert!(!encoded.contains("sk-live-123"));
    assert!(!encoded.contains("Bearer xyz"));
    assert!(!encoded.contains("\"abc\""));
    assert!(encoded.contains("visible"));
}

#[test]
fn redacts_tokens_in_free_text() {
    let redacted = redact_text("authorization: Bearer abc123 api_key=zzz normal");
    assert!(!redacted.contains("abc123"));
    assert!(!redacted.contains("zzz"));
    assert!(redacted.contains("normal"));
}

#[test]
fn writes_redacted_ndjson_per_thread() {
    let dir = tempfile::tempdir().expect("dir");
    let logger = NdjsonProtocolLogger::new(dir.path(), "thread/1");
    logger.log(
        Direction::Outgoing,
        r#"{"method":"session/prompt","params":{"apiKey":"sk-secret","text":"hello"}}"#,
    );
    logger.log(Direction::Incoming, r#"{"result":"ok"}"#);
    logger.log(Direction::Stderr, "error: Bearer abc leaked");

    let contents = fs::read_to_string(logger.path()).expect("log file");
    let lines: Vec<&str> = contents.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(!contents.contains("sk-secret"));
    assert!(!contents.contains("Bearer abc"));
    let first: Value = serde_json::from_str(lines[0]).expect("json");
    assert_eq!(first["direction"], "out");
    assert_eq!(first["payload"]["params"]["apiKey"], "<redacted>");
    assert_eq!(first["payload"]["params"]["text"], "hello");
}

#[test]
fn non_json_frames_are_stored_as_redacted_text() {
    let dir = tempfile::tempdir().expect("dir");
    let logger = NdjsonProtocolLogger::new(dir.path(), "thread-1");
    logger.log(Direction::Stderr, "fatal token=supersecret");
    let contents = fs::read_to_string(logger.path()).expect("log file");
    assert!(contents.contains("<redacted>"));
    assert!(!contents.contains("supersecret"));
}
