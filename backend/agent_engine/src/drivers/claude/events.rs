//! Normalizes Claude Code stream-json frames into the shared `ProviderEvent` stream.

use std::{collections::HashMap, path::PathBuf};

use agent_contracts::{
    ApprovalDecision, ApprovalOption, FileChangeEntry, FileChangeOperation, ItemId, MessageId,
    PlanStep, PlanUpdateKind, ProviderError, ProviderEvent, ProviderInstanceId, ProviderThreadId,
    RuntimeRequestId, RuntimeRequestKind, SubagentId, SubagentStatus, ThreadId, ToolCallKind,
    ToolCallStatus, TurnId, TurnTerminalStatus, UserInputQuestion, UserInputQuestionOption,
};
use serde_json::Value;

use super::{
    task_output::{locate_task_output, read_task_output_delta, task_output_root},
    usage::{classify_claude_usage_limit, turn_usage_from_result, usage_snapshot_from_rate_limit},
};

/// Reply state for a `can_use_tool` control request.
#[derive(Clone, Debug)]
pub enum ClaudePendingRequest {
    Approval {
        control_request_id: String,
        kind: RuntimeRequestKind,
    },
    UserInput {
        control_request_id: String,
        input: Value,
    },
}

/// A control request projected into a contract event plus its reply state.
#[derive(Clone, Debug)]
pub struct ClaudeServerRequest {
    pub event: ProviderEvent,
    pub pending: ClaudePendingRequest,
}

#[derive(Clone, Debug)]
struct ToolInfo {
    item_id: ItemId,
}

#[derive(Clone, Debug)]
struct BackgroundTask {
    tool_use_id: Option<String>,
    description: String,
}

fn string(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn item_id(raw: &str) -> Option<ItemId> {
    ItemId::parse(format!("claude-item-{raw}")).ok()
}

fn runtime_request_id(raw: &str) -> Option<RuntimeRequestId> {
    RuntimeRequestId::parse(format!("claude-request-{raw}")).ok()
}

fn tool_kind(name: &str) -> ToolCallKind {
    match name {
        "Bash" | "BashOutput" | "KillBash" => ToolCallKind::CommandExecution,
        "Read" | "NotebookRead" => ToolCallKind::FileRead,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ToolCallKind::FileChange,
        "WebSearch" | "WebFetch" => ToolCallKind::WebSearch,
        name if name.starts_with("mcp__") => ToolCallKind::McpToolCall,
        _ => ToolCallKind::DynamicToolCall,
    }
}

fn approval_kind(name: &str, input: &Value) -> RuntimeRequestKind {
    if name == "Bash" {
        return RuntimeRequestKind::Command;
    }
    if name == "Read" {
        return RuntimeRequestKind::FileRead;
    }
    if matches!(name, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") {
        return RuntimeRequestKind::FileChange;
    }
    if input.get("mcpServerName").is_some() || name.starts_with("mcp__") {
        return RuntimeRequestKind::McpElicitation;
    }
    RuntimeRequestKind::Permission
}

fn approval_options() -> Vec<ApprovalOption> {
    vec![
        ApprovalOption {
            option_id: "accept".to_string(),
            decision: ApprovalDecision::Accept,
            label: "Allow".to_string(),
            warning: None,
        },
        ApprovalOption {
            option_id: "acceptForSession".to_string(),
            decision: ApprovalDecision::AcceptForSession,
            label: "Allow for this session".to_string(),
            warning: None,
        },
        ApprovalOption {
            option_id: "decline".to_string(),
            decision: ApprovalDecision::Decline,
            label: "Deny".to_string(),
            warning: None,
        },
        ApprovalOption {
            option_id: "cancel".to_string(),
            decision: ApprovalDecision::Cancel,
            label: "Cancel turn".to_string(),
            warning: None,
        },
    ]
}

fn description_for_tool(name: &str, input: &Value) -> String {
    match name {
        "Bash" => string(input, "command").unwrap_or_else(|| "Run a shell command".to_string()),
        "Read" => format!(
            "Read {}",
            string(input, "file_path").unwrap_or_else(|| "a file".to_string())
        ),
        "Edit" | "Write" | "MultiEdit" => format!(
            "Modify {}",
            string(input, "file_path").unwrap_or_else(|| "a file".to_string())
        ),
        _ => format!("Allow Claude to use {name}"),
    }
}

fn tool_result_status(block: &Value) -> ToolCallStatus {
    if block
        .get("is_error")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        ToolCallStatus::Failed
    } else {
        ToolCallStatus::Completed
    }
}

fn tool_result_output(block: &Value) -> Option<Value> {
    block
        .get("content")
        .cloned()
        .or_else(|| block.get("output").cloned())
}

/// Stateful mapper for one Claude Code process.
pub struct ClaudeEventMapper {
    thread_id: ThreadId,
    instance_id: ProviderInstanceId,
    session_id: Option<String>,
    active_turn: Option<TurnId>,
    next_turn_ordinal: u32,
    tools: HashMap<String, ToolInfo>,
    background: HashMap<String, BackgroundTask>,
    task_offsets: HashMap<String, u64>,
    task_root: PathBuf,
    plan_text: HashMap<String, String>,
    streamed_reasoning: std::collections::HashSet<String>,
    stream_message: Option<String>,
    stream_block: Option<String>,
}

impl ClaudeEventMapper {
    pub fn new(
        thread_id: ThreadId,
        instance_id: ProviderInstanceId,
        environment: &HashMap<String, String>,
        cwd: &str,
    ) -> Self {
        Self {
            thread_id,
            instance_id,
            session_id: None,
            active_turn: None,
            next_turn_ordinal: 1,
            tools: HashMap::new(),
            background: HashMap::new(),
            task_offsets: HashMap::new(),
            task_root: task_output_root(environment, cwd),
            plan_text: HashMap::new(),
            streamed_reasoning: std::collections::HashSet::new(),
            stream_message: None,
            stream_block: None,
        }
    }

    pub fn set_session_id(&mut self, session_id: String) {
        self.session_id = Some(session_id);
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn expect_turn(&mut self, turn: TurnId) {
        self.active_turn = Some(turn);
    }

    pub fn active_turn(&self) -> Option<TurnId> {
        self.active_turn.clone()
    }

    /// Number of background tasks Claude still owns for this session.
    pub fn background_count(&self) -> usize {
        self.background.len()
    }

    fn current_turn(&mut self) -> Option<TurnId> {
        if self.active_turn.is_none() {
            let turn = TurnId::parse(format!("claude-turn-{}", self.next_turn_ordinal)).ok()?;
            self.next_turn_ordinal += 1;
            self.active_turn = Some(turn);
        }
        self.active_turn.clone()
    }

    /// Projects one stream-json frame into contract events.
    pub fn handle_frame(&mut self, frame: &Value) -> Vec<ProviderEvent> {
        match frame.get("type").and_then(Value::as_str) {
            Some("assistant") => self.on_assistant(frame),
            Some("user") => self.on_user(frame),
            Some("stream_event") => self.on_stream_event(frame),
            Some("result") => self.on_result(frame),
            Some("rate_limit_event") => self.on_rate_limit(frame),
            Some("system") => self.on_system(frame),
            _ => Vec::new(),
        }
    }

    /// Projects a `control_request` frame; other control subtypes return `None`.
    pub fn handle_control_request(&self, frame: &Value) -> Option<ClaudeServerRequest> {
        let request = frame.get("request")?;
        if request.get("subtype").and_then(Value::as_str) != Some("can_use_tool") {
            return None;
        }
        let control_request_id = string(frame, "request_id")?;
        let request_id = runtime_request_id(&control_request_id)?;
        let tool_name = string(request, "tool_name").unwrap_or_else(|| "tool".to_string());
        let input = request.get("input").cloned().unwrap_or(Value::Null);
        let turn_id = self.active_turn.clone();

        if tool_name == "AskUserQuestion" {
            let questions = input
                .get("questions")
                .and_then(Value::as_array)
                .map(|questions| {
                    questions
                        .iter()
                        .enumerate()
                        .filter_map(|(index, question)| {
                            Some(UserInputQuestion {
                                id: format!("question-{index}"),
                                header: string(question, "header").unwrap_or_default(),
                                question: string(question, "question")?,
                                options: question
                                    .get("options")
                                    .and_then(Value::as_array)
                                    .map(|options| {
                                        options
                                            .iter()
                                            .filter_map(|option| {
                                                Some(UserInputQuestionOption {
                                                    label: string(option, "label")?,
                                                    description: string(option, "description")
                                                        .unwrap_or_default(),
                                                    value: None,
                                                })
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default(),
                                multi_select: question
                                    .get("multiSelect")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                                allow_custom_answer: true,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            return Some(ClaudeServerRequest {
                event: ProviderEvent::UserInputRequested {
                    thread_id: self.thread_id.clone(),
                    turn_id,
                    request_id,
                    questions,
                },
                pending: ClaudePendingRequest::UserInput {
                    control_request_id,
                    input,
                },
            });
        }

        let command = (tool_name == "Bash")
            .then(|| string(&input, "command"))
            .flatten();
        Some(ClaudeServerRequest {
            event: ProviderEvent::ApprovalRequested {
                thread_id: self.thread_id.clone(),
                turn_id,
                request_id,
                kind: approval_kind(&tool_name, &input),
                prompt: description_for_tool(&tool_name, &input),
                reason: None,
                tool_name: Some(tool_name.clone()),
                command,
                raw_input: Some(input.clone()),
                options: approval_options(),
            },
            pending: ClaudePendingRequest::Approval {
                control_request_id,
                kind: approval_kind(&tool_name, &input),
            },
        })
    }

    fn on_system(&mut self, frame: &Value) -> Vec<ProviderEvent> {
        let subtype = frame
            .get("subtype")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(turn_id) = self.current_turn() else {
            return Vec::new();
        };
        match subtype {
            "init" => {
                let Some(session) = string(frame, "session_id") else {
                    return Vec::new();
                };
                self.session_id = Some(session.clone());
                vec![ProviderEvent::ThreadBound {
                    thread_id: self.thread_id.clone(),
                    provider_thread_id: ProviderThreadId::parse(&session)
                        .unwrap_or_else(|_| ProviderThreadId::parse("claude-thread").expect("id")),
                    native_thread_id: Some(session),
                }]
            }
            "task_started" => {
                let Some(task_id) = string(frame, "task_id") else {
                    return Vec::new();
                };
                let tool_use_id = string(frame, "tool_use_id");
                self.background.insert(
                    task_id.clone(),
                    BackgroundTask {
                        tool_use_id: tool_use_id.clone(),
                        description: string(frame, "description").unwrap_or_default(),
                    },
                );
                let subagent_id = SubagentId::parse(format!("claude-task-{task_id}"))
                    .unwrap_or_else(|_| SubagentId::parse("claude-task").expect("id"));
                vec![
                    ProviderEvent::SubagentUpdated {
                        thread_id: self.thread_id.clone(),
                        subagent_id,
                        parent_turn_id: Some(turn_id),
                        role: "background-task".to_string(),
                        status: SubagentStatus::Running,
                        prompt_summary: string(frame, "description"),
                        progress: None,
                        result_summary: None,
                        child_thread_id: None,
                        native_session_id: self.session_id.clone(),
                    },
                    ProviderEvent::BackgroundWorkUpdated {
                        thread_id: self.thread_id.clone(),
                        provider_turn_id: None,
                        pending_count: self.background.len(),
                    },
                ]
            }
            "task_progress" => self.task_output_events(frame, SubagentStatus::Running),
            "task_notification" => {
                let status = match frame.get("status").and_then(Value::as_str) {
                    Some("completed") => SubagentStatus::Completed,
                    Some("failed") => SubagentStatus::Failed,
                    _ => SubagentStatus::Cancelled,
                };
                let mut events = self.task_output_events(frame, status);
                if let Some(task_id) = string(frame, "task_id") {
                    self.background.remove(&task_id);
                }
                events.push(ProviderEvent::BackgroundWorkUpdated {
                    thread_id: self.thread_id.clone(),
                    provider_turn_id: None,
                    pending_count: self.background.len(),
                });
                events
            }
            _ => Vec::new(),
        }
    }

    fn task_output_events(&mut self, frame: &Value, status: SubagentStatus) -> Vec<ProviderEvent> {
        let Some(turn_id) = self.current_turn() else {
            return Vec::new();
        };
        let Some(task_id) = string(frame, "task_id") else {
            return Vec::new();
        };
        let tool_use_id = string(frame, "tool_use_id").or_else(|| {
            self.background
                .get(&task_id)
                .and_then(|task| task.tool_use_id.clone())
        });
        let item = tool_use_id
            .as_deref()
            .and_then(item_id)
            .or_else(|| item_id(&format!("task-{task_id}")));
        let mut events = Vec::new();
        if let (Some(session), Some(item)) = (self.session_id.clone(), item.clone()) {
            if let Some(path) = locate_task_output(&self.task_root, &session, &task_id) {
                let offset = self.task_offsets.get(&task_id).copied().unwrap_or(0);
                if let Ok((chunk, next)) = read_task_output_delta(&path, offset) {
                    self.task_offsets.insert(task_id.clone(), next);
                    if !chunk.is_empty() {
                        events.push(ProviderEvent::ToolCallOutputDelta {
                            thread_id: self.thread_id.clone(),
                            turn_id: turn_id.clone(),
                            item_id: item,
                            chunk,
                        });
                    }
                }
            }
        }
        let subagent_id = SubagentId::parse(format!("claude-task-{task_id}"))
            .unwrap_or_else(|_| SubagentId::parse("claude-task").expect("id"));
        events.push(ProviderEvent::SubagentUpdated {
            thread_id: self.thread_id.clone(),
            subagent_id,
            parent_turn_id: Some(turn_id),
            role: "background-task".to_string(),
            status,
            prompt_summary: string(frame, "description").or_else(|| {
                self.background
                    .get(&task_id)
                    .map(|task| task.description.clone())
            }),
            progress: string(frame, "summary"),
            result_summary: string(frame, "summary"),
            child_thread_id: None,
            native_session_id: self.session_id.clone(),
        });
        events
    }

    fn on_assistant(&mut self, frame: &Value) -> Vec<ProviderEvent> {
        let Some(turn_id) = self.current_turn() else {
            return Vec::new();
        };
        let message = frame.get("message").cloned().unwrap_or(Value::Null);
        let message_id = string(&message, "id").unwrap_or_else(|| format!("claude-{}", turn_id));
        let message_ref = MessageId::parse(&message_id).ok();
        let item = item_id(&message_id);
        let mut events = Vec::new();
        let mut tools = Vec::new();
        if let Some(content) = message.get("content").and_then(Value::as_array) {
            for block in content {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(text) = string(block, "text").filter(|text| !text.is_empty()) {
                            events.push(ProviderEvent::TextCompleted {
                                thread_id: self.thread_id.clone(),
                                turn_id: turn_id.clone(),
                                item_id: item.clone(),
                                message_id: message_ref.clone(),
                                full_text: text,
                            });
                        }
                    }
                    Some("thinking") => {
                        if self.streamed_reasoning.contains(&message_id) {
                            continue;
                        }
                        if let Some(text) =
                            string(block, "thinking").filter(|text| !text.is_empty())
                        {
                            events.push(ProviderEvent::ReasoningDelta {
                                thread_id: self.thread_id.clone(),
                                turn_id: turn_id.clone(),
                                item_id: item_id(&format!("reasoning-{message_id}")),
                                delta: text,
                            });
                        }
                    }
                    Some("tool_use") => {
                        let Some(tool_id) = string(block, "id") else {
                            continue;
                        };
                        let name = string(block, "name").unwrap_or_else(|| "tool".to_string());
                        let input = block.get("input").cloned().unwrap_or(Value::Null);
                        let kind = tool_kind(&name);
                        let tool_item = item_id(&tool_id).or_else(|| item.clone());
                        let Some(tool_item) = tool_item else {
                            continue;
                        };
                        self.tools.insert(
                            tool_id.clone(),
                            ToolInfo {
                                item_id: tool_item.clone(),
                            },
                        );
                        if name == "ExitPlanMode" {
                            let plan_markdown = string(&input, "plan")
                                .or_else(|| string(&input, "content"))
                                .unwrap_or_default();
                            let plan_id = format!("plan-{tool_id}");
                            self.plan_text
                                .insert(plan_id.clone(), plan_markdown.clone());
                            events.push(ProviderEvent::PlanUpdated {
                                thread_id: self.thread_id.clone(),
                                turn_id: turn_id.clone(),
                                plan_id,
                                kind: PlanUpdateKind::ProposedPlan,
                                markdown: Some(plan_markdown),
                                steps: Vec::new(),
                                streaming: false,
                            });
                        }
                        if name == "TodoWrite" {
                            events.push(ProviderEvent::PlanUpdated {
                                thread_id: self.thread_id.clone(),
                                turn_id: turn_id.clone(),
                                plan_id: format!("todo-{tool_id}"),
                                kind: PlanUpdateKind::TodoList,
                                markdown: None,
                                steps: plan_steps_from_todo(&input),
                                streaming: false,
                            });
                        }
                        if name == "AskUserQuestion" {
                            continue;
                        }
                        tools.push(ProviderEvent::ToolCallStarted {
                            thread_id: self.thread_id.clone(),
                            turn_id: turn_id.clone(),
                            item_id: tool_item.clone(),
                            tool_name: name,
                            kind,
                            input: Some(input),
                        });
                        if kind == ToolCallKind::FileChange {
                            if let Some(path) = block
                                .get("input")
                                .and_then(|input| string(input, "file_path"))
                            {
                                events.push(ProviderEvent::FileChanged {
                                    thread_id: self.thread_id.clone(),
                                    turn_id: turn_id.clone(),
                                    item_id: tool_item,
                                    changes: vec![FileChangeEntry {
                                        operation: FileChangeOperation::Modify,
                                        path,
                                        old_path: None,
                                        diff: None,
                                    }],
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        events.extend(tools);
        events
    }

    fn on_user(&mut self, frame: &Value) -> Vec<ProviderEvent> {
        let Some(turn_id) = self.current_turn() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        let content = frame
            .get("message")
            .and_then(|message| message.get("content"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for block in content {
            if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                continue;
            }
            let Some(tool_id) = string(&block, "tool_use_id") else {
                continue;
            };
            let Some(info) = self.tools.get(&tool_id) else {
                continue;
            };
            events.push(ProviderEvent::ToolCallCompleted {
                thread_id: self.thread_id.clone(),
                turn_id: turn_id.clone(),
                item_id: info.item_id.clone(),
                status: tool_result_status(&block),
                output: tool_result_output(&block),
                exit_code: None,
                error: block
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    .then(|| "Tool call failed".to_string()),
            });
        }
        events
    }

    fn on_stream_event(&mut self, frame: &Value) -> Vec<ProviderEvent> {
        let Some(turn_id) = self.current_turn() else {
            return Vec::new();
        };
        let event = frame.get("event").cloned().unwrap_or(Value::Null);
        let event_type = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match event_type {
            "message_start" => {
                self.stream_message = event
                    .get("message")
                    .and_then(|message| string(message, "id"));
                self.stream_block = None;
                Vec::new()
            }
            "content_block_start" => {
                self.stream_block = event
                    .get("content_block")
                    .and_then(|block| string(block, "type"));
                Vec::new()
            }
            "content_block_stop" => {
                self.stream_block = None;
                Vec::new()
            }
            "content_block_delta" => {
                let delta = event.get("delta").cloned().unwrap_or(Value::Null);
                let message_ref = self
                    .stream_message
                    .clone()
                    .and_then(|message| MessageId::parse(&message).ok());
                let item = self
                    .stream_message
                    .clone()
                    .and_then(|message| item_id(&message));
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        let Some(text) = string(&delta, "text").filter(|text| !text.is_empty())
                        else {
                            return Vec::new();
                        };
                        vec![ProviderEvent::TextDelta {
                            thread_id: self.thread_id.clone(),
                            turn_id,
                            item_id: item,
                            message_id: message_ref,
                            delta: text,
                        }]
                    }
                    Some("thinking_delta") => {
                        let Some(text) = string(&delta, "thinking").filter(|text| !text.is_empty())
                        else {
                            return Vec::new();
                        };
                        if let Some(message) = self.stream_message.clone() {
                            self.streamed_reasoning.insert(message);
                        }
                        vec![ProviderEvent::ReasoningDelta {
                            thread_id: self.thread_id.clone(),
                            turn_id,
                            item_id: self
                                .stream_message
                                .clone()
                                .and_then(|message| item_id(&format!("reasoning-{message}"))),
                            delta: text,
                        }]
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    fn on_result(&mut self, frame: &Value) -> Vec<ProviderEvent> {
        let is_error = frame
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let task_notification = frame
            .get("origin")
            .and_then(|origin| origin.get("kind"))
            .and_then(Value::as_str)
            == Some("task-notification");
        let num_turns = frame.get("num_turns").and_then(Value::as_i64).unwrap_or(0);
        // Background task settlements arrive as zero-turn results and must not end the parent turn.
        if task_notification && num_turns == 0 && !is_error {
            return Vec::new();
        }
        let Some(turn_id) = self.active_turn.take() else {
            return Vec::new();
        };
        let subtype = frame
            .get("subtype")
            .and_then(Value::as_str)
            .unwrap_or("success");
        let terminal_reason = frame
            .get("terminal_reason")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let api_error_status = frame.get("api_error_status").and_then(Value::as_i64);
        let rate_limit_info = frame
            .get("api_error_params")
            .and_then(|params| params.get("rate_limit_info"));
        let error = classify_claude_usage_limit(
            rate_limit_info,
            api_error_status,
            frame.get("result").and_then(Value::as_str),
        )
        .or_else(|| {
            (is_error || subtype != "success").then(|| ProviderError::Other {
                message: frame
                    .get("result")
                    .and_then(Value::as_str)
                    .unwrap_or("Claude could not complete the turn.")
                    .to_string(),
                retryable: false,
            })
        });
        let status = if terminal_reason == "aborted_streaming" || terminal_reason == "aborted_tools"
        {
            TurnTerminalStatus::Interrupted
        } else if subtype == "success" && !is_error && error.is_none() {
            TurnTerminalStatus::Completed
        } else {
            TurnTerminalStatus::Failed
        };
        vec![
            ProviderEvent::TurnUsageReported {
                thread_id: self.thread_id.clone(),
                turn_id: turn_id.clone(),
                usage: turn_usage_from_result(frame),
            },
            ProviderEvent::TurnTerminal {
                thread_id: self.thread_id.clone(),
                turn_id,
                provider_turn_id: None,
                status,
                error,
                prompt_dropped: false,
                thread_reusable: status != TurnTerminalStatus::Failed,
            },
        ]
    }

    fn on_rate_limit(&mut self, frame: &Value) -> Vec<ProviderEvent> {
        let Some(info) = frame
            .get("rate_limit_info")
            .or_else(|| frame.get("rate_limit_Info"))
        else {
            return Vec::new();
        };
        let Some(snapshot) = usage_snapshot_from_rate_limit(info, chrono::Utc::now()) else {
            return Vec::new();
        };
        vec![ProviderEvent::UsageLimitsUpdated {
            instance_id: self.instance_id.clone(),
            limits: snapshot,
        }]
    }

    /// Terminal failure emitted when the Claude process exits mid-turn.
    pub fn process_exit_event(&mut self) -> Option<ProviderEvent> {
        let turn_id = self.active_turn.take()?;
        Some(ProviderEvent::TurnTerminal {
            thread_id: self.thread_id.clone(),
            turn_id,
            provider_turn_id: None,
            status: TurnTerminalStatus::Failed,
            error: Some(ProviderError::ProcessExited {
                code: None,
                signal: None,
                message: "Claude Code exited before finishing the turn.".to_string(),
                retryable: true,
            }),
            prompt_dropped: false,
            thread_reusable: false,
        })
    }

    /// Validates a plan artifact update (kept for parity with plan-mode capability checks).
    pub fn plan_markdown(&self, plan_id: &str) -> Option<&String> {
        self.plan_text.get(plan_id)
    }
}

/// Returns the plan steps reported by a Claude `TodoWrite` tool call.
pub fn plan_steps_from_todo(input: &Value) -> Vec<PlanStep> {
    input
        .get("todos")
        .and_then(Value::as_array)
        .map(|todos| {
            todos
                .iter()
                .enumerate()
                .filter_map(|(index, todo)| {
                    Some(PlanStep {
                        id: format!("step-{}", index + 1),
                        text: string(todo, "content")?,
                        status: match todo.get("status").and_then(Value::as_str) {
                            Some("completed") => agent_contracts::PlanStepStatus::Completed,
                            Some("in_progress") => agent_contracts::PlanStepStatus::Running,
                            _ => agent_contracts::PlanStepStatus::Pending,
                        },
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
