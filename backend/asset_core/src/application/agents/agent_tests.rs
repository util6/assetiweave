use super::*;
use std::sync::Arc;

use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionPortError, AgentTargetSummary, ModelDescriptor,
    ProviderInstanceId,
};
use async_trait::async_trait;

use crate::backend::{
    domain::agents::{
        AgentInstallation, AgentMarketProtocol, DistributionType, InstallationStatus, Ownership,
        ProtocolStatus, RuntimeStatus,
    },
    infrastructure::{agent_market::AgentRuntimeManager, runtime::AppRuntime},
    store::{load_local_request_context_sqlx, system::AgentInstallationRepository, Database},
};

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
async fn resolve_available_agent_for_keeps_the_configured_agent_when_present() {
    let mut port = FakePort::new();
    port.targets = vec![
        target("claude", "Claude", true),
        target("codex", "Codex", true),
    ];
    let (service, root) = service_with_port(Arc::new(port)).await;
    service
        .runtime
        .update_app_settings_value(serde_json::json!({
            "agentAssignments": {
                "memory.generation": { "agentId": "claude" }
            }
        }));

    let (agent_id, model) = service
        .resolve_available_agent_for(&ActionId::new("memory.generation"))
        .expect("configured agent resolves");
    assert_eq!(agent_id.as_str(), "claude");
    assert!(model.is_none());

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn resolve_available_agent_for_falls_back_to_a_present_target() {
    let mut port = FakePort::new();
    port.targets = vec![target("codex", "Codex", true)];
    let (service, root) = service_with_port(Arc::new(port)).await;
    service
        .runtime
        .update_app_settings_value(serde_json::json!({
            "agentAssignments": {
                "memory.generation": { "agentId": "claude" }
            }
        }));

    let (agent_id, model) = service
        .resolve_available_agent_for(&ActionId::new("memory.generation"))
        .expect("falls back to first available target");
    assert_eq!(agent_id.as_str(), "codex");
    assert!(model.is_none());

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn acp_startup_health_refresh_checks_installed_agents() {
    let (service, repository, root) = acp_service_fixture().await;

    let scheduled = service
        .agent_runtime_manager
        .prepare_startup_health_refresh()
        .await
        .expect("mark acp health unchecked");
    assert_eq!(scheduled, 1);
    let summary = service
        .agent_runtime_manager
        .clone()
        .refresh_installed_agent_health()
        .await
        .expect("refresh acp startup health");
    assert_eq!(summary.checked, 1);
    assert_eq!(summary.available, 1);
    assert_eq!(summary.unavailable, 0);

    let installation = service
        .list_installed_agents()
        .await
        .expect("list refreshed acp installation")
        .into_iter()
        .find(|installation| installation.agent_id == "acp-fixture")
        .expect("acp installation view");
    assert!(!installation.health_stale);

    drop(service);
    drop(repository);
    let _ = std::fs::remove_dir_all(root);
}

async fn acp_service_fixture() -> (
    AppService,
    crate::backend::store::system::AgentInstallationRepository,
    std::path::PathBuf,
) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-acp-agent-health-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create acp fixture root");
    let db_path = root.join("app.db");
    let db = Database::open_initialized_async(&db_path)
        .await
        .expect("open database");
    let pool = db.pool().clone();
    let context = load_local_request_context_sqlx(&pool)
        .await
        .expect("load request context");
    let program = crate::backend::infrastructure::host_process::resolve_host_executable("node")
        .expect("node runtime for acp fixture");
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("test-fixtures/fake-acp-agent.mjs");
    let args = vec![fixture.to_string_lossy().to_string()];
    let stale = (chrono::Utc::now() - chrono::Duration::minutes(31)).to_rfc3339();
    let installation = AgentInstallation {
        agent_id: "acp-fixture".to_string(),
        installation_id: uuid::Uuid::new_v4().to_string(),
        display_name: "ACP Fixture".to_string(),
        catalog_item_version: "1.0.0".to_string(),
        agent_version: "1.0.0".to_string(),
        protocol: AgentMarketProtocol::Acp,
        distribution_id: "system-fixture".to_string(),
        distribution_type: DistributionType::Binary,
        ownership: Ownership::System,
        install_dir: None,
        resolved_program: program.clone(),
        args: args.clone(),
        definition_json: serde_json::json!({
            "id": "acp-fixture",
            "display_name": "ACP Fixture",
            "protocol": "acp",
            "program": program.to_string_lossy(),
            "args": args,
            "env": [],
        }),
        integrity_json: None,
        source_registry: "acp-fixture".to_string(),
        catalog_version: "2026.09.01.1".to_string(),
        enabled: true,
        installation_status: InstallationStatus::Ready,
        runtime_status: RuntimeStatus::Ready,
        runtime_error_code: None,
        runtime_error_message: None,
        runtime_checked_at: Some(stale.clone()),
        protocol_status: ProtocolStatus::Ready,
        protocol_error_code: None,
        protocol_error_message: None,
        protocol_checked_at: Some(stale.clone()),
        model_status: Some("ready".to_string()),
        model_error_code: None,
        model_checked_at: Some(stale),
        installed_at: "2026-08-01T00:00:00Z".to_string(),
        updated_at: "2026-08-01T00:00:00Z".to_string(),
    };
    let repository = AgentInstallationRepository::new(db.pool().clone());
    repository
        .upsert_active(&installation)
        .await
        .expect("persist acp fixture");
    let manager = Arc::new(AgentRuntimeManager::new(
        db.pool().clone(),
        root.join("agent-executions"),
    ));
    manager
        .reload()
        .await
        .expect("restore acp fixture registry");
    let agent_runtime = manager.runtime();
    let app_runtime = AppRuntime::for_test(
        db_path.clone(),
        db.clone(),
        context.clone(),
        manager.clone(),
        agent_runtime.clone(),
    )
    .await;
    let service = AppService {
        runtime: app_runtime.clone(),
        db,
        db_path,
        context,
        agent_runtime_manager: manager,
        agent_execution_port: app_runtime.agent_execution_port(),
        agent_runtime,
        browser_runtime: app_runtime.browser_runtime(),
        system_browser_reader: app_runtime.system_browser_reader(),
    };

    (service, repository, root)
}
