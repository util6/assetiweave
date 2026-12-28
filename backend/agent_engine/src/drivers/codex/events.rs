//! Normalizes Codex App Server notifications into the shared `ProviderEvent` stream.

use std::collections::{BTreeMap, HashMap, HashSet};

use agent_contracts::{
    ApprovalDecision, ApprovalOption, FileChangeEntry, FileChangeOperation, ItemId, MessageId,
    PlanStep, PlanStepStatus, PlanUpdateKind, ProviderError, ProviderEvent, ProviderInstanceId,
    ProviderThreadId, ProviderTurnId, RuntimeRequestId, RuntimeRequestKind, SubagentId,
    SubagentStatus, ThreadId, ToolCallKind, ToolCallStatus, TurnId, TurnTerminalStatus,
    UserInputQuestion, UserInputQuestionOption,
};
use serde_json::Value;

use super::usage::{
    classify_codex_turn_error, codex_usage_limits, CodexRateLimits, CodexTokenUsage,
    CodexTurnUsageAccumulator,
};

/// Request awaiting a host response before the Codex turn can continue.
#[derive(Clone, Debug)]
pub enum CodexPendingRequest {
    Approval {
        rpc_id: Value,
        kind: RuntimeRequestKind,
    },
    UserInput {
        rpc_id: Value,
        native_question_ids: BTreeMap<String, String>,
    },
}

/// A server-initiated request projected into a contract event plus its reply state.
#[derive(Clone, Debug)]
pub struct CodexServerRequest {
    pub event: ProviderEvent,
    pub pending: CodexPendingRequest,
}

fn id_of(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn item_id(native: &str) -> Option<ItemId> {
    ItemId::parse(format!("codex-item-{native}")).ok()
}

fn runtime_request_id(native: &str) -> Option<RuntimeRequestId> {
    RuntimeRequestId::parse(format!("codex-request-{native}")).ok()
}

fn provider_turn_id(native: &str) -> Option<ProviderTurnId> {
    ProviderTurnId::parse(native).ok()
}

fn tool_kind(item_type: &str) -> ToolCallKind {
    match item_type {
        "commandExecution" => ToolCallKind::CommandExecution,
        "fileChange" => ToolCallKind::FileChange,
        "mcpToolCall" => ToolCallKind::McpToolCall,
        "webSearch" => ToolCallKind::WebSearch,
        "imageGeneration" | "imageView" => ToolCallKind::ImageView,
        _ => ToolCallKind::DynamicToolCall,
    }
}

/// Item types that carry the conversation itself and therefore have **no** tool side effect.
///
/// Codex streams `item/started` / `item/completed` for every item in a turn, including the
/// user's own message and the model's answer. Treating those as tool calls would make the
/// stateless one-shot no-tool lock abort every single translation before the model could
/// answer, so they must be recognised and dropped. Unknown item types deliberately stay on
/// the tool side: the safety lock must fail closed.
fn is_conversational_item(item_type: &str) -> bool {
    matches!(
        item_type,
        "userMessage" | "agentMessage" | "reasoning" | "plan" | "todoList" | "error"
    )
}

fn tool_status(status: &str) -> ToolCallStatus {
    match status {
        "completed" => ToolCallStatus::Completed,
        "failed" => ToolCallStatus::Failed,
        "declined" => ToolCallStatus::Declined,
        "cancelled" | "interrupted" => ToolCallStatus::Cancelled,
        _ => ToolCallStatus::Running,
    }
}

fn terminal_status(status: &str) -> TurnTerminalStatus {
    match status {
        "failed" => TurnTerminalStatus::Failed,
        "interrupted" => TurnTerminalStatus::Interrupted,
        "cancelled" => TurnTerminalStatus::Cancelled,
        _ => TurnTerminalStatus::Completed,
    }
}

fn plan_step_status(status: &str) -> PlanStepStatus {
    match status {
        "completed" => PlanStepStatus::Completed,
        "inProgress" | "in_progress" | "running" => PlanStepStatus::Running,
        _ => PlanStepStatus::Pending,
    }
}

fn file_operation(kind: &str) -> FileChangeOperation {
    match kind {
        "delete" => FileChangeOperation::Delete,
        "rename" => FileChangeOperation::Rename,
        "add" | "create" => FileChangeOperation::Create,
        _ => FileChangeOperation::Modify,
    }
}

fn approval_options() -> Vec<ApprovalOption> {
    vec![
        ApprovalOption {
            option_id: "accept".to_string(),
            decision: ApprovalDecision::Accept,
            label: "Allow once".to_string(),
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
            label: "Decline".to_string(),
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

/// Stateful mapper for one live Codex session.
pub struct CodexEventMapper {
    thread_id: ThreadId,
    instance_id: ProviderInstanceId,
    awaiting_turn: Option<TurnId>,
    turns_by_native: HashMap<String, TurnId>,
    native_by_turn: HashMap<TurnId, String>,
    terminal_turns: HashSet<String>,
    usage: HashMap<String, CodexTurnUsageAccumulator>,
    plan_text: HashMap<String, String>,
}

impl CodexEventMapper {
    pub fn new(
        thread_id: ThreadId,
        instance_id: ProviderInstanceId,
        native_thread_id: &str,
    ) -> Self {
        let mut turns_by_native = HashMap::new();
        turns_by_native.insert(native_thread_id.to_string(), thread_id.clone());
        Self {
            thread_id,
            instance_id,
            awaiting_turn: None,
            turns_by_native: HashMap::new(),
            native_by_turn: HashMap::new(),
            terminal_turns: HashSet::new(),
            usage: HashMap::new(),
            plan_text: HashMap::new(),
        }
    }

    /// Registers the application turn that the next `turn/started` frame belongs to.
    pub fn expect_turn(&mut self, turn_id: TurnId) {
        self.awaiting_turn = Some(turn_id);
    }

    /// Binds a native turn id returned by `turn/start`.
    pub fn bind_turn(&mut self, native_turn: &str, turn_id: TurnId) {
        self.turns_by_native
            .insert(native_turn.to_string(), turn_id.clone());
        self.native_by_turn
            .insert(turn_id.clone(), native_turn.to_string());
        if self.awaiting_turn.as_ref() == Some(&turn_id) {
            self.awaiting_turn = None;
        }
        self.usage.entry(native_turn.to_string()).or_default();
    }

    /// Returns the app turn id for a native turn, creating a stable synthetic binding if needed.
    fn turn_for(&mut self, native_turn: &str) -> Option<TurnId> {
        if let Some(turn) = self.turns_by_native.get(native_turn) {
            return Some(turn.clone());
        }
        let turn = self
            .awaiting_turn
            .take()
            .or_else(|| TurnId::parse(format!("codex-turn-{native_turn}")).ok())?;
        self.bind_turn(native_turn, turn.clone());
        Some(turn)
    }

    /// Projects one server notification into zero or more contract events.
    pub fn handle_notification(&mut self, method: &str, params: &Value) -> Vec<ProviderEvent> {
        match method {
            "turn/started" => self.on_turn_started(params),
            "turn/completed" => self.on_turn_completed(params),
            "item/started" => self.on_item_started(params),
            "item/completed" => self.on_item_completed(params),
            "item/agentMessage/delta" => self.on_text_delta(params),
            "item/reasoning/textDelta" | "item/reasoning/summaryTextDelta" => {
                self.on_reasoning_delta(params)
            }
            "item/commandExecution/outputDelta" => self.on_tool_output(params),
            "item/plan/delta" => self.on_plan_delta(params),
            "turn/plan/updated" => self.on_todo_plan(params),
            "thread/tokenUsage/updated" => self.on_token_usage(params),
            "account/rateLimits/updated" => self.on_rate_limits(params),
            _ => Vec::new(),
        }
    }

    pub fn handle_server_request(
        &self,
        rpc_id: &Value,
        method: &str,
        params: &Value,
    ) -> Option<CodexServerRequest> {
        let native_turn = id_of(params, "turnId");
        let turn_id = native_turn
            .as_deref()
            .and_then(|native| self.turns_by_native.get(native).cloned());
        let native_item = params
            .get("approvalId")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| id_of(params, "itemId"))
            .or_else(|| id_of(params, "requestId"))
            .or_else(|| rpc_id.as_str().map(str::to_string))?;
        let request_id = runtime_request_id(&native_item)?;
        let rpc_id = rpc_id.clone();

        match method {
            "item/commandExecution/requestApproval"
            | "item/fileChange/requestApproval"
            | "item/permissions/requestApproval" => {
                let kind = match method {
                    "item/commandExecution/requestApproval" => RuntimeRequestKind::Command,
                    "item/fileChange/requestApproval" => RuntimeRequestKind::FileChange,
                    _ => RuntimeRequestKind::Permission,
                };
                let prompt = id_of(params, "command")
                    .or_else(|| id_of(params, "reason"))
                    .unwrap_or_else(|| match kind {
                        RuntimeRequestKind::Command => {
                            "Codex requests command approval.".to_string()
                        }
                        RuntimeRequestKind::FileChange => {
                            "Codex requests file-change approval.".to_string()
                        }
                        _ => "Codex requests permission.".to_string(),
                    });
                let tool_name = match kind {
                    RuntimeRequestKind::Command => "command_execution",
                    RuntimeRequestKind::FileChange => "file_change",
                    _ => "permissions",
                }
                .to_string();
                Some(CodexServerRequest {
                    event: ProviderEvent::ApprovalRequested {
                        thread_id: self.thread_id.clone(),
                        turn_id: turn_id.clone(),
                        request_id,
                        kind,
                        prompt,
                        reason: id_of(params, "reason"),
                        tool_name: Some(tool_name),
                        command: id_of(params, "command"),
                        raw_input: Some(params.clone()),
                        options: approval_options(),
                    },
                    pending: CodexPendingRequest::Approval { rpc_id, kind },
                })
            }
            "item/tool/requestUserInput" => {
                let questions = params
                    .get("questions")
                    .and_then(Value::as_array)
                    .map(|questions| {
                        questions
                            .iter()
                            .enumerate()
                            .filter_map(|(index, question)| {
                                let native_id = id_of(question, "id")
                                    .unwrap_or_else(|| format!("question-{index}"));
                                let options = question
                                    .get("options")
                                    .and_then(Value::as_array)
                                    .map(|options| {
                                        options
                                            .iter()
                                            .filter_map(|option| {
                                                Some(UserInputQuestionOption {
                                                    label: id_of(option, "label")?,
                                                    description: id_of(option, "description")
                                                        .unwrap_or_default(),
                                                    value: id_of(option, "value"),
                                                })
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                Some(UserInputQuestion {
                                    id: native_id,
                                    header: id_of(question, "header").unwrap_or_default(),
                                    question: id_of(question, "question")?,
                                    options,
                                    multi_select: question
                                        .get("multiSelect")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                    allow_custom_answer: question
                                        .get("isOther")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(true),
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let native_question_ids = questions
                    .iter()
                    .map(|question| (question.id.clone(), question.id.clone()))
                    .collect();
                Some(CodexServerRequest {
                    event: ProviderEvent::UserInputRequested {
                        thread_id: self.thread_id.clone(),
                        turn_id,
                        request_id,
                        questions,
                    },
                    pending: CodexPendingRequest::UserInput {
                        rpc_id,
                        native_question_ids,
                    },
                })
            }
            _ => None,
        }
    }

    fn on_turn_started(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = params
            .get("turn")
            .and_then(|turn| id_of(turn, "id"))
            .or_else(|| id_of(params, "turnId"))
        else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        vec![ProviderEvent::TurnStarted {
            thread_id: self.thread_id.clone(),
            turn_id,
            provider_turn_id: provider_turn_id(&native_turn),
            model: params.get("turn").and_then(|turn| id_of(turn, "model")),
        }]
    }

    fn on_turn_completed(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = params
            .get("turn")
            .and_then(|turn| id_of(turn, "id"))
            .or_else(|| id_of(params, "turnId"))
        else {
            return Vec::new();
        };
        if !self.terminal_turns.insert(native_turn.clone()) {
            return Vec::new();
        }
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let turn = params.get("turn").cloned().unwrap_or(Value::Null);
        let native_status = id_of(&turn, "status").unwrap_or_else(|| "completed".to_string());
        let error = turn.get("error");
        let error_info = error.and_then(|error| id_of(error, "codexErrorInfo"));
        let error_message = error.and_then(|error| id_of(error, "message"));
        let provider_error =
            classify_codex_turn_error(error_message.as_deref(), error_info.as_deref(), None)
                // A failed turn that is not a usage limit must keep its upstream message. Dropping it
                // leaves the caller with a bare「provider turn failed」, which makes an environment
                // problem (an unsupported model on this account, a gateway outage) undiagnosable.
                .or_else(|| {
                    let message = error_message?;
                    Some(ProviderError::Protocol {
                        operation: "turn/completed".to_string(),
                        message: match error_info.as_deref() {
                            Some(info) => format!("{message} ({info})"),
                            None => message,
                        },
                        retryable: false,
                    })
                });
        let status = terminal_status(&native_status);
        vec![ProviderEvent::TurnTerminal {
            thread_id: self.thread_id.clone(),
            turn_id,
            provider_turn_id: provider_turn_id(&native_turn),
            status,
            error: provider_error,
            prompt_dropped: false,
            thread_reusable: status != TurnTerminalStatus::Failed,
        }]
    }

    fn on_item_started(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = id_of(params, "turnId") else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let Some(item) = params.get("item") else {
            return Vec::new();
        };
        let Some(native_item) = id_of(item, "id") else {
            return Vec::new();
        };
        let Some(item_id) = item_id(&native_item) else {
            return Vec::new();
        };
        let item_type = id_of(item, "type").unwrap_or_default();

        if item_type == "subAgentActivity" {
            let status = match id_of(item, "kind").as_deref() {
                Some("completed") => SubagentStatus::Completed,
                Some("failed") => SubagentStatus::Failed,
                Some("cancelled") => SubagentStatus::Cancelled,
                _ => SubagentStatus::Running,
            };
            return vec![ProviderEvent::SubagentUpdated {
                thread_id: self.thread_id.clone(),
                subagent_id: SubagentId::parse(format!("codex-subagent-{native_item}"))
                    .unwrap_or_else(|_| SubagentId::parse("codex-subagent").expect("static id")),
                parent_turn_id: Some(turn_id),
                role: id_of(item, "agentName")
                    .or_else(|| id_of(item, "role"))
                    .unwrap_or_else(|| "subagent".to_string()),
                status,
                prompt_summary: id_of(item, "prompt"),
                progress: id_of(item, "summary"),
                result_summary: None,
                child_thread_id: None,
                native_session_id: id_of(item, "threadId"),
            }];
        }

        // The user's own message and the model's answer are items too, but they are not tool
        // side effects. Emitting `ToolCallStarted` for them would trip the stateless one-shot
        // no-tool lock on every turn before the model could answer at all.
        if is_conversational_item(&item_type) {
            return Vec::new();
        }

        let input = item.get("input").cloned().or_else(|| {
            if item_type == "commandExecution" {
                Some(serde_json::json!({
                    "command": item.get("command").cloned().unwrap_or(Value::Null),
                    "cwd": item.get("cwd").cloned().unwrap_or(Value::Null),
                }))
            } else {
                None
            }
        });
        vec![ProviderEvent::ToolCallStarted {
            thread_id: self.thread_id.clone(),
            turn_id,
            item_id,
            tool_name: id_of(item, "name")
                .or_else(|| id_of(item, "tool"))
                .or_else(|| {
                    if item_type == "commandExecution" {
                        Some("command".to_string())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| item_type.clone()),
            kind: tool_kind(&item_type),
            input,
        }]
    }

    fn on_item_completed(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = id_of(params, "turnId") else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let Some(item) = params.get("item") else {
            return Vec::new();
        };
        let Some(native_item) = id_of(item, "id") else {
            return Vec::new();
        };
        let Some(item_id) = item_id(&native_item) else {
            return Vec::new();
        };
        let item_type = id_of(item, "type").unwrap_or_default();

        if item_type == "agentMessage" {
            let Some(full_text) = id_of(item, "text") else {
                return Vec::new();
            };
            return vec![ProviderEvent::TextCompleted {
                thread_id: self.thread_id.clone(),
                turn_id,
                item_id: Some(item_id),
                message_id: MessageId::parse(format!("codex-message-{native_item}")).ok(),
                full_text,
            }];
        }

        if item_type == "fileChange" {
            let changes = item
                .get("changes")
                .and_then(Value::as_array)
                .map(|changes| {
                    changes
                        .iter()
                        .filter_map(|change| {
                            Some(FileChangeEntry {
                                operation: file_operation(&id_of(change, "kind")?),
                                path: id_of(change, "path")?,
                                old_path: id_of(change, "oldPath"),
                                diff: id_of(change, "diff"),
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            return vec![ProviderEvent::FileChanged {
                thread_id: self.thread_id.clone(),
                turn_id,
                item_id,
                changes,
            }];
        }

        if is_conversational_item(&item_type) {
            return Vec::new();
        }

        let status = tool_status(&id_of(item, "status").unwrap_or_else(|| "completed".to_string()));
        vec![ProviderEvent::ToolCallCompleted {
            thread_id: self.thread_id.clone(),
            turn_id,
            item_id,
            status,
            output: item.get("aggregatedOutput").cloned().or_else(|| {
                item.get("result")
                    .cloned()
                    .or_else(|| item.get("output").cloned())
            }),
            exit_code: item
                .get("exitCode")
                .and_then(Value::as_i64)
                .and_then(|code| i32::try_from(code).ok()),
            error: id_of(item, "error"),
        }]
    }

    fn on_text_delta(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = id_of(params, "turnId") else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let Some(delta) = id_of(params, "delta") else {
            return Vec::new();
        };
        vec![ProviderEvent::TextDelta {
            thread_id: self.thread_id.clone(),
            turn_id,
            item_id: id_of(params, "itemId").and_then(|id| item_id(&id)),
            message_id: id_of(params, "itemId")
                .and_then(|id| MessageId::parse(format!("codex-message-{id}")).ok()),
            delta,
        }]
    }

    fn on_reasoning_delta(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = id_of(params, "turnId") else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let Some(delta) = id_of(params, "delta") else {
            return Vec::new();
        };
        vec![ProviderEvent::ReasoningDelta {
            thread_id: self.thread_id.clone(),
            turn_id,
            item_id: id_of(params, "itemId").and_then(|id| item_id(&id)),
            delta,
        }]
    }

    fn on_tool_output(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = id_of(params, "turnId") else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let (Some(item_id), Some(chunk)) = (
            id_of(params, "itemId").and_then(|id| item_id(&id)),
            id_of(params, "delta"),
        ) else {
            return Vec::new();
        };
        vec![ProviderEvent::ToolCallOutputDelta {
            thread_id: self.thread_id.clone(),
            turn_id,
            item_id,
            chunk,
        }]
    }

    fn on_plan_delta(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = id_of(params, "turnId") else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let (Some(native_item), Some(delta)) = (id_of(params, "itemId"), id_of(params, "delta"))
        else {
            return Vec::new();
        };
        let text = self.plan_text.entry(native_item.clone()).or_default();
        text.push_str(&delta);
        vec![ProviderEvent::PlanUpdated {
            thread_id: self.thread_id.clone(),
            turn_id,
            plan_id: native_item,
            kind: PlanUpdateKind::ProposedPlan,
            markdown: Some(text.clone()),
            steps: Vec::new(),
            streaming: true,
        }]
    }

    fn on_todo_plan(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = id_of(params, "turnId") else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let steps = params
            .get("plan")
            .and_then(Value::as_array)
            .map(|steps| {
                steps
                    .iter()
                    .enumerate()
                    .map(|(index, step)| PlanStep {
                        id: format!("step-{}", index + 1),
                        text: id_of(step, "step").unwrap_or_else(|| format!("Step {}", index + 1)),
                        status: plan_step_status(
                            &id_of(step, "status").unwrap_or_else(|| "pending".to_string()),
                        ),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        vec![ProviderEvent::PlanUpdated {
            thread_id: self.thread_id.clone(),
            turn_id,
            plan_id: format!("turn-plan:{native_turn}"),
            kind: PlanUpdateKind::TodoList,
            markdown: id_of(params, "explanation"),
            steps,
            streaming: false,
        }]
    }

    fn on_token_usage(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(native_turn) = id_of(params, "turnId") else {
            return Vec::new();
        };
        let Some(turn_id) = self.turn_for(&native_turn) else {
            return Vec::new();
        };
        let Some(token_usage) = params.get("tokenUsage") else {
            return Vec::new();
        };
        let Ok(usage) = serde_json::from_value::<CodexTokenUsage>(token_usage.clone()) else {
            return Vec::new();
        };
        let accumulator = self.usage.entry(native_turn).or_default();
        vec![ProviderEvent::TurnUsageReported {
            thread_id: self.thread_id.clone(),
            turn_id,
            usage: accumulator.observe(&usage),
        }]
    }

    fn on_rate_limits(&mut self, params: &Value) -> Vec<ProviderEvent> {
        let Some(rate_limits) = params.get("rateLimits") else {
            return Vec::new();
        };
        let Ok(limits) = serde_json::from_value::<CodexRateLimits>(rate_limits.clone()) else {
            return Vec::new();
        };
        vec![ProviderEvent::UsageLimitsUpdated {
            instance_id: self.instance_id.clone(),
            limits: codex_usage_limits(&limits, chrono::Utc::now()),
        }]
    }

    /// Maps the session's thread id into a provider thread binding value.
    pub fn provider_thread_id(&self, native_thread: &str) -> Option<ProviderThreadId> {
        ProviderThreadId::parse(native_thread).ok()
    }

    /// Returns a `ThreadBound` event for an established native thread.
    pub fn thread_bound(&self, native_thread: &str) -> ProviderEvent {
        ProviderEvent::ThreadBound {
            thread_id: self.thread_id.clone(),
            provider_thread_id: ProviderThreadId::parse(native_thread)
                .unwrap_or_else(|_| ProviderThreadId::parse("codex-thread").expect("static id")),
            native_thread_id: Some(native_thread.to_string()),
        }
    }

    /// Terminal failure helper used when the process exits mid-turn.
    pub fn process_exit_event(&self, message: &str) -> ProviderEvent {
        let turn_id = self
            .awaiting_turn
            .clone()
            .or_else(|| TurnId::parse("codex-turn-unknown").ok())
            .unwrap_or_else(|| TurnId::parse("codex-turn").expect("static id"));
        ProviderEvent::TurnTerminal {
            thread_id: self.thread_id.clone(),
            turn_id,
            provider_turn_id: None,
            status: TurnTerminalStatus::Failed,
            error: Some(ProviderError::ProcessExited {
                code: None,
                signal: None,
                message: message.to_string(),
                retryable: true,
            }),
            prompt_dropped: false,
            thread_reusable: false,
        }
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
