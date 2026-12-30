use agent_client_protocol::schema::v1::SessionNotification;
use agent_contracts::{
    PlanStepStatus, ProviderEvent, ThreadId, ToolCallKind, ToolCallStatus, TurnId,
};

use super::normalize_notification;

fn thread() -> ThreadId {
    ThreadId::parse("thread-1").expect("thread")
}

fn turn() -> TurnId {
    TurnId::parse("turn-1").expect("turn")
}

fn notification(value: serde_json::Value) -> SessionNotification {
    serde_json::from_value(value).expect("session notification")
}

#[test]
fn maps_message_chunk_to_text_delta() {
    let events = normalize_notification(
        notification(serde_json::json!({
            "sessionId": "session-1",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "hello"}
            }
        })),
        &thread(),
        Some(&turn()),
    );
    assert_eq!(events.len(), 1);
    match &events[0] {
        ProviderEvent::TextDelta { delta, .. } => assert_eq!(delta, "hello"),
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn maps_thought_chunk_to_reasoning_delta() {
    let events = normalize_notification(
        notification(serde_json::json!({
            "sessionId": "session-1",
            "update": {
                "sessionUpdate": "agent_thought_chunk",
                "content": {"type": "text", "text": "thinking"}
            }
        })),
        &thread(),
        Some(&turn()),
    );
    assert!(matches!(events[0], ProviderEvent::ReasoningDelta { .. }));
}

#[test]
fn maps_tool_call_start_and_completion() {
    let start = normalize_notification(
        notification(serde_json::json!({
            "sessionId": "session-1",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "tool-1",
                "title": "Run tests",
                "kind": "execute",
                "status": "pending",
                "rawInput": {"command": "cargo test"}
            }
        })),
        &thread(),
        Some(&turn()),
    );
    match &start[0] {
        ProviderEvent::ToolCallStarted {
            kind, tool_name, ..
        } => {
            assert_eq!(*kind, ToolCallKind::CommandExecution);
            assert_eq!(tool_name, "Run tests");
        }
        other => panic!("unexpected event: {other:?}"),
    }

    let completed = normalize_notification(
        notification(serde_json::json!({
            "sessionId": "session-1",
            "update": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "tool-1",
                "status": "completed",
                "rawOutput": {"ok": true}
            }
        })),
        &thread(),
        Some(&turn()),
    );
    match &completed[0] {
        ProviderEvent::ToolCallCompleted { status, .. } => {
            assert_eq!(*status, ToolCallStatus::Completed);
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn maps_plan_update_to_steps() {
    let events = normalize_notification(
        notification(serde_json::json!({
            "sessionId": "session-1",
            "update": {
                "sessionUpdate": "plan",
                "entries": [
                    {"content": "first", "priority": "high", "status": "completed"},
                    {"content": "second", "priority": "medium", "status": "in_progress"}
                ]
            }
        })),
        &thread(),
        Some(&turn()),
    );
    match &events[0] {
        ProviderEvent::PlanUpdated { steps, .. } => {
            assert_eq!(steps.len(), 2);
            assert_eq!(steps[0].status, PlanStepStatus::Completed);
            assert_eq!(steps[1].status, PlanStepStatus::Running);
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn ignores_notifications_outside_a_turn() {
    let events = normalize_notification(
        notification(serde_json::json!({
            "sessionId": "session-1",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "late"}
            }
        })),
        &thread(),
        None,
    );
    assert!(events.is_empty());
}

#[test]
fn maps_config_option_update() {
    let events = normalize_notification(
        notification(serde_json::json!({
            "sessionId": "session-1",
            "update": {
                "sessionUpdate": "config_option_update",
                "configOptions": [{
                    "id": "reasoning",
                    "name": "Reasoning",
                    "type": "select",
                    "currentValue": "high",
                    "options": [
                        {"value": "high", "name": "High"},
                        {"value": "low", "name": "Low"}
                    ]
                }]
            }
        })),
        &thread(),
        Some(&turn()),
    );
    match &events[0] {
        ProviderEvent::ConfigOptionsUpdated { options, .. } => {
            assert_eq!(options.len(), 1);
            assert_eq!(
                crate::primitives::config_options::option_id(&options[0]),
                "reasoning"
            );
        }
        other => panic!("unexpected event: {other:?}"),
    }
}
