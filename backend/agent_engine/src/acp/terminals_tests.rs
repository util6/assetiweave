use std::collections::BTreeMap;
use std::time::Duration;

use agent_client_protocol::schema::v1::{CreateTerminalRequest, SessionId, TerminalId};

use super::ClientTerminalRegistry;

fn workspace() -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().expect("temp");
    let canonical = std::fs::canonicalize(temp.path()).expect("canonical");
    (temp, canonical)
}

fn registry(root: &std::path::Path) -> ClientTerminalRegistry {
    ClientTerminalRegistry::new(
        root.to_path_buf(),
        BTreeMap::from([(
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string()),
        )]),
    )
}

#[tokio::test]
async fn captures_output_and_exit_status() {
    let (_temp, root) = workspace();
    let registry = registry(&root);
    let request = CreateTerminalRequest::new(SessionId::new("session-1"), "sh")
        .args(vec!["-c".to_string(), "printf 'hello'".to_string()])
        .cwd(root.clone());
    let id = registry.create(&request).await.expect("create");
    let status = registry
        .wait_with_timeout(&id, Duration::from_secs(5))
        .await
        .expect("exit");
    assert_eq!(status.exit_code, Some(0));
    let output = registry.output(&id).await.expect("output");
    assert_eq!(output.output, "hello");
    assert!(!output.truncated);
    registry.release(&id).await.expect("release");
}

#[tokio::test]
async fn rejects_unknown_terminal_ids() {
    let (_temp, root) = workspace();
    let registry = registry(&root);
    let id = TerminalId::new("missing");
    assert!(registry.output(&id).await.is_err());
    assert!(registry.wait(&id).await.is_err());
    assert!(registry.kill(&id).await.is_err());
}

#[tokio::test]
async fn rejects_cwd_outside_workspace() {
    let (_temp, root) = workspace();
    let registry = registry(&root);
    let outside = std::fs::canonicalize(std::env::temp_dir()).expect("temp dir");
    let request = CreateTerminalRequest::new(SessionId::new("session-1"), "sh").cwd(outside);
    assert!(registry.create(&request).await.is_err());
}

#[tokio::test]
async fn output_is_bounded_from_the_front() {
    let (_temp, root) = workspace();
    let registry = registry(&root);
    let request = CreateTerminalRequest::new(SessionId::new("session-1"), "sh")
        .args(vec![
            "-c".to_string(),
            "printf 'aaaaaaaaaa'; printf 'bbbbbbbbbb'".to_string(),
        ])
        .cwd(root.clone())
        .output_byte_limit(Some(5));
    let id = registry.create(&request).await.expect("create");
    registry
        .wait_with_timeout(&id, Duration::from_secs(5))
        .await
        .expect("exit");
    let output = registry.output(&id).await.expect("output");
    assert!(output.truncated);
    assert!(output.output.len() <= 5);
}

#[tokio::test]
async fn shutdown_terminates_all_terminals() {
    let (_temp, root) = workspace();
    let registry = registry(&root);
    let request = CreateTerminalRequest::new(SessionId::new("session-1"), "sh")
        .args(vec!["-c".to_string(), "sleep 5".to_string()])
        .cwd(root.clone());
    let id = registry.create(&request).await.expect("create");
    registry.shutdown().await;
    assert!(registry.output(&id).await.is_err());
}
