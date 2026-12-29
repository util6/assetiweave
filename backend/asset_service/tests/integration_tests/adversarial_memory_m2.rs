//! Adversarial integration tests for the `memory.cognition` capability (ADR-0031 T09 / M1 T04).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_contracts::{
    AgentBindingCandidate, AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, CapabilityProbeState, DriverKind, InferenceStopReason, ModelDescriptor,
    ProviderCapabilities, ProviderInstanceId, StorageLayout, StructuredOutputMode,
};
use asset_service::ai_orchestration::{
    MemoryCognitionInput, RunIdParams, RunListParams, RunStatus, RunTriggerKind,
};
use asset_service::conversations::{
    import_conversation_sessions_sqlx, parse_canonical_session_id_parts,
    upsert_conversation_adapter_sqlx, upsert_conversation_stream_sqlx, ConversationAdapter,
    ConversationAdapterKind, ConversationAdapterTrustState, ConversationPartKind,
    ConversationPartRole, ConversationSourceKind, ConversationStream, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use asset_service::memory::{
    project_path_to_slug, MemoryNodeKind, MemoryNodeTodo, MemoryScope, MemoryScopeRebuildParams,
    MemoryTreeNode, NodeStatus, TodoVerdict, TopicTree,
};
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

async fn seed_session_with_turns(
    service: &AppService,
    ext_id: &str,
    project_path: &str,
    turn_count: usize,
) -> String {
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
    let turns = (0..turn_count)
        .map(|idx| NormalizedConversationTurn {
            external_id: Some(format!("{ext_id}-t{}", idx + 1)),
            turn_index: idx as i64,
            prompt: format!("Prompt for step {}", idx + 1),
            title: None,
            started_at: Some(ts.clone()),
            ended_at: Some(ts.clone()),
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some(format!("Outcome for step {}", idx + 1)),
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
        })
        .collect();
    let session = NormalizedConversationSession {
        external_id: ext_id.to_string(),
        title: Some("Memory Cognition Architecture".to_string()),
        project_path: Some(project_path.to_string()),
        started_at: Some(ts.clone()),
        updated_at: Some(ts),
        source_locator: None,
        source_fingerprint: None,
        turns,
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
                limit: Some(20),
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

async fn seed_session(service: &AppService, ext_id: &str, project_path: &str) -> String {
    seed_session_with_turns(service, ext_id, project_path, 1).await
}

#[tokio::test(flavor = "multi_thread")]
async fn adversarial_memory_cognition_repairs_once_and_advances_watermark_only_on_success() {
    let harness = Harness::new("repair");
    let service = harness.open(true).await;
    let sid = seed_session(&service, "adv-ext-1", "/code/adv-order").await;
    let slug = project_path_to_slug("/code/adv-order");

    let port = ScriptedPort::new(vec![
        r#"{"action":"final","payload":{"commits":[{"session_id":"foreign-session","topic_id":"general","status":"completed","summary":"bad"}]}}"#.to_string(),
        format!(
            r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid}","topic_id":"batch-verification","topic_name":"Batch Verification","kind":"task","status":"completed","turn_index":1,"summary":"Enforce topic hygiene and batch scope"}}]}}}}"#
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
            no_sync: true,
            ..Default::default()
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

    let err = service
        .ai_orchestration()
        .run_memory_cognition(MemoryCognitionInput {
            project_slug: Some(slug.clone()),
            no_sync: true,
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

#[tokio::test(flavor = "multi_thread")]
async fn adversarial_memory_cognition_preloads_l1_skills_tree_and_splits_35_turn_session_windows() {
    let harness = Harness::new("window");
    let service = harness.open(true).await;
    let sid = seed_session_with_turns(&service, "adv-win-35", "/code/adv-window", 35).await;
    let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(&sid);
    let slug = project_path_to_slug("/code/adv-window");

    // Seed an existing active unexplored node in the project tree.
    let mut state = asset_service::memory::ProjectMemoryState::new(&slug);
    let mut tree = TopicTree::new("legacy-topic", "既有主题");
    tree.description = Some("旧版待收口事项".to_string());
    tree.insert_node(
        MemoryTreeNode {
            id: "seed0001#T1".to_string(),
            parent_id: None,
            topic_id: "legacy-topic".to_string(),
            summary: "旧版遗留的并发锁排查任务".to_string(),
            status: NodeStatus::Unexplored,
            source_session_id: "seed0001".to_string(),
            turn_index: 1,
            turn_started_at: Some("2026-11-30T10:00:00Z".to_string()),
            kind: Some(MemoryNodeKind::Task),
            context: Some("切换 WAL 之前留下的排查项".to_string()),
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: Some(MemoryNodeTodo {
                why_pending: "等待长会话完成".to_string(),
                next_step: "复核锁超时日志".to_string(),
                verdict: TodoVerdict::Unverified,
                reality_note: None,
                checked_at: None,
                checked_git_head: None,
            }),
            created_at: "2026-11-30T10:00:00Z".to_string(),
            updated_at: "2026-11-30T10:00:00Z".to_string(),
        },
        true,
    );
    state.topic_trees.insert("legacy-topic".to_string(), tree);
    service
        .memory()
        .memory_storage()
        .write_project_state_atomic(&slug, &state)
        .unwrap();

    // Seed an `implement-spec` skill invocation for the 35-turn session.
    let (head, _) = parse_canonical_session_id_parts(&sid).expect("canonical sid");
    sqlx::query(
        "INSERT INTO conversation_skill_invocations \
         (session_id, turn_index, occurrence_index, char_start, char_end, skill_slug, syntax_kind, raw_token, raw_skill_path) \
         VALUES (?1, 0, 0, 0, 15, 'implement-spec', 'slash', '/implement-spec', NULL)",
    )
    .bind(head.as_slice())
    .execute(service.pool())
    .await
    .unwrap();

    let port = ScriptedPort::new(vec![
        // Window 1 [1..=20]: completes milestone & attaches [流程待收口] unexplored child.
        format!(
            r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid}","topic_id":"wal-migration","topic_name":"WAL 迁移与评审","topic_description":"完成数据库迁移与后续评审","kind":"task","status":"completed","turn_index":20,"summary":"完成前二十轮 WAL 迁移主干实现","detail":"覆盖核心读写连接池改造","unexplored_branches":[{{"turn_index":20,"kind":"task","summary":"为 WAL 迁移实现补齐 code-review 评审收口","context":"[流程待收口] 已运行 implement-spec 尚未评审","why_pending":"本窗口未检索到对应评审会话","next_step":"运行 /code-review 审查 diff"}}]}}]}}}}"#
        ),
        // Window 2 [21..=35]: closes both the spawned follow-up and the seeded legacy node via node_updates!
        format!(
            r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid}","topic_id":"wal-migration","parent_node_id":"{short_id}#T20","kind":"decision","status":"completed","turn_index":35,"summary":"完成剩余轮次评审并确认保留 WAL 方案","detail":"压测无阻塞"}}],"node_updates":[{{"node_id":"{short_id}#T20.1","new_status":"completed","status_reason":"后半窗口已完成代码评审","resolved_by_session_id":"{sid}"}},{{"node_id":"seed0001#T1","new_status":"dismissed","status_reason":"已被 WAL 迁移取代"}}]}}}}"#
        ),
    ]);
    let svc = service.with_execution_port(port.clone());

    let preview = svc
        .ai_orchestration()
        .run_memory_cognition(MemoryCognitionInput {
            project_slug: Some(slug.clone()),
            dry_run: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(preview.batches_planned, 2);
    assert_eq!(preview.previews[0].window_start_turn, Some(1));
    assert_eq!(preview.previews[0].window_end_turn, Some(20));
    assert_eq!(preview.previews[1].window_start_turn, Some(21));
    assert_eq!(preview.previews[1].window_end_turn, Some(35));

    let out = svc
        .ai_orchestration()
        .run_memory_cognition(MemoryCognitionInput {
            project_slug: Some(slug.clone()),
            no_sync: true,
            ..Default::default()
        })
        .await
        .expect("windowed run succeeds");
    assert_eq!(out.batches_succeeded, 2);
    assert_eq!(out.commits_applied, 2);
    assert_eq!(out.node_updates_applied, 2);
    assert_eq!(out.watermarks_advanced, 2);

    // Inspect preloaded prompts sent to ScriptedPort.
    let prompts = port.prompts.lock().expect("lock").clone();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("implement-spec"));
    assert!(prompts[0].contains("seed0001#T1"));
    assert!(prompts[0].contains("Prompt for step 1"));
    assert!(prompts[0].contains("Prompt for step 20"));
    assert!(!prompts[0].contains("Prompt for step 21"));
    assert!(prompts[1].contains("window=[21..=35]"));
    assert!(prompts[1].contains(&format!("{short_id}#T20.1")));
    assert!(prompts[1].contains("Prompt for step 21"));
    assert!(prompts[1].contains("Prompt for step 35"));

    // Final watermark is 35 and aggregated last_sync.json includes nodes from BOTH windows.
    assert_eq!(
        svc.memory()
            .check_memory_session_watermark(&slug, &sid)
            .await
            .unwrap(),
        Some(35)
    );
    let last_sync = svc.memory().get_memory_last_sync().await.unwrap().unwrap();
    let synced_ids: Vec<&str> = last_sync.nodes.iter().map(|n| n.node_id.as_str()).collect();
    assert!(synced_ids.contains(&format!("{short_id}#T20").as_str()));
    assert!(synced_ids.contains(&format!("{short_id}#T35").as_str()));
    assert!(synced_ids.contains(&"seed0001#T1"));

    // Window 1 milestone stays completed and its spawned follow-up is now completed by window 2.
    let final_state = svc
        .memory()
        .get_project_memory_state(&slug)
        .await
        .unwrap()
        .unwrap();
    let wal_tree = final_state.topic_trees.get("wal-migration").unwrap();
    assert_eq!(
        wal_tree.nodes[&format!("{short_id}#T20.1")]
            .parent_id
            .as_deref(),
        Some(format!("{short_id}#T20").as_str())
    );
    assert_eq!(
        wal_tree.nodes[&format!("{short_id}#T20.1")].status,
        NodeStatus::Completed
    );
    assert_eq!(
        final_state.topic_trees["legacy-topic"].nodes["seed0001#T1"].status,
        NodeStatus::Dismissed
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn adversarial_memory_cognition_single_window_failure_stops_watermark_at_window_end() {
    let harness = Harness::new("win-partial");
    let service = harness.open(true).await;
    let sid = seed_session_with_turns(&service, "adv-win-part", "/code/adv-win-part", 35).await;
    let slug = project_path_to_slug("/code/adv-win-part");

    let port = ScriptedPort::new(vec![
        // Window 1 [1..=20] succeeds
        format!(
            r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid}","topic_id":"win-part","topic_name":"分段推进测试","kind":"task","status":"completed","turn_index":20,"summary":"完成前二十轮分段提炼测试验证"}}]}}}}"#
        ),
        // Window 2 [21..=35] fails twice
        r#"{"action":"final","payload":{"commits":[{"session_id":"bad","topic_id":"general","status":"completed","summary":"bad"}]}}"#.to_string(),
        r#"{"action":"final","payload":{"commits":[{"session_id":"bad","topic_id":"general","status":"completed","summary":"still bad"}]}}"#.to_string(),
    ]);
    let svc = service.with_execution_port(port);
    let out = svc
        .ai_orchestration()
        .run_memory_cognition(MemoryCognitionInput {
            project_slug: Some(slug.clone()),
            no_sync: true,
            ..Default::default()
        })
        .await
        .expect("returns summary");
    assert_eq!(out.batches_succeeded, 1);
    assert_eq!(out.batches_failed, 1);
    // Critical invariant: watermark stops at 20, never jumps prematurely to 35!
    assert_eq!(
        svc.memory()
            .check_memory_session_watermark(&slug, &sid)
            .await
            .unwrap(),
        Some(20)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn adversarial_memory_cognition_manual_rebuild_ignores_disabled_generation_flag() {
    let harness = Harness::new("manual-rebuild");
    let service = harness.open(true).await;
    service
        .save_app_settings(serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "test-instance", "modelId": "m1" }
            },
            "memory": {
                "generationEnabled": false
            }
        }))
        .await
        .unwrap();
    let sid = seed_session(&service, "adv-manual-1", "/code/adv-manual").await;
    let slug = project_path_to_slug("/code/adv-manual");

    let port = ScriptedPort::new(vec![format!(
        r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid}","topic_id":"manual-trigger","topic_name":"手动触发验证","kind":"task","status":"completed","turn_index":1,"summary":"关闭旧开关后手动重建仍正常执行并落盘"}}]}}}}"#
    )]);
    let svc = service.with_execution_port(port);

    let rebuild = svc
        .ai_orchestration()
        .rebuild_memory_scope(MemoryScopeRebuildParams {
            scope: MemoryScope {
                project_path: Some("/code/adv-manual".to_string()),
                ..Default::default()
            },
            target: None,
            project_path: None,
            project_slug: None,
            reason: None,
            force: false,
            no_sync: None,
        })
        .await
        .expect("manual rebuild accepted");
    assert!(rebuild.accepted);
    assert_eq!(rebuild.scheduled_task_ids.len(), 1);
    let task_id = &rebuild.scheduled_task_ids[0];

    // Wait up to 10s for the TaskPipeline task to reach terminal state.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(snap) = svc.kernel().task_runtime().get(task_id) {
            if !snap.state.is_active() {
                assert_eq!(
                    snap.state,
                    asset_core::tasks::TaskState::Succeeded,
                    "unexpected task state: {:?}",
                    snap.state
                );
                break;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for memory cognition task"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    assert_eq!(
        svc.memory()
            .check_memory_session_watermark(&slug, &sid)
            .await
            .unwrap(),
        Some(1)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn adversarial_memory_cognition_first_window_failure_blocks_later_window_watermark() {
    let harness = Harness::new("win1-fail");
    let service = harness.open(true).await;
    let sid = seed_session_with_turns(&service, "adv-win1-fail", "/code/adv-win1-fail", 35).await;
    let slug = project_path_to_slug("/code/adv-win1-fail");

    let port = ScriptedPort::new(vec![
        // Window 1 [1..=20] fails twice; Window 2 must NOT be executed.
        r#"{"action":"final","payload":{"commits":[{"session_id":"bad","topic_id":"general","status":"completed","summary":"bad"}]}}"#.to_string(),
        r#"{"action":"final","payload":{"commits":[{"session_id":"bad","topic_id":"general","status":"completed","summary":"still bad"}]}}"#.to_string(),
    ]);
    let svc = service.with_execution_port(port.clone());
    let out = svc
        .ai_orchestration()
        .run_memory_cognition(MemoryCognitionInput {
            project_slug: Some(slug.clone()),
            no_sync: true,
            ..Default::default()
        })
        .await
        .expect("returns summary");
    assert_eq!(out.batches_succeeded, 0);
    assert_eq!(out.batches_failed, 2);
    assert_eq!(
        port.prompts.lock().expect("lock").len(),
        2,
        "window 2 must never be sent to the model when window 1 failed"
    );
    assert_eq!(
        svc.memory()
            .check_memory_session_watermark(&slug, &sid)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn adversarial_memory_cognition_unbound_fails_upfront_without_clearing_watermark() {
    let harness = Harness::new("unbound-preflight");
    let service = harness.open(false).await;
    let sid = seed_session(&service, "adv-unbound-1", "/code/adv-unbound").await;
    let slug = project_path_to_slug("/code/adv-unbound");

    let storage = service.memory().memory_storage();
    let mut ledger = storage.load_or_migrate_watermarks().unwrap();
    ledger.set_watermark(&sid, 1, Some(slug.clone()), true);
    storage.write_watermarks_atomic(&ledger).unwrap();

    let rebuild_err = service
        .ai_orchestration()
        .rebuild_memory_scope(MemoryScopeRebuildParams {
            scope: MemoryScope {
                project_path: Some("/code/adv-unbound".to_string()),
                ..Default::default()
            },
            target: None,
            project_path: None,
            project_slug: None,
            reason: None,
            force: false,
            no_sync: Some(true),
        })
        .await
        .expect_err("unbound rebuild must fail synchronously");
    assert!(
        rebuild_err.code().contains("ai_binding") || rebuild_err.to_string().contains("ai_binding")
    );

    let retry_err = service
        .ai_orchestration()
        .retry_memory_cognition_session(asset_service::memory::MemorySessionRetryParams {
            session_id: sid.clone(),
            no_sync: Some(true),
        })
        .await
        .expect_err("unbound session retry must fail synchronously");
    assert!(
        retry_err.code().contains("ai_binding") || retry_err.to_string().contains("ai_binding")
    );

    // Critical invariant: failed binding pre-flight check MUST NOT wipe existing watermark.
    assert_eq!(
        service
            .memory()
            .check_memory_session_watermark(&slug, &sid)
            .await
            .unwrap(),
        Some(1)
    );
}
