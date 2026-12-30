use std::collections::HashMap;

use asset_core::contracts::{AppError, AppResult};
use conversations::{
    upsert_conversation_adapter_sqlx, upsert_conversation_stream_sqlx, ConversationAdapter,
    ConversationAdapterKind, ConversationAdapterTrustState, ConversationPartKind,
    ConversationPartRole, ConversationSourceKind, ConversationStream, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use memory::NodeStatus;

use super::prepare::SessionWindowSpec;
use super::verify::verify_batch_output;
use super::*;
use crate::engine::{CapabilityExecContext, VerificationOutcome};
use crate::runs::{get_run_detail, list_runs, RunListParams, RunStatus, RunTriggerKind};
use crate::test_support::{ok_resp, ready_candidate, test_ctx, FakePort};

async fn seed_unprocessed_session(
    ctx: &CapabilityExecContext,
    ext_id: &str,
    project_path: &str,
    prompt: &str,
) -> AppResult<String> {
    let pool = ctx.kernel().pool();
    let adapter = ConversationAdapter {
        id: "adapter-mem-test".to_string(),
        name: "Mem Test".to_string(),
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
    };
    upsert_conversation_adapter_sqlx(pool, &adapter).await?;
    let stream = ConversationStream {
        id: "stream-mem-test".to_string(),
        adapter_id: "adapter-mem-test".to_string(),
        name: "Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: project_path.to_string(),
        config_json: None,
        created_at: "2026-12-01T00:00:00Z".to_string(),
        updated_at: "2026-12-01T00:00:00Z".to_string(),
    };
    upsert_conversation_stream_sqlx(pool, &stream).await?;

    let ts = "2026-12-01T01:00:00Z".to_string();
    let session = NormalizedConversationSession {
        external_id: ext_id.to_string(),
        title: Some("Storage Design".to_string()),
        project_path: Some(project_path.to_string()),
        started_at: Some(ts.clone()),
        updated_at: Some(ts.clone()),
        source_locator: None,
        source_fingerprint: None,
        turns: vec![NormalizedConversationTurn {
            external_id: Some(format!("{ext_id}-t1")),
            turn_index: 0,
            prompt: prompt.to_string(),
            title: None,
            started_at: Some(ts.clone()),
            ended_at: Some(ts),
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("Chose SQLite WAL mode for local persistence.".to_string()),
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
    conversations::import_conversation_sessions_sqlx(pool, &stream, &[session], false)
        .await
        .map_err(|err| AppError::External(err.to_string()))?;
    let items = ctx
        .conversations()
        .list_conversation_sessions(conversations::ConversationSessionListParams {
            adapter_id: Some("adapter-mem-test".to_string()),
            source_id: Some("stream-mem-test".to_string()),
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
        })
        .await?;
    items
        .into_iter()
        .find(|item| item.session.external_id == ext_id)
        .map(|item| item.session.id)
        .ok_or_else(|| AppError::NotFound(format!("seeded session '{ext_id}' not found")))
}

#[test]
fn verifier_enforces_hygiene_kind_todo_fields_and_intra_batch_chaining() {
    let windows = HashMap::from([
        (
            "s1".to_string(),
            SessionWindowSpec {
                short_id: "aaaa1111".to_string(),
                window_start_turn: 2,
                window_end_turn: 4,
            },
        ),
        (
            "s2".to_string(),
            SessionWindowSpec {
                short_id: "bbbb2222".to_string(),
                window_start_turn: 1,
                window_end_turn: 3,
            },
        ),
    ]);
    let existing_node_topics = HashMap::from([
        ("old00001#T1".to_string(), "sqlite-wal".to_string()),
        ("other001#T1".to_string(), "other-topic".to_string()),
    ]);

    let bad = r#"{
        "commits": [
            { "session_id": "s1", "topic_id": "misc", "kind": "todo", "status": "unexplored", "turn_index": 1, "parent_node_id": "ghost-node", "summary": "[aaaa1111#T1] bad" },
            { "session_id": "foreign-id", "topic_id": "sqlite-wal", "parent_node_id": "other001#T1", "kind": "task", "status": "completed", "turn_index": 1, "summary": "短" }
        ],
        "node_updates": [
            { "node_id": "missing#T9", "new_status": "unexplored", "status_reason": "" }
        ],
        "skipped_sessions": [
            { "session_id": "s1", "reason": "overlap" }
        ]
    }"#;
    match verify_batch_output(bad, &windows, &existing_node_topics) {
        VerificationOutcome::NeedsRepair { diagnostics } => {
            assert!(diagnostics.iter().any(|d| d.contains("misc")));
            assert!(diagnostics.iter().any(|d| d.contains("kind")));
            assert!(diagnostics.iter().any(|d| d.contains("turn_index 1")));
            assert!(diagnostics.iter().any(|d| d.contains("anchor prefix")));
            assert!(diagnostics
                .iter()
                .any(|d| d.contains("context is required")));
            assert!(diagnostics
                .iter()
                .any(|d| d.contains("why_pending is required")));
            assert!(diagnostics
                .iter()
                .any(|d| d.contains("next_step is required")));
            assert!(diagnostics.iter().any(|d| d.contains("foreign-id")));
            assert!(diagnostics
                .iter()
                .any(|d| d.contains("belongs to topic 'other-topic', not 'sqlite-wal'")));
            assert!(diagnostics.iter().any(|d| d.contains("length")));
            assert!(diagnostics.iter().any(|d| d.contains("missing#T9")));
            assert!(diagnostics.iter().any(|d| d.contains("status_reason")));
            assert!(diagnostics.iter().any(|d| d.contains("s2")));
        }
        VerificationOutcome::Valid(_) => panic!("must reject invalid batch output"),
    }

    // Intra-batch chaining: s2 references s1's newly created node aaaa1111#T2 and updates old00001#T1.
    let good = r#"{
        "commits": [
            {
                "session_id": "s1",
                "topic_id": "sqlite-wal",
                "topic_name": "SQLite WAL 稳定性",
                "kind": "decision",
                "status": "completed",
                "turn_index": 2,
                "summary": "决定将本地库切换到 WAL 模式提升并发读",
                "detail": "减少读写锁冲突",
                "unexplored_branches": [
                    { "turn_index": 2, "kind": "task", "summary": "补充跨进程写锁超时压测", "why_pending": "本轮仅改配置未跑压测", "next_step": "编写并发读写集成测试" }
                ]
            },
            {
                "session_id": "s2",
                "topic_id": "sqlite-wal",
                "parent_node_id": "aaaa1111#T2",
                "kind": "task",
                "status": "completed",
                "turn_index": 1,
                "summary": "补充完成 WAL 跨进程并发读压测校验"
            }
        ],
        "node_updates": [
            { "node_id": "aaaa1111#T2.1", "new_status": "completed", "status_reason": "压测已在后续会话补齐", "resolved_by_session_id": "s2" },
            { "node_id": "old00001#T1", "new_status": "dismissed", "status_reason": "旧锁方案已弃用" }
        ]
    }"#;
    match verify_batch_output(good, &windows, &existing_node_topics) {
        VerificationOutcome::Valid(draft) => {
            assert_eq!(draft.commits.len(), 2);
            assert_eq!(draft.node_updates.len(), 2);
        }
        VerificationOutcome::NeedsRepair { diagnostics } => {
            panic!("expected valid intra-batch chaining, got {diagnostics:?}");
        }
    }
}

#[tokio::test]
async fn dry_run_performs_zero_llm_calls_and_invalid_binding_records_failed_run() {
    let port = FakePort::new(vec![ready_candidate("inst-a")], Vec::new());
    let (_dir, ctx) = test_ctx(port.clone(), serde_json::json!({})).await;
    let sid = seed_unprocessed_session(&ctx, "ext-dry-1", "/code/demo", "init db")
        .await
        .expect("seed");

    let dry = MemoryCognitionCapability::new()
        .run(
            &ctx,
            MemoryCognitionInput {
                dry_run: true,
                no_sync: true,
                ..Default::default()
            },
        )
        .await
        .expect("dry run ok");
    assert!(dry.dry_run);
    assert_eq!(dry.sessions_discovered, 1);
    assert_eq!(dry.previews[0].session_ids, vec![sid.clone()]);
    assert!(port.requests.lock().expect("lock").is_empty());
    assert!(
        list_runs(ctx.kernel().read_pool(), &RunListParams::default())
            .await
            .expect("runs")
            .is_empty()
    );

    let err = MemoryCognitionCapability::new()
        .run(
            &ctx,
            MemoryCognitionInput {
                no_sync: true,
                ..Default::default()
            },
        )
        .await
        .expect_err("unbound slot must fail");
    assert!(err.code().contains("ai_binding") || err.to_string().contains("ai_binding"));
    let runs = list_runs(ctx.kernel().read_pool(), &RunListParams::default())
        .await
        .expect("runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, RunStatus::Failed);
}

#[tokio::test]
async fn happy_path_repairs_once_fixes_self_ablation_and_failed_batch_preserves_watermark() {
    let port = FakePort::with_ok_responses(vec![
        ok_resp(
            r#"{"action":"final","payload":{"commits":[{"session_id":"PLACEHOLDER","topic_id":"general","status":"unexplored","summary":"bad"}]}}"#,
        ),
        ok_resp(
            r#"{"action":"final","payload":{"commits":[{"session_id":"PLACEHOLDER","topic_id":"sqlite-wal","topic_name":"SQLite WAL","kind":"task","status":"unexplored","turn_index":1,"summary":"将本地存储切换至 WAL 模式以减少锁冲突","context":"处理多进程并发读写报错","todo":{"why_pending":"本轮只完成了方案调研","next_step":"修改数据库连接初始化参数并补单测"},"unexplored_branches":[{"turn_index":1,"kind":"task","summary":"核查 WAL 文件在桌面退出时的回收策略","why_pending":"尚未验证关闭路径","next_step":"检查 shutdown 钩子并补测试"}]}]}}"#,
        ),
    ]);
    let (_dir, ctx) = test_ctx(
        port.clone(),
        serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;
    let sid = seed_unprocessed_session(&ctx, "ext-run-1", "/code/demo", "wal design")
        .await
        .expect("seed");
    for r in port.responses.lock().expect("lock").iter_mut().flatten() {
        r.text = r.text.replace("PLACEHOLDER", &sid);
    }

    let out = MemoryCognitionCapability::new()
        .run(
            &ctx,
            MemoryCognitionInput {
                trigger_kind: Some(RunTriggerKind::Cli),
                no_sync: true,
                ..Default::default()
            },
        )
        .await
        .expect("run succeeds");
    assert_eq!(out.batches_succeeded, 1);
    assert_eq!(out.batches_failed, 0);
    assert_eq!(out.commits_applied, 1);
    assert_eq!(out.watermarks_advanced, 1);
    assert_eq!(
        out.presync.as_ref().map(|p| p.status.as_str()),
        Some("skipped")
    );

    let run_id = out.run_id.expect("run id");
    let detail = get_run_detail(ctx.kernel().read_pool(), &run_id)
        .await
        .expect("detail");
    assert_eq!(detail.run.status, RunStatus::Succeeded);
    assert_eq!(detail.attempts[0].repair_count, 1);
    assert_eq!(
        ctx.memory()
            .check_memory_session_watermark("code-demo", &sid)
            .await
            .expect("wm"),
        Some(1)
    );

    // Self-ablation fix: both unexplored main node and its unexplored sibling remain active.
    let state = ctx
        .memory()
        .get_project_memory_state("code-demo")
        .await
        .unwrap()
        .unwrap();
    let tree = state.topic_trees.get("sqlite-wal").unwrap();
    let active = tree.active_unexplored_nodes();
    assert_eq!(active.len(), 2, "both unexplored siblings must stay active");
    assert!(active.iter().all(|n| n.status == NodeStatus::Unexplored));
    assert!(active.iter().all(|n| n.parent_id.is_none()));

    // Aggregated last_sync.json written once at end of run.
    let last_sync = ctx.memory().get_memory_last_sync().await.unwrap().unwrap();
    assert_eq!(last_sync.nodes.len(), 2);

    // Second session fails twice -> watermark stays None, and retry_run_id targets only that failed session.
    let sid2 = seed_unprocessed_session(&ctx, "ext-fail-2", "/code/fail-proj", "bad batch")
        .await
        .expect("seed 2");
    {
        let mut queue = port.responses.lock().expect("lock");
        queue.push_back(Ok(ok_resp(&format!(
            r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid2}","topic_id":"general","status":"completed","summary":"bad"}}]}}}}"#
        ))));
        queue.push_back(Ok(ok_resp(&format!(
            r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid2}","topic_id":"general","status":"completed","summary":"still bad"}}]}}}}"#
        ))));
    }
    let fail_out = MemoryCognitionCapability::new()
        .run(
            &ctx,
            MemoryCognitionInput {
                no_sync: true,
                ..Default::default()
            },
        )
        .await
        .expect("returns structured run summary");
    assert_eq!(fail_out.batches_failed, 1);
    assert_eq!(fail_out.commits_applied, 0);
    assert_eq!(fail_out.watermarks_advanced, 0);
    assert_eq!(
        ctx.memory()
            .check_memory_session_watermark("code-fail-proj", &sid2)
            .await
            .expect("wm2"),
        None
    );

    let failed_run_id = fail_out.run_id.expect("failed run id");
    let retry_preview = MemoryCognitionCapability::new()
        .run(
            &ctx,
            MemoryCognitionInput {
                dry_run: true,
                retry_run_id: Some(failed_run_id),
                ..Default::default()
            },
        )
        .await
        .expect("retry preview ok");
    assert_eq!(retry_preview.sessions_discovered, 1);
    assert_eq!(retry_preview.previews[0].session_ids, vec![sid2.clone()]);

    let explicit_preview = MemoryCognitionCapability::new()
        .run(
            &ctx,
            MemoryCognitionInput {
                dry_run: true,
                session_ids: Some(vec![sid2.clone()]),
                ..Default::default()
            },
        )
        .await
        .expect("session filter preview ok");
    assert_eq!(explicit_preview.sessions_discovered, 1);
    assert_eq!(explicit_preview.previews[0].session_ids, vec![sid2]);
}
