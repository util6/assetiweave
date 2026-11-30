use agent_contracts::{
    DriverKind, ProbeMode, ProviderAdapter, ProviderInstanceConfig, ProviderInstanceId,
};

use super::{generic_capabilities, GenericAcpDriver};

fn config(source: serde_json::Value) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("generic-one").expect("instance"),
        DriverKind::GenericAcp,
    );
    config.driver_config = Some(source);
    config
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
async fn model_discovery_is_empty_until_agent_advertises() {
    let driver = GenericAcpDriver::new(tempfile::tempdir().expect("root").path());
    let models = driver
        .discover_models(&config(serde_json::json!({"command": "true"})))
        .await
        .expect("models");
    assert!(models.is_empty());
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
        storage_layout: agent_contracts::StorageLayout::T3Isolated,
        cwd: workspace.path().to_string_lossy().into_owned(),
        extra_roots: Vec::new(),
        permission_mode: agent_contracts::PermissionMode::Supervised,
        interaction_mode: agent_contracts::provider::InteractionMode::default(),
        model_selection: None,
        resume_native_thread_id: None,
    };
    let error = driver.open_session(input).await.err().expect("spawn fails");
    assert!(error.to_string().contains("was not found"));
}

#[test]
fn generic_capabilities_have_no_native_permission_enforcement() {
    assert!(!generic_capabilities().native_permission_enforcement);
    assert!(generic_capabilities().supports_mcp_tools);
}
