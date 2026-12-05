//! Projection of recorded Antigravity ACP session frames into control-plane events.
//!
//! This is the replay seam: a fixture stream of `session/update` notifications and a final prompt
//! response must produce the same events a live ACP transport would. Subagent updates are
//! projected read-only and never terminate the parent turn.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use agent_client_protocol::schema::v1::{
    ContentBlock, PlanEntryStatus, SessionConfigKind, SessionConfigOption,
    SessionConfigOptionCategory, SessionConfigSelectOptions, SessionNotification, SessionUpdate,
    StopReason, ToolCallContent, ToolCallStatus as AcpToolStatus, ToolKind,
};
use agent_contracts::{
    FileChangeEntry, FileChangeOperation, ItemId, PlanStep, PlanStepStatus, PlanUpdateKind,
    ProviderError, ProviderEvent, ProviderOptionChoice, ProviderOptionDescriptor, SubagentId,
    SubagentStatus, ThreadId, ToolCallKind, ToolCallStatus, TurnId, TurnTerminalStatus,
};
use chrono::{DateTime, Utc};

use super::{
    subagent::{
        classify_subagent_tool_call, prompt_summary, subagent_identifier, AntigravitySubagentBatch,
    },
    usage_limit::finish_status,
};

fn item_id_for(tool_call_id: &str) -> ItemId {
    ItemId::parse(format!("tool:{}", tool_call_id.trim()))
        .or_else(|_| ItemId::parse("tool:unknown"))
        .expect("static fallback item id")
}

fn text_item_id(turn_id: &TurnId) -> ItemId {
    ItemId::parse(format!("{turn_id}:text")).expect("text item id")
}

fn reasoning_item_id(turn_id: &TurnId) -> ItemId {
    ItemId::parse(format!("{turn_id}:reasoning")).expect("reasoning item id")
}

fn plan_id(turn_id: &TurnId) -> String {
    format!("{turn_id}:plan")
}

fn tool_kind(kind: ToolKind, title: &str, raw_input: Option<&serde_json::Value>) -> ToolCallKind {
    let title = title.trim();
    if title.starts_with("Run mcp_") || title.starts_with("Running mcp_") {
        return ToolCallKind::McpToolCall;
    }
    if raw_input.is_some_and(|input| {
        input.get("CommandLine").is_some()
            || input.get("command").is_some()
            || input.get("command_line").is_some()
    }) {
        return ToolCallKind::CommandExecution;
    }
    match kind {
        ToolKind::Read => ToolCallKind::FileRead,
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move => ToolCallKind::FileChange,
        ToolKind::Execute => ToolCallKind::CommandExecution,
        ToolKind::Search => ToolCallKind::WebSearch,
        ToolKind::Fetch => ToolCallKind::McpToolCall,
        ToolKind::Think | ToolKind::SwitchMode | ToolKind::Other => ToolCallKind::DynamicToolCall,
        _ => ToolCallKind::DynamicToolCall,
    }
}

fn tool_status(status: AcpToolStatus) -> ToolCallStatus {
    match status {
        AcpToolStatus::Completed => ToolCallStatus::Completed,
        AcpToolStatus::Failed => ToolCallStatus::Failed,
        AcpToolStatus::Pending | AcpToolStatus::InProgress => ToolCallStatus::Running,
        _ => ToolCallStatus::Running,
    }
}

fn is_terminal(status: AcpToolStatus) -> bool {
    matches!(status, AcpToolStatus::Completed | AcpToolStatus::Failed)
}

fn plan_step_status(status: PlanEntryStatus) -> PlanStepStatus {
    match status {
        PlanEntryStatus::Pending => PlanStepStatus::Pending,
        PlanEntryStatus::InProgress => PlanStepStatus::Running,
        PlanEntryStatus::Completed => PlanStepStatus::Completed,
        _ => PlanStepStatus::Pending,
    }
}

fn update_step_status(status: Option<&str>) -> PlanStepStatus {
    match status.unwrap_or_default() {
        "done" | "completed" => PlanStepStatus::Completed,
        "in_progress" | "running" | "active" => PlanStepStatus::Running,
        _ => PlanStepStatus::Pending,
    }
}

fn render_diff(path: &str, old_text: Option<&str>, new_text: &str) -> String {
    const MAX_DIFF_CHARS: usize = 16_384;
    let mut diff = format!("--- a/{path}\n+++ b/{path}\n");
    if let Some(old_text) = old_text {
        if !old_text.is_empty() {
            diff.push('-');
            diff.push_str(old_text);
            if !old_text.ends_with('\n') {
                diff.push('\n');
            }
        }
    }
    diff.push('+');
    diff.push_str(new_text);
    if !new_text.ends_with('\n') {
        diff.push('\n');
    }
    if diff.len() > MAX_DIFF_CHARS {
        diff.truncate(MAX_DIFF_CHARS);
        diff.push_str("[diff truncated]");
    }
    diff
}

fn file_changes(content: &[ToolCallContent]) -> Vec<FileChangeEntry> {
    content
        .iter()
        .filter_map(|entry| {
            let ToolCallContent::Diff(diff) = entry else {
                return None;
            };
            let path = diff.path.to_string_lossy().to_string();
            let operation = match diff.old_text.as_deref() {
                None | Some("") => FileChangeOperation::Create,
                Some(_) => FileChangeOperation::Modify,
            };
            Some(FileChangeEntry {
                operation,
                path: path.clone(),
                old_path: None,
                diff: Some(render_diff(&path, diff.old_text.as_deref(), &diff.new_text)),
            })
        })
        .collect()
}

fn exit_code(raw_output: Option<&serde_json::Value>) -> Option<i32> {
    let output = raw_output?;
    ["exitCode", "exit_code"]
        .iter()
        .find_map(|key| output.get(key).and_then(|value| value.as_i64()))
        .and_then(|value| i32::try_from(value).ok())
}

fn raw_output_value(raw_output: Option<&serde_json::Value>) -> Option<serde_json::Value> {
    raw_output.cloned()
}

fn config_descriptors(options: &[SessionConfigOption]) -> Vec<ProviderOptionDescriptor> {
    options
        .iter()
        .filter_map(|option| match &option.kind {
            SessionConfigKind::Select(select) => {
                let entries: Vec<_> = match &select.options {
                    SessionConfigSelectOptions::Ungrouped(entries) => entries.iter().collect(),
                    SessionConfigSelectOptions::Grouped(groups) => groups
                        .iter()
                        .flat_map(|group| group.options.iter())
                        .collect(),
                    _ => return None,
                };
                Some(ProviderOptionDescriptor::Select {
                    id: option.id.0.to_string(),
                    label: option.name.clone(),
                    description: option.description.clone(),
                    options: entries
                        .into_iter()
                        .map(|entry| ProviderOptionChoice {
                            id: entry.value.to_string(),
                            label: if entry.name.trim().is_empty() {
                                entry.value.to_string()
                            } else {
                                entry.name.clone()
                            },
                            description: entry.description.clone(),
                            is_default: entry.value == select.current_value,
                        })
                        .collect(),
                    current_value: Some(select.current_value.to_string()),
                    role: option.category.as_ref().map(|category| match category {
                        SessionConfigOptionCategory::Model => "model".to_string(),
                        SessionConfigOptionCategory::ThoughtLevel => "thought_level".to_string(),
                        SessionConfigOptionCategory::Mode => "mode".to_string(),
                        SessionConfigOptionCategory::ModelConfig => "model_config".to_string(),
                        SessionConfigOptionCategory::Other(other) => other.clone(),
                        _ => "other".to_string(),
                    }),
                })
            }
            SessionConfigKind::Boolean(boolean) => Some(ProviderOptionDescriptor::Boolean {
                id: option.id.0.to_string(),
                label: option.name.clone(),
                description: option.description.clone(),
                current_value: Some(boolean.current_value),
            }),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Debug)]
struct ObservedSubagent {
    role: String,
}

#[derive(Default)]
struct SubagentTracker {
    open: BTreeMap<SubagentId, ObservedSubagent>,
    batches: HashMap<String, Vec<SubagentId>>,
}

impl AntigravityTurnProjector {
    fn register_subagents(
        &mut self,
        tool_call_id: &str,
        batch: &AntigravitySubagentBatch,
    ) -> Vec<ProviderEvent> {
        let mut ids = Vec::new();
        let mut events = Vec::new();
        for (index, launch) in batch.launches.iter().enumerate() {
            let Ok(subagent_id) = SubagentId::parse(subagent_identifier(tool_call_id, index))
            else {
                continue;
            };
            self.subagents.open.insert(
                subagent_id.clone(),
                ObservedSubagent {
                    role: launch.role.clone(),
                },
            );
            ids.push(subagent_id.clone());
            events.push(ProviderEvent::SubagentUpdated {
                thread_id: self.thread_id.clone(),
                subagent_id,
                parent_turn_id: Some(self.turn_id.clone()),
                role: launch.role.clone(),
                status: SubagentStatus::Running,
                prompt_summary: prompt_summary(&launch.prompt),
                progress: None,
                result_summary: None,
                child_thread_id: None,
                native_session_id: None,
            });
        }
        if !ids.is_empty() {
            self.subagents.batches.insert(tool_call_id.to_string(), ids);
        }
        events
    }

    fn settle_subagents(
        &mut self,
        tool_call_id: &str,
        status: SubagentStatus,
    ) -> Vec<ProviderEvent> {
        let Some(ids) = self.subagents.batches.remove(tool_call_id) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for id in ids {
            if let Some(observed) = self.subagents.open.remove(&id) {
                events.push(ProviderEvent::SubagentUpdated {
                    thread_id: self.thread_id.clone(),
                    subagent_id: id,
                    parent_turn_id: Some(self.turn_id.clone()),
                    role: observed.role,
                    status,
                    prompt_summary: None,
                    progress: None,
                    result_summary: None,
                    child_thread_id: None,
                    native_session_id: None,
                });
            }
        }
        events
    }

    /// Number of subagents still observed as running.
    pub fn running_subagent_count(&self) -> usize {
        self.subagents.open.len()
    }

    fn begin_tool_call(
        &mut self,
        tool_call_id: &str,
        title: &str,
        kind: ToolKind,
        raw_input: Option<&serde_json::Value>,
        content: &[ToolCallContent],
        is_mcp_tool_call: bool,
    ) -> Vec<ProviderEvent> {
        if !self.tool_started.insert(tool_call_id.to_string()) {
            return Vec::new();
        }
        let item_id = item_id_for(tool_call_id);
        self.tool_items
            .insert(tool_call_id.to_string(), item_id.clone());
        let mut events = vec![ProviderEvent::ToolCallStarted {
            thread_id: self.thread_id.clone(),
            turn_id: self.turn_id.clone(),
            item_id: item_id.clone(),
            tool_name: title.to_string(),
            kind: tool_kind(kind, title, raw_input),
            input: raw_input.cloned(),
        }];
        if let Some(batch) =
            raw_input.and_then(|input| classify_subagent_tool_call(title, input, is_mcp_tool_call))
        {
            events.extend(self.register_subagents(tool_call_id, &batch));
        }
        if let Some(steps) = raw_input.and_then(update_steps) {
            events.push(self.plan_update("todo", PlanUpdateKind::TodoList, steps));
        }
        let changes = file_changes(content);
        if !changes.is_empty() && self.file_changes_emitted.insert(tool_call_id.to_string()) {
            events.push(ProviderEvent::FileChanged {
                thread_id: self.thread_id.clone(),
                turn_id: self.turn_id.clone(),
                item_id,
                changes,
            });
        }
        events
    }
}

struct ToolCallFrame<'a> {
    tool_call_id: &'a str,
    title: &'a str,
    kind: ToolKind,
    status: AcpToolStatus,
    raw_input: Option<&'a serde_json::Value>,
    raw_output: Option<&'a serde_json::Value>,
    content: &'a [ToolCallContent],
    is_mcp_tool_call: bool,
}

fn update_steps(raw_input: &serde_json::Value) -> Option<Vec<PlanStep>> {
    let steps = raw_input.get("steps")?.as_array()?;
    let steps: Vec<PlanStep> = steps
        .iter()
        .enumerate()
        .filter_map(|(index, step)| {
            let text = step.get("title").and_then(|title| title.as_str())?.trim();
            if text.is_empty() {
                return None;
            }
            Some(PlanStep {
                id: format!("step-{index}"),
                text: text.to_string(),
                status: update_step_status(step.get("status").and_then(|status| status.as_str())),
            })
        })
        .collect();
    (!steps.is_empty()).then_some(steps)
}

/// Projects one Antigravity turn from recorded ACP updates.
pub struct AntigravityTurnProjector {
    thread_id: ThreadId,
    turn_id: TurnId,
    message_text: String,
    reasoning_text: String,
    tool_started: BTreeSet<String>,
    tool_terminal: BTreeSet<String>,
    tool_items: HashMap<String, ItemId>,
    file_changes_emitted: BTreeSet<String>,
    subagents: SubagentTracker,
}

impl AntigravityTurnProjector {
    /// Creates a projector for one application thread and turn.
    pub fn new(thread_id: ThreadId, turn_id: TurnId) -> Self {
        Self {
            thread_id,
            turn_id,
            message_text: String::new(),
            reasoning_text: String::new(),
            tool_started: BTreeSet::new(),
            tool_terminal: BTreeSet::new(),
            tool_items: HashMap::new(),
            file_changes_emitted: BTreeSet::new(),
            subagents: SubagentTracker::default(),
        }
    }

    fn plan_update(
        &self,
        plan_suffix: &str,
        kind: PlanUpdateKind,
        steps: Vec<PlanStep>,
    ) -> ProviderEvent {
        ProviderEvent::PlanUpdated {
            thread_id: self.thread_id.clone(),
            turn_id: self.turn_id.clone(),
            plan_id: format!("{}:{plan_suffix}", plan_id(&self.turn_id)),
            kind,
            markdown: None,
            steps,
            streaming: false,
        }
    }

    fn tool_terminal_event(
        &mut self,
        tool_call_id: &str,
        status: AcpToolStatus,
        raw_output: Option<&serde_json::Value>,
    ) -> Vec<ProviderEvent> {
        if is_terminal(status) && !self.tool_terminal.insert(tool_call_id.to_string()) {
            return Vec::new();
        }
        if !is_terminal(status) {
            return Vec::new();
        }
        let item_id = self
            .tool_items
            .get(tool_call_id)
            .cloned()
            .unwrap_or_else(|| item_id_for(tool_call_id));
        let mut events = vec![ProviderEvent::ToolCallCompleted {
            thread_id: self.thread_id.clone(),
            turn_id: self.turn_id.clone(),
            item_id,
            status: tool_status(status),
            output: raw_output_value(raw_output),
            exit_code: exit_code(raw_output),
            error: (status == AcpToolStatus::Failed)
                .then(|| "the Antigravity tool failed".to_string()),
        }];
        let subagent_status = match status {
            AcpToolStatus::Failed => SubagentStatus::Failed,
            _ => SubagentStatus::Completed,
        };
        events.extend(self.settle_subagents(tool_call_id, subagent_status));
        events
    }

    fn project_tool_call(&mut self, frame: ToolCallFrame<'_>) -> Vec<ProviderEvent> {
        let mut events = self.begin_tool_call(
            frame.tool_call_id,
            frame.title,
            frame.kind,
            frame.raw_input,
            frame.content,
            frame.is_mcp_tool_call,
        );
        events.extend(self.tool_terminal_event(frame.tool_call_id, frame.status, frame.raw_output));
        events
    }

    /// Projects one ACP session update.
    pub fn project(&mut self, update: &SessionUpdate) -> Vec<ProviderEvent> {
        match update {
            SessionUpdate::AgentMessageChunk(chunk) => {
                let ContentBlock::Text(text) = &chunk.content else {
                    return Vec::new();
                };
                self.message_text.push_str(&text.text);
                vec![ProviderEvent::TextDelta {
                    thread_id: self.thread_id.clone(),
                    turn_id: self.turn_id.clone(),
                    item_id: Some(text_item_id(&self.turn_id)),
                    message_id: None,
                    delta: text.text.clone(),
                }]
            }
            SessionUpdate::AgentThoughtChunk(chunk) => {
                let ContentBlock::Text(text) = &chunk.content else {
                    return Vec::new();
                };
                self.reasoning_text.push_str(&text.text);
                vec![ProviderEvent::ReasoningDelta {
                    thread_id: self.thread_id.clone(),
                    turn_id: self.turn_id.clone(),
                    item_id: Some(reasoning_item_id(&self.turn_id)),
                    delta: text.text.clone(),
                }]
            }
            SessionUpdate::ToolCall(tool_call) => {
                let call_id = tool_call.tool_call_id.to_string();
                self.project_tool_call(ToolCallFrame {
                    tool_call_id: &call_id,
                    title: &tool_call.title,
                    kind: tool_call.kind,
                    status: tool_call.status,
                    raw_input: tool_call.raw_input.as_ref(),
                    raw_output: tool_call.raw_output.as_ref(),
                    content: &tool_call.content,
                    is_mcp_tool_call: tool_call
                        .meta
                        .as_ref()
                        .and_then(|meta| meta.get("is_mcp_tool_call"))
                        .and_then(|value| value.as_bool())
                        == Some(true),
                })
            }
            SessionUpdate::ToolCallUpdate(update) => {
                let title = update.fields.title.clone().unwrap_or_default();
                let kind = update.fields.kind.unwrap_or_default();
                let status = update.fields.status.unwrap_or_default();
                let content = update.fields.content.clone().unwrap_or_default();
                let mut events = self.begin_tool_call(
                    update.tool_call_id.to_string().as_str(),
                    &title,
                    kind,
                    update.fields.raw_input.as_ref(),
                    &content,
                    update
                        .meta
                        .as_ref()
                        .and_then(|meta| meta.get("is_mcp_tool_call"))
                        .and_then(|value| value.as_bool())
                        == Some(true),
                );
                let changes = file_changes(&content);
                let call_id = update.tool_call_id.to_string();
                if !changes.is_empty() && self.file_changes_emitted.insert(call_id.clone()) {
                    events.push(ProviderEvent::FileChanged {
                        thread_id: self.thread_id.clone(),
                        turn_id: self.turn_id.clone(),
                        item_id: self
                            .tool_items
                            .get(&call_id)
                            .cloned()
                            .unwrap_or_else(|| item_id_for(&call_id)),
                        changes,
                    });
                }
                if let Some(steps) = update.fields.raw_input.as_ref().and_then(update_steps) {
                    events.push(self.plan_update("todo", PlanUpdateKind::TodoList, steps));
                }
                events.extend(self.tool_terminal_event(
                    &call_id,
                    status,
                    update.fields.raw_output.as_ref(),
                ));
                events
            }
            SessionUpdate::Plan(plan) => {
                let steps = plan
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| PlanStep {
                        id: format!("step-{index}"),
                        text: entry.content.clone(),
                        status: plan_step_status(entry.status.clone()),
                    })
                    .collect();
                vec![self.plan_update("acp", PlanUpdateKind::TodoList, steps)]
            }
            SessionUpdate::ConfigOptionUpdate(update) => {
                vec![ProviderEvent::ConfigOptionsUpdated {
                    thread_id: Some(self.thread_id.clone()),
                    options: config_descriptors(&update.config_options),
                }]
            }
            _ => Vec::new(),
        }
    }

    /// Projects a complete ACP session notification.
    pub fn project_notification(
        &mut self,
        notification: &SessionNotification,
    ) -> Vec<ProviderEvent> {
        self.project(&notification.update)
    }

    fn finish_head(&mut self) -> Vec<ProviderEvent> {
        let mut events = Vec::new();
        if !self.message_text.is_empty() {
            events.push(ProviderEvent::TextCompleted {
                thread_id: self.thread_id.clone(),
                turn_id: self.turn_id.clone(),
                item_id: Some(text_item_id(&self.turn_id)),
                message_id: None,
                full_text: std::mem::take(&mut self.message_text),
            });
        }
        self.reasoning_text.clear();
        let running = self.running_subagent_count();
        if running > 0 {
            events.push(ProviderEvent::BackgroundWorkUpdated {
                thread_id: self.thread_id.clone(),
                provider_turn_id: None,
                pending_count: running,
            });
        }
        events
    }

    fn terminal_event(
        &self,
        status: TurnTerminalStatus,
        error: Option<ProviderError>,
    ) -> ProviderEvent {
        ProviderEvent::TurnTerminal {
            thread_id: self.thread_id.clone(),
            turn_id: self.turn_id.clone(),
            provider_turn_id: None,
            status,
            error,
            prompt_dropped: false,
            thread_reusable: true,
        }
    }

    /// Completes the turn, projecting accumulated text and the terminal status.
    ///
    /// Running subagents are reported as background work; they never force the parent turn to
    /// terminate and they are not settled by the parent turn.
    pub fn finish_prompt(
        &mut self,
        stop_reason: StopReason,
        error_text: Option<&str>,
        now: DateTime<Utc>,
    ) -> Vec<ProviderEvent> {
        let mut events = self.finish_head();
        let reason = match stop_reason {
            StopReason::EndTurn => "end_turn",
            StopReason::MaxTokens => "max_tokens",
            StopReason::MaxTurnRequests => "max_turn_requests",
            StopReason::Refusal => "refusal",
            StopReason::Cancelled => "cancelled",
            _ => "unknown",
        };
        let (status, error) = finish_status(reason, error_text, now);
        events.push(self.terminal_event(status, error));
        events
    }

    /// Completes the turn from a transport-level failure.
    ///
    /// The error is preserved verbatim so quota exhaustion keeps its structured reset timestamp.
    pub fn finish_failure(&mut self, error: ProviderError) -> Vec<ProviderEvent> {
        let mut events = self.finish_head();
        let status = match &error {
            ProviderError::Cancelled { .. } => TurnTerminalStatus::Cancelled,
            _ => TurnTerminalStatus::Failed,
        };
        events.push(self.terminal_event(status, Some(error)));
        events
    }
}

#[cfg(test)]
#[path = "projection_tests.rs"]
mod tests;
