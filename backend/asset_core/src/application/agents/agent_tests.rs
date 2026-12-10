use super::*;
use std::sync::Arc;

use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionPortError, AgentTargetSummary, ModelDescriptor,
    ProviderInstanceId,
};
use async_trait::async_trait;

/// Records the target it was asked about and returns canned snapshots, so the
/// four capability methods can be proven to delegate to the execution port.
struct FakePort {
    targets: Vec<AgentTargetSummary>,
    availability: AgentAvailabilitySnapshot,
    connection: AgentAvailabilitySnapshot,
    models: Vec<ModelDescriptor>,
    model_error: Option<AgentExecutionPortError>,
}

impl FakePort {
    fn new() -> Self {
        Self {
            targets: Vec::new(),
            availability: AgentAvailabilitySnapshot::default(),
            connection: AgentAvailabilitySnapshot::default(),
            models: Vec::new(),
            model_error: None,
        }
    }
}

#[async_trait]
impl agent_contracts::AgentExecutionPort for FakePort {
    async fn execute(
        &self,
        _request: agent_contracts::AgentExecutionRequest,
    ) -> Result<agent_contracts::AgentExecutionResponse, AgentExecutionPortError> {
        Err(AgentExecutionPortError::Cancelled {
            message: "fake port does not execute".to_string(),
        })
    }

    fn check_availability_cached(
        &self,
        _target: &agent_contracts::AgentExecutionTarget,
    ) -> AgentAvailabilitySnapshot {
        self.availability.clone()
    }

    async fn check_connection(
        &self,
        _target: &agent_contracts::AgentExecutionTarget,
    ) -> AgentAvailabilitySnapshot {
        self.connection.clone()
    }

    async fn discover_models(
        &self,
        _target: &agent_contracts::AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        match &self.model_error {
            Some(error) => Err(error.clone()),
            None => Ok(self.models.clone()),
        }
    }

    fn list_available_targets(&self) -> Vec<AgentTargetSummary> {
        self.targets.clone()
    }
}

fn temp_root(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-agent-port-{tag}-{}",
        uuid::Uuid::new_v4()
    ))
}

async fn service_with_port(port: Arc<FakePort>) -> (AppService, std::path::PathBuf) {
    let root = temp_root("svc");
    std::fs::create_dir_all(&root).expect("create temp root");
    let db_path = root.join("app.db");
    let service = AppService::open_with_db_path_and_execution_port(db_path, port)
        .await
        .expect("service with injected port");
    (service, root)
}

fn target(id: &str, display_name: &str, available: bool) -> AgentTargetSummary {
    AgentTargetSummary {
        target_id: id.to_string(),
        provider_instance_id: ProviderInstanceId::parse(id).ok(),
        display_name: display_name.to_string(),
        available,
    }
}

#[tokio::test]
async fn list_agent_catalog_projects_available_targets_from_the_port() {
    let mut port = FakePort::new();
    port.targets = vec![
        target("claude", "Claude", true),
        target("codex", "Codex", false),
    ];
    let (service, root) = service_with_port(Arc::new(port)).await;

    let catalog = service.list_agent_catalog().expect("catalog from port");
    assert_eq!(catalog.len(), 2);
    assert_eq!(catalog[0].id, "claude");
    assert_eq!(catalog[0].display_name, "Claude");
    assert_eq!(catalog[1].id, "codex");

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn check_agent_connection_maps_the_port_snapshot() {
    let mut port = FakePort::new();
    port.connection = AgentAvailabilitySnapshot {
        target_id: "claude".to_string(),
        available: true,
        installed: true,
        connected: true,
        version: Some("1.2.3".to_string()),
        error_code: None,
        error: None,
    };
    let (service, root) = service_with_port(Arc::new(port)).await;

    let result = service
        .check_agent_connection(AgentConnectionCheckRequest {
            agent_id: "claude".to_string(),
            mode: AgentConnectionCheckMode::Connection,
        })
        .await
        .expect("connection from port");
    assert!(result.available);
    assert!(result.connected);
    assert!(result.execution_ready);
    assert_eq!(result.version.as_deref(), Some("1.2.3"));
    assert!(result.error_code.is_none());

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn check_agent_connection_surfaces_a_failed_connection() {
    let mut port = FakePort::new();
    port.connection = AgentAvailabilitySnapshot {
        target_id: "claude".to_string(),
        available: false,
        installed: true,
        connected: false,
        version: None,
        error_code: Some("acp_connection_failed".to_string()),
        error: Some("handshake failed".to_string()),
    };
    let (service, root) = service_with_port(Arc::new(port)).await;

    let result = service
        .check_agent_connection(AgentConnectionCheckRequest {
            agent_id: "claude".to_string(),
            mode: AgentConnectionCheckMode::Connection,
        })
        .await
        .expect("connection result is represented, not thrown");
    assert!(!result.available);
    assert!(!result.connected);
    assert!(!result.execution_ready);
    assert_eq!(result.error_code.as_deref(), Some("acp_connection_failed"));
    assert!(result.error.is_some());

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn check_agent_connection_installation_mode_uses_cached_availability_only() {
    let mut port = FakePort::new();
    port.availability = AgentAvailabilitySnapshot {
        target_id: "claude".to_string(),
        available: true,
        installed: true,
        connected: false,
        version: Some("1.0.0-cached".to_string()),
        error_code: None,
        error: None,
    };
    port.connection = AgentAvailabilitySnapshot {
        target_id: "claude".to_string(),
        available: false,
        installed: false,
        connected: false,
        version: Some("should-not-be-used".to_string()),
        error_code: Some("active_probe_unexpected".to_string()),
        error: Some("unexpected active check".to_string()),
    };
    let (service, root) = service_with_port(Arc::new(port)).await;

    let result = service
        .check_agent_connection(AgentConnectionCheckRequest {
            agent_id: "claude".to_string(),
            mode: AgentConnectionCheckMode::Installation,
        })
        .await
        .expect("cached availability from port");
    assert!(result.available);
    assert!(result.installed);
    assert!(!result.connected);
    assert_eq!(result.version.as_deref(), Some("1.0.0-cached"));
    assert!(result.error_code.is_none());

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn with_execution_port_updates_runtime_so_from_runtime_views_share_it() {
    let root = temp_root("runtime-rebind");
    std::fs::create_dir_all(&root).expect("create temp root");
    let db_path = root.join("app.db");
    let initial = AppService::open_with_db_path(db_path)
        .await
        .expect("open service");

    let mut replacement = FakePort::new();
    replacement.targets = vec![target("custom-rebound", "Custom Rebound", true)];
    let rebound = initial.with_execution_port(Arc::new(replacement));

    let view_from_runtime = AppService::from_runtime(&rebound.runtime);
    let catalog = view_from_runtime
        .list_agent_catalog()
        .expect("catalog from runtime view");
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].id, "custom-rebound");

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn list_agent_models_projects_port_model_descriptors() {
    let mut default_model = ModelDescriptor::simple("claude-opus", "Opus");
    default_model.badge = Some("flagship".to_string());
    default_model.is_default = true;
    let mut port = FakePort::new();
    port.models = vec![
        default_model,
        ModelDescriptor::simple("claude-haiku", "Haiku"),
    ];
    let (service, root) = service_with_port(Arc::new(port)).await;

    let result = service
        .list_agent_models(AgentModelsRequest {
            agent_id: "claude".to_string(),
        })
        .await
        .expect("models from port");
    assert!(result.available);
    assert_eq!(result.models.len(), 2);
    assert_eq!(result.models[0].id, "claude-opus");
    assert_eq!(result.models[0].label, "Opus");
    assert_eq!(result.models[0].description.as_deref(), Some("flagship"));
    assert_eq!(result.current_model_id.as_deref(), Some("claude-opus"));
    assert!(result.error_code.is_none());

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn list_agent_models_reports_port_error_as_unavailable() {
    let mut port = FakePort::new();
    port.model_error = Some(AgentExecutionPortError::AgentNotFound {
        target: "claude".to_string(),
    });
    let (service, root) = service_with_port(Arc::new(port)).await;

    let result = service
        .list_agent_models(AgentModelsRequest {
            agent_id: "claude".to_string(),
        })
        .await
        .expect("model error is represented as unavailable");
    assert!(!result.available);
    assert!(result.models.is_empty());
    assert_eq!(result.error_code.as_deref(), Some("agent_not_found"));

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn save_app_settings_rejects_an_unknown_binding_slot() {
    let (service, root) = service_with_port(Arc::new(FakePort::new())).await;

    let err = service
        .save_app_settings(serde_json::json!({
            "aiBusinessBindings": {
                "memory.generation": { "providerInstanceId": "claude" }
            }
        }))
        .await
        .expect_err("a retired slot key must be refused");
    assert!(err.to_string().contains("ai_binding_slot_unknown"));

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn save_app_settings_rejects_a_malformed_instance_slug() {
    let (service, root) = service_with_port(Arc::new(FakePort::new())).await;

    let err = service
        .save_app_settings(serde_json::json!({
            "aiBusinessBindings": {
                "translation.card": { "providerInstanceId": "not a slug!" }
            }
        }))
        .await
        .expect_err("an unparseable instance slug must be refused");
    assert!(err.to_string().contains("ai_binding_invalid"));

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn save_app_settings_keeps_a_binding_whose_instance_is_gone() {
    // A binding to an uninstalled instance must stay persistable so the UI can present it
    // as「绑定需修复」instead of the migration silently dropping the user's record.
    let (service, root) = service_with_port(Arc::new(FakePort::new())).await;

    service
        .save_app_settings(serde_json::json!({
            "aiBusinessBindings": {
                "translation.card": { "providerInstanceId": "uninstalled", "modelId": null }
            }
        }))
        .await
        .expect("an unusable binding must still be saved");

    let view = service
        .ai_business_bindings()
        .await
        .expect("bindings view");
    let slot = view
        .slots
        .iter()
        .find(|slot| slot.slot == "translation.card")
        .expect("slot present");
    assert_eq!(
        slot.repair_reason,
        Some(agent_contracts::AiBindingRepairReason::InstanceMissing)
    );
    assert_eq!(slot.provider_instance_id.as_deref(), Some("uninstalled"));

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn resolve_ai_binding_never_substitutes_another_instance() {
    let mut port = FakePort::new();
    port.targets = vec![target("codex", "Codex", true)];
    let (service, root) = service_with_port(Arc::new(port)).await;
    service
        .runtime
        .update_app_settings_value(serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "claude" }
            }
        }));

    // The bound instance is absent while a perfectly good one exists — the good one must
    // NOT be silently substituted.
    let error = service
        .resolve_ai_binding(agent_contracts::AiBusinessSlot::MemoryCognition)
        .await
        .expect_err("must not fall back to another instance");
    assert_eq!(error.view().code, "ai_binding_needs_repair");

    let _ = std::fs::remove_dir_all(root);
}
