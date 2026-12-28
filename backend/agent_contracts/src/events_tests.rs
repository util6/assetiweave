use super::*;
use chrono::Utc;

#[test]
fn turn_usage_zero_detection_and_roundtrip() {
    let empty = TurnUsage::default();
    assert!(empty.is_all_zero());

    let populated = TurnUsage {
        input_tokens: 1200,
        cached_input_tokens: 800,
        cache_creation_tokens: 100,
        reasoning_tokens: 250,
        output_tokens: 300,
        cost_usd: Some(0.015),
        currency: Some("USD".to_string()),
        usage_status: TurnUsageStatus::Complete,
        has_subagents: false,
        models: vec!["claude-opus-5-5".to_string()],
    };
    assert!(!populated.is_all_zero());

    let encoded = serde_json::to_string(&populated).expect("serialize turn usage");
    let decoded: TurnUsage = serde_json::from_str(&encoded).expect("deserialize turn usage");
    assert_eq!(decoded, populated);
}

#[test]
fn provider_event_variants_roundtrip_json_cleanly() {
    let tid = ThreadId::parse("thread-1").expect("valid thread id");
    let turn_id = TurnId::parse("turn-1").expect("valid turn id");
    let reset = Utc::now();

    let events = vec![
        ProviderEvent::StartupPhase {
            thread_id: Some(tid.clone()),
            phase: Some("initializing".to_string()),
        },
        ProviderEvent::TextDelta {
            thread_id: tid.clone(),
            turn_id: turn_id.clone(),
            item_id: Some(ItemId::parse("item-1").expect("valid item id")),
            message_id: None,
            delta: "hello".to_string(),
        },
        ProviderEvent::ApprovalRequested {
            thread_id: tid.clone(),
            turn_id: Some(turn_id.clone()),
            request_id: RuntimeRequestId::parse("req-1").expect("valid req id"),
            kind: RuntimeRequestKind::Command,
            prompt: "Run cargo test?".to_string(),
            reason: None,
            tool_name: Some("command_execution".to_string()),
            command: Some("cargo test".to_string()),
            raw_input: Some(serde_json::json!({ "command": "cargo test" })),
            options: vec![ApprovalOption {
                option_id: "allow-once".to_string(),
                decision: ApprovalDecision::Accept,
                label: "Allow once".to_string(),
                warning: None,
            }],
        },
        ProviderEvent::SubagentUpdated {
            thread_id: tid.clone(),
            subagent_id: SubagentId::parse("sub-1").expect("valid subagent id"),
            parent_turn_id: Some(turn_id.clone()),
            role: "Codebase Researcher".to_string(),
            status: SubagentStatus::Running,
            prompt_summary: Some("Inspect contracts".to_string()),
            progress: Some("Reading files".to_string()),
            result_summary: None,
            child_thread_id: None,
            native_session_id: Some("native-sub-1".to_string()),
        },
        ProviderEvent::TurnTerminal {
            thread_id: tid,
            turn_id,
            provider_turn_id: None,
            status: TurnTerminalStatus::Failed,
            error: Some(ProviderError::usage_limit(Some(reset), "Quota exceeded")),
            prompt_dropped: false,
            thread_reusable: true,
        },
    ];

    for event in events {
        let json = serde_json::to_string(&event).expect("serialize provider event");
        let decoded: ProviderEvent =
            serde_json::from_str(&json).expect("deserialize provider event");
        assert_eq!(decoded, event);
    }
}
