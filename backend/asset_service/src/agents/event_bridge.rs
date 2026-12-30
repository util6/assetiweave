use agent_contracts::{
    ProviderError, ProviderEvent, SubagentStatus, ToolCallStatus, TurnTerminalStatus,
};

use super::session_events::{
    SessionEvent, SessionEventDelivery, SessionEventIdentity, SessionEventKind,
    SessionProcessingState, SessionTaskStatus, SessionToolState,
};

/// Projects a [`ProviderEvent`] into a [`SessionEvent`] for memory session streams.
pub(crate) fn map_provider_event_to_session_event(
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

#[cfg(test)]
#[path = "event_bridge_tests.rs"]
mod tests;
