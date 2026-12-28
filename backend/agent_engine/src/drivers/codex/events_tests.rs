use agent_contracts::{
    ProviderEvent, ProviderInstanceId, RuntimeRequestKind, ThreadId, TurnId, TurnTerminalStatus,
};
use serde_json::json;

use super::*;

fn mapper() -> CodexEventMapper {
    CodexEventMapper::new(
        ThreadId::parse("thread-1").expect("thread"),
        ProviderInstanceId::parse("codex-work").expect("instance"),
        "native-thread-1",
    )
}

fn turn() -> TurnId {
    TurnId::parse("turn-1").expect("turn")
}

#[test]
fn maps_turn_text_and_terminal_frames() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());

    let started = mapper.handle_notification(
        "turn/started",
        &json!({ "turn": { "id": "native-turn-1" } }),
    );
    assert!(matches!(
        started.as_slice(),
        [ProviderEvent::TurnStarted { turn_id, .. }] if turn_id.as_str() == "turn-1"
    ));

    let delta = mapper.handle_notification(
        "item/agentMessage/delta",
        &json!({ "turnId": "native-turn-1", "itemId": "item-1", "delta": "Hello" }),
    );
    assert!(matches!(
        delta.as_slice(),
        [ProviderEvent::TextDelta { delta, .. }] if delta == "Hello"
    ));

    let completed = mapper.handle_notification(
        "item/completed",
        &json!({
            "turnId": "native-turn-1",
            "item": {
                "id": "item-1",
                "type": "agentMessage",
                "text": "Hello world",
            },
        }),
    );
    assert!(matches!(
        completed.as_slice(),
        [ProviderEvent::TextCompleted { full_text, .. }] if full_text == "Hello world"
    ));

    let terminal = mapper.handle_notification(
        "turn/completed",
        &json!({ "turn": { "id": "native-turn-1", "status": "completed" } }),
    );
    assert!(matches!(
        terminal.as_slice(),
        [ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Completed,
            ..
        }]
    ));
    // Duplicate terminal frames are suppressed.
    assert!(mapper
        .handle_notification(
            "turn/completed",
            &json!({ "turn": { "id": "native-turn-1", "status": "completed" } }),
        )
        .is_empty());
}

#[test]
fn maps_tool_items_and_output() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    mapper.handle_notification(
        "turn/started",
        &json!({ "turn": { "id": "native-turn-1" } }),
    );

    let started = mapper.handle_notification(
        "item/started",
        &json!({
            "turnId": "native-turn-1",
            "item": { "id": "cmd-1", "type": "commandExecution", "command": "ls" },
        }),
    );
    assert!(matches!(
        started.as_slice(),
        [ProviderEvent::ToolCallStarted {
            kind: ToolCallKind::CommandExecution,
            ..
        }]
    ));

    let output = mapper.handle_notification(
        "item/commandExecution/outputDelta",
        &json!({ "turnId": "native-turn-1", "itemId": "cmd-1", "delta": "a.txt\n" }),
    );
    assert!(matches!(
        output.as_slice(),
        [ProviderEvent::ToolCallOutputDelta { chunk, .. }] if chunk == "a.txt\n"
    ));

    let completed = mapper.handle_notification(
        "item/completed",
        &json!({
            "turnId": "native-turn-1",
            "item": { "id": "cmd-1", "type": "commandExecution", "status": "completed", "aggregatedOutput": "a.txt\n", "exitCode": 0 },
        }),
    );
    assert!(matches!(
        completed.as_slice(),
        [ProviderEvent::ToolCallCompleted {
            status: ToolCallStatus::Completed,
            exit_code: Some(0),
            ..
        }]
    ));
}

#[test]
fn maps_command_approval_request() {
    let mapper = mapper();
    let request = mapper
        .handle_server_request(
            &json!("rpc-1"),
            "item/commandExecution/requestApproval",
            &json!({
                "threadId": "native-thread-1",
                "turnId": "native-turn-1",
                "itemId": "cmd-1",
                "approvalId": "approval-1",
                "command": "rm -rf build",
                "reason": "cleanup",
            }),
        )
        .expect("approval");
    match &request.event {
        ProviderEvent::ApprovalRequested {
            request_id,
            kind: RuntimeRequestKind::Command,
            tool_name,
            command,
            raw_input,
            options,
            ..
        } => {
            assert_eq!(request_id.as_str(), "codex-request-approval-1");
            assert_eq!(tool_name.as_deref(), Some("command_execution"));
            assert_eq!(command.as_deref(), Some("rm -rf build"));
            assert_eq!(
                raw_input
                    .as_ref()
                    .and_then(|v| v.get("reason"))
                    .and_then(Value::as_str),
                Some("cleanup")
            );
            assert_eq!(options.len(), 4);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(matches!(
        request.pending,
        CodexPendingRequest::Approval { ref rpc_id, .. } if rpc_id == &json!("rpc-1")
    ));
}

#[test]
fn maps_structured_user_input_request() {
    let mapper = mapper();
    let request = mapper
        .handle_server_request(
            &json!(7),
            "item/tool/requestUserInput",
            &json!({
                "threadId": "native-thread-1",
                "turnId": "native-turn-1",
                "itemId": "question-1",
                "questions": [{
                    "id": "choice",
                    "header": "Confirm",
                    "question": "Which branch?",
                    "options": [
                        { "label": "main", "description": "Release branch" },
                        { "label": "dev", "description": "Integration branch" }
                    ],
                    "isOther": true,
                }],
            }),
        )
        .expect("user input");
    match &request.event {
        ProviderEvent::UserInputRequested { questions, .. } => {
            assert_eq!(questions.len(), 1);
            assert_eq!(questions[0].id, "choice");
            assert_eq!(questions[0].options.len(), 2);
            assert!(questions[0].allow_custom_answer);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(matches!(
        request.pending,
        CodexPendingRequest::UserInput { .. }
    ));
}

#[test]
fn maps_rate_limits_and_plan_updates() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    mapper.handle_notification(
        "turn/started",
        &json!({ "turn": { "id": "native-turn-1" } }),
    );

    let plan = mapper.handle_notification(
        "turn/plan/updated",
        &json!({
            "turnId": "native-turn-1",
            "explanation": "Investigate",
            "plan": [
                { "step": "Read logs", "status": "completed" },
                { "step": "Patch code", "status": "inProgress" }
            ],
        }),
    );
    assert!(matches!(
        plan.as_slice(),
        [ProviderEvent::PlanUpdated { kind: PlanUpdateKind::TodoList, steps, .. }] if steps.len() == 2
    ));

    let usage = mapper.handle_notification(
        "account/rateLimits/updated",
        &json!({
            "rateLimits": {
                "limitId": "codex",
                "primary": { "usedPercent": 25.0, "windowDurationMins": 300, "resetsAt": 1800000000 },
            },
        }),
    );
    match usage.as_slice() {
        [ProviderEvent::UsageLimitsUpdated { limits, .. }] => {
            assert_eq!(limits.windows.len(), 1);
            assert_eq!(limits.windows[0].used_percent, 25.0);
        }
        other => panic!("unexpected events: {other:?}"),
    }
}

/// Codex streams `item/started` / `item/completed` for the user's own message and the model's
/// answer too. Those must never surface as tool calls: the stateless one-shot no-tool lock
/// aborts on the first tool event, so a false positive makes every Codex one-shot fail before
/// the model can answer.
#[test]
fn conversational_items_are_never_reported_as_tool_calls() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    mapper.handle_notification(
        "turn/started",
        &json!({ "turn": { "id": "native-turn-1" } }),
    );

    for item_type in [
        "userMessage",
        "agentMessage",
        "reasoning",
        "plan",
        "todoList",
        "error",
    ] {
        let started = mapper.handle_notification(
            "item/started",
            &json!({
                "turnId": "native-turn-1",
                "item": { "id": format!("item-{item_type}"), "type": item_type },
            }),
        );
        assert!(
            started.is_empty(),
            "item/started for {item_type} must not become a tool call: {started:?}"
        );
    }

    for item_type in ["userMessage", "reasoning", "plan", "todoList", "error"] {
        let completed = mapper.handle_notification(
            "item/completed",
            &json!({
                "turnId": "native-turn-1",
                "item": { "id": format!("done-{item_type}"), "type": item_type },
            }),
        );
        assert!(
            completed.is_empty(),
            "item/completed for {item_type} must not become a tool call: {completed:?}"
        );
    }
}

/// A failed turn that is not a usage limit must keep the upstream message: swallowing it into
/// a bare「provider turn failed」makes an environment problem undiagnosable.
#[test]
fn a_failed_turn_keeps_its_upstream_message() {
    let mut mapper = mapper();
    mapper.expect_turn(turn());
    mapper.handle_notification(
        "turn/started",
        &json!({ "turn": { "id": "native-turn-1" } }),
    );

    let events = mapper.handle_notification(
        "turn/completed",
        &json!({
            "turn": {
                "id": "native-turn-1",
                "status": "failed",
                "error": {
                    "message": "The 'gpt-6-astra' model is not supported when using Codex with a ChatGPT account.",
                    "codexErrorInfo": "modelNotFound",
                },
            },
        }),
    );

    let error = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::TurnTerminal { error, .. } => error.clone(),
            _ => None,
        })
        .expect("a failed turn must carry an error");
    let rendered = error.to_string();
    assert!(
        rendered.contains("gpt-6-astra") && rendered.contains("modelNotFound"),
        "the upstream message must survive: {rendered}"
    );
}
