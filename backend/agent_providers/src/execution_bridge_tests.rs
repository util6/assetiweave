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
    ts.service
        .probe_passive(&id)
        .await
        .expect("passive probe confirms the fake driver");
    let service = Arc::new(ts.service.clone());
    let dir = ts.dir;
    (dir, service, adapter, id)
}

#[tokio::test]
async fn unprobed_instance_is_refused_before_any_child_process_is_spawned() {
    // A fresh instance that was never probed: no persisted capability row exists at all.
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .service
        .create_instance(ts.instance_config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");
    let id = record.config.instance_id.clone();
    let service = Arc::new(ts.service.clone());
    let bridge = service.execution_bridge();

    let error = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect_err("unprobed instance must be refused");

    match error {
        AgentExecutionPortError::UnsupportedCapability {
            missing,
            unconfirmed,
            ..
        } => {
            assert!(unconfirmed, "an unprobed snapshot denies nothing");
            assert!(missing.is_empty(), "phantom missing list: {missing:?}");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(adapter.open_session_count(), 0, "gate must precede spawn");
}

#[tokio::test]
async fn confirmed_instance_without_traceless_execution_names_the_missing_capability() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let mut capabilities = adapter.declared_capabilities();
    capabilities.supports_ephemeral_session = false;
    adapter.set_declared_capabilities(capabilities);
    service.probe_active(&id).await.expect("active probe");
    let bridge = service.execution_bridge();

    let error = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect_err("missing capability must be refused");

    match error {
        AgentExecutionPortError::UnsupportedCapability {
            missing,
            unconfirmed,
            ..
        } => {
            assert!(!unconfirmed);
            assert_eq!(missing, vec!["ephemeral_session".to_string()]);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(adapter.open_session_count(), 0, "gate must precede spawn");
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
    service
        .probe_passive(&second.config.instance_id)
        .await
        .expect("passive probe");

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

    let passive_models = bridge
        .discover_models_cached(&AgentExecutionTarget::for_instance(id.clone()))
        .expect("models");
    assert!(
        !passive_models
            .iter()
            .any(|model| model.slug == "gpt-6-astra"),
        "passive probe must not inject static manifest models: {passive_models:?}"
    );
    assert!(bridge
        .discover_models_cached(&AgentExecutionTarget::for_legacy_agent("codex"))
        .expect("legacy models")
        .is_empty());

    service
        .refresh_status(&id, None)
        .await
        .expect("active refresh");
    bridge
        .refresh_cache()
        .await
        .expect("refresh cache after probe");
    let models = bridge
        .discover_models_cached(&AgentExecutionTarget::for_instance(id.clone()))
        .expect("models");
    assert!(models.iter().any(|model| model.slug == "fake-model"));
    assert!(!models.iter().any(|model| model.slug == "gpt-6-astra"));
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

fn turn_id() -> agent_contracts::TurnId {
    agent_contracts::TurnId::parse("turn-1").expect("turn id")
}

fn item_id() -> agent_contracts::ItemId {
    agent_contracts::ItemId::parse("item-1").expect("item id")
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
    ts.service.probe_passive(&id).await.expect("passive probe");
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
        tool_name: Some("command_execution".to_string()),
        command: Some("rm -rf /".to_string()),
        raw_input: Some(serde_json::json!({ "command": "rm -rf /" })),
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

#[tokio::test]
async fn cached_lookup_and_model_preferences_apply_to_generic_acp_legacy_targets() {
    use agent_contracts::{InstanceModelPreferences, ModelDescriptor, ModelPreference};

    let adapter = Arc::new(FakeAdapter::new(DriverKind::GenericAcp));
    adapter.set_models(vec![
        ModelDescriptor::simple("model-a", "Model A"),
        ModelDescriptor::simple("model-b", "Model B"),
        ModelDescriptor::simple("model-c", "Model C"),
    ]);
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let mut cfg = ts.instance_config("opencode", DriverKind::GenericAcp);
    cfg.driver_config = Some(serde_json::json!({ "agent": "opencode" }));
    ts.service
        .create_instance(cfg, None)
        .await
        .expect("create opencode");
    ts.service
        .set_model_preferences(
            &ProviderInstanceId::parse("opencode").expect("id"),
            InstanceModelPreferences {
                models: vec![
                    ModelPreference {
                        slug: "model-c".to_string(),
                        favorite: true,
                        hidden: false,
                    },
                    ModelPreference {
                        slug: "model-b".to_string(),
                        favorite: false,
                        hidden: true,
                    },
                ],
            },
        )
        .await
        .expect("set preferences");
    ts.service
        .probe_passive(&ProviderInstanceId::parse("opencode").expect("id"))
        .await
        .expect("probe passive");

    let service = Arc::new(ts.service.clone());
    let bridge = service.execution_bridge();
    bridge.refresh_cache().await.expect("refresh cache");

    let target = AgentExecutionTarget::for_legacy_agent("opencode");
    let availability = bridge.check_availability_cached(&target);
    assert!(availability.available, "opencode must resolve in cache");
    assert_eq!(availability.target_id, "opencode");

    let models = bridge
        .discover_models_cached(&target)
        .expect("discover cached");
    let slugs: Vec<&str> = models.iter().map(|m| m.slug.as_str()).collect();
    assert_eq!(slugs, vec!["model-c", "model-a"]);
}

#[tokio::test]
async fn discover_models_hydrates_runtime_binary_and_sensitive_env() {
    use crate::{
        domain::{ProviderRuntimeRecord, RuntimeForm, RuntimeSource},
        service_parameters::EnvVarInput,
    };

    let adapter = Arc::new(FakeAdapter::new(DriverKind::GenericAcp));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let id = ProviderInstanceId::parse("opencode").expect("id");
    let mut cfg = ts.instance_config("opencode", DriverKind::GenericAcp);
    cfg.driver_config = Some(serde_json::json!({ "agent": "opencode" }));
    ts.service.create_instance(cfg, None).await.expect("create");
    ts.service
        .repository()
        .upsert_runtime(&ProviderRuntimeRecord {
            driver: DriverKind::Custom("opencode".to_string()),
            source: RuntimeSource::SystemPath,
            form: Some(RuntimeForm::CustomCommand),
            binary_path: Some("/opt/homebrew/bin/opencode".to_string()),
            managed_dir: None,
            version: None,
            launch_args: vec!["acp".to_string()],
            env: Default::default(),
            updated_at: chrono::Utc::now(),
        })
        .await
        .expect("upsert runtime");
    ts.service
        .set_instance_env_vars(
            &id,
            vec![EnvVarInput {
                name: "OPENCODE_API_KEY".to_string(),
                value: "secret-value".to_string(),
                sensitive: true,
            }],
        )
        .await
        .expect("set env");

    let service = Arc::new(ts.service.clone());
    let bridge = service.execution_bridge();
    bridge
        .discover_models(&AgentExecutionTarget::for_instance(id))
        .await
        .expect("discover models");

    let seen = adapter.last_discover_config().expect("discover config");
    assert_eq!(
        seen.binary_override_path.as_ref().map(PortablePath::as_str),
        Some("/opt/homebrew/bin/opencode")
    );
    assert_eq!(seen.launch_args, vec!["acp".to_string()]);
    assert!(seen
        .env_overrides
        .iter()
        .any(|var| var.name == "OPENCODE_API_KEY" && var.value == "secret-value"));
}

#[tokio::test]
async fn one_shot_teardown_cancels_deletes_closes_and_waits_before_reclaiming_the_workspace() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let bridge = service.execution_bridge();
    bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect("execute");

    let order = adapter.teardown_order();
    let position = |step: &str| {
        order
            .iter()
            .position(|entry| *entry == step)
            .unwrap_or_else(|| panic!("{step} missing from teardown order {order:?}"))
    };
    assert!(
        position("delete") < position("close"),
        "session/delete must precede closing the connection: {order:?}"
    );
    assert!(
        position("close") < position("wait"),
        "the child process must be waited for after the connection closes: {order:?}"
    );
    // The scratch dir is gone only because every step above already ran.
    let cwd = adapter.last_open_request().expect("session").cwd;
    assert!(!std::path::Path::new(&cwd).exists());
}

#[tokio::test]
async fn a_one_shot_turn_that_tries_to_run_a_tool_is_cut_off_immediately() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let thread = ThreadId::parse("thread-tool").expect("thread id");
    adapter.set_injected_events(vec![ProviderEvent::ToolCallStarted {
        thread_id: thread,
        turn_id: turn_id(),
        item_id: item_id(),
        tool_name: "shell".to_string(),
        kind: agent_contracts::ToolCallKind::CommandExecution,
        input: None,
    }]);
    let bridge = service.execution_bridge();

    let error = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(id),
            "translate",
        ))
        .await
        .expect_err("a tool call must abort a one-shot turn");

    match error {
        AgentExecutionPortError::ExecutionFailed {
            code, retryable, ..
        } => {
            assert_eq!(code, "tool_call_denied");
            assert!(!retryable);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(adapter.interrupts() >= 1, "the turn must be interrupted");
}

#[tokio::test]
async fn a_persistent_turn_may_still_use_tools() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let thread = ThreadId::parse("thread-tool").expect("thread id");
    adapter.set_injected_events(vec![ProviderEvent::ToolCallStarted {
        thread_id: thread,
        turn_id: turn_id(),
        item_id: item_id(),
        tool_name: "recall_search".to_string(),
        kind: agent_contracts::ToolCallKind::McpToolCall,
        input: None,
    }]);
    let bridge = service.execution_bridge();
    let mut request = execution_request(AgentExecutionTarget::for_instance(id), "recall");
    request.mode = AgentExecutionMode::Persistent {
        context_key: "tenant-a:recall".to_string(),
        replay: false,
        restore_only: false,
    };

    let response = bridge.execute(request).await.expect("tools stay available");
    assert_eq!(response.text, "fake response");
}

#[tokio::test]
async fn driver_target_prefers_resolved_driver_default_over_first_instance() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let first = ts
        .service
        .create_instance(ts.instance_config("codex-first", DriverKind::Codex), None)
        .await
        .expect("create first");
    let second = ts
        .service
        .create_instance(ts.instance_config("codex-second", DriverKind::Codex), None)
        .await
        .expect("create second");
    ts.service
        .probe_passive(&first.config.instance_id)
        .await
        .expect("probe first");
    ts.service
        .probe_passive(&second.config.instance_id)
        .await
        .expect("probe second");
    ts.service
        .set_driver_default_instance(&DriverKind::Codex, &second.config.instance_id)
        .await
        .expect("set second as default");

    let service = Arc::new(ts.service.clone());
    let bridge = service.execution_bridge();
    bridge.refresh_cache().await.expect("refresh");

    let response = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_legacy_agent("codex"),
            "ping",
        ))
        .await
        .expect("execute on driver target");
    assert_eq!(
        response.resolved_instance_id.as_ref(),
        Some(&second.config.instance_id)
    );
}

#[tokio::test]
async fn stateless_inference_adapter_executes_without_opening_session_and_rejects_pool_target() {
    struct DirectInferenceFake {
        open_calls: std::sync::atomic::AtomicUsize,
        infer_calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl agent_contracts::ProviderAdapter for DirectInferenceFake {
        fn driver_kind(&self) -> DriverKind {
            DriverKind::DirectHttp
        }

        async fn capabilities(
            &self,
            _config: &agent_contracts::ProviderInstanceConfig,
        ) -> Result<agent_contracts::ProviderCapabilities, agent_contracts::ProviderError> {
            Ok(agent_contracts::ProviderCapabilities {
                supports_text_generation: true,
                supports_stateless_inference: true,
                supports_ephemeral_session: true,
                supports_streaming: true,
                probe_state: agent_contracts::CapabilityProbeState::Confirmed,
                ..agent_contracts::ProviderCapabilities::default()
            })
        }

        async fn probe_status(
            &self,
            config: &agent_contracts::ProviderInstanceConfig,
            _mode: agent_contracts::ProbeMode,
        ) -> Result<agent_contracts::ProviderStatusSnapshot, agent_contracts::ProviderError>
        {
            Ok(agent_contracts::ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::DirectHttp,
                display_name: config.display_name.clone(),
                enabled: true,
                installed: true,
                available: true,
                state: agent_contracts::ProviderHealthState::Ready,
                auth_status: agent_contracts::ProviderAuthStatus::Authenticated,
                account_identifier: None,
                version: Some("openai_chat".to_string()),
                probed_version: Some("openai_chat".to_string()),
                probed_config_fingerprint: None,
                capabilities: self.capabilities(config).await?,
                models: vec![crate::test_support::model("gpt-4o-mini")],
                models_retained: false,
                usage_limits: None,
                checked_at: chrono::Utc::now(),
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            })
        }

        async fn discover_models(
            &self,
            _config: &agent_contracts::ProviderInstanceConfig,
        ) -> Result<Vec<agent_contracts::ModelDescriptor>, agent_contracts::ProviderError> {
            Ok(vec![crate::test_support::model("gpt-4o-mini")])
        }

        async fn run_inference(
            &self,
            input: agent_contracts::InferenceRequest,
        ) -> Result<agent_contracts::InferenceResponse, agent_contracts::ProviderError> {
            self.infer_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(agent_contracts::InferenceResponse {
                text: format!("ok:{}", input.model),
                model: Some(input.model),
                ..agent_contracts::InferenceResponse::default()
            })
        }

        async fn open_session(
            &self,
            _input: agent_contracts::OpenSessionRequest,
        ) -> Result<Box<dyn agent_contracts::ProviderSession>, agent_contracts::ProviderError>
        {
            self.open_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(agent_contracts::ProviderError::UnsupportedCapability {
                capability: "agent_session".to_string(),
                message: "must never be called".to_string(),
            })
        }
    }

    let adapter = Arc::new(DirectInferenceFake {
        open_calls: std::sync::atomic::AtomicUsize::new(0),
        infer_calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let ts = TestService::new().await;
    ts.service.register_adapter(adapter.clone());
    let record = ts
        .create_instance("openai-main", DriverKind::DirectHttp)
        .await;
    ts.service
        .probe_active(&record.config.instance_id)
        .await
        .expect("active probe");
    let bridge = Arc::new(ts.service.clone()).execution_bridge();
    bridge.refresh_cache().await.expect("refresh");

    let resp = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(record.config.instance_id.clone()),
            "hello",
        ))
        .await
        .expect("direct inference executes");
    assert_eq!(resp.text, "ok:gpt-4o-mini");
    assert_eq!(
        adapter
            .infer_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(
        adapter.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        0
    );

    // MemoryRecall (stateful tool session) must be refused before spawning.
    let mut recall = execution_request(
        AgentExecutionTarget::for_instance(record.config.instance_id.clone()),
        "recall",
    );
    recall.purpose = agent_contracts::AgentExecutionPurpose::Recall;
    let recall_err = bridge.execute(recall).await.expect_err("recall blocked");
    assert!(matches!(
        recall_err,
        AgentExecutionPortError::UnsupportedCapability { .. }
    ));

    // FailoverPool target seam returns honest UnsupportedCapability.
    let pool_id = agent_contracts::FailoverPoolId::parse("pool-main").expect("pool id");
    let pool_err = bridge
        .execute(execution_request(
            AgentExecutionTarget::for_route(agent_contracts::ExecutionRouteTarget::FailoverPool(
                pool_id,
            )),
            "hello",
        ))
        .await
        .expect_err("pool seam unimplemented");
    assert!(matches!(
        pool_err,
        AgentExecutionPortError::UnsupportedCapability { .. }
    ));
}

#[tokio::test]
async fn stateless_inference_forwards_structured_input_strips_unconfirmed_json_schema_and_propagates_length(
) {
    struct CapturingInferenceFake {
        captured: std::sync::Mutex<Vec<agent_contracts::InferenceRequest>>,
        supports_native_structured_output: bool,
        model_structured_override: Option<bool>,
        model_temperature_override: Option<bool>,
        stop_reason: agent_contracts::InferenceStopReason,
    }

    #[async_trait::async_trait]
    impl agent_contracts::ProviderAdapter for CapturingInferenceFake {
        fn driver_kind(&self) -> DriverKind {
            DriverKind::DirectHttp
        }

        async fn capabilities(
            &self,
            _config: &agent_contracts::ProviderInstanceConfig,
        ) -> Result<agent_contracts::ProviderCapabilities, agent_contracts::ProviderError> {
            Ok(agent_contracts::ProviderCapabilities {
                supports_text_generation: true,
                supports_stateless_inference: true,
                supports_native_system_instruction: true,
                supports_native_structured_output: self.supports_native_structured_output,
                supports_ephemeral_session: true,
                supports_streaming: true,
                probe_state: agent_contracts::CapabilityProbeState::Confirmed,
                ..agent_contracts::ProviderCapabilities::default()
            })
        }

        async fn probe_status(
            &self,
            config: &agent_contracts::ProviderInstanceConfig,
            _mode: agent_contracts::ProbeMode,
        ) -> Result<agent_contracts::ProviderStatusSnapshot, agent_contracts::ProviderError>
        {
            let mut model = crate::test_support::model("o3-mini");
            model.structured_json_schema = self.model_structured_override;
            model.temperature = self.model_temperature_override;
            Ok(agent_contracts::ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::DirectHttp,
                display_name: config.display_name.clone(),
                enabled: true,
                installed: true,
                available: true,
                state: agent_contracts::ProviderHealthState::Ready,
                auth_status: agent_contracts::ProviderAuthStatus::Authenticated,
                account_identifier: None,
                version: Some("openai_chat".to_string()),
                probed_version: Some("openai_chat".to_string()),
                probed_config_fingerprint: None,
                capabilities: self.capabilities(config).await?,
                models: vec![model],
                models_retained: false,
                usage_limits: None,
                checked_at: chrono::Utc::now(),
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            })
        }

        async fn discover_models(
            &self,
            _config: &agent_contracts::ProviderInstanceConfig,
        ) -> Result<Vec<agent_contracts::ModelDescriptor>, agent_contracts::ProviderError> {
            Ok(vec![crate::test_support::model("o3-mini")])
        }

        async fn run_inference(
            &self,
            request: agent_contracts::InferenceRequest,
        ) -> Result<agent_contracts::InferenceResponse, agent_contracts::ProviderError> {
            self.captured.lock().expect("lock").push(request);
            Ok(agent_contracts::InferenceResponse {
                text: "{\"ok\":true}".to_string(),
                stop_reason: self.stop_reason,
                model: Some("o3-mini".to_string()),
                ..agent_contracts::InferenceResponse::default()
            })
        }
    }

    let adapter = Arc::new(CapturingInferenceFake {
        captured: std::sync::Mutex::new(Vec::new()),
        supports_native_structured_output: false,
        model_structured_override: None,
        model_temperature_override: Some(false),
        stop_reason: agent_contracts::InferenceStopReason::Length,
    });
    let ts = TestService::new().await;
    ts.service.register_adapter(adapter.clone());
    let record = ts
        .create_instance("openai-strict", DriverKind::DirectHttp)
        .await;
    ts.service
        .probe_active(&record.config.instance_id)
        .await
        .expect("probe");
    let bridge = Arc::new(ts.service.clone()).execution_bridge();

    let mut req = execution_request(
        AgentExecutionTarget::for_instance(record.config.instance_id.clone()),
        "",
    );
    req.structured_input = Some(agent_contracts::InferenceInput {
        system_instruction: Some("Return strict JSON.".to_string()),
        messages: vec![agent_contracts::InferenceMessage::user_text("classify")],
        tools: vec![agent_contracts::InferenceToolDefinition {
            name: "noop".to_string(),
            description: None,
            parameters_schema: serde_json::json!({ "type": "object" }),
        }],
        response_format: Some(agent_contracts::InferenceResponseFormat::JsonSchema {
            name: "verdict".to_string(),
            schema: serde_json::json!({ "type": "object" }),
            strict: true,
        }),
        max_output_tokens: Some(256),
        temperature: Some(0.5),
    });

    let resp = bridge.execute(req).await.expect("execute");
    assert_eq!(
        resp.stop_reason,
        Some(agent_contracts::InferenceStopReason::Length)
    );
    assert_eq!(
        resp.structured_output_mode,
        Some(agent_contracts::StructuredOutputMode::PromptJsonFallback)
    );

    let captured = adapter.captured.lock().expect("lock");
    assert_eq!(captured.len(), 1);
    let sent = &captured[0];
    assert_eq!(
        sent.input.system_instruction.as_deref(),
        Some("Return strict JSON.")
    );
    assert_eq!(sent.input.messages.len(), 1);
    assert_eq!(sent.input.tools.len(), 1);
    assert_eq!(sent.input.max_output_tokens, Some(256));
    assert!(
        sent.input.response_format.is_none(),
        "unconfirmed json_schema must not be sent on wire"
    );
    assert!(
        sent.input.temperature.is_none(),
        "model temperature=false must drop temperature"
    );
}

#[tokio::test]
async fn scoped_ephemeral_reuses_one_session_and_cleans_up_on_close_error_and_cancel() {
    // 1. Multi-turn reuse + explicit close teardown + workspace cleanup
    let (dir, service, adapter, id) = service_with_instance().await;
    let bridge = service.execution_bridge();
    let guard = agent_contracts::ScopedEphemeralGuard::new(bridge.clone(), "scope-reuse");

    let mut turn1 = execution_request(AgentExecutionTarget::for_instance(id.clone()), "turn 1");
    turn1.mode = guard.mode();
    turn1.extra_env.insert(
        "AIWC_POLICY_TOKEN".to_string(),
        "tok-ephemeral-123".to_string(),
    );
    let debug = format!("{turn1:?}");
    assert!(!debug.contains("tok-ephemeral-123"));
    bridge.execute(turn1).await.expect("turn 1");

    let mut turn2 = execution_request(AgentExecutionTarget::for_instance(id.clone()), "turn 2");
    turn2.mode = guard.mode();
    bridge.execute(turn2).await.expect("turn 2");

    assert_eq!(adapter.open_session_count(), 1, "must reuse one session");
    assert_eq!(adapter.closed_sessions(), 0, "stay alive until close");

    let open_req = adapter.last_open_request().expect("open req");
    let cwd = std::path::PathBuf::from(&open_req.cwd);
    assert!(cwd.starts_with(scratch_root(dir.path())));
    assert!(cwd.exists());
    assert!(open_req.is_ephemeral());
    assert!(open_req
        .instance_config
        .env_overrides
        .iter()
        .any(|var| var.name == "AIWC_POLICY_TOKEN"
            && var.value == "tok-ephemeral-123"
            && var.sensitive));
    let persisted = service
        .repository()
        .get_instance(&id)
        .await
        .expect("get instance")
        .expect("present");
    assert!(
        !persisted
            .config
            .env_overrides
            .iter()
            .any(|var| var.name == "AIWC_POLICY_TOKEN"),
        "extra_env must never be persisted to control_plane.sqlite"
    );

    let cleanup = guard.close().await.expect("close").expect("cleanup");
    assert_eq!(cleanup.session_deleted, Some(true));
    assert!(cleanup.workspace_removed);
    assert_eq!(adapter.closed_sessions(), 1);
    assert!(!cwd.exists());

    // 2. Turn failure immediately tears down session + scratch dir
    let (_dir2, service2, adapter2, id2) = service_with_instance().await;
    let bridge2 = service2.execution_bridge();
    adapter2.set_terminal(TurnTerminalStatus::Failed, None);
    let mut failing = execution_request(AgentExecutionTarget::for_instance(id2), "fail");
    failing.mode = AgentExecutionMode::ScopedEphemeral {
        scope_key: "scope-fail".to_string(),
    };
    bridge2.execute(failing).await.expect_err("failed turn");
    assert_eq!(adapter2.closed_sessions(), 1);
    let fail_cwd = std::path::PathBuf::from(adapter2.last_open_request().expect("open").cwd);
    assert!(!fail_cwd.exists());

    // 3. Turn cancellation immediately tears down session + scratch dir
    let (_dir3, service3, adapter3, id3) = service_with_instance().await;
    let bridge3 = service3.execution_bridge();
    adapter3.set_terminal(TurnTerminalStatus::Cancelled, None);
    let mut cancelled = execution_request(AgentExecutionTarget::for_instance(id3), "cancel");
    cancelled.mode = AgentExecutionMode::ScopedEphemeral {
        scope_key: "scope-cancel".to_string(),
    };
    bridge3
        .execute(cancelled)
        .await
        .expect_err("cancelled turn");
    assert_eq!(adapter3.closed_sessions(), 1);
    let cancel_cwd = std::path::PathBuf::from(adapter3.last_open_request().expect("open").cwd);
    assert!(!cancel_cwd.exists());
}

#[tokio::test]
async fn scoped_ephemeral_without_approval_hook_keeps_no_tool_lock() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let thread = ThreadId::parse("thread-scoped-tool").expect("thread id");
    adapter.set_injected_events(vec![ProviderEvent::ToolCallStarted {
        thread_id: thread,
        turn_id: turn_id(),
        item_id: item_id(),
        tool_name: "shell".to_string(),
        kind: agent_contracts::ToolCallKind::CommandExecution,
        input: None,
    }]);
    let bridge = service.execution_bridge();
    let mut request = execution_request(AgentExecutionTarget::for_instance(id), "attempt tool");
    request.mode = AgentExecutionMode::ScopedEphemeral {
        scope_key: "scope-no-tool".to_string(),
    };

    let err = bridge
        .execute(request)
        .await
        .expect_err("no-tool lock must hold without approval_hook");
    assert_eq!(err.code(), "tool_call_denied");
    assert_eq!(adapter.closed_sessions(), 1);
}

struct ScriptedApprovalHook {
    action: agent_contracts::ApprovalHookAction,
}

#[async_trait::async_trait]
impl agent_contracts::AgentExecutionApprovalHook for ScriptedApprovalHook {
    async fn decide_approval(&self, _event: &ProviderEvent) -> Option<ApprovalDecision> {
        Some(ApprovalDecision::Decline)
    }

    async fn handle_approval(
        &self,
        _event: &ProviderEvent,
    ) -> Option<agent_contracts::ApprovalHookAction> {
        Some(self.action.clone())
    }
}

#[tokio::test]
async fn approval_hook_soft_decline_guides_agent_and_completes_turn() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let thread = ThreadId::parse("thread-soft-decline").expect("thread id");
    adapter.set_response_text("recovered after soft decline");
    adapter.set_injected_events(vec![ProviderEvent::ApprovalRequested {
        thread_id: thread,
        turn_id: None,
        request_id: RuntimeRequestId::parse("req-soft").expect("request id"),
        kind: RuntimeRequestKind::Command,
        prompt: "ls".to_string(),
        reason: None,
        tool_name: Some("command_execution".to_string()),
        command: Some("ls".to_string()),
        raw_input: Some(serde_json::json!({ "command": "ls" })),
        options: Vec::new(),
    }]);
    let bridge = service.execution_bridge();
    let mut request = execution_request(AgentExecutionTarget::for_instance(id), "explore");
    request.mode = AgentExecutionMode::ScopedEphemeral {
        scope_key: "scope-soft-decline".to_string(),
    };
    request.approval_hook = Some(Arc::new(ScriptedApprovalHook {
        action: agent_contracts::ApprovalHookAction::SoftDecline {
            feedback: "use aiwc only".to_string(),
        },
    }));

    let resp = bridge
        .execute(request)
        .await
        .expect("soft decline must keep turn alive");
    assert_eq!(resp.text, "recovered after soft decline");

    let responses = adapter.runtime_request_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].decision, Some(ApprovalDecision::Decline));
    assert_eq!(responses[0].feedback.as_deref(), Some("use aiwc only"));
}

#[tokio::test]
async fn approval_hook_abort_terminates_turn_with_reason() {
    let (_dir, service, adapter, id) = service_with_instance().await;
    let thread = ThreadId::parse("thread-abort").expect("thread id");
    adapter.set_injected_events(vec![ProviderEvent::ApprovalRequested {
        thread_id: thread,
        turn_id: None,
        request_id: RuntimeRequestId::parse("req-abort").expect("request id"),
        kind: RuntimeRequestKind::Command,
        prompt: "cat /etc/passwd".to_string(),
        reason: None,
        tool_name: Some("command_execution".to_string()),
        command: Some("cat /etc/passwd".to_string()),
        raw_input: Some(serde_json::json!({ "command": "cat /etc/passwd" })),
        options: Vec::new(),
    }]);
    let bridge = service.execution_bridge();
    let mut request = execution_request(AgentExecutionTarget::for_instance(id), "explore");
    request.mode = AgentExecutionMode::ScopedEphemeral {
        scope_key: "scope-abort".to_string(),
    };
    request.approval_hook = Some(Arc::new(ScriptedApprovalHook {
        action: agent_contracts::ApprovalHookAction::Abort {
            reason: "exceeded unauthorized command denial limit (3)".to_string(),
        },
    }));

    let err = bridge
        .execute(request)
        .await
        .expect_err("abort must terminate turn");
    match err {
        AgentExecutionPortError::ExecutionFailed { code, message, .. } => {
            assert_eq!(code, "interactive_request_unsupported");
            assert!(message.contains("exceeded unauthorized command denial limit (3)"));
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let responses = adapter.runtime_request_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].decision, Some(ApprovalDecision::Decline));
    assert_eq!(
        responses[0].feedback.as_deref(),
        Some("exceeded unauthorized command denial limit (3)")
    );
}
