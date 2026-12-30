use super::map_provider_event_to_session_event;
use crate::agents::session_events::{
    SessionEventDelivery, SessionEventKind, SessionProcessingState, SessionTaskStatus,
    SessionToolState,
};
use agent_contracts::{
    ItemId, ProviderError, ProviderEvent, SubagentId, SubagentStatus, ThreadId, ToolCallKind,
    ToolCallStatus, TurnId, TurnTerminalStatus,
};

fn thread_id() -> ThreadId {
    ThreadId::parse("thread-1").expect("valid thread id")
}

fn turn_id() -> TurnId {
    TurnId::parse("turn-1").expect("valid turn id")
}

fn item_id(val: &str) -> ItemId {
    ItemId::parse(val).expect("valid item id")
}

#[test]
fn maps_text_tool_subagent_and_terminal_events() {
    let text = map_provider_event_to_session_event(
        "exec-1",
        &ProviderEvent::TextDelta {
            thread_id: thread_id(),
            turn_id: turn_id(),
            item_id: Some(item_id("msg-1")),
            message_id: None,
            delta: "hello".to_string(),
        },
    )
    .expect("text delta mapped");
    assert_eq!(text.identity.item_id, "msg-1");
    assert_eq!(text.delivery, SessionEventDelivery::Live);
    assert_eq!(
        text.kind,
        SessionEventKind::AssistantTextDelta {
            text: "hello".to_string()
        }
    );

    let tool_start = map_provider_event_to_session_event(
        "exec-1",
        &ProviderEvent::ToolCallStarted {
            thread_id: thread_id(),
            turn_id: turn_id(),
            item_id: item_id("tool-1"),
            tool_name: "read".to_string(),
            kind: ToolCallKind::DynamicToolCall,
            input: None,
        },
    )
    .expect("tool start mapped");
    assert_eq!(tool_start.identity.item_id, "tool-1");
    assert!(matches!(
        tool_start.kind,
        SessionEventKind::ToolStart { .. }
    ));

    let tool_delta = map_provider_event_to_session_event(
        "exec-1",
        &ProviderEvent::ToolCallOutputDelta {
            thread_id: thread_id(),
            turn_id: turn_id(),
            item_id: item_id("tool-1"),
            chunk: "line".to_string(),
        },
    )
    .expect("tool delta mapped");
    assert!(matches!(
        tool_delta.kind,
        SessionEventKind::ToolUpdate {
            state: SessionToolState::Running,
            ..
        }
    ));

    let tool_done = map_provider_event_to_session_event(
        "exec-1",
        &ProviderEvent::ToolCallCompleted {
            thread_id: thread_id(),
            turn_id: turn_id(),
            item_id: item_id("tool-1"),
            status: ToolCallStatus::Completed,
            output: None,
            exit_code: None,
            error: None,
        },
    )
    .expect("tool done mapped");
    assert!(matches!(
        tool_done.kind,
        SessionEventKind::ToolResult { success: true, .. }
    ));

    let subagent = map_provider_event_to_session_event(
        "exec-1",
        &ProviderEvent::SubagentUpdated {
            thread_id: thread_id(),
            subagent_id: SubagentId::parse("sub-1").expect("valid subagent id"),
            parent_turn_id: Some(turn_id()),
            role: "worker".to_string(),
            status: SubagentStatus::Failed,
            prompt_summary: None,
            progress: None,
            result_summary: None,
            child_thread_id: None,
            native_session_id: None,
        },
    )
    .expect("subagent mapped");
    assert_eq!(
        subagent.kind,
        SessionEventKind::TaskStatus {
            status: SessionTaskStatus::Failed
        }
    );

    let failed = map_provider_event_to_session_event(
        "exec-1",
        &ProviderEvent::TurnTerminal {
            thread_id: thread_id(),
            turn_id: turn_id(),
            provider_turn_id: None,
            status: TurnTerminalStatus::Failed,
            error: Some(ProviderError::Other {
                message: "boom".to_string(),
                retryable: true,
            }),
            prompt_dropped: false,
            thread_reusable: false,
        },
    )
    .expect("terminal failed mapped");
    assert!(matches!(
        failed.kind,
        SessionEventKind::Error {
            retryable: true,
            ..
        }
    ));
}

#[test]
fn maps_startup_phase_and_ignores_non_stream_events() {
    let processing = map_provider_event_to_session_event(
        "exec-1",
        &ProviderEvent::StartupPhase {
            thread_id: Some(thread_id()),
            phase: Some("processing".to_string()),
        },
    )
    .expect("processing mapped");
    assert_eq!(
        processing.kind,
        SessionEventKind::Processing {
            state: SessionProcessingState::Active
        }
    );

    let empty = map_provider_event_to_session_event(
        "exec-1",
        &ProviderEvent::StartupPhase {
            thread_id: Some(thread_id()),
            phase: None,
        },
    );
    assert!(empty.is_none());
}
