use asset_core::contracts::{AppResult, StateDomain};
use asset_core::db::load_state_revisions_sqlx;
use conversations::{
    upsert_conversation_adapter_sqlx, upsert_conversation_stream_sqlx, ConversationAdapter,
    ConversationAdapterKind, ConversationAdapterTrustState, ConversationPartKind,
    ConversationPartRole, ConversationSourceKind, ConversationStream, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};

use super::*;
use crate::runs::{decide_gate, get_run_detail, GateDecideParams, GateDecision};
use crate::test_support::{ok_resp, test_ctx, FakePort};

async fn seed_two_sessions(ctx: &CapabilityExecContext) -> AppResult<(String, String)> {
    let pool = ctx.kernel().pool();
    upsert_conversation_adapter_sqlx(
        pool,
        &ConversationAdapter {
            id: "adapter-tg".to_string(),
            name: "TG Adapter".to_string(),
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
    .await?;
    let stream = ConversationStream {
        id: "stream-tg".to_string(),
        adapter_id: "adapter-tg".to_string(),
        name: "TG Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/code/tg".to_string(),
        config_json: None,
        created_at: "2026-12-01T00:00:00Z".to_string(),
        updated_at: "2026-12-01T00:00:00Z".to_string(),
    };
    upsert_conversation_stream_sqlx(pool, &stream).await?;
    let ts = "2026-12-01T01:00:00Z".to_string();
    let sessions: Vec<_> = ["tg-1", "tg-2"]
        .into_iter()
        .map(|ext_id| NormalizedConversationSession {
            external_id: ext_id.to_string(),
            title: Some(format!("Session {ext_id}")),
            project_path: Some("/code/tg".to_string()),
            started_at: Some(ts.clone()),
            updated_at: Some(ts.clone()),
            source_locator: None,
            source_fingerprint: None,
            turns: vec![NormalizedConversationTurn {
                external_id: Some(format!("{ext_id}-t1")),
                turn_index: 0,
                prompt: "Design topic grouping gate".to_string(),
                title: None,
                started_at: Some(ts.clone()),
                ended_at: Some(ts.clone()),
                model: None,
                parts: vec![NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("Use approval gate before commit.".to_string()),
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
        })
        .collect();
    conversations::import_conversation_sessions_sqlx(pool, &stream, &sessions, false)
        .await
        .map_err(|err| AppError::External(err.to_string()))?;
    let items = ctx
        .conversations()
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: Some("adapter-tg".to_string()),
            source_id: Some("stream-tg".to_string()),
            query: None,
            limit: Some(10),
            offset: None,
            project_path: None,
            since: None,
            until: None,
            window: None,
            range: None,
            parent_session_id: None,
            order_asc: true,
            model_tag_ids: None,
            skill_ids: None,
        })
        .await?;
    Ok((items[0].session.id.clone(), items[1].session.id.clone()))
}

#[test]
fn verifier_rejects_general_topic_unknown_and_duplicate_sessions() {
    let candidates = HashSet::from(["s1".to_string(), "s2".to_string()]);
    let bad = r#"{
        "groups": [
            { "topic_id": "general", "topic_name": "Misc", "session_ids": ["s1", "ghost"] },
            { "topic_id": "arch", "topic_name": "Arch", "session_ids": ["s1"] }
        ]
    }"#;
    match verify_proposal_json(bad, &candidates) {
        VerificationOutcome::NeedsRepair { diagnostics } => {
            assert!(diagnostics.iter().any(|d| d.contains("general")));
            assert!(diagnostics.iter().any(|d| d.contains("ghost")));
            assert!(diagnostics.iter().any(|d| d.contains("duplicate")));
        }
        VerificationOutcome::Valid(_) => panic!("must reject invalid proposal"),
    }
}

#[tokio::test]
async fn topic_grouping_repairs_once_creates_pending_gate_and_approves_idempotently() {
    let port = FakePort::with_ok_responses(vec![
        ok_resp(r#"{"groups":[{"topic_id":"general","topic_name":"Bad","session_ids":["S1"]}]}"#),
        ok_resp(
            r#"{"groups":[{"topic_id":"gate-design","topic_name":"Gate Design","rationale":"Shared topic","session_ids":["S1","S2"]}]}"#,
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
    let (s1, s2) = seed_two_sessions(&ctx).await.expect("seed sessions");
    for resp in port.responses.lock().expect("lock").iter_mut().flatten() {
        resp.text = resp.text.replace("S1", &s1).replace("S2", &s2);
    }

    let output = TopicGroupingCapability::new()
        .run(&ctx, TopicGroupingInput::default())
        .await
        .expect("topic grouping creates gate");
    assert_eq!(output.gate_status, GateStatus::Pending);
    assert_eq!(output.groups.len(), 1);

    let detail_before = get_run_detail(ctx.kernel().read_pool(), &output.run_id)
        .await
        .expect("detail before");
    assert_eq!(detail_before.run.status, RunStatus::AwaitingGate);
    assert_eq!(detail_before.attempts[0].repair_count, 1);

    let rev_before = load_state_revisions_sqlx(ctx.kernel().read_pool())
        .await
        .expect("rev")
        .revision(StateDomain::Orchestration);
    let approved = decide_gate(
        ctx.kernel().pool(),
        &GateDecideParams {
            gate_id: output.gate_id.clone(),
            decision: GateDecision::Approve,
            note: Some("approved".to_string()),
        },
    )
    .await
    .expect("approve gate");
    assert!(!approved.idempotent_replay);
    assert_eq!(approved.gate.status, GateStatus::Approved);

    let detail_after = get_run_detail(ctx.kernel().read_pool(), &output.run_id)
        .await
        .expect("detail after");
    assert_eq!(detail_after.run.status, RunStatus::Succeeded);

    let rev_after_first = load_state_revisions_sqlx(ctx.kernel().read_pool())
        .await
        .expect("rev")
        .revision(StateDomain::Orchestration);
    assert_eq!(rev_after_first, rev_before + 1);

    // Repeating approval is idempotent and does NOT bump state_revisions again.
    let replay = decide_gate(
        ctx.kernel().pool(),
        &GateDecideParams {
            gate_id: output.gate_id,
            decision: GateDecision::Approve,
            note: Some("again".to_string()),
        },
    )
    .await
    .expect("idempotent replay");
    assert!(replay.idempotent_replay);
    let rev_after_replay = load_state_revisions_sqlx(ctx.kernel().read_pool())
        .await
        .expect("rev")
        .revision(StateDomain::Orchestration);
    assert_eq!(rev_after_replay, rev_after_first);
}
