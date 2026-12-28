use super::{
    has_startup_self_check_arg, memory_recall_mcp_tools_result, should_emit_task_snapshot,
};
use asset_core::tasks::{TaskChangeClass, TaskKind, TaskSnapshot, TaskState};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[test]
fn memory_recall_mcp_block_tool_requires_turn_id() {
    let tools = memory_recall_mcp_tools_result();
    let block = tools["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .find(|tool| tool["name"] == serde_json::json!("memory_recall_block"))
        .expect("memory_recall_block tool");
    let schema = &block["inputSchema"];
    let properties = schema["properties"].as_object().expect("properties object");
    assert!(properties.contains_key("turn_id"));
    assert!(!properties.contains_key("question_id"));
    assert_eq!(
        properties["turn_id"],
        serde_json::json!({ "type": "string" })
    );
    let required = schema["required"].as_array().expect("required array");
    assert_eq!(
        required,
        &vec![
            serde_json::json!("record_kind"),
            serde_json::json!("session_id"),
            serde_json::json!("turn_id"),
            serde_json::json!("block_id"),
        ]
    );
}

#[test]
fn recognizes_startup_self_check_argument_without_matching_similar_values() {
    assert!(has_startup_self_check_arg([
        "assetiweave",
        "--startup-self-check"
    ]));
    assert!(!has_startup_self_check_arg([
        "assetiweave",
        "--startup-self-check=true"
    ]));
}

#[test]
fn structural_and_terminal_task_snapshots_bypass_desktop_throttle() {
    let mut last_emitted: HashMap<String, Instant> = HashMap::new();
    let mut snap = TaskSnapshot::empty("task-1");
    snap.kind = TaskKind::ConversationSync;
    snap.user_visible = true;
    snap.state = TaskState::Running;
    let t0 = Instant::now();

    // 首帧 Cosmetic 允许放行
    snap.change_class = TaskChangeClass::Cosmetic;
    assert!(should_emit_task_snapshot(&snap, &mut last_emitted, t0));

    // 10ms 内的第二帧 Cosmetic 被节流
    let now = t0 + Duration::from_millis(10);
    assert!(!should_emit_task_snapshot(&snap, &mut last_emitted, now));

    // 但同窗口内的 Structural 帧必须无条件放行
    snap.change_class = TaskChangeClass::Structural;
    assert!(should_emit_task_snapshot(&snap, &mut last_emitted, now));

    // 终态帧也必须无条件放行并清理节流记录
    snap.state = TaskState::Succeeded;
    snap.change_class = TaskChangeClass::Structural;
    assert!(should_emit_task_snapshot(&snap, &mut last_emitted, now));
    assert!(!last_emitted.contains_key("task-1"));
}

#[test]
fn silent_ai_execution_snapshots_emit_while_other_silent_tasks_stay_suppressed() {
    let mut last_emitted: HashMap<String, Instant> = HashMap::new();
    let now = Instant::now();

    let mut hidden_sync = TaskSnapshot::empty("sync-hidden");
    hidden_sync.kind = TaskKind::ConversationSync;
    hidden_sync.user_visible = false;
    assert!(!should_emit_task_snapshot(
        &hidden_sync,
        &mut last_emitted,
        now
    ));

    let mut hidden_ai = TaskSnapshot::empty("ai-hidden");
    hidden_ai.kind = TaskKind::AiExecution;
    hidden_ai.user_visible = false;
    hidden_ai.change_class = TaskChangeClass::Structural;
    assert!(should_emit_task_snapshot(&hidden_ai, &mut last_emitted, now));
}

/// T13 / ADR-0029: desktop consumes the web bridge only through the curated
/// `asset_service::web_bridge` namespace re-exported from the `web_bridge` slice.
mod web_bridge {
    use asset_service::web_bridge::{
        WebBridgePairingCodeView, WebBridgeRuntime, WebBridgeService, WebBridgeState,
        WebBridgeStatusView, WebCompanionInstanceView, WebCompanionSyncOutcome,
        WebCompanionSyncParams, WebCompanionSyncResult, DEFAULT_BRIDGE_PORT,
    };

    #[test]
    fn namespace_exposes_the_curated_web_bridge_surface() {
        assert_eq!(DEFAULT_BRIDGE_PORT, 47329);
        let _ = std::any::type_name::<WebBridgeService>();
        let _ = std::any::type_name::<WebBridgeRuntime>();
        let _ = std::any::type_name::<WebBridgeState>();
        let _ = std::any::type_name::<WebCompanionInstanceView>();
        let _ = std::any::type_name::<WebBridgeStatusView>();
    }

    #[test]
    fn sync_params_and_result_keep_their_wire_shape() {
        let params: WebCompanionSyncParams = serde_json::from_value(serde_json::json!({
            "site_ids": ["gemini-web"],
            "account_identifiers": ["alice@example.com"],
            "mode": "incremental"
        }))
        .expect("deserialize sync params");
        assert_eq!(params.site_ids, vec!["gemini-web".to_string()]);
        assert_eq!(
            params.account_identifiers,
            Some(vec!["alice@example.com".to_string()])
        );
        assert_eq!(params.mode.as_deref(), Some("incremental"));
        let defaults: WebCompanionSyncParams =
            serde_json::from_value(serde_json::json!({})).expect("defaults");
        assert!(defaults.site_ids.is_empty());
        assert!(defaults.account_identifiers.is_none());
        assert!(defaults.mode.is_none());

        let result: WebCompanionSyncResult = serde_json::from_value(serde_json::json!({
            "outcome": "companion_offline"
        }))
        .expect("deserialize sync result");
        assert_eq!(result.outcome, WebCompanionSyncOutcome::CompanionOffline);
        assert!(result.task_id.is_none());
        assert!(result.site_reports.is_empty());

        let code = WebBridgePairingCodeView {
            code: "1234-5678".to_string(),
            expires_in_seconds: 300,
        };
        let value = serde_json::to_value(&code).expect("serialize pairing code");
        assert_eq!(value["code"], serde_json::json!("1234-5678"));
        assert_eq!(value["expires_in_seconds"], serde_json::json!(300));
    }
}
