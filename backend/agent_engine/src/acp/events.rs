//! ACP wire notification conversion.

use agent_client_protocol::schema::v1::{
    ContentBlock, ContentChunk, Plan, SessionConfigKind, SessionConfigOption,
    SessionConfigSelectOptions, SessionNotification, SessionUpdate, ToolCall, ToolCallStatus,
    ToolCallUpdate, ToolKind,
};
use agent_contracts::{
    ItemId, PlanStep, PlanStepStatus, PlanUpdateKind, ProviderEvent, ProviderOptionChoice,
    ProviderOptionDescriptor, ThreadId, ToolCallKind, ToolCallStatus as NormalizedToolCallStatus,
    TurnId,
};

/// Converts one ACP session notification into zero or more normalized events.
pub fn normalize_notification(
    notification: SessionNotification,
    thread_id: &ThreadId,
    turn_id: Option<&TurnId>,
) -> Vec<ProviderEvent> {
    let Some(turn_id) = turn_id else {
        return Vec::new();
    };
    let thread_id = thread_id.clone();
    let turn_id = turn_id.clone();
    match notification.update {
        SessionUpdate::AgentMessageChunk(chunk) => text_chunk(chunk)
            .map(|delta| {
                vec![ProviderEvent::TextDelta {
                    thread_id,
                    turn_id,
                    item_id: None,
                    message_id: None,
                    delta,
                }]
            })
            .unwrap_or_default(),
        SessionUpdate::AgentThoughtChunk(chunk) => text_chunk(chunk)
            .map(|delta| {
                vec![ProviderEvent::ReasoningDelta {
                    thread_id,
                    turn_id,
                    item_id: None,
                    delta,
                }]
            })
            .unwrap_or_default(),
        SessionUpdate::ToolCall(tool_call) => vec![tool_started(thread_id, turn_id, tool_call)],
        SessionUpdate::ToolCallUpdate(update) => tool_updated(thread_id, turn_id, update)
            .into_iter()
            .collect(),
        SessionUpdate::Plan(plan) => vec![plan_updated(thread_id, turn_id, plan)],
        SessionUpdate::ConfigOptionUpdate(update) => vec![ProviderEvent::ConfigOptionsUpdated {
            thread_id: Some(thread_id),
            options: update
                .config_options
                .iter()
                .filter_map(convert_config_option)
                .collect(),
        }],
        _ => Vec::new(),
    }
}

fn text_chunk(chunk: ContentChunk) -> Option<String> {
    match chunk.content {
        ContentBlock::Text(text) => Some(text.text),
        _ => None,
    }
}

fn tool_started(thread_id: ThreadId, turn_id: TurnId, tool_call: ToolCall) -> ProviderEvent {
    ProviderEvent::ToolCallStarted {
        thread_id,
        turn_id,
        item_id: item_id(&tool_call.tool_call_id),
        tool_name: tool_call.title,
        kind: tool_kind(tool_call.kind),
        input: tool_call.raw_input,
    }
}

fn tool_updated(
    thread_id: ThreadId,
    turn_id: TurnId,
    update: ToolCallUpdate,
) -> Option<ProviderEvent> {
    let item_id = item_id(&update.tool_call_id);
    match update.fields.status {
        Some(ToolCallStatus::Completed) => Some(ProviderEvent::ToolCallCompleted {
            thread_id,
            turn_id,
            item_id,
            status: NormalizedToolCallStatus::Completed,
            output: update.fields.raw_output,
            exit_code: None,
            error: None,
        }),
        Some(ToolCallStatus::Failed) => {
            let error = update
                .fields
                .raw_output
                .as_ref()
                .map(|output| output.to_string());
            Some(ProviderEvent::ToolCallCompleted {
                thread_id,
                turn_id,
                item_id,
                status: NormalizedToolCallStatus::Failed,
                output: update.fields.raw_output,
                exit_code: None,
                error,
            })
        }
        _ => update
            .fields
            .raw_output
            .map(|output| ProviderEvent::ToolCallOutputDelta {
                thread_id,
                turn_id,
                item_id,
                chunk: output.to_string(),
            }),
    }
}

fn plan_updated(thread_id: ThreadId, turn_id: TurnId, plan: Plan) -> ProviderEvent {
    ProviderEvent::PlanUpdated {
        thread_id,
        turn_id,
        plan_id: "plan".to_string(),
        kind: PlanUpdateKind::TodoList,
        markdown: None,
        steps: plan
            .entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| PlanStep {
                id: index.to_string(),
                text: entry.content,
                status: match entry.status {
                    agent_client_protocol::schema::v1::PlanEntryStatus::Pending => {
                        PlanStepStatus::Pending
                    }
                    agent_client_protocol::schema::v1::PlanEntryStatus::InProgress => {
                        PlanStepStatus::Running
                    }
                    agent_client_protocol::schema::v1::PlanEntryStatus::Completed => {
                        PlanStepStatus::Completed
                    }
                    _ => PlanStepStatus::Pending,
                },
            })
            .collect(),
        streaming: false,
    }
}

/// Converts an ACP session config option into a declarative UI option.
pub fn convert_config_option(option: &SessionConfigOption) -> Option<ProviderOptionDescriptor> {
    match &option.kind {
        SessionConfigKind::Select(select) => {
            let choices = match &select.options {
                SessionConfigSelectOptions::Ungrouped(options) => options
                    .iter()
                    .map(|choice| ProviderOptionChoice {
                        id: choice.value.to_string(),
                        label: choice.name.clone(),
                        description: choice.description.clone(),
                        is_default: choice.value == select.current_value,
                    })
                    .collect(),
                SessionConfigSelectOptions::Grouped(groups) => groups
                    .iter()
                    .flat_map(|group| group.options.iter())
                    .map(|choice| ProviderOptionChoice {
                        id: choice.value.to_string(),
                        label: choice.name.clone(),
                        description: choice.description.clone(),
                        is_default: choice.value == select.current_value,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Some(ProviderOptionDescriptor::Select {
                id: option.id.to_string(),
                label: option.name.clone(),
                description: option.description.clone(),
                options: choices,
                current_value: Some(select.current_value.to_string()),
                role: None,
            })
        }
        SessionConfigKind::Boolean(boolean) => Some(ProviderOptionDescriptor::Boolean {
            id: option.id.to_string(),
            label: option.name.clone(),
            description: option.description.clone(),
            current_value: Some(boolean.current_value),
        }),
        _ => None,
    }
}

fn item_id(tool_call_id: &impl std::fmt::Display) -> ItemId {
    ItemId::parse(format!("tool-{tool_call_id}"))
        .unwrap_or_else(|_| ItemId::parse("tool-unknown").expect("static tool item id is valid"))
}

fn tool_kind(kind: ToolKind) -> ToolCallKind {
    match kind {
        ToolKind::Read => ToolCallKind::FileRead,
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move => ToolCallKind::FileChange,
        ToolKind::Execute => ToolCallKind::CommandExecution,
        ToolKind::Search | ToolKind::Fetch => ToolCallKind::WebSearch,
        _ => ToolCallKind::DynamicToolCall,
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
