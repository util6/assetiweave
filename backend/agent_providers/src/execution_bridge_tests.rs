use std::{path::Path, sync::Arc};

use agent_contracts::{
    AgentExecutionMode, AgentExecutionPortError, AgentExecutionTarget, ApprovalDecision,
    DriverKind, PermissionMode, PortablePath, ProviderEvent, ProviderInstanceId, RuntimeRequestId,
    RuntimeRequestKind, ThreadId, TurnTerminalStatus,
};

use super::*;
use crate::test_support::{execution_request, FakeAdapter, TestService};

async fn service_with_instance() -> (
    tempfile::TempDir,
    Arc<ProviderService>,
    Arc<FakeAdapter>,
    ProviderInstanceId,
) {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(ts.instance_config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");
    let id = record.config.instance_id.clone();
    let service = Arc::new(ts.service.clone());
    let dir = ts.dir;
    (dir, service, adapter, id)
}

#[tokio::test]
async fn one_shot_routes_to_the_requested_instance_and_closes_session() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let bridge = service.execution_bridge();
    adapter.set_response_text("translated text");
    let response = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id.clone()),
            "translate this",
        ))
        .await
        .expect("execute");
    assert_eq!(response.text, "translated text");
    assert_eq!(response.resolved_instance_id.as_ref(), Some(&id));
    assert_eq!(response.protocol, "codex");
    assert_eq!(adapter.last_instance(), Some(id));
    assert_eq!(adapter.open_session_count(), 1);
    assert_eq!(adapter.closed_sessions(), 1);
}

#[tokio::test]
async fn legacy_agent_id_falls_back_to_first_ready_instance_of_driver() {
    let (_dir, service, adapter, _id) = service_with_instance().await;
    let mut other = service
        .repository()
        .get_instance(&ProviderInstanceId::parse("codex-work").expect("id"))
        .await
        .expect("get")
        .expect("present")
        .config;
    other.instance_id = ProviderInstanceId::parse("codex-zeta").expect("id");
    let second = service.create_instance(other, None).await.expect("second");
    assert_eq!(second.config.instance_id.as_str(), "codex-zeta");

    let bridge = service.execution_bridge();
    let response = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_legacy_agent("codex"),
            "optimize prompt",
        ))
        .await
        .expect("execute");
    assert_eq!(
        response.resolved_instance_id.as_ref().map(|id| id.as_str()),
        Some("codex-work")
    );

    let response = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(second.config.instance_id.clone()),
            "again",
        ))
        .await
        .expect("execute");
    assert_eq!(
        response.resolved_instance_id.as_ref().map(|id| id.as_str()),
        Some("codex-zeta")
    );
    assert_eq!(adapter.last_instance(), Some(second.config.instance_id));
}

#[tokio::test]
async fn persistent_context_reuses_session_and_reads_replay_snapshot() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    adapter.set_snapshot_messages(vec![serde_json::json!({
        "role": "assistant",
        "content": [{"type": "text", "text": "prior answer"}]
    })]);
    let bridge = service.execution_bridge();

    let mut first = execution_request(
        AgentExecutionTarget::for_instance(id.clone()),
        "remember this",
    );
    first.mode = AgentExecutionMode::Persistent {
        context_key: "tenant-a:context".to_string(),
        replay: false,
        restore_only: false,
    };
    bridge.execute(first.clone()).await.expect("first execute");
    bridge.execute(first).await.expect("second execute");
    assert_eq!(adapter.open_session_count(), 1);
    assert_eq!(adapter.closed_sessions(), 0);

    let mut restore = execution_request(AgentExecutionTarget::for_instance(id.clone()), "");
    restore.mode = AgentExecutionMode::Persistent {
        context_key: "tenant-a:restore".to_string(),
        replay: false,
        restore_only: true,
    };
    let response = bridge.execute(restore).await.expect("restore");
    assert_eq!(response.text, "");
    assert_eq!(response.replay_text.as_deref(), Some("prior answer"));
    assert_eq!(adapter.open_session_count(), 2);
}

#[tokio::test]
async fn availability_and_model_mirror_refresh_without_spawning_sessions() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    service.probe_passive(&id).await.expect("passive probe");
    let bridge = service.execution_bridge();
    bridge.refresh_cache().await.expect("refresh cache");

    let availability =
        bridge.check_availability_cached(&AgentExecutionTarget::for_instance(id.clone()));
    assert!(availability.available);
    assert!(availability.connected);
    assert_eq!(availability.version.as_deref(), Some("1.0.0"));

    let models = bridge
        .discover_models_cached(&AgentExecutionTarget::for_instance(id.clone()))
        .expect("models");
    assert!(models.iter().any(|model| model.slug == "fake-model"));
    assert!(models.iter().any(|model| model.slug == "gpt-6-astra"));
    assert_eq!(bridge.list_available_targets().len(), 1);
    assert_eq!(adapter.open_session_count(), 0);
}

#[tokio::test]
async fn pre_cancelled_request_does_not_open_a_session() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let bridge = service.execution_bridge();
    let request = execution_request(AgentExecutionTarget::for_instance(id), "translate");
    request.cancellation.cancel();
    let error = bridge.execute(request).await.expect_err("cancelled");
    assert!(matches!(error, AgentExecutionPortError::Cancelled { .. }));
    assert_eq!(adapter.open_session_count(), 0);
}

#[tokio::test]
async fn failed_terminal_status_maps_to_execution_failed() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    adapter.set_terminal(TurnTerminalStatus::Failed, None);
    let bridge = service.execution_bridge();
    let error = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect_err("failed");
    match error {
        AgentExecutionPortError::ExecutionFailed { code, .. } => {
            assert_eq!(code, "turn_failed");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(adapter.closed_sessions(), 1);
}

#[tokio::test]
async fn empty_output_is_rejected_and_session_is_closed() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    adapter.set_response_text("");
    let bridge = service.execution_bridge();
    let error = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect_err("empty");
    assert!(matches!(error, AgentExecutionPortError::EmptyOutput { .. }));
    assert_eq!(adapter.closed_sessions(), 1);
}

fn scratch_root(root: &Path) -> std::path::PathBuf {
    root.join("cache").join("execution-scratch")
}

#[tokio::test]
async fn default_working_directory_is_an_isolated_scratch_dir_under_the_cache_anchor() {
    let (dir, service, adapter, id) = service_with_instance().await;
    let host_cwd = std::env::current_dir().expect("host cwd");
    let bridge = service.execution_bridge();

    bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id.clone()),
            "translate",
        ))
        .await
        .expect("execute");

    let request = adapter.last_open_request().expect("session opened");
    let cwd = std::path::PathBuf::from(&request.cwd);
    assert!(
        cwd.starts_with(scratch_root(dir.path())),
        "cwd {} escaped the managed cache scratch root",
        cwd.display()
    );
    assert_ne!(cwd, host_cwd, "default cwd must never be the host cwd");
    // The scratch dir is removed once the one-shot turn settles.
    assert!(!cwd.exists(), "scratch dir was not cleaned up on success");

    // The default permission mode is supervised, never full access.
    assert_eq!(request.permission_mode, PermissionMode::Supervised);
    let requested = adapter.permission_modes();
    assert!(!requested.is_empty());
    assert!(
        requested
            .iter()
            .all(|mode| *mode == PermissionMode::Supervised),
        "ensure_thread/start_turn requested a mode other than supervised: {requested:?}"
    );
}

#[tokio::test]
async fn each_one_shot_gets_a_unique_scratch_directory() {
    let (dir, service, adapter, id) = service_with_instance().await;
    let bridge = service.execution_bridge();

    bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id.clone()),
            "first",
        ))
        .await
        .expect("first");
    let first = adapter.last_open_request().expect("first session").cwd;
    bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "second",
        ))
        .await
        .expect("second");
    let second = adapter.last_open_request().expect("second session").cwd;

    assert_ne!(first, second, "scratch dir must be unique per call");
    assert!(std::path::Path::new(&first).starts_with(scratch_root(dir.path())));
    assert!(std::path::Path::new(&second).starts_with(scratch_root(dir.path())));
}

#[tokio::test]
async fn explicit_isolated_directory_is_used_verbatim_and_not_cleaned_up() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let isolated = PortablePath::parse("@cache/explicit-isolation").expect("portable");
    let mut config = ts.instance_config("codex-work", DriverKind::Codex);
    config.isolated_dir = Some(isolated);
    let record = ts
        .service
        .create_instance(config, None)
        .await
        .expect("create instance with isolated dir");
    let id = record.config.instance_id.clone();
    let expected = ts.anchors.cache.join("explicit-isolation");
    let host_cwd = std::env::current_dir().expect("host cwd");
    let service = Arc::new(ts.service.clone());
    let bridge = service.execution_bridge();

    bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect("execute");

    let request = adapter.last_open_request().expect("session opened");
    let cwd = std::path::PathBuf::from(&request.cwd);
    assert_eq!(cwd, expected, "explicit isolated dir must be honored");
    assert_ne!(cwd, host_cwd);
    // We do not create or remove an explicit user directory.
    assert!(!cwd.starts_with(scratch_root(ts.dir.path())));
}

#[tokio::test]
async fn interactive_approval_request_is_rejected_without_hanging_or_leaking_session() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let thread = ThreadId::parse("thread-approval").expect("thread id");
    adapter.set_injected_events(vec![ProviderEvent::ApprovalRequested {
        thread_id: thread,
        turn_id: None,
        request_id: RuntimeRequestId::parse("req-approval").expect("request id"),
        kind: RuntimeRequestKind::Command,
        prompt: "run rm -rf /".to_string(),
        reason: Some("destructive command".to_string()),
        options: Vec::new(),
    }]);
    let bridge = service.execution_bridge();

    let error = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect_err("interactive approval must be rejected");

    match error {
        AgentExecutionPortError::ExecutionFailed { code, message, .. } => {
            assert_eq!(code, "interactive_request_unsupported");
            assert!(message.contains("approval"), "message: {message}");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    // The bridge explicitly declines the runtime request, then interrupts and closes the session.
    let responses = adapter.runtime_request_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].request_id.as_str(), "req-approval");
    assert_eq!(responses[0].decision, Some(ApprovalDecision::Decline));
    assert!(adapter.interrupts() >= 1);
    assert_eq!(adapter.closed_sessions(), 1);
    let cwd = adapter.last_open_request().expect("session").cwd;
    assert!(
        !std::path::Path::new(&cwd).exists(),
        "scratch dir must be cleaned up after rejection"
    );
}

#[tokio::test]
async fn interactive_user_input_request_is_rejected_with_cancel_response() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let thread = ThreadId::parse("thread-input").expect("thread id");
    adapter.set_injected_events(vec![ProviderEvent::UserInputRequested {
        thread_id: thread,
        turn_id: None,
        request_id: RuntimeRequestId::parse("req-input").expect("request id"),
        questions: Vec::new(),
    }]);
    let bridge = service.execution_bridge();

    let error = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect_err("interactive user input must be rejected");

    assert!(matches!(
        error,
        AgentExecutionPortError::ExecutionFailed { code, .. } if code == "interactive_request_unsupported"
    ));
    let responses = adapter.runtime_request_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].request_id.as_str(), "req-input");
    assert_eq!(responses[0].decision, Some(ApprovalDecision::Cancel));
}

#[tokio::test]
async fn scratch_directory_is_cleaned_up_when_the_turn_fails() {
    let (dir, service, adapter, id) = service_with_instance().await;
    adapter.set_terminal(TurnTerminalStatus::Failed, None);
    let bridge = service.execution_bridge();

    bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect_err("failed turn");

    let cwd = adapter.last_open_request().expect("session").cwd;
    assert!(
        !std::path::Path::new(&cwd).exists(),
        "scratch dir must be cleaned up on failure"
    );
    assert!(std::path::Path::new(&cwd).starts_with(scratch_root(dir.path())));
}
