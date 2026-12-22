use super::*;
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
use std::sync::Mutex;
use uuid::Uuid;

struct MockBranchAgentRuntime {
    call_count: AtomicUsize,
    prompts_received: Mutex<Vec<String>>,
    responses: Mutex<Vec<AppResult<String>>>,
}

impl MockBranchAgentRuntime {
    fn new(responses: Vec<AppResult<String>>) -> Self {
        Self {
            call_count: AtomicUsize::new(0),
            prompts_received: Mutex::new(Vec::new()),
            responses: Mutex::new(responses),
        }
    }

    fn calls(&self) -> usize {
        self.call_count.load(Ordering::SeqCst)
    }

    fn prompts(&self) -> Vec<String> {
        self.prompts_received.lock().unwrap().clone()
    }
}

#[async_trait]
impl AgentExecutionPort for MockBranchAgentRuntime {
    /// Advertises one capable instance so the memory gates can admit the bound instance. A
    /// port that lists nothing is read as "binding needs repair", never as "anything goes".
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
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        self.call_count.fetch_add(1, Ordering::SeqCst);
        self.prompts_received
            .lock()
            .unwrap()
            .push(request.prompt.clone());
        let res = {
            let mut list = self.responses.lock().unwrap();
            if list.is_empty() {
                Ok(r#"{
                    "action": "commit",
                    "topic_id": "default-topic",
                    "status": "completed",
                    "turn_index": 0,
                    "summary": "Default mock commit"
                }"#
                .to_string())
            } else {
                list.remove(0)
            }
        };

        match res {
            Ok(text) => Ok(AgentExecutionResponse {
                text,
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
            }),
            Err(err) => Err(AgentExecutionPortError::ExecutionFailed {
                code: "mock_error".to_string(),
                message: err.to_string(),
                retryable: false,
            }),
        }
    }
}

async fn setup_fixture_service(
    test_name: &str,
) -> (AppService, std::path::PathBuf, std::path::PathBuf) {
    let base = std::env::temp_dir().join(format!(
        "assetiweave-branch-{}-{}",
        test_name,
        Uuid::new_v4()
    ));
    let db_dir = base.join("db");
    // 记忆根目录由运行时锚定在数据库同级目录，不再另建兄弟目录。
    let mem_dir = db_dir.join("memories");
    std::fs::create_dir_all(&db_dir).expect("create db dir");
    std::fs::create_dir_all(&mem_dir).expect("create mem dir");

    let service = AppService::open_with_db_path(db_dir.join("app.db"))
        .await
        .expect("open test service");
    // The memory chains read their binding from app settings; an unbound slot stops the
    // pipeline instead of silently picking an engine (#407).
    service
        .save_app_settings(serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "test-instance", "modelId": null },
                "memory.recall": { "providerInstanceId": "test-instance", "modelId": null }
            }
        }))
        .await
        .expect("bind the memory slots for this fixture");
    (service, base, mem_dir)
}

fn create_test_session(
    ext_id: &str,
    timestamp: &str,
    project_path: Option<&str>,
    turns: Vec<NormalizedConversationTurn>,
) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: ext_id.to_string(),
        title: Some(format!("Test Session {}", ext_id)),
        project_path: project_path.map(|s| s.to_string()),
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some(format!("fixture://{}", ext_id)),
        source_fingerprint: Some(format!("fp-{}", ext_id)),
        turns,
        user_visible: Some(true),
        ..Default::default()
    }
}

fn make_qa_turn(idx: u32, q: &str, a: &str) -> NormalizedConversationTurn {
    let now = chrono::Utc::now();
    let ts = (now - chrono::Duration::hours(2)).to_rfc3339();
    NormalizedConversationTurn {
        external_id: Some(format!("turn-{idx}")),
        turn_index: idx as i64,
        prompt: q.to_string(),
        title: None,
        started_at: Some(ts.clone()),
        ended_at: Some(ts),
        model: None,
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some(a.to_string()),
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

async fn insert_adapter_and_source(
    service: &AppService,
    adapter_id: &str,
    source_id: &str,
) -> ConversationStream {
    let pool = service.pool();
    let _tenant_id = "default";

    let adapter = ConversationAdapter {
        id: adapter_id.to_string(),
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
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "Test Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/code/proj-test".to_string(),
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
    source
}

#[tokio::test(flavor = "multi_thread")]
async fn test_oldest_first_sorting_order_workflow() {
    let (service, root_base, _mem_dir) = setup_fixture_service("oldest-first").await;
    let pool = service.pool();
    let _tenant_id = "default";
    let storage = service.memory_storage();
    let source = insert_adapter_and_source(&service, "ad-order", "src-order").await;

    // Create 3 sessions with distinct timestamps: t1 (oldest) < t2 (middle) < t3 (newest)
    let now = chrono::Utc::now();
    let t1 = (now - chrono::Duration::hours(10)).to_rfc3339();
    let t2 = (now - chrono::Duration::hours(5)).to_rfc3339();
    let t3 = (now - chrono::Duration::hours(1)).to_rfc3339();

    let sess1 = create_test_session(
        "sess-old-001",
        &t1,
        Some("/code/proj-order"),
        vec![make_qa_turn(0, "question 1", "answer 1")],
    );
    let sess2 = create_test_session(
        "sess-mid-002",
        &t2,
        Some("/code/proj-order"),
        vec![make_qa_turn(0, "question 2", "answer 2")],
    );
    let sess3 = create_test_session(
        "sess-new-003",
        &t3,
        Some("/code/proj-order"),
        vec![make_qa_turn(0, "question 3", "answer 3")],
    );

    // Import into DB in REVERSE chronological order (newest first, then oldest, then mid)
    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        &[sess3.clone(), sess1.clone(), sess2.clone()],
        false,
    )
    .await
    .unwrap();

    let runtime = MockBranchAgentRuntime::new(vec![
        Ok(r#"{
            "action": "commit",
            "topic_id": "order-topic",
            "status": "completed",
            "turn_index": 0,
            "summary": "Processed session 1"
        }"#
        .to_string()),
        Ok(r#"{
            "action": "commit",
            "topic_id": "order-topic",
            "status": "completed",
            "turn_index": 0,
            "summary": "Processed session 2"
        }"#
        .to_string()),
        Ok(r#"{
            "action": "commit",
            "topic_id": "order-topic",
            "status": "completed",
            "turn_index": 0,
            "summary": "Processed session 3"
        }"#
        .to_string()),
    ]);

    let report = service
        .run_session_branch_workflow_at(Some(&runtime), Some(&storage), now)
        .await
        .unwrap();

    assert_eq!(report.processed_count, 3);
    assert_eq!(report.skipped_count, 0);
    assert_eq!(runtime.calls(), 3);

    // Verify chronological execution order from prompts received
    let prompts = runtime.prompts();
    assert_eq!(prompts.len(), 3);
    assert!(
        prompts[0].contains("question 1"),
        "First prompt must be oldest session (sess-old-001)"
    );
    assert!(
        prompts[1].contains("question 2"),
        "Second prompt must be middle session (sess-mid-002)"
    );
    assert!(
        prompts[2].contains("question 3"),
        "Third prompt must be newest session (sess-new-003)"
    );

    drop(service);
    std::fs::remove_dir_all(root_base).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_watermark_match_zero_llm_calls_short_circuit() {
    let (service, root_base, _mem_dir) = setup_fixture_service("watermark-zero-llm").await;
    let pool = service.pool();
    let _tenant_id = "default";
    let storage = service.memory_storage();
    let source = insert_adapter_and_source(&service, "ad-wm", "src-wm").await;

    let now = chrono::Utc::now();
    let ts = (now - chrono::Duration::hours(2)).to_rfc3339();

    let sess = create_test_session(
        "sess-wm-001",
        &ts,
        Some("/code/proj-wm"),
        vec![
            make_qa_turn(0, "question 0", "answer 0"),
            make_qa_turn(1, "question 1", "answer 1"),
        ],
    );

    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        std::slice::from_ref(&sess),
        false,
    )
    .await
    .unwrap();

    let proj_slug = project_path_to_slug("/code/proj-wm");
    let db_session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            pool,
            crate::backend::domain::ConversationRecordKind::Session,
            "sess-wm-001",
        )
        .await
        .unwrap();

    // Manually record watermark turn = 2 in .state/projects/<slug>.json
    service
        .advance_memory_session_watermark_in(&proj_slug, &db_session_id, 2, &storage)
        .await
        .unwrap();

    // Mock agent with 0 responses: if it is called, it would error or increment call count
    let runtime = MockBranchAgentRuntime::new(Vec::new());

    let report = service
        .run_session_branch_workflow_at(Some(&runtime), Some(&storage), now)
        .await
        .unwrap();

    // Must be skipped with 0 LLM calls!
    assert_eq!(report.scanned_count, 1);
    assert_eq!(report.processed_count, 0);
    assert_eq!(report.skipped_count, 1);
    assert_eq!(
        runtime.calls(),
        0,
        "Watermark match MUST result in 0 LLM calls!"
    );

    drop(service);
    std::fs::remove_dir_all(root_base).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_zero_sessions_markdown_and_zero_sqlite_watermarks() {
    let (service, root_base, _mem_dir) = setup_fixture_service("zero-sessions-md").await;
    let pool = service.pool();
    let _tenant_id = "default";
    let storage = service.memory_storage();
    let source = insert_adapter_and_source(&service, "ad-zero", "src-zero").await;

    let now = chrono::Utc::now();
    let ts = (now - chrono::Duration::hours(2)).to_rfc3339();

    let sess = create_test_session(
        "sess-zero-001",
        &ts,
        Some("/code/proj-zero"),
        vec![make_qa_turn(0, "implement zero sessions md", "done")],
    );

    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        std::slice::from_ref(&sess),
        false,
    )
    .await
    .unwrap();

    let runtime = MockBranchAgentRuntime::new(vec![Ok(r#"{
        "action": "commit",
        "topic_id": "zero-sessions",
        "topic_name": "Zero Sessions Architecture",
        "status": "completed",
        "turn_index": 0,
        "summary": "Eliminated sessions/*.md entirely",
        "unexplored_siblings": [
            {"turn_index": 0, "summary": "Verify multi-tree branching"}
        ]
    }"#
    .to_string())]);

    let report = service
        .run_session_branch_workflow_at(Some(&runtime), Some(&storage), now)
        .await
        .unwrap();

    assert_eq!(report.processed_count, 1);
    assert_eq!(runtime.calls(), 1);

    // 1. Verify ZERO sessions/*.md generated
    let sessions_dir = storage.sessions_dir();
    if sessions_dir.exists() {
        let entries: Vec<_> = std::fs::read_dir(&sessions_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert!(
            entries.is_empty(),
            "sessions/ directory must NOT contain any files"
        );
    }

    // 2. Verify memory_session_watermarks table is dropped (watermarks are single-track in .state/)
    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'memory_session_watermarks')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(
        !table_exists,
        "memory_session_watermarks table must be dropped"
    );

    // 3. Verify .state/projects/<slug>.json contains watermark and topic tree
    let proj_slug = project_path_to_slug("/code/proj-zero");
    let db_session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            pool,
            crate::backend::domain::ConversationRecordKind::Session,
            "sess-zero-001",
        )
        .await
        .unwrap();
    let state = service
        .get_project_memory_state_in(&proj_slug, &storage)
        .await
        .unwrap()
        .expect("Project state must exist");
    assert_eq!(state.get_watermark(&db_session_id), Some(1));
    assert!(state.topic_trees.contains_key("zero-sessions"));

    // 4. Verify projects/<slug>.md is projected
    let proj_md = storage
        .read_markdown(format!("projects/{proj_slug}.md"))
        .unwrap()
        .expect("projects/<slug>.md must exist");
    assert!(proj_md.contains("Zero Sessions Architecture"));
    assert!(proj_md.contains("Eliminated sessions/*.md entirely"));

    drop(service);
    std::fs::remove_dir_all(root_base).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_empty_qa_turns_session_advances_watermark_without_llm() {
    let (service, root_base, _mem_dir) = setup_fixture_service("empty-turns").await;
    let pool = service.pool();
    let _tenant_id = "default";
    let storage = service.memory_storage();
    let source = insert_adapter_and_source(&service, "ad-empty", "src-empty").await;

    let now = chrono::Utc::now();
    let ts = (now - chrono::Duration::hours(2)).to_rfc3339();

    // Session with NO turns
    let sess = create_test_session("sess-empty-001", &ts, Some("/code/proj-empty"), Vec::new());

    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        std::slice::from_ref(&sess),
        false,
    )
    .await
    .unwrap();

    let runtime = MockBranchAgentRuntime::new(Vec::new());

    let report = service
        .run_session_branch_workflow_at(Some(&runtime), Some(&storage), now)
        .await
        .unwrap();

    assert_eq!(report.scanned_count, 1);
    assert_eq!(report.processed_count, 0);
    assert_eq!(report.skipped_count, 1);
    assert_eq!(runtime.calls(), 0, "No QA turns means 0 LLM calls");

    // Watermark advanced to 0 in global watermarks.json ledger
    let db_session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            pool,
            crate::backend::domain::ConversationRecordKind::Session,
            "sess-empty-001",
        )
        .await
        .unwrap();
    let short_id = crate::backend::domain::conversation_id_fragment(&db_session_id);
    let ledger = storage.load_or_migrate_watermarks().unwrap();
    assert_eq!(
        ledger.to_turn_index().get(&db_session_id).copied(),
        Some(0),
        "Watermark must be recorded under full session_id in watermarks.json"
    );
    assert_eq!(
        ledger.get_watermark(&short_id),
        Some(0),
        "Short ID lookup must remain compatible"
    );

    drop(service);
    std::fs::remove_dir_all(root_base).ok();
}
