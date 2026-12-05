use agent_contracts::{
    ItemId, ProviderError, ProviderEvent, SubagentId, SubagentStatus, ThreadId, ToolCallKind,
    ToolCallStatus, TurnId, TurnTerminalStatus,
};

use super::{
    SessionEvent, SessionEventDelivery, SessionEventIdentity, SessionEventKind,
    SessionProcessingState, SessionTaskStatus, SessionToolState,
};

/// Projects a [`ProviderEvent`] into a legacy [`SessionEvent`] for existing memory session streams.
pub fn map_provider_event_to_session_event(
    execution_id: &str,
    event: &ProviderEvent,
) -> Option<SessionEvent> {
    let mut item_id = execution_id.to_string();
    let kind = match event {
        ProviderEvent::StartupPhase {
            phase: Some(phase), ..
        } => {
            item_id = format!("phase:{phase}");
            if phase == "processing" {
                SessionEventKind::Processing {
                    state: SessionProcessingState::Active,
                }
            } else {
                SessionEventKind::Notice {
                    code: phase.clone(),
                    detail: None,
                }
            }
        }
        ProviderEvent::StartupPhase { phase: None, .. }
        | ProviderEvent::SessionStateChanged { .. }
        | ProviderEvent::ThreadBound { .. }
        | ProviderEvent::FileChanged { .. }
        | ProviderEvent::PlanUpdated { .. }
        | ProviderEvent::ApprovalRequested { .. }
        | ProviderEvent::ApprovalResolved { .. }
        | ProviderEvent::UserInputRequested { .. }
        | ProviderEvent::UserInputResolved { .. }
        | ProviderEvent::BackgroundWorkUpdated { .. }
        | ProviderEvent::TurnUsageReported { .. }
        | ProviderEvent::ModelsDiscovered { .. }
        | ProviderEvent::UsageLimitsUpdated { .. }
        | ProviderEvent::ConfigOptionsUpdated { .. } => return None,
        ProviderEvent::TurnStarted { .. } => SessionEventKind::Processing {
            state: SessionProcessingState::Started,
        },
        ProviderEvent::TextDelta {
            item_id: id, delta, ..
        } => {
            if let Some(id) = id {
                item_id = id.as_str().to_string();
            }
            SessionEventKind::AssistantTextDelta {
                text: delta.clone(),
            }
        }
        ProviderEvent::TextCompleted {
            item_id: id,
            full_text,
            ..
        } => {
            if let Some(id) = id {
                item_id = id.as_str().to_string();
            }
            SessionEventKind::AssistantTextSnapshot {
                text: full_text.clone(),
            }
        }
        ProviderEvent::ReasoningDelta {
            item_id: id, delta, ..
        } => {
            if let Some(id) = id {
                item_id = id.as_str().to_string();
            }
            SessionEventKind::ThinkingDelta {
                text: delta.clone(),
            }
        }
        ProviderEvent::ToolCallStarted {
            item_id: id,
            tool_name,
            input,
            ..
        } => {
            item_id = id.as_str().to_string();
            SessionEventKind::ToolStart {
                name: Some(tool_name.clone()),
                raw_input: input.clone(),
            }
        }
        ProviderEvent::ToolCallOutputDelta {
            item_id: id, chunk, ..
        } => {
            item_id = id.as_str().to_string();
            SessionEventKind::ToolUpdate {
                state: SessionToolState::Running,
                detail: Some(chunk.clone()),
                raw_output: None,
            }
        }
        ProviderEvent::ToolCallCompleted {
            item_id: id,
            status,
            output,
            error,
            ..
        } => {
            item_id = id.as_str().to_string();
            SessionEventKind::ToolResult {
                success: *status == ToolCallStatus::Completed,
                detail: error.clone(),
                raw_output: output.clone(),
            }
        }
        ProviderEvent::SubagentUpdated {
            subagent_id,
            status,
            ..
        } => {
            item_id = subagent_id.as_str().to_string();
            SessionEventKind::TaskStatus {
                status: match status {
                    SubagentStatus::Running => SessionTaskStatus::Running,
                    SubagentStatus::Completed => SessionTaskStatus::Succeeded,
                    SubagentStatus::Failed => SessionTaskStatus::Failed,
                    SubagentStatus::Cancelled => SessionTaskStatus::Cancelled,
                },
            }
        }
        ProviderEvent::TurnTerminal { status, error, .. } => match status {
            TurnTerminalStatus::Completed => SessionEventKind::TerminalResult { text: None },
            TurnTerminalStatus::Cancelled | TurnTerminalStatus::Interrupted => {
                SessionEventKind::Cancel
            }
            TurnTerminalStatus::Failed => SessionEventKind::Error {
                code: error
                    .as_ref()
                    .map(|e| e.error_code().to_string())
                    .unwrap_or_else(|| "execution_failed".to_string()),
                retryable: error.as_ref().is_some_and(ProviderError::is_retryable),
            },
        },
    };

    Some(SessionEvent {
        identity: SessionEventIdentity {
            session_id: execution_id.to_string(),
            member_id: execution_id.to_string(),
            execution_id: execution_id.to_string(),
            turn_id: execution_id.to_string(),
            item_id,
            event_id: String::new(),
        },
        sequence: 0,
        delivery: SessionEventDelivery::Live,
        kind,
        truncation: None,
    })
}

/// Projects a legacy [`SessionEvent`] emitted by `AgentExecutionRuntime` into [`ProviderEvent`].
pub fn map_session_event_to_provider_event(
    execution_id: &str,
    event: &SessionEvent,
) -> Option<ProviderEvent> {
    let thread_id = sanitize_id(
        &event.identity.session_id,
        execution_id,
        "legacy-thread",
        |s| ThreadId::parse(s),
    )?;
    let turn_id = sanitize_id(&event.identity.turn_id, execution_id, "legacy-turn", |s| {
        TurnId::parse(s)
    })?;
    let item_id = sanitize_id(&event.identity.item_id, "legacy-item", "legacy-item", |s| {
        ItemId::parse(s)
    })?;

    Some(match &event.kind {
        SessionEventKind::UserMessageAcknowledged { accepted, .. } => ProviderEvent::StartupPhase {
            thread_id: Some(thread_id),
            phase: Some(
                if *accepted {
                    "user_acknowledged"
                } else {
                    "user_rejected"
                }
                .to_string(),
            ),
        },
        SessionEventKind::AssistantTextDelta { text } => ProviderEvent::TextDelta {
            thread_id,
            turn_id,
            item_id: Some(item_id),
            message_id: None,
            delta: text.clone(),
        },
        SessionEventKind::AssistantTextSnapshot { text } => ProviderEvent::TextCompleted {
            thread_id,
            turn_id,
            item_id: Some(item_id),
            message_id: None,
            full_text: text.clone(),
        },
        SessionEventKind::Processing { state } => match state {
            SessionProcessingState::Started => ProviderEvent::TurnStarted {
                thread_id,
                turn_id,
                provider_turn_id: None,
                model: None,
            },
            SessionProcessingState::Active => ProviderEvent::StartupPhase {
                thread_id: Some(thread_id),
                phase: Some("processing".to_string()),
            },
            SessionProcessingState::Completed => ProviderEvent::TurnTerminal {
                thread_id,
                turn_id,
                provider_turn_id: None,
                status: TurnTerminalStatus::Completed,
                error: None,
                prompt_dropped: false,
                thread_reusable: true,
            },
        },
        SessionEventKind::ThinkingDelta { text } | SessionEventKind::ThinkingSnapshot { text } => {
            ProviderEvent::ReasoningDelta {
                thread_id,
                turn_id,
                item_id: Some(item_id),
                delta: text.clone(),
            }
        }
        SessionEventKind::ToolStart { name, raw_input } => ProviderEvent::ToolCallStarted {
            thread_id,
            turn_id,
            item_id,
            tool_name: name.clone().unwrap_or_else(|| "tool".to_string()),
            kind: ToolCallKind::DynamicToolCall,
            input: raw_input.clone(),
        },
        SessionEventKind::ToolUpdate {
            state,
            detail,
            raw_output,
        } => match state {
            SessionToolState::Running => ProviderEvent::ToolCallOutputDelta {
                thread_id,
                turn_id,
                item_id,
                chunk: detail.clone().unwrap_or_default(),
            },
            SessionToolState::Succeeded
            | SessionToolState::Failed
            | SessionToolState::Cancelled => ProviderEvent::ToolCallCompleted {
                thread_id,
                turn_id,
                item_id,
                status: match state {
                    SessionToolState::Succeeded => ToolCallStatus::Completed,
                    SessionToolState::Failed => ToolCallStatus::Failed,
                    SessionToolState::Cancelled => ToolCallStatus::Cancelled,
                    SessionToolState::Running => ToolCallStatus::Running,
                },
                output: raw_output.clone(),
                exit_code: None,
                error: detail.clone(),
            },
        },
        SessionEventKind::ToolResult {
            success,
            detail,
            raw_output,
        } => ProviderEvent::ToolCallCompleted {
            thread_id,
            turn_id,
            item_id,
            status: if *success {
                ToolCallStatus::Completed
            } else {
                ToolCallStatus::Failed
            },
            output: raw_output.clone(),
            exit_code: None,
            error: if *success { None } else { detail.clone() },
        },
        SessionEventKind::TaskProjection { task_id } => ProviderEvent::SubagentUpdated {
            thread_id,
            subagent_id: sanitize_id(task_id, "subagent", "subagent", |s| SubagentId::parse(s))?,
            parent_turn_id: Some(turn_id),
            role: "subagent".to_string(),
            status: SubagentStatus::Running,
            prompt_summary: None,
            progress: None,
            result_summary: None,
            child_thread_id: None,
            native_session_id: None,
        },
        SessionEventKind::TaskStatus { status } => ProviderEvent::SubagentUpdated {
            thread_id,
            subagent_id: sanitize_id(item_id.as_str(), "subagent", "subagent", |s| {
                SubagentId::parse(s)
            })?,
            parent_turn_id: Some(turn_id),
            role: "subagent".to_string(),
            status: match status {
                SessionTaskStatus::Queued | SessionTaskStatus::Running => SubagentStatus::Running,
                SessionTaskStatus::Succeeded => SubagentStatus::Completed,
                SessionTaskStatus::Failed => SubagentStatus::Failed,
                SessionTaskStatus::Cancelled => SubagentStatus::Cancelled,
            },
            prompt_summary: None,
            progress: None,
            result_summary: None,
            child_thread_id: None,
            native_session_id: None,
        },
        SessionEventKind::TaskResult { success, detail } => ProviderEvent::SubagentUpdated {
            thread_id,
            subagent_id: sanitize_id(item_id.as_str(), "subagent", "subagent", |s| {
                SubagentId::parse(s)
            })?,
            parent_turn_id: Some(turn_id),
            role: "subagent".to_string(),
            status: if *success {
                SubagentStatus::Completed
            } else {
                SubagentStatus::Failed
            },
            prompt_summary: None,
            progress: None,
            result_summary: detail.clone(),
            child_thread_id: None,
            native_session_id: None,
        },
        SessionEventKind::Notice { code, .. } => ProviderEvent::StartupPhase {
            thread_id: Some(thread_id),
            phase: Some(code.clone()),
        },
        SessionEventKind::TerminalResult { text } => {
            if let Some(full_text) = text {
                ProviderEvent::TextCompleted {
                    thread_id,
                    turn_id,
                    item_id: Some(item_id),
                    message_id: None,
                    full_text: full_text.clone(),
                }
            } else {
                ProviderEvent::TurnTerminal {
                    thread_id,
                    turn_id,
                    provider_turn_id: None,
                    status: TurnTerminalStatus::Completed,
                    error: None,
                    prompt_dropped: false,
                    thread_reusable: true,
                }
            }
        }
        SessionEventKind::Cancel => ProviderEvent::TurnTerminal {
            thread_id,
            turn_id,
            provider_turn_id: None,
            status: TurnTerminalStatus::Cancelled,
            error: Some(ProviderError::Cancelled {
                message: "cancelled".to_string(),
            }),
            prompt_dropped: false,
            thread_reusable: false,
        },
        SessionEventKind::Error { code, retryable } => ProviderEvent::TurnTerminal {
            thread_id,
            turn_id,
            provider_turn_id: None,
            status: TurnTerminalStatus::Failed,
            error: Some(ProviderError::Other {
                message: code.clone(),
                retryable: *retryable,
            }),
            prompt_dropped: false,
            thread_reusable: false,
        },
    })
}

fn sanitize_id<T, E>(
    primary: &str,
    secondary: &str,
    fallback: &str,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Option<T> {
    for candidate in [primary, secondary, fallback] {
        let cleaned = candidate.trim().replace('\0', "");
        let bounded: String = cleaned.chars().take(256).collect();
        if !bounded.is_empty() {
            if let Ok(parsed) = parse(&bounded) {
                return Some(parsed);
            }
        }
    }
    None
}
