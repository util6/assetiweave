use agent_contracts::{
    AgentBindingCandidate, CapabilityProbeState, DriverKind, ModelDescriptor, ProviderCapabilities,
    ProviderInstanceId, StorageLayout,
};
use memory::{MemoryRecallSessionCreateParams, MemoryRecallTurnSendParams};

use super::*;
use crate::test_support::{ok_resp, test_ctx, FakePort};

fn recall_candidate(id: &str) -> AgentBindingCandidate {
    AgentBindingCandidate {
        target_id: id.to_string(),
        provider_instance_id: Some(ProviderInstanceId::parse(id).expect("id")),
        display_name: id.to_string(),
        driver: DriverKind::GenericAcp,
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
            supports_agent_session: true,
            supports_native_resume: true,
            // Deliberately false: memory.recall no longer requires MCP tools!
            supports_mcp_tools: false,
            supports_ephemeral_session: true,
            probe_state: CapabilityProbeState::Confirmed,
            ..ProviderCapabilities::default()
        },
        models: vec![ModelDescriptor::simple("m1", "M1")],
        default_model: Some("m1".to_string()),
    }
}

#[tokio::test]
async fn channel_b_recall_works_without_mcp_and_rejects_fabricated_references() {
    let port = FakePort::new(
        vec![recall_candidate("inst-a")],
        vec![
            Ok(ok_resp(
                r#"{"action":"call_cli","argv":["conversation","list","--no-sync"]}"#,
            )),
            Ok(ok_resp(
                r#"{"action":"final","payload":{"answer":"找到了关键结论。","sessionReferences":[],"contentReferences":[],"followUpSuggestions":["查看相关提交"]}}"#,
            )),
            // First attempt cites a fabricated ID -> must trigger in-session repair-once!
            Ok(ok_resp(
                r#"{"action":"final","payload":{"answer":"伪造引用","sessionReferences":[{"recordKind":"session","sessionId":"does-not-exist"}],"contentReferences":[],"followUpSuggestions":[]}}"#,
            )),
            // Repaired second attempt succeeds cleanly inside the same exploration run.
            Ok(ok_resp(
                r#"{"action":"final","payload":{"answer":"已修正引用。","sessionReferences":[],"contentReferences":[],"followUpSuggestions":[]}}"#,
            )),
            // Double fabricated attempt fails hard after exhausting repair-once.
            Ok(ok_resp(
                r#"{"action":"final","payload":{"answer":"仍伪造","sessionReferences":[{"recordKind":"session","sessionId":"does-not-exist"}],"contentReferences":[],"followUpSuggestions":[]}}"#,
            )),
            Ok(ok_resp(
                r#"{"action":"final","payload":{"answer":"依旧伪造","sessionReferences":[{"recordKind":"session","sessionId":"still-missing"}],"contentReferences":[],"followUpSuggestions":[]}}"#,
            )),
        ],
    );
    let (_dir, ctx) = test_ctx(
        port.clone(),
        serde_json::json!({
            "aiBusinessBindings": {
                "memory.recall": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;

    let session = ctx
        .memory()
        .create_memory_recall_session(MemoryRecallSessionCreateParams::default())
        .await
        .expect("create session without mcp");
    let (prepared_session, turn) = ctx
        .memory()
        .prepare_memory_recall_turn(MemoryRecallTurnSendParams {
            session_id: session.id.clone(),
            query: "上次发布的结论是什么".to_string(),
        })
        .await
        .expect("prepare turn");

    let valid = MemoryRecallCapability::new()
        .run_session_turn(&ctx, &prepared_session, &turn)
        .await
        .expect("valid recall output succeeds");
    assert_eq!(valid.answer, "找到了关键结论。");
    ctx.memory()
        .complete_memory_recall_turn(&session.id, &turn.id, &valid)
        .await
        .expect("persist completed turn");

    let (prepared_session_2, turn_2) = ctx
        .memory()
        .prepare_memory_recall_turn(MemoryRecallTurnSendParams {
            session_id: session.id.clone(),
            query: "查一条先伪造再修正的记录".to_string(),
        })
        .await
        .expect("prepare second turn");
    let repaired = MemoryRecallCapability::new()
        .run_session_turn(&ctx, &prepared_session_2, &turn_2)
        .await
        .expect("fabricated reference triggers in-session repair-once and succeeds");
    assert_eq!(repaired.answer, "已修正引用。");
    ctx.memory()
        .complete_memory_recall_turn(&session.id, &turn_2.id, &repaired)
        .await
        .expect("persist repaired turn");

    let (prepared_session_3, turn_3) = ctx
        .memory()
        .prepare_memory_recall_turn(MemoryRecallTurnSendParams {
            session_id: session.id.clone(),
            query: "查一条持续伪造的记录".to_string(),
        })
        .await
        .expect("prepare third turn");
    let err = MemoryRecallCapability::new()
        .run_session_turn(&ctx, &prepared_session_3, &turn_3)
        .await
        .expect_err("repeated fabricated session references must fail after repair budget");
    assert!(err.to_string().contains("invalid or out-of-scope"));
}
