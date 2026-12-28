use std::{collections::HashMap, fs};

use agent_contracts::{
    PlanStepStatus, PlanUpdateKind, ProviderEvent, ProviderInstanceId, RuntimeRequestKind,
    SubagentStatus, ThreadId, ToolCallKind, ToolCallStatus, TurnId, TurnTerminalStatus,
};
use serde_json::json;
use tempfile::tempdir;

use super::*;

fn mapper() -> ClaudeEventMapper {
    ClaudeEventMapper::new(
        ThreadId::parse("thread-1").expect("thread"),
        ProviderInstanceId::parse("claude-work").expect("instance"),
        &HashMap::new(),
        "/tmp",
    )
}

fn turn() -> TurnId {
    TurnId::parse("turn-1").expect("turn")
}

#[test]
fn assistant_text_tools_and_results_share_item_ids() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    let events = mapper.handle_frame(&json!({
        "type": "assistant",
        "message": {
            "id": "msg-1",
            "content": [
                { "type": "text", "text": "Here you go" },
                { "type": "tool_use", "id": "tool-1", "name": "Bash", "input": { "command": "ls" } },
                { "type": "tool_use", "id": "tool-2", "name": "Edit", "input": { "file_path": "/tmp/a.rs" } }
            ]
        }
    }));
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::TextCompleted { full_text, .. } if full_text == "Here you go"
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::ToolCallStarted { tool_name, kind, .. }
            if tool_name == "Bash" && *kind == ToolCallKind::CommandExecution
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::FileChanged { changes, .. }
            if changes[0].path == "/tmp/a.rs"
    )));

    let completed = mapper.handle_frame(&json!({
        "type": "user",
        "message": {
            "content": [
                { "type": "tool_result", "tool_use_id": "tool-1", "content": "ok" }
            ]
        }
    }));
    assert_eq!(completed.len(), 1);
    match &completed[0] {
        ProviderEvent::ToolCallCompleted {
            item_id,
            status,
            output,
            ..
        } => {
            assert_eq!(item_id.as_str(), "claude-item-tool-1");
            assert_eq!(*status, ToolCallStatus::Completed);
            assert_eq!(output, &Some(json!("ok")));
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn streamed_text_and_reasoning_are_forwarded_and_snapshots_deduped() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    mapper.handle_frame(&json!({
        "type": "stream_event",
        "event": { "type": "message_start", "message": { "id": "msg-2" } }
    }));
    let deltas = mapper.handle_frame(&json!({
        "type": "stream_event",
        "event": {
            "type": "content_block_delta",
            "delta": { "type": "thinking_delta", "thinking": "weighing options" }
        }
    }));
    assert!(matches!(
        &deltas[0],
        ProviderEvent::ReasoningDelta { delta, .. } if delta == "weighing options"
    ));
    let deltas = mapper.handle_frame(&json!({
        "type": "stream_event",
        "event": {
            "type": "content_block_delta",
            "delta": { "type": "text_delta", "text": "Hel" }
        }
    }));
    assert!(matches!(
        &deltas[0],
        ProviderEvent::TextDelta { delta, .. } if delta == "Hel"
    ));

    let snapshot = mapper.handle_frame(&json!({
        "type": "assistant",
        "message": {
            "id": "msg-2",
            "content": [
                { "type": "thinking", "thinking": "weighing options" },
                { "type": "text", "text": "Hello" }
            ]
        }
    }));
    assert!(snapshot
        .iter()
        .any(|event| matches!(event, ProviderEvent::TextCompleted { full_text, .. } if full_text == "Hello")));
    assert!(!snapshot
        .iter()
        .any(|event| matches!(event, ProviderEvent::ReasoningDelta { .. })));
}

#[test]
fn exit_plan_mode_and_todo_write_emit_plan_artifacts() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    let events = mapper.handle_frame(&json!({
        "type": "assistant",
        "message": {
            "id": "msg-plan",
            "content": [
                { "type": "tool_use", "id": "tool-plan", "name": "ExitPlanMode", "input": { "plan": "# Plan" } },
                {
                    "type": "tool_use",
                    "id": "tool-todo",
                    "name": "TodoWrite",
                    "input": {
                        "todos": [
                            { "content": "step a", "status": "in_progress" },
                            { "content": "step b", "status": "completed" }
                        ]
                    }
                }
            ]
        }
    }));
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::PlanUpdated { kind: PlanUpdateKind::ProposedPlan, markdown: Some(markdown), .. }
            if markdown == "# Plan"
    )));
    let todo = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::PlanUpdated {
                kind: PlanUpdateKind::TodoList,
                steps,
                ..
            } => Some(steps),
            _ => None,
        })
        .expect("todo plan");
    assert_eq!(todo.len(), 2);
    assert_eq!(todo[0].status, PlanStepStatus::Running);
    assert_eq!(todo[1].status, PlanStepStatus::Completed);
}

#[test]
fn tool_control_requests_become_approvals_and_questions() {
    let mapper = mapper();
    let approval = mapper
        .handle_control_request(&json!({
            "type": "control_request",
            "request_id": "req-1",
            "request": {
                "subtype": "can_use_tool",
                "tool_name": "Bash",
                "input": { "command": "rm -rf build" }
            }
        }))
        .expect("approval");
    match &approval.event {
        ProviderEvent::ApprovalRequested {
            request_id,
            kind,
            prompt,
            tool_name,
            command,
            raw_input,
            options,
            ..
        } => {
            assert_eq!(request_id.as_str(), "claude-request-req-1");
            assert_eq!(*kind, RuntimeRequestKind::Command);
            assert_eq!(prompt, "rm -rf build");
            assert_eq!(tool_name.as_deref(), Some("Bash"));
            assert_eq!(command.as_deref(), Some("rm -rf build"));
            assert_eq!(
                raw_input
                    .as_ref()
                    .and_then(|v| v.get("command"))
                    .and_then(Value::as_str),
                Some("rm -rf build")
            );
            assert_eq!(options.len(), 4);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(matches!(
        approval.pending,
        ClaudePendingRequest::Approval {
            kind: RuntimeRequestKind::Command,
            ..
        }
    ));

    let question = mapper
        .handle_control_request(&json!({
            "type": "control_request",
            "request_id": "req-2",
            "request": {
                "subtype": "can_use_tool",
                "tool_name": "AskUserQuestion",
                "input": {
                    "questions": [{
                        "header": "Target",
                        "question": "Which environment?",
                        "multiSelect": false,
                        "options": [
                            { "label": "Staging", "description": "safe" },
                            { "label": "Production", "description": "live" }
                        ]
                    }]
                }
            }
        }))
        .expect("question");
    match &question.event {
        ProviderEvent::UserInputRequested { questions, .. } => {
            assert_eq!(questions.len(), 1);
            assert_eq!(questions[0].question, "Which environment?");
            assert_eq!(questions[0].options.len(), 2);
            assert!(questions[0].allow_custom_answer);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(matches!(
        question.pending,
        ClaudePendingRequest::UserInput { .. }
    ));

    assert!(mapper
        .handle_control_request(&json!({
            "type": "control_request",
            "request_id": "req-3",
            "request": { "subtype": "get_usage" }
        }))
        .is_none());
}

#[test]
fn result_frames_report_usage_and_terminal_status() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    let events = mapper.handle_frame(&json!({
        "type": "result",
        "subtype": "success",
        "is_error": false,
        "num_turns": 1,
        "usage": {
            "input_tokens": 5,
            "cache_read_input_tokens": 2,
            "output_tokens": 7
        },
        "total_cost_usd": 0.1
    }));
    assert!(matches!(
        &events[0],
        ProviderEvent::TurnUsageReported { usage, .. }
            if usage.input_tokens == 5 && usage.output_tokens == 7 && usage.cost_usd == Some(0.1)
    ));
    assert!(matches!(
        &events[1],
        ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Completed,
            error: None,
            thread_reusable: true,
            ..
        }
    ));
    assert!(mapper.active_turn().is_none());

    mapper.expect_turn(turn());
    let events = mapper.handle_frame(&json!({
        "type": "result",
        "subtype": "error_during_execution",
        "is_error": true,
        "api_error_status": 429,
        "result": "Rate limited by Anthropic.",
        "num_turns": 1
    }));
    match &events[1] {
        ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Failed,
            error: Some(error),
            thread_reusable: false,
            ..
        } => assert!(error.is_usage_limit()),
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn background_task_results_do_not_settle_the_parent_turn() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    let events = mapper.handle_frame(&json!({
        "type": "result",
        "subtype": "success",
        "num_turns": 0,
        "origin": { "kind": "task-notification" }
    }));
    assert!(events.is_empty());
    assert_eq!(mapper.active_turn(), Some(turn()));

    let events = mapper.handle_frame(&json!({
        "type": "result",
        "subtype": "success",
        "num_turns": 1
    }));
    assert!(matches!(
        &events[1],
        ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Completed,
            ..
        }
    ));
}

#[test]
fn interrupted_results_settle_as_interrupted() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    let events = mapper.handle_frame(&json!({
        "type": "result",
        "subtype": "error_during_execution",
        "is_error": true,
        "terminal_reason": "aborted_streaming",
        "num_turns": 1
    }));
    assert!(matches!(
        &events[1],
        ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Interrupted,
            ..
        }
    ));
}

#[test]
fn rate_limit_events_update_usage_windows() {
    let mut mapper = mapper();
    let events = mapper.handle_frame(&json!({
        "type": "rate_limit_event",
        "rate_limit_info": {
            "status": "rejected",
            "rateLimitType": "five_hour",
            "resetsAt": 1_800_000_000
        }
    }));
    match &events[0] {
        ProviderEvent::UsageLimitsUpdated { limits, .. } => {
            assert_eq!(limits.windows.len(), 1);
            assert_eq!(limits.windows[0].used_percent, 100.0);
            assert!(limits.windows[0].resets_at.is_some());
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn background_tasks_stream_output_and_clear_on_notification() {
    let temp = tempdir().expect("temp");
    let env = HashMap::from([(
        "CLAUDE_CODE_TMPDIR".to_string(),
        temp.path().to_string_lossy().to_string(),
    )]);
    let root = crate::drivers::claude::task_output::task_output_root(&env, "/tmp");
    let tasks = root.join("project").join("session-1").join("tasks");
    fs::create_dir_all(&tasks).expect("tasks");
    fs::write(tasks.join("task-1.output"), "running step\n").expect("output");

    let mut mapper = ClaudeEventMapper::new(
        ThreadId::parse("thread-1").expect("thread"),
        ProviderInstanceId::parse("claude-work").expect("instance"),
        &env,
        "/tmp",
    );
    mapper.expect_turn(turn());
    mapper.set_session_id("session-1".to_string());

    let started = mapper.handle_frame(&json!({
        "type": "system",
        "subtype": "task_started",
        "task_id": "task-1",
        "tool_use_id": "tool-9",
        "description": "Index the workspace"
    }));
    assert!(started.iter().any(|event| matches!(
        event,
        ProviderEvent::SubagentUpdated {
            status: SubagentStatus::Running,
            prompt_summary: Some(summary),
            ..
        } if summary == "Index the workspace"
    )));
    assert!(started.iter().any(|event| matches!(
        event,
        ProviderEvent::BackgroundWorkUpdated {
            pending_count: 1,
            ..
        }
    )));
    assert_eq!(mapper.background_count(), 1);

    let progress = mapper.handle_frame(&json!({
        "type": "system",
        "subtype": "task_progress",
        "task_id": "task-1",
        "summary": "indexed 10 files"
    }));
    assert!(progress.iter().any(|event| matches!(
        event,
        ProviderEvent::ToolCallOutputDelta { item_id, chunk, .. }
            if item_id.as_str() == "claude-item-tool-9" && chunk == "running step\n"
    )));

    let finished = mapper.handle_frame(&json!({
        "type": "system",
        "subtype": "task_notification",
        "task_id": "task-1",
        "status": "completed",
        "summary": "indexed 42 files"
    }));
    assert!(finished.iter().any(|event| matches!(
        event,
        ProviderEvent::SubagentUpdated {
            status: SubagentStatus::Completed,
            result_summary: Some(summary),
            ..
        } if summary == "indexed 42 files"
    )));
    assert!(finished.iter().any(|event| matches!(
        event,
        ProviderEvent::BackgroundWorkUpdated {
            pending_count: 0,
            ..
        }
    )));
    assert_eq!(mapper.background_count(), 0);
}
