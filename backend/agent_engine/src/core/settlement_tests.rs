use agent_contracts::{
    ApprovalDecision, ItemId, ProviderEvent, RuntimeRequestId, SubagentId, SubagentStatus,
    ThreadId, ToolCallKind, ToolCallStatus, TurnId, TurnTerminalStatus,
};

use super::TurnSettlement;

fn thread() -> ThreadId {
    ThreadId::parse("thread-1").expect("thread")
}

fn turn() -> TurnId {
    TurnId::parse("turn-1").expect("turn")
}

fn item() -> ItemId {
    ItemId::parse("item-1").expect("item")
}

fn request() -> RuntimeRequestId {
    RuntimeRequestId::parse("request-1").expect("request")
}

#[test]
fn settles_open_tool_approval_question_and_subagent_once() {
    let mut settlement = TurnSettlement::new(thread(), turn());
    settlement.observe(&ProviderEvent::ToolCallStarted {
        thread_id: thread(),
        turn_id: turn(),
        item_id: item(),
        tool_name: "shell".to_string(),
        kind: ToolCallKind::CommandExecution,
        input: None,
    });
    settlement.observe(&ProviderEvent::ApprovalRequested {
        thread_id: thread(),
        turn_id: Some(turn()),
        request_id: request(),
        kind: agent_contracts::RuntimeRequestKind::Command,
        prompt: "run".to_string(),
        reason: None,
        tool_name: None,
        command: None,
        raw_input: None,
        options: Vec::new(),
    });
    settlement.observe(&ProviderEvent::UserInputRequested {
        thread_id: thread(),
        turn_id: Some(turn()),
        request_id: RuntimeRequestId::parse("question-1").expect("request"),
        questions: Vec::new(),
    });
    settlement.observe(&ProviderEvent::SubagentUpdated {
        thread_id: thread(),
        subagent_id: SubagentId::parse("subagent-1").expect("subagent"),
        parent_turn_id: Some(turn()),
        role: "researcher".to_string(),
        status: SubagentStatus::Running,
        prompt_summary: None,
        progress: None,
        result_summary: None,
        child_thread_id: None,
        native_session_id: None,
    });
    settlement.observe(&ProviderEvent::BackgroundWorkUpdated {
        thread_id: thread(),
        provider_turn_id: None,
        pending_count: 2,
    });

    let events = settlement.settle(TurnTerminalStatus::Interrupted, None, false, true);
    assert!(settlement.is_settled());

    let mut tool_settled = false;
    let mut approval_settled = false;
    let mut question_settled = false;
    let mut subagent_settled = false;
    let mut background_zeroed = false;
    let mut terminal = false;
    for event in &events {
        match event {
            ProviderEvent::ToolCallCompleted {
                status, item_id, ..
            } if item_id == &item() => {
                assert_eq!(*status, ToolCallStatus::Cancelled);
                tool_settled = true;
            }
            ProviderEvent::ApprovalResolved {
                request_id,
                decision,
                ..
            } if request_id == &request() => {
                assert_eq!(*decision, ApprovalDecision::Cancel);
                approval_settled = true;
            }
            ProviderEvent::UserInputResolved {
                request_id,
                answers,
                ..
            } if request_id.as_str() == "question-1" => {
                assert!(answers.is_empty());
                question_settled = true;
            }
            ProviderEvent::SubagentUpdated { status, .. } => {
                assert_eq!(*status, SubagentStatus::Cancelled);
                subagent_settled = true;
            }
            ProviderEvent::BackgroundWorkUpdated { pending_count, .. } => {
                assert_eq!(*pending_count, 0);
                background_zeroed = true;
            }
            ProviderEvent::TurnTerminal { status, .. } => {
                assert_eq!(*status, TurnTerminalStatus::Interrupted);
                terminal = true;
            }
            _ => {}
        }
    }
    assert!(tool_settled && approval_settled && question_settled);
    assert!(subagent_settled && background_zeroed && terminal);
    assert!(settlement
        .settle(TurnTerminalStatus::Failed, None, false, false)
        .is_empty());
}

#[test]
fn resolved_requests_are_not_re_settled() {
    let mut settlement = TurnSettlement::new(thread(), turn());
    let request_id = request();
    settlement.observe(&ProviderEvent::ApprovalRequested {
        thread_id: thread(),
        turn_id: Some(turn()),
        request_id: request_id.clone(),
        kind: agent_contracts::RuntimeRequestKind::FileRead,
        prompt: "read".to_string(),
        reason: None,
        tool_name: None,
        command: None,
        raw_input: None,
        options: Vec::new(),
    });
    settlement.observe(&ProviderEvent::ApprovalResolved {
        thread_id: thread(),
        request_id,
        decision: ApprovalDecision::Accept,
        feedback: None,
    });
    let events = settlement.settle(TurnTerminalStatus::Completed, None, false, true);
    assert!(!events
        .iter()
        .any(|event| matches!(event, ProviderEvent::ApprovalResolved { .. })));
}

#[test]
fn ignores_events_from_other_turns() {
    let mut settlement = TurnSettlement::new(thread(), turn());
    settlement.observe(&ProviderEvent::ToolCallStarted {
        thread_id: thread(),
        turn_id: TurnId::parse("turn-2").expect("turn"),
        item_id: item(),
        tool_name: "other".to_string(),
        kind: ToolCallKind::CommandExecution,
        input: None,
    });
    let events = settlement.settle(TurnTerminalStatus::Completed, None, false, true);
    assert!(!events
        .iter()
        .any(|event| matches!(event, ProviderEvent::ToolCallCompleted { .. })));
}

#[test]
fn settled_turn_is_marked_by_observed_terminal() {
    let mut settlement = TurnSettlement::new(thread(), turn());
    settlement.observe(&ProviderEvent::TurnTerminal {
        thread_id: thread(),
        turn_id: turn(),
        provider_turn_id: None,
        status: TurnTerminalStatus::Completed,
        error: None,
        prompt_dropped: false,
        thread_reusable: true,
    });
    assert!(settlement.is_settled());
    assert!(settlement
        .settle(TurnTerminalStatus::Completed, None, false, true)
        .is_empty());
}

#[test]
fn settlement_can_report_failure_error_and_empty_answers() {
    let mut settlement = TurnSettlement::new(thread(), turn());
    settlement.observe(&ProviderEvent::UserInputRequested {
        thread_id: thread(),
        turn_id: None,
        request_id: request(),
        questions: Vec::new(),
    });
    let error = agent_contracts::ProviderError::ProcessExited {
        code: Some(9),
        signal: None,
        message: "crashed".to_string(),
        retryable: false,
    };
    let events = settlement.settle(TurnTerminalStatus::Failed, Some(error), true, false);
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::UserInputResolved { answers, .. } if answers.is_empty()
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::TurnTerminal {
            prompt_dropped: true,
            thread_reusable: false,
            ..
        }
    )));
}
