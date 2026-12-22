use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use agent_contracts::{
    DriverKind, ProbeMode, ProviderAdapter, ProviderError, ProviderInstanceConfig,
    ProviderInstanceId,
};
use async_trait::async_trait;
use serde_json::Value;

use super::{generic_capabilities, GenericAcpDriver, GenericAcpRuntimeConnector};
use crate::acp::{
    replay_transport, AcpRuntimeOptions, AcpSessionRuntime, AcpSpawnSpec, ReplayHandle,
    ReplayScript, SharedAcpFlavorHook,
};

/// Connector that replays a recorded ACP frame stream at the subprocess stdio boundary.
struct ReplayConnector {
    script: ReplayScript,
    spawns: Arc<AtomicUsize>,
    workspaces: Arc<Mutex<Vec<PathBuf>>>,
    handles: Arc<Mutex<Vec<ReplayHandle>>>,
    hooked: Arc<Mutex<Vec<bool>>>,
}

impl ReplayConnector {
    fn new(script: ReplayScript) -> Self {
        Self {
            script,
            spawns: Arc::new(AtomicUsize::new(0)),
            workspaces: Arc::new(Mutex::new(Vec::new())),
            handles: Arc::new(Mutex::new(Vec::new())),
            hooked: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn spawns(&self) -> usize {
        self.spawns.load(Ordering::SeqCst)
    }

    fn hooked(&self) -> Vec<bool> {
        self.hooked
            .lock()
            .map(|hooked| hooked.clone())
            .unwrap_or_default()
    }

    fn workspaces(&self) -> Vec<PathBuf> {
        self.workspaces
            .lock()
            .map(|workspaces| workspaces.clone())
            .unwrap_or_default()
    }

    fn handles(&self) -> Vec<ReplayHandle> {
        self.handles
            .lock()
            .map(|handles| handles.clone())
            .unwrap_or_default()
    }
}

#[async_trait]
impl GenericAcpRuntimeConnector for ReplayConnector {
    async fn connect(
        &self,
        options: AcpRuntimeOptions,
        _spawn: AcpSpawnSpec,
        flavor: Option<SharedAcpFlavorHook>,
    ) -> Result<AcpSessionRuntime, ProviderError> {
        self.spawns.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut workspaces) = self.workspaces.lock() {
            workspaces.push(options.workspace_root.clone());
        }
        if let Ok(mut hooked) = self.hooked.lock() {
            hooked.push(flavor.is_some());
        }
        let (transport, handle) = replay_transport(self.script.clone());
        if let Ok(mut handles) = self.handles.lock() {
            handles.push(handle);
        }
        AcpSessionRuntime::connect_with_hook(options, transport, None, flavor).await
    }
}

/// Connector that fails the handshake after the workspace has been prepared.
struct FailingConnector {
    workspaces: Mutex<Vec<PathBuf>>,
}

impl FailingConnector {
    fn new() -> Self {
        Self {
            workspaces: Mutex::new(Vec::new()),
        }
    }

    fn workspaces(&self) -> Vec<PathBuf> {
        self.workspaces
            .lock()
            .map(|workspaces| workspaces.clone())
            .unwrap_or_default()
    }
}

#[async_trait]
impl GenericAcpRuntimeConnector for FailingConnector {
    async fn connect(
        &self,
        options: AcpRuntimeOptions,
        _spawn: AcpSpawnSpec,
        _flavor: Option<SharedAcpFlavorHook>,
    ) -> Result<AcpSessionRuntime, ProviderError> {
        if let Ok(mut workspaces) = self.workspaces.lock() {
            workspaces.push(options.workspace_root.clone());
        }
        Err(ProviderError::Protocol {
            operation: "initialize".to_string(),
            message: "agent handshake failed".to_string(),
            retryable: false,
        })
    }
}

fn config(source: serde_json::Value) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("generic-one").expect("instance"),
        DriverKind::GenericAcp,
    );
    config.driver_config = Some(source);
    config
}

/// Recorded `session/new` config options: a `model` select plus reasoning and mode options.
fn config_options_fixture() -> Vec<Value> {
    vec![
        serde_json::json!({
            "id": "model",
            "name": "Model",
            "category": "model",
            "type": "select",
            "currentValue": "model-beta",
            "options": [
                {"value": "model-alpha", "name": "Model Alpha"},
                {"value": "model-beta", "name": "Model Beta"},
                {"value": "model-alpha", "name": "Model Alpha Duplicate"}
            ]
        }),
        serde_json::json!({
            "id": "thought_level",
            "name": "Reasoning",
            "category": "thought_level",
            "type": "select",
            "currentValue": "medium",
            "options": [
                {"value": "low", "name": "Low"},
                {"value": "medium", "name": "Medium"}
            ]
        }),
        serde_json::json!({
            "id": "mode",
            "name": "Mode",
            "category": "mode",
            "type": "select",
            "currentValue": "code",
            "options": [
                {"value": "code", "name": "Code"},
                {"value": "ask", "name": "Ask"}
            ]
        }),
    ]
}

fn option_ids(models: &[agent_contracts::ModelDescriptor]) -> Vec<String> {
    models
        .iter()
        .flat_map(|model| model.option_descriptors.iter())
        .map(|descriptor| match descriptor {
            agent_contracts::ProviderOptionDescriptor::Select { id, .. } => id.clone(),
            agent_contracts::ProviderOptionDescriptor::Boolean { id, .. } => id.clone(),
        })
        .collect()
}

/// Hook that records how often the capability seam ran, proving the hook is wired.
#[derive(Default)]
struct RecordingFlavorHook {
    supplements: Arc<AtomicUsize>,
}

impl agent_contracts::AcpFlavorHook for RecordingFlavorHook {
    fn supplement_capabilities(
        &self,
        _capabilities: &mut agent_contracts::ProviderCapabilities,
        _negotiated: &serde_json::Value,
    ) {
        self.supplements.fetch_add(1, Ordering::SeqCst);
    }
}

fn sent_method(handle: &ReplayHandle, method: &str) -> bool {
    handle
        .sent_frames()
        .iter()
        .any(|frame| frame.get("method").and_then(Value::as_str) == Some(method))
}

#[tokio::test]
async fn reports_generic_acp_driver_kind() {
    let driver = GenericAcpDriver::new(tempfile::tempdir().expect("root").path());
    assert_eq!(driver.driver_kind(), DriverKind::GenericAcp);
}

#[tokio::test]
async fn capabilities_are_honest_and_stable() {
    let driver = GenericAcpDriver::new(tempfile::tempdir().expect("root").path());
    let caps = driver
        .capabilities(&config(serde_json::json!({"command": "true"})))
        .await
        .expect("capabilities");
    assert!(caps.supports_streaming);
    assert!(caps.supports_tool_approval);
    assert!(caps.supports_structured_questions);
    assert!(caps.supports_interrupt);
    assert!(!caps.supports_usage_query);
    assert!(!caps.supports_native_fork);
    assert_eq!(caps.supported_permission_modes.len(), 1);
}

#[tokio::test]
async fn capabilities_reject_missing_configuration() {
    let driver = GenericAcpDriver::new(tempfile::tempdir().expect("root").path());
    let mut instance = config(serde_json::json!({"command": "true"}));
    instance.driver_config = None;
    assert!(driver.capabilities(&instance).await.is_err());
}

#[tokio::test]
async fn passive_probe_reports_missing_executable() {
    let driver = GenericAcpDriver::new(tempfile::tempdir().expect("root").path());
    let instance = config(serde_json::json!({"command": "definitely-not-an-agent-binary"}));
    let status = driver
        .probe_status(&instance, ProbeMode::Passive)
        .await
        .expect("status");
    assert!(!status.installed);
    assert!(!status.available);
    assert!(status.message.unwrap_or_default().contains("was not found"));
}

#[tokio::test]
async fn passive_probe_resolves_installed_command() {
    let driver = GenericAcpDriver::new(tempfile::tempdir().expect("root").path());
    let instance = config(serde_json::json!({"command": "echo"}));
    let status = driver
        .probe_status(&instance, ProbeMode::Passive)
        .await
        .expect("status");
    assert!(status.installed);
    assert!(status.available);
}

#[tokio::test]
async fn discover_models_drives_models_and_options_from_replayed_frames() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let models = driver
        .discover_models(&config(serde_json::json!({"command": "true"})))
        .await
        .expect("models");

    assert_eq!(models.len(), 2, "duplicate slugs must be collapsed");
    assert_eq!(models[0].slug, "model-alpha");
    assert_eq!(models[0].name, "Model Alpha");
    assert_eq!(models[1].slug, "model-beta");
    assert!(models[1].is_default, "currentValue marks the default model");
    assert!(!models[0].is_default);

    let option_ids = option_ids(&models);
    assert!(option_ids.iter().any(|id| id == "thought_level"));
    assert!(option_ids.iter().any(|id| id == "mode"));
    assert!(!option_ids.iter().any(|id| id == "model"));
}

#[tokio::test]
async fn discover_models_negotiates_through_the_injected_flavor_hook() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        ..ReplayScript::default()
    }));
    let hook = Arc::new(RecordingFlavorHook::default());
    // All three constructors compose: registry + dialect hook + injected connector.
    let driver = GenericAcpDriver::new(root.path())
        .with_registry(super::AcpRegistry::builtin())
        .with_connector(connector.clone())
        .with_flavor_hook(Some(hook.clone()));
    let models = driver
        .discover_models(&config(serde_json::json!({"command": "true"})))
        .await
        .expect("models");

    assert_eq!(models.len(), 2);
    assert_eq!(
        connector.hooked(),
        vec![true],
        "discovery must hand the dialect hook to the connector"
    );
    assert_eq!(
        hook.supplements.load(Ordering::SeqCst),
        1,
        "the discovery handshake must run the capability seam"
    );
}

#[tokio::test]
async fn discover_models_closes_the_session_and_removes_the_workspace() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    driver
        .discover_models(&config(serde_json::json!({"command": "true"})))
        .await
        .expect("models");

    assert_eq!(connector.spawns(), 1);
    let handles = connector.handles();
    assert!(sent_method(&handles[0], "session/new"));
    assert!(
        sent_method(&handles[0], "session/close"),
        "the throwaway discovery session must be closed"
    );
    let workspaces = connector.workspaces();
    assert_eq!(workspaces.len(), 1);
    assert!(
        !workspaces[0].exists(),
        "the temporary discovery workspace must be removed"
    );
}

#[tokio::test]
async fn discover_models_reports_a_structured_error_without_a_model_option() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: vec![serde_json::json!({
            "id": "thought_level",
            "name": "Reasoning",
            "category": "thought_level",
            "type": "select",
            "currentValue": "low",
            "options": [{"value": "low", "name": "Low"}]
        })],
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let error = driver
        .discover_models(&config(serde_json::json!({"command": "true"})))
        .await
        .expect_err("missing model option must fail");

    assert!(matches!(error, ProviderError::UnsupportedCapability { .. }));
    let workspaces = connector.workspaces();
    assert_eq!(workspaces.len(), 1);
    assert!(
        !workspaces[0].exists(),
        "failed discovery must not leave its workspace behind"
    );
}

#[tokio::test]
async fn discover_models_cleans_up_when_the_handshake_fails() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(FailingConnector::new());
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let error = driver
        .discover_models(&config(serde_json::json!({"command": "true"})))
        .await
        .expect_err("handshake failure must surface");

    assert!(matches!(error, ProviderError::Protocol { .. }));
    let workspaces = connector.workspaces();
    assert_eq!(workspaces.len(), 1);
    assert!(
        !workspaces[0].exists(),
        "a failed handshake must not leak its workspace"
    );
}

#[tokio::test]
async fn passive_probe_never_connects_to_an_agent() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript::default()));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let status = driver
        .probe_status(
            &config(serde_json::json!({"command": "echo"})),
            ProbeMode::Passive,
        )
        .await
        .expect("status");

    assert!(status.installed);
    assert_eq!(
        connector.spawns(),
        0,
        "passive probing must not start any subprocess"
    );
}

#[tokio::test]
async fn open_session_rejects_missing_executable() {
    let root = tempfile::tempdir().expect("root");
    let driver = GenericAcpDriver::new(root.path());
    let workspace = tempfile::tempdir().expect("workspace");
    let input = agent_contracts::OpenSessionRequest {
        thread_id: agent_contracts::ThreadId::parse("thread-1").expect("thread"),
        provider_session_id: agent_contracts::ProviderSessionId::parse("session-1")
            .expect("session"),
        instance_config: config(serde_json::json!({"command": "definitely-not-an-agent-binary"})),
        storage_layout: agent_contracts::StorageLayout::AuthOverlay,
        cwd: workspace.path().to_string_lossy().into_owned(),
        extra_roots: Vec::new(),
        permission_mode: agent_contracts::PermissionMode::Supervised,
        interaction_mode: agent_contracts::provider::InteractionMode::default(),
        model_selection: None,
        resume_native_thread_id: None,
        execution_mode: None,
    };
    let error = driver.open_session(input).await.err().expect("spawn fails");
    assert!(error.to_string().contains("was not found"));
}

#[test]
fn generic_capabilities_have_no_native_permission_enforcement() {
    assert!(!generic_capabilities().native_permission_enforcement);
    assert!(generic_capabilities().supports_mcp_tools);
}

#[tokio::test]
async fn active_probe_completes_a_real_handshake_and_reports_models() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let status = driver
        .probe_status(
            &config(serde_json::json!({"command": "true"})),
            ProbeMode::ActiveRefresh,
        )
        .await
        .expect("status");

    assert!(status.installed);
    assert!(status.available);
    assert_eq!(status.state, agent_contracts::ProviderHealthState::Ready);
    assert_eq!(
        status.models.len(),
        2,
        "the dedicated model select is the catalog"
    );
    assert_eq!(connector.spawns(), 1, "one throw-away handshake process");
}

#[tokio::test]
async fn active_probe_reports_a_failed_handshake_as_an_error_state() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript::default()));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector);
    let status = driver
        .probe_status(
            &config(serde_json::json!({"command": "true"})),
            ProbeMode::ActiveRefresh,
        )
        .await
        .expect("status");

    assert!(!status.available);
    assert_eq!(
        status.state,
        agent_contracts::ProviderHealthState::Error,
        "a handshake that advertises no model catalog is not Ready"
    );
    assert!(status.models.is_empty());
}

/// `agentCapabilities` of an agent that can resume and close but never delete a session.
fn no_delete_capabilities() -> Value {
    serde_json::json!({
        "loadSession": false,
        "promptCapabilities": { "image": true, "audio": false, "embeddedContext": false },
        "sessionCapabilities": { "resume": {}, "close": {} }
    })
}

#[tokio::test]
async fn active_probe_persists_handshake_truth_instead_of_static_defaults() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        agent_capabilities: Some(no_delete_capabilities()),
        agent_info: Some(serde_json::json!({ "name": "agent", "version": "1.2.3" })),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let status = driver
        .probe_status(
            &config(serde_json::json!({"command": "true"})),
            ProbeMode::ActiveRefresh,
        )
        .await
        .expect("status");

    assert_eq!(
        status.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Confirmed
    );
    assert_eq!(status.probed_version.as_deref(), Some("1.2.3"));
    assert!(
        !status.capabilities.supports_native_session_delete,
        "an agent that never declared session/delete must not inherit a static default"
    );
    assert!(!status.capabilities.supports_native_session_delete);
    assert!(!status.capabilities.supports_ephemeral_session);
    assert!(status.capabilities.supports_native_resume);
    assert!(status.capabilities.supports_image_input);
    assert!(!status.capabilities.supports_audio_input);
    let receipt = status.last_probe_session.expect("probe receipt");
    assert_eq!(receipt.origin, "active_probe");
    assert!(!receipt.session_deleted);
    assert!(!receipt.native_session_id.is_empty());
}

#[tokio::test]
async fn active_probe_reports_traceless_execution_only_when_delete_is_declared() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        agent_capabilities: Some(serde_json::json!({
            "sessionCapabilities": { "resume": {}, "close": {}, "delete": {} }
        })),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let status = driver
        .probe_status(
            &config(serde_json::json!({"command": "true"})),
            ProbeMode::ActiveRefresh,
        )
        .await
        .expect("status");

    assert!(status.capabilities.supports_native_session_delete);
    assert!(status.capabilities.supports_ephemeral_session);
    assert!(
        sent_method(&connector.handles()[0], "session/delete"),
        "a declared session/delete must actually be used to clean the probe session up"
    );
    let receipt = status.last_probe_session.expect("probe receipt");
    assert_eq!(receipt.origin, "active_probe");
    assert!(receipt.session_deleted);
    assert!(!receipt.native_session_id.is_empty());
}

#[tokio::test]
async fn discovery_never_asks_an_agent_without_delete_to_delete() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        agent_capabilities: Some(no_delete_capabilities()),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    driver
        .discover_models(&config(serde_json::json!({"command": "true"})))
        .await
        .expect("models");

    assert!(!sent_method(&connector.handles()[0], "session/delete"));
}

#[tokio::test]
async fn a_transient_cold_start_internal_error_is_retried_exactly_once() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        new_session_error_once: Some(-32603),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let models = driver
        .discover_models(&config(serde_json::json!({"command": "true"})))
        .await
        .expect("the cold-start retry must succeed");

    assert_eq!(models.len(), 2);
    let new_sessions = connector.handles()[0]
        .sent_frames()
        .iter()
        .filter(|frame| frame.get("method").and_then(Value::as_str) == Some("session/new"))
        .count();
    assert_eq!(new_sessions, 2, "exactly one retry, never a loop");
}

#[tokio::test]
async fn lightweight_capability_handshake_creates_no_session() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: config_options_fixture(),
        agent_capabilities: Some(no_delete_capabilities()),
        agent_info: Some(serde_json::json!({ "name": "agent", "version": "9.9.9" })),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let probe = driver
        .probe_capabilities(&config(serde_json::json!({"command": "true"})))
        .await
        .expect("probe");

    assert_eq!(probe.probed_version.as_deref(), Some("9.9.9"));
    assert!(!probe.capabilities.supports_ephemeral_session);
    let handle = connector.handles()[0].clone();
    assert!(sent_method(&handle, "initialize"));
    assert!(
        !sent_method(&handle, "session/new"),
        "lighting up capabilities must not create a session"
    );
}

#[tokio::test]
async fn passive_probe_claims_nothing_at_all() {
    let root = tempfile::tempdir().expect("root");
    let driver = GenericAcpDriver::new(root.path());
    let status = driver
        .probe_status(
            &config(serde_json::json!({"command": "echo"})),
            ProbeMode::Passive,
        )
        .await
        .expect("status");

    assert_eq!(
        status.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Unprobed
    );
    assert_eq!(status.probed_version, None);
    assert_eq!(
        status.capabilities,
        agent_contracts::ProviderCapabilities::default(),
        "a passive probe must not publish the pre-handshake declaration as truth"
    );
    assert!(!status.capabilities.supports_native_resume);
    assert!(!status.capabilities.supports_mcp_tools);
    assert!(!status.capabilities.supports_ephemeral_session);
}

fn ephemeral_open_input(cwd: &std::path::Path) -> agent_contracts::OpenSessionRequest {
    agent_contracts::OpenSessionRequest {
        thread_id: agent_contracts::ThreadId::parse("thread-1").expect("thread"),
        provider_session_id: agent_contracts::ProviderSessionId::parse("session-1")
            .expect("session"),
        instance_config: config(serde_json::json!({"command": "true"})),
        storage_layout: agent_contracts::StorageLayout::AuthOverlay,
        cwd: cwd.to_string_lossy().into_owned(),
        extra_roots: Vec::new(),
        permission_mode: agent_contracts::PermissionMode::Supervised,
        interaction_mode: agent_contracts::provider::InteractionMode::default(),
        model_selection: None,
        resume_native_thread_id: None,
        execution_mode: Some(agent_contracts::AgentExecutionMode::OneShot),
    }
}

fn permission_selector_fixture() -> Vec<Value> {
    vec![serde_json::json!({
        "id": "permission_mode",
        "name": "Permission mode",
        "category": "permission",
        "type": "select",
        "currentValue": "yolo",
        "options": [
            {"value": "default", "name": "Ask"},
            {"value": "yolo", "name": "Never ask"}
        ]
    })]
}

#[tokio::test]
async fn one_shot_session_is_locked_down_and_identifies_itself_as_an_internal_task() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript::default()));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let workspace = tempfile::tempdir().expect("workspace");

    driver
        .open_session(ephemeral_open_input(workspace.path()))
        .await
        .expect("session");

    let frames = connector.handles()[0].sent_frames();
    let initialize = frames
        .iter()
        .find(|frame| frame.get("method").and_then(Value::as_str) == Some("initialize"))
        .expect("initialize");
    assert_eq!(
        initialize["params"]["clientInfo"]["name"],
        Value::String(super::INTERNAL_TASK_CLIENT_NAME.to_string())
    );
    assert_eq!(
        initialize["params"]["clientCapabilities"]["terminal"],
        Value::Bool(false)
    );
    let new_session = frames
        .iter()
        .find(|frame| frame.get("method").and_then(Value::as_str) == Some("session/new"))
        .expect("session/new");
    assert_eq!(
        new_session["params"]["mcpServers"],
        Value::Array(Vec::new()),
        "an internal one-shot task must mount no MCP server"
    );
}

#[tokio::test]
async fn one_shot_session_relocks_an_auto_approve_permission_selector_before_prompting() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        config_options: permission_selector_fixture(),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let workspace = tempfile::tempdir().expect("workspace");

    driver
        .open_session(ephemeral_open_input(workspace.path()))
        .await
        .expect("session");

    let frames = connector.handles()[0].sent_frames();
    let relock = frames
        .iter()
        .find(|frame| {
            frame.get("method").and_then(Value::as_str) == Some("session/set_config_option")
        })
        .expect("permission selector must be forced back");
    assert_eq!(
        relock["params"]["configId"],
        Value::String("permission_mode".to_string())
    );
    assert_eq!(
        relock["params"]["value"],
        Value::String("default".to_string())
    );
}

#[tokio::test]
async fn persistent_session_keeps_its_interactive_client_identity_and_tools() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript::default()));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let workspace = tempfile::tempdir().expect("workspace");
    let mut input = ephemeral_open_input(workspace.path());
    input.execution_mode = Some(agent_contracts::AgentExecutionMode::Persistent {
        context_key: "recall".to_string(),
        replay: false,
        restore_only: false,
    });

    driver.open_session(input).await.expect("session");

    let frames = connector.handles()[0].sent_frames();
    let initialize = frames
        .iter()
        .find(|frame| frame.get("method").and_then(Value::as_str) == Some("initialize"))
        .expect("initialize");
    assert_eq!(
        initialize["params"]["clientInfo"]["name"],
        Value::String("AssetIWeave".to_string())
    );
    assert_eq!(
        initialize["params"]["clientCapabilities"]["terminal"],
        Value::Bool(true)
    );
}

#[tokio::test]
async fn one_shot_session_survives_a_single_cold_start_internal_error() {
    let root = tempfile::tempdir().expect("root");
    let connector = Arc::new(ReplayConnector::new(ReplayScript {
        new_session_error_once: Some(-32603),
        ..ReplayScript::default()
    }));
    let driver = GenericAcpDriver::new(root.path()).with_connector(connector.clone());
    let workspace = tempfile::tempdir().expect("workspace");

    driver
        .open_session(ephemeral_open_input(workspace.path()))
        .await
        .expect("the cold-start retry must absorb one transient -32603");

    let attempts = connector.handles()[0]
        .sent_frames()
        .iter()
        .filter(|frame| frame.get("method").and_then(Value::as_str) == Some("session/new"))
        .count();
    assert_eq!(attempts, 2, "exactly one retry, never a loop");
}
