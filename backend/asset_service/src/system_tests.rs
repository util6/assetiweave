use crate::conversations::{ConversationAdapterRuntimeKind, ConversationAdapterRuntimeStatus};
use crate::system::conversation_runtime_doctor_summary;
use crate::AppService;
use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, AgentExecutionTarget, AgentTargetSummary, ModelDescriptor,
};
use async_trait::async_trait;
use std::fs;
use std::sync::Arc;
use uuid::Uuid;

struct FakeAgentPort;

#[async_trait]
impl AgentExecutionPort for FakeAgentPort {
    async fn execute(
        &self,
        _request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        panic!("runtime execution is outside this constructor test")
    }

    fn check_availability_cached(
        &self,
        _target: &AgentExecutionTarget,
    ) -> AgentAvailabilitySnapshot {
        AgentAvailabilitySnapshot::default()
    }

    async fn check_connection(&self, _target: &AgentExecutionTarget) -> AgentAvailabilitySnapshot {
        AgentAvailabilitySnapshot::default()
    }

    async fn discover_models(
        &self,
        _target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        Ok(Vec::new())
    }

    fn list_available_targets(&self) -> Vec<AgentTargetSummary> {
        Vec::new()
    }
}

#[tokio::test]
async fn app_service_accepts_an_injected_execution_port() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-runtime-injection-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let port: Arc<dyn AgentExecutionPort> = Arc::new(FakeAgentPort);

    let service = AppService::open_with_db_path_and_execution_port(db_path.clone(), port.clone())
        .await
        .expect("open service with fake port");

    assert!(Arc::ptr_eq(&service.agent_execution_port, &port));
    drop(service);
    let _ = std::fs::remove_file(db_path);
}

#[tokio::test]
async fn default_app_services_use_independent_runtime_snapshots() {
    let first_path = std::env::temp_dir().join(format!(
        "assetiweave-runtime-shared-first-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let second_path = std::env::temp_dir().join(format!(
        "assetiweave-runtime-shared-second-{}.sqlite",
        uuid::Uuid::new_v4()
    ));

    let first = AppService::open_with_db_path(first_path.clone())
        .await
        .expect("first service");
    let second = AppService::open_with_db_path(second_path.clone())
        .await
        .expect("second service");

    assert!(!Arc::ptr_eq(&first.runtime, &second.runtime));
    drop(first);
    drop(second);
    let _ = std::fs::remove_file(first_path);
    let _ = std::fs::remove_file(second_path);
}

#[test]
fn runtime_doctor_ignores_unavailable_unrequired_runtimes() {
    let statuses = vec![
        runtime_status(ConversationAdapterRuntimeKind::Node, false, None),
        runtime_status(ConversationAdapterRuntimeKind::Python, true, Some(">=3.10")),
        runtime_status(ConversationAdapterRuntimeKind::Bash, true, None),
    ];

    let (status, message) = conversation_runtime_doctor_summary(&statuses);

    assert_eq!(status, "pass");
    assert!(message.contains("all required conversation plugin runtimes available"));
    assert!(!message.contains("node runtime missing"));
}

#[test]
fn runtime_doctor_warns_for_unavailable_required_runtimes() {
    let statuses = vec![
        runtime_status(ConversationAdapterRuntimeKind::Node, false, Some(">=20")),
        runtime_status(ConversationAdapterRuntimeKind::Python, true, None),
        runtime_status(ConversationAdapterRuntimeKind::Bash, true, None),
    ];

    let (status, message) = conversation_runtime_doctor_summary(&statuses);

    assert_eq!(status, "warn");
    assert!(message.contains("missing required conversation plugin runtimes"));
    assert!(message.contains("node >=20"));
}

fn runtime_status(
    kind: ConversationAdapterRuntimeKind,
    available: bool,
    required_version: Option<&str>,
) -> ConversationAdapterRuntimeStatus {
    ConversationAdapterRuntimeStatus {
        kind,
        program: "runtime".to_string(),
        available,
        version: None,
        required_version: required_version.map(str::to_string),
        error: None,
        hint: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_reports_conversation_adapter_runtime_statuses() {
    let root = std::env::temp_dir().join(format!("assetiweave-doctor-runtime-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create temp dir");
    ::conversations::test_support::copy_builtin_adapter(
        "codex",
        &root
            .join("home")
            .join("conversation-adapters")
            .join("codex"),
    )
    .expect("stage codex adapter fixture");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    // #346: doctor derives runtime requirements from declared/enabled plugins.
    service
        .conversations()
        .set_conversation_adapter_enabled("codex", true)
        .await
        .expect("declare codex plugin enabled");

    let report = service.run_doctor().await.expect("run doctor");
    let checks = report["checks"].as_array().expect("doctor checks");
    let runtime_check = checks
        .iter()
        .find(|check| check["name"] == "conversation_adapter_runtimes")
        .expect("runtime check");
    let details = runtime_check["details"]
        .as_array()
        .expect("runtime details");
    let kinds = details
        .iter()
        .filter_map(|detail| detail["kind"].as_str())
        .collect::<Vec<_>>();
    let node_available = details
        .iter()
        .find(|detail| detail["kind"].as_str() == Some("node"))
        .and_then(|detail| detail["available"].as_bool())
        .unwrap_or(false);
    let node_required_version = details
        .iter()
        .find(|detail| detail["kind"].as_str() == Some("node"))
        .and_then(|detail| detail["required_version"].as_str());

    assert_eq!(
        runtime_check["status"].as_str(),
        Some(if node_available { "pass" } else { "warn" })
    );
    assert_eq!(kinds, vec!["node", "python", "bash"]);
    assert_eq!(node_required_version, Some(">=20"));
    assert!(runtime_check["message"]
        .as_str()
        .expect("runtime message")
        .contains("runtimes available"));

    fs::remove_dir_all(root).ok();
}
