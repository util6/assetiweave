//! Shared unit-test fixtures for `ai_orchestration` capabilities.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use agent_contracts::{
    AgentBindingCandidate, AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, CapabilityProbeState, DriverKind, ExecutionCancellation,
    InferenceStopReason, ModelDescriptor, ProviderCapabilities, ProviderInstanceId, StorageLayout,
    StructuredOutputMode,
};
use asset_core::contracts::agents::NoopMemoryAgentSessionPort;
use asset_core::contracts::{
    NoopConversationSearchPort, NoopSkillInvocationStatsPort, NoopTrackedSkillCatalogPort,
};
use asset_core::db::Database;
use asset_core::runtime::app_settings::canonicalize_settings;
use asset_core::runtime::{KernelRuntime, RuntimeConfig};
use asset_core::tasks::TaskRuntime;
use async_trait::async_trait;
use conversation_search::ConversationSearchService;
use conversations::{ConversationsRuntime, ConversationsService};
use memory::{MemoryReferenceStore, MemoryRuntime, MemoryService};
use skills::{SkillsGenerationLibrary, SkillsRuntime, SkillsService, SkillsSourceRootLookup};

use crate::cli_policy::CliPolicyRegistry;
use crate::engine::CapabilityExecContext;

pub(crate) struct FakePort {
    pub(crate) candidates: Vec<AgentBindingCandidate>,
    pub(crate) responses: Mutex<VecDeque<Result<AgentExecutionResponse, AgentExecutionPortError>>>,
    pub(crate) requests: Mutex<Vec<AgentExecutionRequest>>,
}

impl FakePort {
    pub(crate) fn with_ok_responses(responses: Vec<AgentExecutionResponse>) -> Arc<Self> {
        Self::new(
            vec![ready_candidate("inst-a")],
            responses.into_iter().map(Ok).collect(),
        )
    }

    pub(crate) fn new(
        candidates: Vec<AgentBindingCandidate>,
        responses: Vec<Result<AgentExecutionResponse, AgentExecutionPortError>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            candidates,
            responses: Mutex::new(responses.into()),
            requests: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait]
impl AgentExecutionPort for FakePort {
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        self.requests.lock().expect("lock").push(request);
        self.responses
            .lock()
            .expect("lock")
            .pop_front()
            .expect("unexpected extra execute call")
    }

    async fn list_binding_candidates(&self) -> Vec<AgentBindingCandidate> {
        self.candidates.clone()
    }
}

pub(crate) fn ready_candidate(id: &str) -> AgentBindingCandidate {
    AgentBindingCandidate {
        target_id: id.to_string(),
        provider_instance_id: Some(ProviderInstanceId::parse(id).expect("id")),
        display_name: id.to_string(),
        driver: DriverKind::DirectHttp,
        account_identifier: None,
        storage_layout: StorageLayout::AuthOverlay,
        plan_label: None,
        is_default_for_driver: true,
        quota_summary: None,
        enabled: true,
        available: true,
        connected: true,
        connectivity_status: agent_contracts::ConnectivityStatus::Connected,
        error_code: None,
        error_message: None,
        models_retained: false,
        cooldown_until: None,
        capabilities: ProviderCapabilities {
            supports_text_generation: true,
            supports_ephemeral_session: true,
            supports_stateless_inference: true,
            supports_native_system_instruction: true,
            probe_state: CapabilityProbeState::Confirmed,
            ..ProviderCapabilities::default()
        },
        models: vec![ModelDescriptor::simple("m1", "M1")],
        default_model: Some("m1".to_string()),
    }
}

pub(crate) fn ok_resp(text: &str) -> AgentExecutionResponse {
    AgentExecutionResponse {
        text: text.to_string(),
        resolved_instance_id: Some(ProviderInstanceId::parse("inst-a").expect("id")),
        resolved_agent_id: "inst-a".to_string(),
        protocol: "direct_http".to_string(),
        requested_model: Some("m1".to_string()),
        elapsed_ms: 4,
        replay_text: None,
        usage: None,
        stop_reason: Some(InferenceStopReason::Stop),
        structured_output_mode: Some(StructuredOutputMode::PromptJsonFallback),
    }
}

pub(crate) async fn test_ctx(
    port: Arc<dyn AgentExecutionPort>,
    settings_json: serde_json::Value,
) -> (tempfile::TempDir, CapabilityExecContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("app.db");
    let db =
        asset_core::db::open_migrated_database(&db_path, asset_core::db::DatabasePoolProfile::Cli)
            .await
            .expect("open db");
    let settings = canonicalize_settings(settings_json).expect("settings");
    let kernel = KernelRuntime::new(
        db_path.clone(),
        Database::from_pool(db.pool().clone()),
        port,
        TaskRuntime::new(),
        Arc::new(RuntimeConfig::for_isolated_db(db_path)),
        settings,
    );
    let skills = SkillsService::new(
        Arc::clone(&kernel),
        SkillsRuntime::new(
            dir.path().to_path_buf(),
            skills::TargetCatalog::builtin().expect("builtin target catalog"),
        ),
        Arc::new(NoopSkillInvocationStatsPort),
    );
    let source_roots = Arc::new(SkillsSourceRootLookup::new(skills.clone()));
    let generation_skills = Arc::new(SkillsGenerationLibrary::new(skills.clone()));
    let conversations = ConversationsService::new(
        Arc::clone(&kernel),
        ConversationsRuntime::new(Vec::new()),
        Arc::new(MemoryReferenceStore::new(Arc::clone(&kernel))),
        source_roots.clone(),
        Arc::new(NoopConversationSearchPort),
        Arc::new(NoopTrackedSkillCatalogPort),
    );
    let search = ConversationSearchService::new(Arc::clone(&kernel));
    let memory = MemoryService::new(
        Arc::clone(&kernel),
        MemoryRuntime::new(),
        Arc::new(NoopMemoryAgentSessionPort),
        source_roots,
        generation_skills,
        Arc::new(conversations.clone()),
    );
    let ctx = CapabilityExecContext::new(
        kernel,
        skills,
        conversations,
        search,
        memory,
        Arc::new(CliPolicyRegistry::new()),
        ExecutionCancellation::new(),
    );
    (dir, ctx)
}
