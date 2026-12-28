use super::*;
use crate::test_support::AppService;
use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, AgentExecutionTarget, AgentTargetSummary, ModelDescriptor,
};
use async_trait::async_trait;
use std::sync::Arc;

#[test]
fn recall_query_is_redacted_and_bounded() {
    let result = redact_recall_query(" Bearer abcdefghijklmnopqrstuvwxyz1234567890 ");
    assert!(result.is_ok());
    assert!(!result
        .unwrap()
        .contains("abcdefghijklmnopqrstuvwxyz1234567890"));
}

#[test]
fn recall_json_fence_is_removed_without_changing_payload() {
    assert_eq!(strip_json_fence("```json\n{}\n```"), "{}");
}

struct FakeRecallPort;

#[async_trait]
impl AgentExecutionPort for FakeRecallPort {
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
                supports_agent_session: true,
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
        let resolved_agent_id = request
            .target
            .preferred_target_id()
            .unwrap_or("opencode")
            .to_string();
        Ok(AgentExecutionResponse {
            text: r#"{
                    "answer": "找到了一条相关线索。",
                    "sessionReferences": [],
                    "contentReferences": [],
                    "followUpSuggestions": ["继续缩小时间范围"]
                }"#
            .to_string(),
            resolved_instance_id: request.target.provider_instance_id,
            resolved_agent_id,
            protocol: "acp".to_string(),
            requested_model: request.target.model,
            elapsed_ms: 1,
            replay_text: None,
            usage: None,
            stop_reason: None,
            structured_output_mode: None,
        })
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

#[tokio::test(flavor = "multi_thread")]
async fn recall_one_turn_returns_quickly_and_reopens_from_conversation_and_workflow_tables() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-memory-recall-workflow-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create Recall fixture root");
    let db_path = root.join("app.db");
    let port: Arc<dyn AgentExecutionPort> = Arc::new(FakeRecallPort);
    let service = AppService::open_with_db_path_and_execution_port(db_path.clone(), port.clone())
        .await
        .expect("open Recall fixture service");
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

    let invalid = parse_and_validate_recall_output(
        service.memory(),
        &MemoryScope::default(),
        r#"{
                "answer": "引用不存在的记录",
                "sessionReferences": [{"recordKind":"session","sessionId":"missing"}],
                "contentReferences": [],
                "followUpSuggestions": []
            }"#,
    )
    .await;
    assert!(invalid
        .expect_err("invalid Recall reference should be rejected")
        .to_string()
        .contains("out-of-scope"));
    let session = service
        .create_memory_recall_session(MemoryRecallSessionCreateParams {
            scope: MemoryScope {
                project_path: Some(root.to_string_lossy().into_owned()),
                ..MemoryScope::default()
            },
        })
        .await
        .expect("create Recall session");
    let (prepared, queued_turn) = service
        .prepare_memory_recall_turn(MemoryRecallTurnSendParams {
            session_id: session.id.clone(),
            query: "请找出上次关于发布的讨论".to_string(),
        })
        .await
        .expect("prepare Recall turn");
    assert_eq!(prepared.id, session.id);

    let sample_output = MemoryRecallStructuredOutput {
        answer: "找到了一条相关线索。".to_string(),
        session_references: Vec::new(),
        content_references: Vec::new(),
        follow_up_suggestions: vec!["继续缩小时间范围".to_string()],
    };
    service
        .complete_memory_recall_turn(&session.id, &queued_turn.id, &sample_output)
        .await
        .expect("complete Recall turn");

    let completed = service
        .get_memory_recall_session(MemoryRecallSessionGetParams {
            session_id: session.id.clone(),
        })
        .await
        .expect("read Recall session");
    let turn = completed.turns.first().expect("Recall turn");
    let output = turn
        .structured_output
        .as_ref()
        .expect("structured Recall output");
    assert_eq!(output.answer, "找到了一条相关线索。");
    assert!(output.session_references.is_empty());
    assert!(output.content_references.is_empty());
    assert_eq!(output.follow_up_suggestions, vec!["继续缩小时间范围"]);

    let source_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_streams WHERE id='assetiweave-memory-recall'",
    )
    .fetch_one(service.db.pool())
    .await
    .map_err(AppError::external)
    .expect("count sources");
    let (turn_session_bytes, _) =
        conversations::parse_canonical_session_id_parts(&turn.conversation_session_id)
            .expect("canonical recall session id");
    let turn_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_turns WHERE session_id=?1")
            .bind(turn_session_bytes.as_slice())
            .fetch_one(service.db.pool())
            .await
            .map_err(AppError::external)
            .expect("count turns");
    assert_eq!((source_count, turn_count), (1, 1));
    assert_eq!(completed.status, MemoryRecallSessionStatus::Active);

    drop(service);
    let reopened = AppService::open_with_db_path_and_execution_port(db_path.clone(), port)
        .await
        .expect("reopen Recall fixture service");
    let restored = reopened
        .get_memory_recall_session(MemoryRecallSessionGetParams {
            session_id: session.id,
        })
        .await
        .expect("read restored Recall session");
    assert_eq!(restored.turns.len(), 1);
    assert_eq!(
        restored.turns[0]
            .structured_output
            .as_ref()
            .expect("restored Recall output")
            .answer,
        "找到了一条相关线索。"
    );
    drop(reopened);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_session_supports_sequential_turns_without_replaying_completed_turns() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-memory-recall-multiturn-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create multi-turn fixture root");
    let db_path = root.join("app.db");
    let port: Arc<dyn AgentExecutionPort> = Arc::new(FakeRecallPort);
    let service = AppService::open_with_db_path_and_execution_port(db_path.clone(), port)
        .await
        .expect("open multi-turn service");
    service
        .save_app_settings(serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "test-instance", "modelId": null },
                "memory.recall": { "providerInstanceId": "test-instance", "modelId": null }
            }
        }))
        .await
        .expect("bind the memory slots for this fixture");
    let session = service
        .create_memory_recall_session(MemoryRecallSessionCreateParams::default())
        .await
        .expect("create multi-turn session");

    for query in ["先找发布讨论", "再找更早的那次"] {
        let (_, turn) = service
            .prepare_memory_recall_turn(MemoryRecallTurnSendParams {
                session_id: session.id.clone(),
                query: query.to_string(),
            })
            .await
            .expect("prepare sequential Recall turn");
        service
            .complete_memory_recall_turn(
                &session.id,
                &turn.id,
                &MemoryRecallStructuredOutput {
                    answer: format!("完成：{query}"),
                    session_references: Vec::new(),
                    content_references: Vec::new(),
                    follow_up_suggestions: Vec::new(),
                },
            )
            .await
            .expect("complete sequential Recall turn");
    }

    let restored = service
        .get_memory_recall_session(MemoryRecallSessionGetParams {
            session_id: session.id,
        })
        .await
        .expect("read multi-turn session");
    assert_eq!(restored.turns.len(), 2);
    assert_eq!(restored.turns[0].user_text, "先找发布讨论");
    assert_eq!(restored.turns[1].user_text, "再找更早的那次");
    assert!(restored
        .turns
        .iter()
        .all(|turn| turn.status == MemoryRecallTurnStatus::Completed));

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_cancel_is_durable_and_does_not_allow_late_agent_output() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-memory-recall-cancel-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create cancellation fixture root");
    let db_path = root.join("app.db");
    let port: Arc<dyn AgentExecutionPort> = Arc::new(BlockingRecallPort);
    let service = AppService::open_with_db_path_and_execution_port(db_path, port)
        .await
        .expect("open cancellation service");
    service
        .save_app_settings(serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "test-instance", "modelId": null },
                "memory.recall": { "providerInstanceId": "test-instance", "modelId": null }
            }
        }))
        .await
        .expect("bind the memory slots for this fixture");
    let session = service
        .create_memory_recall_session(MemoryRecallSessionCreateParams::default())
        .await
        .expect("create cancellation session");
    let (queued, _) = service
        .prepare_memory_recall_turn(MemoryRecallTurnSendParams {
            session_id: session.id.clone(),
            query: "等待取消".to_string(),
        })
        .await
        .expect("prepare cancellable Recall turn");
    let turn_id = queued.active_turn_id.expect("active turn");
    service
        .cancel_memory_recall_turn(MemoryRecallTurnCancelParams { turn_id })
        .await
        .expect("cancel Recall turn");

    let cancelled = wait_for_recall_turn(&service, &session.id, 1).await;
    assert_eq!(cancelled.turns[0].status, MemoryRecallTurnStatus::Cancelled);
    assert!(cancelled.turns[0].structured_output.is_none());
    assert!(cancelled.active_turn_id.is_none());
    service
        .runtime
        .task_runtime()
        .shutdown_with_grace(std::time::Duration::from_secs(2))
        .await;
    drop(service);
    std::fs::remove_dir_all(root).ok();
}

struct BlockingRecallPort;

#[async_trait]
impl AgentExecutionPort for BlockingRecallPort {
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
                supports_agent_session: true,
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
        request.cancellation.cancelled().await;
        Err(AgentExecutionPortError::Cancelled {
            message: "recall-fixture cancelled".to_string(),
        })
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

async fn wait_for_recall_turn(
    service: &AppService,
    session_id: &str,
    expected_turn_count: usize,
) -> MemoryRecallSession {
    for _ in 0..200 {
        let current = service
            .get_memory_recall_session(MemoryRecallSessionGetParams {
                session_id: session_id.to_string(),
            })
            .await
            .expect("read Recall session while waiting");
        if current.turns.len() >= expected_turn_count
            && current
                .turns
                .last()
                .is_some_and(|turn| turn.status.is_terminal())
        {
            return current;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("Recall turn reached terminal state timed out");
}

#[tokio::test(flavor = "multi_thread")]
async fn recall_legacy_question_prefix_references_resolve_against_turn_records() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-memory-recall-legacy-prefix-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create legacy prefix fixture root");
    let db_path = root.join("app.db");
    let port: Arc<dyn AgentExecutionPort> = Arc::new(FakeRecallPort);
    let service = AppService::open_with_db_path_and_execution_port(db_path, port)
        .await
        .expect("open legacy prefix fixture service");

    let project_path = root.to_string_lossy().into_owned();
    sqlx::query(
        "INSERT INTO conversation_streams (id, adapter_id, name, kind, location, created_at, updated_at) \
         VALUES ('src-legacy', 'codex', 'Legacy Source', 'directory', '/tmp/legacy', '2026-10-01T00:00:00Z', '2026-10-01T00:00:00Z')",
    )
    .execute(service.db.pool())
    .await
    .expect("seed conversation source");

    let (legacy_sid, legacy_head) = ::conversations::test_support::seed_three_tier_session_sqlx(
        service.db.pool(),
        &::conversations::test_support::SeedSessionRow {
            kind: conversations::ConversationRecordKind::Session,
            id_hint: "conversation-session-legacy1",
            source_id: "src-legacy",
            adapter_id: "codex",
            external_id: "ext-legacy-1",
            title: "Legacy Session",
            project_path: Some(&project_path),
            created_at: "2026-10-01T00:00:00Z",
            imported_at: "2026-10-01T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .expect("seed conversation session");

    let legacy_turn_id = ::conversations::test_support::seed_three_tier_turn_sqlx(
        service.db.pool(),
        &::conversations::test_support::SeedTurnRow {
            kind: conversations::ConversationRecordKind::Session,
            session_id: legacy_head,
            canonical_session_id: &legacy_sid,
            turn_index: 0,
            prompt: "Legacy prompt body",
            started_at: "2026-10-01T00:00:00Z",
            imported_at: "2026-10-01T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .expect("seed conversation turn");
    let legacy_question_id = legacy_turn_id.replace("conversation-turn-", "conversation-question-");

    let scope = MemoryScope {
        project_path: Some(project_path),
        ..MemoryScope::default()
    };
    let legacy_ref = MemoryRecallContentReference {
        record_kind: MemoryRecordKind::Session,
        session_id: legacy_sid,
        turn_id: legacy_question_id.clone(),
        part_id: None,
        block_id: format!("{legacy_question_id}-question"),
    };

    assert!(service
        .recall_content_reference_exists_for_scope(&scope, &legacy_ref)
        .await
        .expect("check legacy content reference"));

    let detail = service
        .load_memory_recall_block(&scope, &legacy_ref)
        .await
        .expect("load legacy recall prompt block");
    assert_eq!(detail.locator.turn_id, legacy_turn_id);
    assert_eq!(detail.locator.block_id, format!("{legacy_turn_id}-prompt"));
    assert_eq!(detail.content, "Legacy prompt body");

    drop(service);
    std::fs::remove_dir_all(root).ok();
}
