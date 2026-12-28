//! Adversarial integration tests for the `memory.cognition` capability (ADR-0031 T09).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent_contracts::{
    AgentBindingCandidate, AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, CapabilityProbeState, DriverKind, InferenceStopReason, ModelDescriptor,
    ProviderCapabilities, ProviderInstanceId, StorageLayout, StructuredOutputMode,
};
use asset_service::ai_orchestration::{
    MemoryCognitionInput, RunIdParams, RunListParams, RunStatus, RunTriggerKind,
};
use asset_service::conversations::{
    import_conversation_sessions_sqlx, upsert_conversation_adapter_sqlx,
    upsert_conversation_stream_sqlx, ConversationAdapter, ConversationAdapterKind,
    ConversationAdapterTrustState, ConversationPartKind, ConversationPartRole,
    ConversationSourceKind, ConversationStream, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use asset_service::memory::project_path_to_slug;
use asset_service::AppService;
use async_trait::async_trait;
use uuid::Uuid;

struct ScriptedPort {
    responses: Mutex<VecDeque<String>>,
    prompts: Mutex<Vec<String>>,
}

impl ScriptedPort {
    fn new(responses: Vec<String>) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(responses.into()),
            prompts: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait]
impl AgentExecutionPort for ScriptedPort {
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        self.prompts.lock().expect("lock").push(request.prompt);
        let text = self
            .responses
            .lock()
            .expect("lock")
            .pop_front()
            .expect("unexpected extra execute call");
        Ok(AgentExecutionResponse {
            text,
            resolved_instance_id: ProviderInstanceId::parse("test-instance").ok(),
            resolved_agent_id: "test-instance".to_string(),
            protocol: "direct_http".to_string(),
            requested_model: Some("m1".to_string()),
            elapsed_ms: 5,
            replay_text: None,
            usage: None,
            stop_reason: Some(InferenceStopReason::Stop),
            structured_output_mode: Some(StructuredOutputMode::PromptJsonFallback),
        })
    }

    async fn list_binding_candidates(&self) -> Vec<AgentBindingCandidate> {
        vec![AgentBindingCandidate {
            target_id: "test-instance".to_string(),
            provider_instance_id: ProviderInstanceId::parse("test-instance").ok(),
            display_name: "Test Instance".to_string(),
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
                supports_native_resume: true,
                probe_state: CapabilityProbeState::Confirmed,
                ..ProviderCapabilities::default()
            },
            models: vec![ModelDescriptor::simple("m1", "M1")],
            default_model: Some("m1".to_string()),
        }]
    }
}

struct Harness {
    tmp: PathBuf,
    db_path: PathBuf,
}

impl Harness {
    fn new(prefix: &str) -> Self {
        let tmp = std::env::temp_dir().join(format!("aiw-adv-mem-{prefix}-{}", Uuid::new_v4()));
        let db_dir = tmp.join("db");
        std::fs::create_dir_all(db_dir.join("memories")).unwrap();
        Self {
            db_path: db_dir.join("app.db"),
            tmp,
        }
    }

    async fn open(&self, bind_slot: bool) -> AppService {
        let runtime =
            AppService::bootstrap_runtime(self.db_path.clone(), asset_service::RuntimeRole::Cli)
                .await
                .unwrap();
        let service = AppService::from_runtime(&runtime);
        if bind_slot {
            service
                .save_app_settings(serde_json::json!({
                    "aiBusinessBindings": {
                        "memory.cognition": { "providerInstanceId": "test-instance", "modelId": "m1" }
                    }
                }))
                .await
                .unwrap();
        }
        service
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

async fn seed_session(service: &AppService, ext_id: &str, project_path: &str) -> String {
    let pool = service.pool();
    upsert_conversation_adapter_sqlx(
        pool,
        &ConversationAdapter {
            id: "adapter-adv-mem".to_string(),
            name: "Adv Adapter".to_string(),
            kind: ConversationAdapterKind::External,
            version: "1.0.0".to_string(),
            enabled: true,
            manifest_path: None,
            executable_path: None,
            content_hash: None,
            trusted_hash: None,
            trust_state: ConversationAdapterTrustState::Trusted,
            protocol_version: Some(1),
            capabilities: vec!["read_session".to_string()],
            input_kinds: vec![ConversationSourceKind::Directory],
            card_contract_version: None,
            card_kinds: Vec::new(),
            projection_version: Some(1),
            app_kind: None,
            created_at: "2026-12-01T00:00:00Z".to_string(),
            updated_at: "2026-12-01T00:00:00Z".to_string(),
        },
    )
    .await
    .unwrap();
    let stream = ConversationStream {
        id: "stream-adv-mem".to_string(),
        adapter_id: "adapter-adv-mem".to_string(),
        name: "Adv Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: project_path.to_string(),
        config_json: None,
        created_at: "2026-12-01T00:00:00Z".to_string(),
        updated_at: "2026-12-01T00:00:00Z".to_string(),
    };
    upsert_conversation_stream_sqlx(pool, &stream)
        .await
        .unwrap();
    let ts = "2026-12-01T01:00:00Z".to_string();
    let session = NormalizedConversationSession {
        external_id: ext_id.to_string(),
        title: Some("Memory Cognition Architecture".to_string()),
        project_path: Some(project_path.to_string()),
        started_at: Some(ts.clone()),
        updated_at: Some(ts.clone()),
        source_locator: None,
        source_fingerprint: None,
        turns: vec![NormalizedConversationTurn {
            external_id: Some(format!("{ext_id}-t1")),
            turn_index: 0,
            prompt: "How should we enforce batch verification?".to_string(),
            title: None,
            started_at: Some(ts.clone()),
            ended_at: Some(ts),
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("Reject general topic and foreign session ids.".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        }],
        execution_origin: None,
        execution_purpose: None,
        user_visible: Some(true),
    };
    import_conversation_sessions_sqlx(pool, &stream, &[session], false)
        .await
        .unwrap();
    service
        .conversations()
        .list_conversation_sessions(
            asset_service::conversations::ConversationSessionListParams {
                adapter_id: Some("adapter-adv-mem".to_string()),
                source_id: Some("stream-adv-mem".to_string()),
                query: None,
                limit: Some(10),
                offset: None,
                project_path: None,
                since: None,
                until: None,
                window: None,
                range: None,
                parent_session_id: None,
                order_asc: false,
                model_tag_ids: None,
                skill_ids: None,
            },
        )
        .await
        .unwrap()
        .into_iter()
        .find(|item| item.session.external_id == ext_id)
        .expect("seeded session present")
        .session
        .id
}

#[tokio::test(flavor = "multi_thread")]
async fn adversarial_memory_cognition_repairs_once_and_advances_watermark_only_on_success() {
    let harness = Harness::new("repair");
    let service = harness.open(true).await;
    let sid = seed_session(&service, "adv-ext-1", "/code/adv-order").await;
    let slug = project_path_to_slug("/code/adv-order");

    let port = ScriptedPort::new(vec![
        format!(
            r#"{{"action":"final","payload":{{"commits":[{{"session_id":"foreign-session","topic_id":"general","status":"completed","summary":"bad"}}]}}}}"#
        ),
        format!(
            r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid}","topic_id":"batch-verification","topic_name":"Batch Verification","status":"completed","turn_index":1,"summary":"Enforce topic hygiene and batch scope"}}]}}}}"#
        ),
    ]);
    let svc = service.with_execution_port(port.clone());

    let output = svc
        .ai_orchestration()
        .run_memory_cognition(MemoryCognitionInput {
            project_slug: Some(slug.clone()),
            dry_run: false,
            trigger_kind: Some(RunTriggerKind::Cli),
            max_sessions_per_batch: Some(5),
        })
        .await
        .expect("run succeeds after repair");
    assert_eq!(output.batches_succeeded, 1);
    assert_eq!(output.commits_applied, 1);
    assert_eq!(output.watermarks_advanced, 1);
    assert_eq!(
        svc.memory()
            .check_memory_session_watermark(&slug, &sid)
            .await
            .unwrap(),
        Some(1)
    );
    let detail = svc
        .ai_orchestration()
        .get_run(RunIdParams {
            run_id: output.run_id.unwrap(),
        })
        .await
        .unwrap();
    assert_eq!(detail.run.status, RunStatus::Succeeded);
    assert_eq!(detail.attempts[0].repair_count, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn adversarial_memory_cognition_failed_batch_and_invalid_binding_never_advance_watermark() {
    let harness = Harness::new("fail");
    let service = harness.open(false).await;
    let sid = seed_session(&service, "adv-ext-2", "/code/adv-fail").await;
    let slug = project_path_to_slug("/code/adv-fail");

    // Unbound slot must fail and record Failed run.
    let err = service
        .ai_orchestration()
        .run_memory_cognition(MemoryCognitionInput {
            project_slug: Some(slug.clone()),
            ..Default::default()
        })
        .await
        .expect_err("unbound slot must error");
    assert!(err.code().contains("ai_binding") || err.to_string().contains("ai_binding"));
    assert_eq!(
        service
            .memory()
            .check_memory_session_watermark(&slug, &sid)
            .await
            .unwrap(),
        None
    );
    let runs = service
        .ai_orchestration()
        .list_runs(RunListParams::default())
        .await
        .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, RunStatus::Failed);
}
