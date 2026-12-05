use agent_client_protocol::schema::v1::{SessionNotification, StopReason};
use agent_contracts::{
    PlanStepStatus, ProviderEvent, SubagentStatus, ThreadId, ToolCallKind, ToolCallStatus, TurnId,
    TurnTerminalStatus,
};
use chrono::{DateTime, TimeZone as _, Utc};
use serde_json::{json, Value};

use super::*;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 26, 12, 0, 0)
        .single()
        .expect("time")
}

fn projector() -> AntigravityTurnProjector {
    AntigravityTurnProjector::new(
        ThreadId::parse("thread-1").expect("thread"),
        TurnId::parse("turn-1").expect("turn"),
    )
}

fn notification(value: Value) -> SessionNotification {
    serde_json::from_value(value).expect("session notification")
}

fn text_chunk(text: &str) -> SessionNotification {
    notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": text }
        }
    }))
}

#[test]
fn recorded_stream_projects_text_reasoning_tools_and_terminal() {
    let mut projector = projector();
    let events = projector.project_notification(&text_chunk("Hello "));
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0], ProviderEvent::TextDelta { delta, .. } if delta == "Hello "));
    projector.project_notification(&text_chunk("world"));

    let thought = notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "agent_thought_chunk",
            "content": { "type": "text", "text": "thinking" }
        }
    }));
    let events = projector.project_notification(&thought);
    assert!(
        matches!(&events[0], ProviderEvent::ReasoningDelta { delta, .. } if delta == "thinking")
    );

    let tool = notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-1",
            "title": "Run ls",
            "kind": "execute",
            "status": "pending",
            "rawInput": { "CommandLine": "ls -la" }
        }
    }));
    let events = projector.project_notification(&tool);
    assert!(matches!(
        &events[0],
        ProviderEvent::ToolCallStarted { tool_name, kind, .. }
            if tool_name == "Run ls" && *kind == ToolCallKind::CommandExecution
    ));

    let update = notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-1",
            "status": "completed",
            "rawOutput": { "exitCode": 0, "combinedOutput": "ok" }
        }
    }));
    let events = projector.project_notification(&update);
    assert!(matches!(
        &events[0],
        ProviderEvent::ToolCallCompleted { status, exit_code, .. }
            if *status == ToolCallStatus::Completed && *exit_code == Some(0)
    ));

    let terminal = projector.finish_prompt(StopReason::EndTurn, None, now());
    assert!(
        matches!(&terminal[0], ProviderEvent::TextCompleted { full_text, .. } if full_text == "Hello world")
    );
    assert!(matches!(
        &terminal[1],
        ProviderEvent::TurnTerminal { status, error: None, .. } if *status == TurnTerminalStatus::Completed
    ));
}

#[test]
fn subagent_batches_are_read_only_and_never_end_the_parent_turn() {
    let mut projector = projector();
    let call = notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-subagents",
            "title": "Run invoke_subagent",
            "kind": "other",
            "status": "pending",
            "rawInput": { "Subagents": [
                { "Role": "Researcher", "Prompt": "Find the API docs" },
                { "Role": "Writer", "Prompt": "Draft the summary" }
            ] }
        }
    }));
    let events = projector.project_notification(&call);
    let subagents: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            ProviderEvent::SubagentUpdated {
                role,
                status,
                prompt_summary,
                ..
            } => Some((role.clone(), *status, prompt_summary.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(subagents.len(), 2);
    assert_eq!(subagents[0].0, "Researcher");
    assert_eq!(subagents[0].1, SubagentStatus::Running);
    assert_eq!(subagents[0].2.as_deref(), Some("Find the API docs"));
    assert_eq!(projector.running_subagent_count(), 2);

    let completed = notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-subagents",
            "status": "completed",
            "rawOutput": "both children finished"
        }
    }));
    let events = projector.project_notification(&completed);
    assert!(events
        .iter()
        .all(|event| !matches!(event, ProviderEvent::TurnTerminal { .. })));
    let settled: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            ProviderEvent::SubagentUpdated { status, role, .. } => Some((role.clone(), *status)),
            _ => None,
        })
        .collect();
    assert_eq!(
        settled,
        vec![
            ("Researcher".to_string(), SubagentStatus::Completed),
            ("Writer".to_string(), SubagentStatus::Completed),
        ]
    );
    assert_eq!(projector.running_subagent_count(), 0);

    let terminal = projector.finish_prompt(StopReason::EndTurn, None, now());
    assert!(events
        .iter()
        .all(|event| !matches!(event, ProviderEvent::BackgroundWorkUpdated { .. })));
    assert!(terminal.iter().any(|event| matches!(
        event,
        ProviderEvent::TurnTerminal { status, .. } if *status == TurnTerminalStatus::Completed
    )));
}

#[test]
fn unfinished_subagents_are_reported_as_background_work_at_turn_end() {
    let mut projector = projector();
    projector.project_notification(&notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-swarm",
            "title": "Run swarm",
            "kind": "other",
            "status": "in_progress",
            "rawInput": { "action": "add", "brief": "solo worker" }
        }
    })));
    let terminal = projector.finish_prompt(StopReason::EndTurn, None, now());
    assert!(terminal.iter().any(|event| matches!(
        event,
        ProviderEvent::BackgroundWorkUpdated {
            pending_count: 1,
            ..
        }
    )));
    assert!(terminal.iter().any(|event| matches!(
        event,
        ProviderEvent::TurnTerminal { status, .. } if *status == TurnTerminalStatus::Completed
    )));
}

#[test]
fn quota_refusal_becomes_a_structured_terminal_error() {
    let mut projector = projector();
    projector.project_notification(&text_chunk("partial"));
    let terminal = projector.finish_prompt(
        StopReason::Refusal,
        Some("Error 429, Message: quota gone, Status: RESOURCE_EXHAUSTED [reason:QUOTA_EXHAUSTED quotaResetDelay:30s]"),
        now(),
    );
    let error = terminal.iter().find_map(|event| match event {
        ProviderEvent::TurnTerminal { status, error, .. } => {
            assert_eq!(*status, TurnTerminalStatus::Failed);
            Some(error.clone().expect("error"))
        }
        _ => None,
    });
    let error = error.expect("terminal error");
    assert!(error.is_usage_limit());
    assert_eq!(
        error.resets_at(),
        Some(now() + chrono::Duration::seconds(30))
    );
}

#[test]
fn update_steps_tool_calls_become_todo_plans() {
    let mut projector = projector();
    let events = projector.project_notification(&notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-plan",
            "title": "Run update_steps",
            "kind": "other",
            "status": "pending",
            "rawInput": { "steps": [
                { "title": "Inspect repo", "status": "done" },
                { "title": "Write code", "status": "in_progress" }
            ] }
        }
    })));
    let plan = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::PlanUpdated { steps, kind, .. } => Some((*kind, steps.clone())),
            _ => None,
        })
        .expect("plan");
    assert_eq!(plan.0, PlanUpdateKind::TodoList);
    assert_eq!(plan.1[0].status, PlanStepStatus::Completed);
    assert_eq!(plan.1[1].status, PlanStepStatus::Running);
    assert_eq!(plan.1[1].text, "Write code");
}

#[test]
fn native_plan_updates_project_to_todo_steps() {
    let mut projector = projector();
    let events = projector.project_notification(&notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "plan",
            "entries": [
                { "content": "First", "priority": "medium", "status": "pending" },
                { "content": "Second", "priority": "high", "status": "completed" }
            ]
        }
    })));
    assert!(matches!(
        &events[0],
        ProviderEvent::PlanUpdated { steps, .. }
            if steps.len() == 2 && steps[1].status == PlanStepStatus::Completed
    ));
}

#[test]
fn diff_content_projects_file_changes() {
    let mut projector = projector();
    let events = projector.project_notification(&notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-edit",
            "title": "Run edit",
            "kind": "edit",
            "status": "pending",
            "rawInput": { "path": "/workspace/src/main.rs" },
            "content": [{
                "type": "diff",
                "path": "/workspace/src/main.rs",
                "oldText": "fn old() {}",
                "newText": "fn new() {}"
            }]
        }
    })));
    let change = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::FileChanged { changes, .. } => changes.first().cloned(),
            _ => None,
        })
        .expect("file change");
    assert_eq!(change.path, "/workspace/src/main.rs");
    assert_eq!(change.operation, FileChangeOperation::Modify);
    assert!(change.diff.expect("diff").contains("+fn new() {}"));
}

#[test]
fn config_option_updates_project_descriptors() {
    let mut projector = projector();
    let events = projector.project_notification(&notification(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "config_option_update",
            "configOptions": [{
                "id": "model",
                "name": "Model",
                "category": "model",
                "type": "select",
                "currentValue": "gemini-3-pro",
                "options": [{ "value": "gemini-3-pro", "name": "Gemini 3 Pro" }]
            }]
        }
    })));
    assert!(matches!(
        &events[0],
        ProviderEvent::ConfigOptionsUpdated { options, .. }
            if matches!(&options[0], ProviderOptionDescriptor::Select { current_value, .. }
                if current_value.as_deref() == Some("gemini-3-pro"))
    ));
}

#[test]
fn a_two_turn_replay_starts_each_turn_from_a_clean_projection() {
    let fixture = [text_chunk("first turn"), text_chunk("second part")];
    let mut first = projector();
    for frame in &fixture {
        first.project_notification(frame);
    }
    let terminal = first.finish_prompt(StopReason::EndTurn, None, now());
    assert!(terminal.iter().any(|event| matches!(
        event,
        ProviderEvent::TextCompleted { full_text, .. } if full_text == "first turnsecond part"
    )));

    let mut second = AntigravityTurnProjector::new(
        ThreadId::parse("thread-1").expect("thread"),
        TurnId::parse("turn-2").expect("turn"),
    );
    second.project_notification(&text_chunk("fresh"));
    let terminal = second.finish_prompt(StopReason::Cancelled, None, now());
    assert!(terminal.iter().any(|event| matches!(
        event,
        ProviderEvent::TurnTerminal { status, .. } if *status == TurnTerminalStatus::Cancelled
    )));
}
