use std::collections::HashSet;

use asset_core::contracts::AppResult;
use conversations::{
    upsert_conversation_adapter_sqlx, upsert_conversation_stream_sqlx, ConversationAdapter,
    ConversationAdapterKind, ConversationAdapterTrustState, ConversationPartKind,
    ConversationPartRole, ConversationSourceKind, ConversationStream, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};

use super::verify::verify_batch_output;
use super::*;
use crate::engine::VerificationOutcome;
use crate::runs::{get_run_detail, list_runs, RunListParams};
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
        })
        .await?;
    items
        .into_iter()
        .find(|item| item.session.external_id == ext_id)
        .map(|item| item.session.id)
        .ok_or_else(|| AppError::NotFound(format!("seeded session '{ext_id}' not found")))
}

#[test]
fn verifier_rejects_general_topic_out_of_batch_session_and_missing_coverage() {
    let allowed = HashSet::from(["s1".to_string(), "s2".to_string()]);
    let turn_counts =
        std::collections::HashMap::from([("s1".to_string(), 2u32), ("s2".to_string(), 3u32)]);
    let existing_nodes = HashSet::from(["node-existing".to_string()]);
    let bad = r#"{
        "commits": [
            { "session_id": "s1", "topic_id": "general", "status": "completed", "turn_index": 9, "parent_node_id": "ghost-node", "summary": "bad" },
            { "session_id": "foreign-id", "topic_id": "sqlite", "status": "completed", "summary": "x" }
        ],
        "skipped_sessions": [
            { "session_id": "s1", "reason": "overlap" }
        ]
    }"#;
    match verify_batch_output(bad, &allowed, &turn_counts, &existing_nodes) {
        VerificationOutcome::NeedsRepair { diagnostics } => {
            assert!(diagnostics.iter().any(|d| d.contains("general")));
            assert!(diagnostics.iter().any(|d| d.contains("foreign-id")));
            assert!(diagnostics.iter().any(|d| d.contains("s2")));
            assert!(diagnostics.iter().any(|d| d.contains("turn_index")));
            assert!(diagnostics.iter().any(|d| d.contains("ghost-node")));
            assert!(diagnostics
                .iter()
                .any(|d| d.contains("both commits and skipped_sessions")));
        }
        VerificationOutcome::Valid(_) => panic!("must reject invalid batch output"),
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

    // Without binding, run MUST return Err and persist Failed ledger record (never Ok).
    let err = MemoryCognitionCapability::new()
        .run(&ctx, MemoryCognitionInput::default())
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
async fn happy_path_repairs_once_commits_node_and_advances_watermark_while_failed_batch_preserves_watermark(
) {
    let port = FakePort::with_ok_responses(vec![
        // First response rejected for topic_id="general"
        ok_resp(
            r#"{"action":"final","payload":{"commits":[{"session_id":"PLACEHOLDER","topic_id":"general","status":"completed","summary":"bad"}]}}"#,
        ),
        // Second response valid
        ok_resp(
            r#"{"action":"final","payload":{"commits":[{"session_id":"PLACEHOLDER","topic_id":"sqlite-wal","topic_name":"SQLite WAL","status":"completed","turn_index":1,"summary":"Switched storage to WAL mode"}]}}"#,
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
    // Patch real session_id into queued mock responses.
    for r in port.responses.lock().expect("lock").iter_mut().flatten() {
        r.text = r.text.replace("PLACEHOLDER", &sid);
    }

    let out = MemoryCognitionCapability::new()
        .run(
            &ctx,
            MemoryCognitionInput {
                trigger_kind: Some(RunTriggerKind::Cli),
                ..Default::default()
            },
        )
        .await
        .expect("run succeeds");
    assert_eq!(out.batches_succeeded, 1);
    assert_eq!(out.batches_failed, 0);
    assert_eq!(out.commits_applied, 1);
    assert_eq!(out.watermarks_advanced, 1);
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

    // Seed a second session and force verification failure twice -> watermark stays None!
    let sid2 = seed_unprocessed_session(&ctx, "ext-fail-2", "/code/fail-proj", "bad batch")
        .await
        .expect("seed 2");
    {
        let mut queue = port.responses.lock().expect("lock");
        queue.push_back(Ok(ok_resp(
            &format!(r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid2}","topic_id":"general","status":"completed","summary":"bad"}}]}}}}"#),
        )));
        queue.push_back(Ok(ok_resp(
            &format!(r#"{{"action":"final","payload":{{"commits":[{{"session_id":"{sid2}","topic_id":"general","status":"completed","summary":"still bad"}}]}}}}"#),
        )));
    }
    let fail_out = MemoryCognitionCapability::new()
        .run(&ctx, MemoryCognitionInput::default())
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
}
