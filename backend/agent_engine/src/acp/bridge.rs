//! Protocol-facing bridge state.
//!
//! Owns the pending approval/questionnaire responders, the current turn gate for safe early
//! cancellation, and conversion from ACP wire types into the normalized [`ProviderEvent`] model.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    CreateElicitationRequest, ElicitationContentValue, ElicitationMode, RequestPermissionRequest,
    ToolKind,
};
use agent_contracts::{
    ApprovalDecision, ApprovalOption, ItemId, ProviderEvent, RuntimeRequestId, RuntimeRequestKind,
    ThreadId, TurnId, UserInputQuestion, UserInputQuestionOption,
};
use tokio::sync::{mpsc, oneshot};

use super::terminals::ClientTerminalRegistry;

/// Decision produced by a permission handler.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PermissionChoice {
    /// The user selected an ACP option id.
    Selected(String),
    /// The request was cancelled or the UI dropped the responder.
    Cancelled,
}

/// Decision produced by a questionnaire handler.
#[derive(Clone, Debug, PartialEq)]
pub enum InputChoice {
    /// The user submitted answers.
    Accept(BTreeMap<String, serde_json::Value>),
    /// The user declined the form.
    Decline,
    /// The form was cancelled.
    Cancel,
}

struct PendingPermission {
    options: Vec<ApprovalOption>,
    tx: oneshot::Sender<PermissionChoice>,
}

struct PendingInput {
    tx: oneshot::Sender<InputChoice>,
}

type PendingPermissions = Arc<Mutex<HashMap<RuntimeRequestId, PendingPermission>>>;
type PendingInputs = Arc<Mutex<HashMap<RuntimeRequestId, PendingInput>>>;
type ActiveTurn = Arc<Mutex<Option<(TurnId, tokio::sync::watch::Sender<bool>)>>>;

/// Shared state between protocol callbacks and the public session handle.
#[derive(Clone)]
pub struct AcpBridge {
    thread_id: ThreadId,
    events: mpsc::UnboundedSender<ProviderEvent>,
    permissions: PendingPermissions,
    inputs: PendingInputs,
    active_turn: ActiveTurn,
    terminals: ClientTerminalRegistry,
}

impl AcpBridge {
    /// Builds a bridge for one application thread.
    pub fn new(
        thread_id: ThreadId,
        events: mpsc::UnboundedSender<ProviderEvent>,
        workspace_root: std::path::PathBuf,
        base_env: BTreeMap<String, String>,
    ) -> Self {
        Self {
            thread_id,
            events,
            permissions: Arc::new(Mutex::new(HashMap::new())),
            inputs: Arc::new(Mutex::new(HashMap::new())),
            active_turn: Arc::new(Mutex::new(None)),
            terminals: ClientTerminalRegistry::new(workspace_root, base_env),
        }
    }

    /// Returns the application thread served by this bridge.
    pub fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }

    /// Returns the terminal registry.
    pub fn terminals(&self) -> &ClientTerminalRegistry {
        &self.terminals
    }

    /// Returns the currently active turn, if any.
    pub fn current_turn(&self) -> Option<TurnId> {
        self.active_turn
            .lock()
            .ok()
            .and_then(|turn| turn.as_ref().map(|(id, _)| id.clone()))
    }

    /// Returns a receiver for an existing turn's dispatch gate.
    pub fn prompt_gate(&self, turn_id: &TurnId) -> Option<tokio::sync::watch::Receiver<bool>> {
        self.active_turn.lock().ok().and_then(|active| {
            active
                .as_ref()
                .filter(|(current, _)| current == turn_id)
                .map(|(_, gate)| gate.subscribe())
        })
    }

    /// Marks `turn_id` active and returns a gate that flips when the prompt is dispatched.
    pub fn begin_turn(&self, turn_id: &TurnId) -> tokio::sync::watch::Receiver<bool> {
        let (tx, rx) = tokio::sync::watch::channel(false);
        if let Ok(mut active) = self.active_turn.lock() {
            *active = Some((turn_id.clone(), tx));
        }
        rx
    }

    /// Signals that the prompt request has been handed to the transport.
    pub fn mark_prompt_dispatched(&self) {
        if let Ok(active) = self.active_turn.lock() {
            if let Some((_, gate)) = active.as_ref() {
                // `send_replace` keeps the latest value even when no receiver is alive yet; the
                // interrupt path subscribes to the gate after the turn has started.
                gate.send_replace(true);
            }
        }
    }

    /// Clears the turn if it is still the active one.
    pub fn finish_turn(&self, turn_id: &TurnId) {
        if let Ok(mut active) = self.active_turn.lock() {
            if active
                .as_ref()
                .is_some_and(|(current, _)| current == turn_id)
            {
                *active = None;
            }
        }
    }

    /// Awaits the prompt dispatch gate, bounded by `timeout`. Returns false on timeout.
    pub async fn wait_prompt_dispatched(
        &self,
        mut gate: tokio::sync::watch::Receiver<bool>,
        timeout: Duration,
    ) -> bool {
        if *gate.borrow() {
            return true;
        }
        tokio::time::timeout(timeout, async move {
            while gate.changed().await.is_ok() {
                if *gate.borrow() {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false)
    }

    /// Emits a normalized event into the runtime pump.
    pub fn emit(&self, event: ProviderEvent) {
        let _ = self.events.send(event);
    }

    /// Registers a permission request and waits for the user's decision.
    pub async fn request_permission(&self, request: &RequestPermissionRequest) -> PermissionChoice {
        let Ok(request_id) = RuntimeRequestId::parse(format!("perm-{}", uuid::Uuid::new_v4()))
        else {
            return PermissionChoice::Cancelled;
        };
        let options = permission_options(&request.options);
        let kind = permission_kind(request.tool_call.fields.kind);
        let prompt = request
            .tool_call
            .fields
            .title
            .clone()
            .unwrap_or_else(|| request.tool_call.tool_call_id.to_string());
        let raw_input = request.tool_call.fields.raw_input.clone();
        let reason = raw_input.as_ref().map(summarize_json);
        let tool_name = request
            .tool_call
            .fields
            .title
            .clone()
            .or_else(|| {
                request
                    .tool_call
                    .fields
                    .kind
                    .map(|kind| format!("{kind:?}").to_ascii_lowercase())
            });
        let command = extract_acp_command(raw_input.as_ref());
        let (tx, rx) = oneshot::channel();
        if let Ok(mut pending) = self.permissions.lock() {
            pending.insert(request_id.clone(), PendingPermission { options, tx });
        } else {
            return PermissionChoice::Cancelled;
        }
        self.emit(ProviderEvent::ApprovalRequested {
            thread_id: self.thread_id.clone(),
            turn_id: self.current_turn(),
            request_id: request_id.clone(),
            kind,
            prompt,
            reason,
            tool_name,
            command,
            raw_input,
            options: self
                .permissions
                .lock()
                .ok()
                .and_then(|pending| pending.get(&request_id).map(|entry| entry.options.clone()))
                .unwrap_or_default(),
        });
        match rx.await {
            Ok(choice) => choice,
            Err(_) => {
                if let Ok(mut pending) = self.permissions.lock() {
                    pending.remove(&request_id);
                }
                PermissionChoice::Cancelled
            }
        }
    }

    /// Registers a structured questionnaire and waits for the user's answers.
    pub async fn request_input(&self, request: &CreateElicitationRequest) -> InputChoice {
        let Ok(request_id) = RuntimeRequestId::parse(format!("input-{}", uuid::Uuid::new_v4()))
        else {
            return InputChoice::Cancel;
        };
        let questions = elicitation_questions(request);
        let (tx, rx) = oneshot::channel();
        if let Ok(mut pending) = self.inputs.lock() {
            pending.insert(request_id.clone(), PendingInput { tx });
        } else {
            return InputChoice::Cancel;
        }
        self.emit(ProviderEvent::UserInputRequested {
            thread_id: self.thread_id.clone(),
            turn_id: self.current_turn(),
            request_id,
            questions,
        });
        match rx.await {
            Ok(choice) => choice,
            Err(_) => InputChoice::Cancel,
        }
    }

    /// Routes a public approval/question response to the matching pending handler.
    pub fn respond(
        &self,
        response: agent_contracts::RuntimeRequestResponse,
    ) -> Result<(), agent_contracts::ProviderError> {
        if let Ok(mut pending) = self.permissions.lock() {
            if let Some(entry) = pending.remove(&response.request_id) {
                let decision = response.decision.unwrap_or(ApprovalDecision::Cancel);
                let choice =
                    permission_choice(&entry.options, response.option_id.as_deref(), decision);
                let selected = matches!(choice, PermissionChoice::Selected(_));
                let _ = entry.tx.send(choice);
                self.emit(ProviderEvent::ApprovalResolved {
                    thread_id: self.thread_id.clone(),
                    request_id: response.request_id,
                    decision: if selected {
                        decision
                    } else {
                        ApprovalDecision::Cancel
                    },
                    feedback: response.feedback,
                });
                return Ok(());
            }
        }
        if let Ok(mut pending) = self.inputs.lock() {
            if let Some(entry) = pending.remove(&response.request_id) {
                let choice = match response.decision {
                    Some(ApprovalDecision::Decline) => InputChoice::Decline,
                    Some(ApprovalDecision::Cancel) | None if response.answers.is_none() => {
                        InputChoice::Cancel
                    }
                    _ => InputChoice::Accept(response.answers.unwrap_or_default()),
                };
                let answers = match &choice {
                    InputChoice::Accept(answers) => answers.clone(),
                    _ => BTreeMap::new(),
                };
                let _ = entry.tx.send(choice);
                self.emit(ProviderEvent::UserInputResolved {
                    thread_id: self.thread_id.clone(),
                    request_id: response.request_id,
                    answers,
                });
                return Ok(());
            }
        }
        Err(agent_contracts::ProviderError::Validation {
            message: format!("no pending runtime request '{}'", response.request_id),
        })
    }

    /// Cancels every pending approval/questionnaire and emits their resolved events.
    pub fn cancel_pending(&self) {
        let permissions: Vec<(RuntimeRequestId, PendingPermission)> = self
            .permissions
            .lock()
            .map(|mut pending| pending.drain().collect())
            .unwrap_or_default();
        for (request_id, entry) in permissions {
            let _ = entry.tx.send(PermissionChoice::Cancelled);
            self.emit(ProviderEvent::ApprovalResolved {
                thread_id: self.thread_id.clone(),
                request_id,
                decision: ApprovalDecision::Cancel,
                feedback: Some("turn cancelled".to_string()),
            });
        }
        let inputs: Vec<(RuntimeRequestId, PendingInput)> = self
            .inputs
            .lock()
            .map(|mut pending| pending.drain().collect())
            .unwrap_or_default();
        for (request_id, entry) in inputs {
            let _ = entry.tx.send(InputChoice::Cancel);
            self.emit(ProviderEvent::UserInputResolved {
                thread_id: self.thread_id.clone(),
                request_id,
                answers: BTreeMap::new(),
            });
        }
    }

    /// Shuts down hosted terminals.
    pub async fn shutdown(&self) {
        self.terminals.shutdown().await;
    }
}

fn permission_options(
    options: &[agent_client_protocol::schema::v1::PermissionOption],
) -> Vec<ApprovalOption> {
    options
        .iter()
        .map(|option| ApprovalOption {
            option_id: option.option_id.to_string(),
            decision: match option.kind {
                agent_client_protocol::schema::v1::PermissionOptionKind::AllowOnce => {
                    ApprovalDecision::Accept
                }
                agent_client_protocol::schema::v1::PermissionOptionKind::AllowAlways => {
                    ApprovalDecision::AcceptAlways
                }
                agent_client_protocol::schema::v1::PermissionOptionKind::RejectOnce
                | agent_client_protocol::schema::v1::PermissionOptionKind::RejectAlways => {
                    ApprovalDecision::Decline
                }
                _ => ApprovalDecision::Decline,
            },
            label: option.name.clone(),
            warning: None,
        })
        .collect()
}

fn permission_choice(
    options: &[ApprovalOption],
    requested_option: Option<&str>,
    decision: ApprovalDecision,
) -> PermissionChoice {
    if let Some(option_id) = requested_option {
        if options.iter().any(|option| option.option_id == option_id) {
            return PermissionChoice::Selected(option_id.to_string());
        }
    }
    if decision == ApprovalDecision::Cancel {
        return PermissionChoice::Cancelled;
    }
    options
        .iter()
        .find(|option| option.decision == decision)
        .or_else(|| {
            options.iter().find(|option| match decision {
                ApprovalDecision::Accept | ApprovalDecision::AcceptForSession => {
                    matches!(
                        option.decision,
                        ApprovalDecision::Accept | ApprovalDecision::AcceptForSession
                    )
                }
                ApprovalDecision::AcceptAlways => option.decision == ApprovalDecision::AcceptAlways,
                ApprovalDecision::Decline => option.decision == ApprovalDecision::Decline,
                ApprovalDecision::Cancel => false,
            })
        })
        .map(|option| PermissionChoice::Selected(option.option_id.clone()))
        .unwrap_or(PermissionChoice::Cancelled)
}

fn permission_kind(kind: Option<ToolKind>) -> RuntimeRequestKind {
    match kind {
        Some(ToolKind::Execute) => RuntimeRequestKind::Command,
        Some(ToolKind::Read) => RuntimeRequestKind::FileRead,
        Some(ToolKind::Edit | ToolKind::Delete | ToolKind::Move) => RuntimeRequestKind::FileChange,
        _ => RuntimeRequestKind::Permission,
    }
}

fn summarize_json(value: &serde_json::Value) -> String {
    let encoded = value.to_string();
    encoded.chars().take(500).collect()
}

/// Converts an ACP elicitation request into normalized user-input questions.
pub fn elicitation_questions(request: &CreateElicitationRequest) -> Vec<UserInputQuestion> {
    match &request.mode {
        ElicitationMode::Form(mode) => form_questions(&mode.requested_schema, &request.message),
        ElicitationMode::Url(mode) => vec![UserInputQuestion {
            id: "url".to_string(),
            header: "Open URL".to_string(),
            question: format!("{}\n{}", request.message, mode.url),
            options: Vec::new(),
            multi_select: false,
            allow_custom_answer: false,
        }],
        ElicitationMode::Other(_) => vec![UserInputQuestion {
            id: "input".to_string(),
            header: "Input".to_string(),
            question: request.message.clone(),
            options: Vec::new(),
            multi_select: false,
            allow_custom_answer: true,
        }],
        _ => vec![freeform_question(&request.message)],
    }
}

fn form_questions(
    schema: &agent_client_protocol::schema::v1::ElicitationSchema,
    message: &str,
) -> Vec<UserInputQuestion> {
    let Ok(value) = serde_json::to_value(schema) else {
        return vec![freeform_question(message)];
    };
    let Some(properties) = value
        .get("properties")
        .and_then(serde_json::Value::as_object)
    else {
        return vec![freeform_question(message)];
    };
    let mut questions = Vec::new();
    for (id, property) in properties {
        let mut options = Vec::new();
        if let Some(values) = property.get("enum").and_then(serde_json::Value::as_array) {
            for value in values {
                if let Some(text) = value.as_str() {
                    options.push(UserInputQuestionOption {
                        label: text.to_string(),
                        description: String::new(),
                        value: Some(text.to_string()),
                    });
                }
            }
        }
        if let Some(variants) = property.get("oneOf").and_then(serde_json::Value::as_array) {
            for variant in variants {
                let value = variant
                    .get("const")
                    .or_else(|| variant.get("enum").and_then(|values| values.get(0)))
                    .and_then(serde_json::Value::as_str);
                let Some(value) = value else {
                    continue;
                };
                options.push(UserInputQuestionOption {
                    label: variant
                        .get("title")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(value)
                        .to_string(),
                    description: variant
                        .get("description")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    value: Some(value.to_string()),
                });
            }
        }
        let question = property
            .get("description")
            .and_then(serde_json::Value::as_str)
            .or_else(|| property.get("title").and_then(serde_json::Value::as_str))
            .unwrap_or(id);
        questions.push(UserInputQuestion {
            id: id.clone(),
            header: property
                .get("title")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(id)
                .to_string(),
            question: question.to_string(),
            options,
            multi_select: property.get("type").and_then(serde_json::Value::as_str) == Some("array"),
            allow_custom_answer: true,
        });
    }
    if questions.is_empty() {
        vec![freeform_question(message)]
    } else {
        questions
    }
}

fn freeform_question(message: &str) -> UserInputQuestion {
    UserInputQuestion {
        id: "input".to_string(),
        header: "Input".to_string(),
        question: message.to_string(),
        options: Vec::new(),
        multi_select: false,
        allow_custom_answer: true,
    }
}

/// Converts normalized answers into ACP elicitation content values.
pub fn answers_to_content(
    answers: &BTreeMap<String, serde_json::Value>,
) -> BTreeMap<String, ElicitationContentValue> {
    answers
        .iter()
        .filter_map(|(key, value)| json_content_value(value).map(|value| (key.clone(), value)))
        .collect()
}

fn json_content_value(value: &serde_json::Value) -> Option<ElicitationContentValue> {
    match value {
        serde_json::Value::String(text) => Some(ElicitationContentValue::String(text.clone())),
        serde_json::Value::Bool(flag) => Some(ElicitationContentValue::Boolean(*flag)),
        serde_json::Value::Number(number) => number
            .as_i64()
            .map(ElicitationContentValue::Integer)
            .or_else(|| number.as_f64().map(ElicitationContentValue::Number)),
        serde_json::Value::Array(items) => {
            let strings = items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            Some(ElicitationContentValue::StringArray(strings))
        }
        _ => None,
    }
}

/// Returns the item id representation used by tool call updates.
pub fn tool_item_id(tool_call_id: &str) -> Option<ItemId> {
    ItemId::parse(format!("tool-{tool_call_id}")).ok()
}

fn extract_acp_command(raw_input: Option<&serde_json::Value>) -> Option<String> {
    let obj = raw_input?.as_object()?;
    for key in ["command", "cmd"] {
        if let Some(value) = obj.get(key) {
            if let Some(text) = value.as_str() {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
            if let Some(parts) = value.as_array() {
                let tokens: Vec<&str> = parts
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect();
                if !tokens.is_empty() {
                    return Some(tokens.join(" "));
                }
            }
        }
    }
    if let Some(parts) = obj.get("argv").and_then(serde_json::Value::as_array) {
        let tokens: Vec<&str> = parts
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        if !tokens.is_empty() {
            return Some(tokens.join(" "));
        }
    }
    None
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
