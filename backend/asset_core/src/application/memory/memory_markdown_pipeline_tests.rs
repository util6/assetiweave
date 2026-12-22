use crate::backend::application::memory::project_path_to_slug;
use crate::backend::application::AppService;
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationSourceKind, ConversationStream,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
};
use agent_contracts::{
    AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest, AgentExecutionResponse,
};
use async_trait::async_trait;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use uuid::Uuid;

fn make_text_turn(ext_id: &str, prompt: &str, bot_text: &str) -> NormalizedConversationTurn {
    let now = chrono::Utc::now();
    let ts = (now - chrono::Duration::hours(2)).to_rfc3339();
    NormalizedConversationTurn {
        external_id: Some(ext_id.to_string()),
        turn_index: 0,
        prompt: prompt.to_string(),
        title: None,
        started_at: Some(ts.clone()),
        ended_at: Some(ts),
        model: None,
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some(bot_text.to_string()),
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
    }
}

fn make_session(
    ext_id: &str,
    title: &str,
    project_path: Option<&str>,
    turns: Vec<NormalizedConversationTurn>,
) -> NormalizedConversationSession {
    let now = chrono::Utc::now();
    let ts = (now - chrono::Duration::hours(2)).to_rfc3339();
    NormalizedConversationSession {
        external_id: ext_id.to_string(),
        title: Some(title.to_string()),
        project_path: project_path.map(|p| p.to_string()),
        started_at: Some(ts.clone()),
        updated_at: Some(ts),
        source_locator: None,
        source_fingerprint: None,
        turns,
        execution_origin: None,
        execution_purpose: None,
        user_visible: Some(true),
    }
}

struct TestPipelineRuntime {
    calls: AtomicUsize,
}

impl TestPipelineRuntime {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl AgentExecutionPort for TestPipelineRuntime {
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let prompt = request.prompt.clone();
        let is_session_1 = prompt.contains("discuss architecture");

        let response = if is_session_1 {
            r#"{
                "action": "commit",
                "topic_id": "storage-engine",
                "topic_name": "Storage Engine Architecture",
                "status": "completed",
                "turn_index": 0,
                "summary": "Completed sqlite storage initialization",
                "unexplored_siblings": [
                    {"turn_index": 0, "summary": "Branch A: evaluate redis cache for distributed cluster"},
                    {"turn_index": 0, "summary": "Branch C: explore zstd compression for payloads"}
                ]
            }"#
            .to_string()
        } else {
            r#"{
                "action": "commit",
                "topic_id": "storage-engine",
                "topic_name": "Storage Engine Architecture",
                "status": "completed",
                "turn_index": 0,
                "summary": "Resolved redis cache and completed integration",
                "unexplored_siblings": [
                    {"turn_index": 0, "summary": "Branch D: metrics collection"}
                ]
            }"#
            .to_string()
        };

        Ok(AgentExecutionResponse {
            text: response,
            resolved_instance_id: request.target.provider_instance_id.clone(),
            resolved_agent_id: request
                .target
                .preferred_target_id()
                .unwrap_or("memory-generation")
                .to_string(),
            protocol: "acp".to_string(),
            requested_model: request.target.model,
            elapsed_ms: 1,
            replay_text: None,
            usage: None,
        })
    }

    /// The double replaces the whole port, so it must also advertise a capability snapshot
    /// the `memory.cognition` gate can admit. A port that lists nothing is read as "binding
    /// needs repair", never as "anything goes".
    async fn list_binding_candidates(&self) -> Vec<agent_contracts::AgentBindingCandidate> {
        vec![agent_contracts::AgentBindingCandidate {
            target_id: "test-instance".to_string(),
            provider_instance_id: agent_contracts::ProviderInstanceId::parse("test-instance").ok(),
            display_name: "Test Instance".to_string(),
            driver: agent_contracts::DriverKind::GenericAcp,
            account_identifier: None,
            storage_layout: agent_contracts::StorageLayout::AuthOverlay,
            plan_label: None,
            is_default_for_driver: false,
            quota_summary: None,
            enabled: true,
            available: true,
            connected: true,
            connectivity_status: agent_contracts::ConnectivityStatus::Connected,
            error_code: None,
            error_message: None,
            models_retained: false,
            cooldown_until: None,
            capabilities: agent_contracts::ProviderCapabilities {
                supports_text_generation: true,
                supports_ephemeral_session: true,
                supports_native_resume: true,
                supports_mcp_tools: true,
                probe_state: agent_contracts::CapabilityProbeState::Confirmed,
                ..agent_contracts::ProviderCapabilities::default()
            },
            models: Vec::new(),
            default_model: None,
        }]
    }
}

async fn setup_pipeline_fixture() -> (AppService, std::path::PathBuf, std::path::PathBuf) {
    let base = std::env::temp_dir().join(format!("assetiweave-pipe-{}", Uuid::new_v4()));
    let db_dir = base.join("db");
    // 记忆根目录由运行时锚定在数据库同级目录，不再另建兄弟目录。
    let mem_dir = db_dir.join("memories");
    std::fs::create_dir_all(&db_dir).unwrap();
    std::fs::create_dir_all(&mem_dir).unwrap();

    let service = AppService::open_with_db_path(db_dir.join("app.db"))
        .await
        .unwrap();
    // The memory-cognition chain reads its binding from app settings; an unbound slot stops
    // the pipeline instead of silently picking an engine.
    service
        .save_app_settings(serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "test-instance", "modelId": null }
            }
        }))
        .await
        .expect("bind memory.cognition for the pipeline fixture");
    (service, base, mem_dir)
}

#[tokio::test(flavor = "multi_thread")]
async fn test_end_to_end_full_memory_pipeline_and_leaf_ablation() {
    let (service, root_base, _mem_dir) = setup_pipeline_fixture().await;
    let pool = service.pool();
    let _tenant_id = "default";
    let storage = service.memory_storage();

    let adapter = ConversationAdapter {
        id: "adapter-pipe-1".to_string(),
        name: "Test Adapter".to_string(),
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
        created_at: "2026-10-21T10:00:00Z".to_string(),
        updated_at: "2026-10-21T10:00:00Z".to_string(),
    };
    let source = ConversationStream {
        id: "source-pipe-1".to_string(),
        adapter_id: "adapter-pipe-1".to_string(),
        name: "Test Pipe Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/code/pipe-proj".to_string(),
        config_json: None,
        created_at: "2026-10-21T10:00:00Z".to_string(),
        updated_at: "2026-10-21T10:00:00Z".to_string(),
    };

    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    let sess1 = make_session(
        "sess-pipe-001",
        "Pipeline Initial Architecture",
        Some("/code/pipe-proj"),
        vec![make_text_turn(
            "turn-1",
            "discuss architecture and redis cache",
            "Initial architecture discussed",
        )],
    );

    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        std::slice::from_ref(&sess1),
        false,
    )
    .await
    .unwrap();

    let agent = Arc::new(TestPipelineRuntime::new());

    // --- Phase 1: Round 1 Execution ---
    let report1 = service
        .run_memory_full_pipeline(Some(agent.as_ref()), Some(&storage))
        .await
        .expect("run full pipeline round 1");

    assert_eq!(report1.session_report.processed_count, 1);
    assert_eq!(report1.session_report.skipped_count, 0);
    assert_eq!(agent.calls.load(Ordering::SeqCst), 1);

    // Verify Project file generated
    let proj_slug = project_path_to_slug("/code/pipe-proj");
    let proj_file = format!("projects/{proj_slug}.md");
    let proj_content = storage
        .read_markdown(&proj_file)
        .unwrap()
        .expect("project markdown must exist");
    assert!(proj_content.contains("Branch A: evaluate redis cache"));
    assert!(proj_content.contains("Branch C: explore zstd compression"));

    // Verify recent/latest.md is NOT written on disk, while last_sync.json and read-time slicing work
    assert!(
        storage.read_markdown("recent/latest.md").unwrap().is_none(),
        "commit must not write static recent/latest.md"
    );
    let last_sync = storage
        .read_last_sync()
        .unwrap()
        .expect("last_sync.json must exist after commit");
    assert!(!last_sync.nodes.is_empty());

    let (recent_view, recent_md) = service
        .query_recent_memory_markdown_and_snapshot_with_storage(
            crate::backend::application::MemoryRecentQueryParams {
                all: true,
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();
    assert_eq!(
        recent_view.status,
        crate::backend::domain::memory::RecentMemoryStatus::Ready
    );
    assert!(recent_md.contains("Branch A: evaluate redis cache"));

    // Verify global memory generated
    assert!(report1.global_report.updated);
    let global_mem = storage
        .read_markdown("MEMORY.md")
        .unwrap()
        .expect("MEMORY.md must exist");
    assert!(global_mem.contains("全局长期记忆"));

    // --- Phase 2: Incremental Session with Topic Evolution ---
    let mut sess2 = make_session(
        "sess-pipe-002",
        "Pipeline Branch Resolution",
        Some("/code/pipe-proj"),
        vec![make_text_turn(
            "turn-2",
            "resolve redis cache and metrics",
            "Redis integration complete",
        )],
    );
    let ts_sess2 = (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
    sess2.updated_at = Some(ts_sess2);

    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        &[sess1.clone(), sess2.clone()],
        false,
    )
    .await
    .unwrap();

    let report2 = service
        .run_memory_full_pipeline(Some(agent.as_ref()), Some(&storage))
        .await
        .expect("run full pipeline round 2");

    assert_eq!(report2.session_report.processed_count, 1); // Only sess-2 processed
    assert_eq!(report2.session_report.skipped_count, 1); // sess-1 skipped via watermark!

    let updated_proj = storage.read_markdown(&proj_file).unwrap().unwrap();
    assert!(updated_proj.contains("Branch D: metrics collection"));

    // --- Phase 3: Idempotent Run without changes ---
    let report3 = service
        .run_memory_full_pipeline(Some(agent.as_ref()), Some(&storage))
        .await
        .expect("run full pipeline round 3");

    assert_eq!(report3.session_report.processed_count, 0);
    assert_eq!(report3.session_report.skipped_count, 2);
    assert_eq!(
        agent.calls.load(Ordering::SeqCst),
        2,
        "Agent not called when all watermarks match"
    );

    drop(service);
    std::fs::remove_dir_all(root_base).ok();
}
