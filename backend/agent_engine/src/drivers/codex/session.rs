//! Live Codex App Server session implementing the shared provider session contract.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use agent_contracts::{
    ApprovalDecision, EnsureThreadRequest, ForkThreadRequest, InterruptTurnRequest,
    OpenSessionRequest, ProviderCapabilities, ProviderError, ProviderEvent, ProviderEventStream,
    ProviderInstanceId, ProviderSession, ProviderSessionId, ProviderSessionState,
    ProviderThreadBinding, ProviderThreadId, ProviderThreadSnapshot, RollbackTarget,
    RollbackThreadRequest, RuntimeRequestId, RuntimeRequestResponse, StartTurnRequest,
    SteerTurnRequest, ThreadId, TurnId, TurnTerminalStatus,
};
use async_trait::async_trait;
use futures::stream;
use serde_json::{json, Value};
use tokio::sync::{broadcast, Mutex, RwLock};

use super::{
    driver::resolved_model,
    events::{CodexEventMapper, CodexPendingRequest, CodexServerRequest},
    protocol::{CodexIncoming, CodexProtocol},
    usage::CodexRateLimits,
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Matches the probe bound in `driver.rs`: a real host `initialize` takes 12-18s once the app
/// server has read the account state, and a tighter cap turns a healthy start into a timeout.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(60);

/// Shared runtime state used by the session and its notification reader.
pub(super) struct CodexSessionShared {
    pub instance_id: ProviderInstanceId,
    pub session_id: ProviderSessionId,
    pub capabilities: ProviderCapabilities,
    pub cwd: String,
    pub events: broadcast::Sender<ProviderEvent>,
    pub protocol: Arc<CodexProtocol>,
    pub mapper: Mutex<CodexEventMapper>,
    pub pending: Mutex<HashMap<RuntimeRequestId, CodexPendingRequest>>,
    pub native_thread: RwLock<Option<String>>,
    pub active_turn: Mutex<Option<TurnId>>,
    pub turn_native: Mutex<HashMap<TurnId, String>>,
    pub turn_order: Mutex<Vec<String>>,
    pub closed: AtomicBool,
    /// Traceless execution: a new thread must be created ephemeral and must not mount the
    /// user's own MCP servers.
    pub ephemeral: bool,
}

async fn emit(shared: &CodexSessionShared, event: ProviderEvent) {
    let _ = shared.events.send(event);
}

fn runtime_request_id(event: &ProviderEvent) -> Option<RuntimeRequestId> {
    match event {
        ProviderEvent::ApprovalRequested { request_id, .. }
        | ProviderEvent::UserInputRequested { request_id, .. } => Some(request_id.clone()),
        _ => None,
    }
}

impl CodexSessionShared {
    async fn fail_pending_requests(&self, thread_id: &ThreadId, message: &str) {
        let mut pending = self.pending.lock().await;
        for (request_id, request) in pending.drain() {
            let rpc_id = match &request {
                CodexPendingRequest::Approval { rpc_id, .. }
                | CodexPendingRequest::UserInput { rpc_id, .. } => rpc_id.clone(),
            };
            let _ = self.protocol.respond_error(&rpc_id, message);
            let event = match request {
                CodexPendingRequest::Approval { .. } => ProviderEvent::ApprovalResolved {
                    thread_id: thread_id.clone(),
                    request_id,
                    decision: ApprovalDecision::Cancel,
                    feedback: Some(message.to_string()),
                },
                CodexPendingRequest::UserInput { .. } => ProviderEvent::UserInputResolved {
                    thread_id: thread_id.clone(),
                    request_id,
                    answers: BTreeMap::new(),
                },
            };
            let _ = self.events.send(event);
        }
    }
}

/// Concrete [`ProviderSession`] backed by one Codex App Server process.
pub struct CodexSession {
    shared: Arc<CodexSessionShared>,
    thread_id: ThreadId,
}

impl CodexSession {
    /// Builds the session, completes the JSON-RPC handshake and starts the reader loop.
    pub async fn open(
        input: OpenSessionRequest,
        protocol: CodexProtocol,
        native_thread: Option<String>,
    ) -> Result<Self, ProviderError> {
        let thread_id = input.thread_id.clone();
        let native_thread = native_thread.or_else(|| input.resume_native_thread_id.clone());
        let capabilities = super::driver::codex_capabilities();
        let (events, _) = broadcast::channel(512);
        let mapper = CodexEventMapper::new(
            thread_id.clone(),
            input.instance_config.instance_id.clone(),
            native_thread.as_deref().unwrap_or("pending"),
        );
        let shared = Arc::new(CodexSessionShared {
            instance_id: input.instance_config.instance_id.clone(),
            session_id: input.provider_session_id.clone(),
            capabilities: capabilities.clone(),
            cwd: input.cwd.clone(),
            events,
            protocol: Arc::new(protocol),
            mapper: Mutex::new(mapper),
            pending: Mutex::new(HashMap::new()),
            native_thread: RwLock::new(native_thread),
            active_turn: Mutex::new(None),
            turn_native: Mutex::new(HashMap::new()),
            turn_order: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
            ephemeral: input.is_ephemeral(),
        });

        initialize(&shared, input.extra_roots.clone()).await?;

        let _ = shared.events.send(ProviderEvent::SessionStateChanged {
            session_id: shared.session_id.clone(),
            status: ProviderSessionState::Ready,
            capabilities: Some(capabilities),
            error: None,
        });

        let reader_shared = Arc::clone(&shared);
        let reader_thread = thread_id.clone();
        tokio::spawn(async move {
            run_reader(reader_shared, reader_thread).await;
        });

        Ok(Self { shared, thread_id })
    }

    fn native_thread(&self) -> Option<String> {
        self.shared
            .native_thread
            .try_read()
            .ok()
            .and_then(|guard| guard.clone())
    }

    async fn set_native_thread(&self, native: String) {
        *self.shared.native_thread.write().await = Some(native.clone());
        let event = self.shared.mapper.lock().await.thread_bound(&native);
        emit(&self.shared, event).await;
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, ProviderError> {
        tokio::time::timeout(
            REQUEST_TIMEOUT,
            self.shared.protocol.request(method, params),
        )
        .await
        .map_err(|_| ProviderError::Timeout {
            message: format!("Codex did not answer {method}."),
        })?
    }

    async fn snapshot(&self, native: &str) -> Result<ProviderThreadSnapshot, ProviderError> {
        let response = self
            .request(
                "thread/read",
                json!({ "threadId": native, "includeTurns": true }),
            )
            .await?;
        let messages = response
            .get("turns")
            .and_then(Value::as_array)
            .cloned()
            .or_else(|| {
                response
                    .get("thread")
                    .and_then(|thread| thread.get("turns"))
                    .and_then(Value::as_array)
                    .cloned()
            })
            .unwrap_or_default();
        Ok(ProviderThreadSnapshot {
            binding: ProviderThreadBinding {
                provider_thread_id: ProviderThreadId::parse(native).map_err(|error| {
                    ProviderError::Validation {
                        message: error.to_string(),
                    }
                })?,
                driver: agent_contracts::DriverKind::Codex,
                instance_id: self.shared.instance_id.clone(),
                native_thread_id: Some(native.to_string()),
                native_storage_root: None,
            },
            messages,
            pending_requests: Vec::new(),
        })
    }

    async fn revert_before(
        &self,
        native_thread: &str,
        before: Option<String>,
    ) -> Result<(), ProviderError> {
        let Some(before_turn) = before else {
            return Ok(());
        };
        self.request(
            "thread/revert",
            json!({ "threadId": native_thread, "beforeTurnId": before_turn }),
        )
        .await
        .map(|_| ())
    }
}

async fn initialize(
    shared: &Arc<CodexSessionShared>,
    _extra_roots: Vec<String>,
) -> Result<(), ProviderError> {
    let params = json!({
        "clientInfo": {
            "name": "assetiweave",
            "title": "AssetIWeave",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "capabilities": { "experimentalApi": true },
    });
    tokio::time::timeout(
        INITIALIZE_TIMEOUT,
        shared.protocol.request("initialize", params),
    )
    .await
    .map_err(|_| ProviderError::Timeout {
        message: "Codex App Server did not answer initialize.".to_string(),
    })??;
    shared.protocol.notify("initialized", Value::Null)?;
    Ok(())
}

async fn run_reader(shared: Arc<CodexSessionShared>, thread_id: ThreadId) {
    while let Some(frame) = shared.protocol.next_incoming().await {
        match frame {
            CodexIncoming::Notification { method, params } => {
                if method == "$parse_error" {
                    continue;
                }
                let events = {
                    shared
                        .mapper
                        .lock()
                        .await
                        .handle_notification(&method, &params)
                };
                for event in events {
                    if matches!(
                        event,
                        ProviderEvent::TurnTerminal {
                            status: TurnTerminalStatus::Completed
                                | TurnTerminalStatus::Interrupted
                                | TurnTerminalStatus::Cancelled,
                            ..
                        }
                    ) {
                        *shared.active_turn.lock().await = None;
                    }
                    let _ = shared.events.send(event);
                }
            }
            CodexIncoming::ServerRequest { id, method, params } => {
                let mapped = {
                    shared
                        .mapper
                        .lock()
                        .await
                        .handle_server_request(&id, &method, &params)
                };
                match mapped {
                    Some(CodexServerRequest { event, pending }) => {
                        if let Some(request_id) = runtime_request_id(&event) {
                            shared.pending.lock().await.insert(request_id, pending);
                        }
                        let _ = shared.events.send(event);
                    }
                    None => {
                        let _ = shared
                            .protocol
                            .respond_error(&id, "Unsupported Codex server request.");
                    }
                }
            }
            CodexIncoming::Closed { message } => {
                if shared.closed.swap(true, Ordering::SeqCst) {
                    break;
                }
                shared.fail_pending_requests(&thread_id, &message).await;
                let _ = shared.events.send(ProviderEvent::SessionStateChanged {
                    session_id: shared.session_id.clone(),
                    status: ProviderSessionState::Error,
                    capabilities: None,
                    error: Some(message.clone()),
                });
                if shared.active_turn.lock().await.is_some() {
                    let event = shared.mapper.lock().await.process_exit_event(&message);
                    let _ = shared.events.send(event);
                }
                break;
            }
        }
    }
}

/// Resolves the `approvalPolicy` value plus the sandbox mode name for a permission mode.
///
/// `thread/start` takes a **plain string** `sandbox` (`read-only` / `workspace-write` /
/// `danger-full-access`), while `turn/start` takes a tagged `sandboxPolicy` object
/// (`{ "type": "readOnly" | "workspaceWrite" | "dangerFullAccess" }`). Sending the object
/// to `thread/start` fails the whole call with `unknown variant 'type'`, so the two
/// representations are kept apart here instead of sharing one JSON value.
fn approval_policy(mode: agent_contracts::PermissionMode) -> (&'static str, &'static str) {
    use agent_contracts::PermissionMode;
    match mode {
        PermissionMode::Supervised => ("untrusted", "read-only"),
        PermissionMode::AutoAcceptEdits | PermissionMode::Auto => ("on-request", "workspace-write"),
        PermissionMode::FullAccess => ("never", "danger-full-access"),
    }
}

/// Ephemeral one-shot tasks must always stay read-only regardless of caller permission mode.
fn effective_permission_mode(
    ephemeral: bool,
    requested: agent_contracts::PermissionMode,
) -> agent_contracts::PermissionMode {
    if ephemeral {
        agent_contracts::PermissionMode::Supervised
    } else {
        requested
    }
}

/// The tagged `sandboxPolicy` object `turn/start` expects for a permission mode.
fn sandbox_policy(mode: agent_contracts::PermissionMode) -> Value {
    use agent_contracts::PermissionMode;
    match mode {
        PermissionMode::Supervised => json!({ "type": "readOnly" }),
        PermissionMode::AutoAcceptEdits | PermissionMode::Auto => {
            json!({ "type": "workspaceWrite" })
        }
        PermissionMode::FullAccess => json!({ "type": "dangerFullAccess" }),
    }
}

fn resolve_decision(input: &RuntimeRequestResponse) -> ApprovalDecision {
    if let Some(decision) = input.decision {
        return decision;
    }
    match input.option_id.as_deref() {
        Some("accept") | Some("accept_once") | Some("allow") | Some("allow_once")
        | Some("approve") => ApprovalDecision::Accept,
        Some("acceptForSession") | Some("accept_for_session") => ApprovalDecision::AcceptForSession,
        Some("acceptAlways") | Some("accept_always") => ApprovalDecision::AcceptAlways,
        Some("decline") => ApprovalDecision::Decline,
        Some("cancel") => ApprovalDecision::Cancel,
        _ => ApprovalDecision::Cancel,
    }
}

#[async_trait]
impl ProviderSession for CodexSession {
    fn instance_id(&self) -> &ProviderInstanceId {
        &self.shared.instance_id
    }

    fn driver_kind(&self) -> agent_contracts::DriverKind {
        agent_contracts::DriverKind::Codex
    }

    fn provider_session_id(&self) -> &ProviderSessionId {
        &self.shared.session_id
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        &self.shared.capabilities
    }

    fn subscribe_events(&self) -> ProviderEventStream {
        let receiver = self.shared.events.subscribe();
        Box::pin(stream::unfold(receiver, |mut receiver| async move {
            loop {
                match receiver.recv().await {
                    Ok(event) => return Some((Ok(event), receiver)),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }))
    }

    async fn ensure_thread(
        &self,
        input: EnsureThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        let model = resolved_model(&input.model_selection);
        let existing = if input.force_new_native_thread {
            None
        } else {
            input
                .existing_binding
                .as_ref()
                .and_then(|binding| binding.native_thread_id.clone())
                .or_else(|| self.native_thread())
        };

        let native = match existing {
            Some(native) => {
                let mut params = json!({ "threadId": native, "excludeTurns": true });
                if let Some(model) = &model {
                    params["model"] = Value::String(model.clone());
                }
                self.request("thread/resume", params).await?;
                self.set_native_thread(native.clone()).await;
                native
            }
            None => {
                let permission_mode =
                    effective_permission_mode(self.shared.ephemeral, input.permission_mode);
                let (approval, sandbox_mode) = approval_policy(permission_mode);
                let mut params = json!({
                    "cwd": self.shared.cwd,
                    "approvalPolicy": approval,
                    "sandbox": sandbox_mode,
                    "config": {},
                });
                if self.shared.ephemeral {
                    // `thread/start { ephemeral: true }` keeps the whole thread in memory, and
                    // an empty `mcp_servers` override stops the host `~/.codex/config.toml`
                    // servers from being mounted into an internal one-shot task.
                    params["ephemeral"] = json!(true);
                    params["config"]["mcp_servers"] = json!({});
                }
                if let Some(model) = &model {
                    params["model"] = Value::String(model.clone());
                }
                let response = self.request("thread/start", params).await?;
                let native = response
                    .get("thread")
                    .and_then(|thread| thread.get("id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ProviderError::Protocol {
                        operation: "thread/start".to_string(),
                        message: "Codex did not return a thread id.".to_string(),
                        retryable: false,
                    })?
                    .to_string();
                self.set_native_thread(native.clone()).await;
                native
            }
        };

        Ok(ProviderThreadBinding {
            provider_thread_id: ProviderThreadId::parse(&native).map_err(|error| {
                ProviderError::Validation {
                    message: error.to_string(),
                }
            })?,
            driver: agent_contracts::DriverKind::Codex,
            instance_id: self.shared.instance_id.clone(),
            native_thread_id: Some(native),
            native_storage_root: None,
        })
    }

    async fn start_turn(&self, input: StartTurnRequest) -> Result<(), ProviderError> {
        let native_thread = input
            .binding
            .native_thread_id
            .clone()
            .or_else(|| self.native_thread())
            .ok_or_else(|| ProviderError::Validation {
                message: "Codex thread is not bound yet.".to_string(),
            })?;
        let permission_mode =
            effective_permission_mode(self.shared.ephemeral, input.permission_mode);
        let (approval, _sandbox_mode) = approval_policy(permission_mode);
        let sandbox = sandbox_policy(permission_mode);
        let collaboration_mode = match input.interaction_mode {
            agent_contracts::provider::InteractionMode::Plan => "plan",
            agent_contracts::provider::InteractionMode::Default => "default",
        };
        let model = resolved_model(&input.model_selection);
        if model.is_none() && collaboration_mode == "plan" {
            return Err(ProviderError::Validation {
                message: "Codex plan mode requires a concrete model selection.".to_string(),
            });
        }
        {
            let mut mapper = self.shared.mapper.lock().await;
            mapper.expect_turn(input.turn_id.clone());
        }
        *self.shared.active_turn.lock().await = Some(input.turn_id.clone());

        let mut params = json!({
            "threadId": native_thread,
            "input": [{ "type": "text", "text": input.message.packed_prompt.text }],
            "cwd": self.shared.cwd,
            "summary": "auto",
            "approvalPolicy": approval,
            "sandboxPolicy": sandbox,
        });
        if let Some(model) = &model {
            params["model"] = Value::String(model.clone());
            params["collaborationMode"] = json!({
                "mode": collaboration_mode,
                "settings": { "model": model },
            });
        }
        let response = self.request("turn/start", params).await?;
        let native_turn = response
            .get("turn")
            .and_then(|turn| turn.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| ProviderError::Protocol {
                operation: "turn/start".to_string(),
                message: "Codex did not return a turn id.".to_string(),
                retryable: false,
            })?;
        {
            let mut mapper = self.shared.mapper.lock().await;
            mapper.bind_turn(&native_turn, input.turn_id.clone());
        }
        self.shared
            .turn_native
            .lock()
            .await
            .insert(input.turn_id, native_turn.clone());
        {
            let mut order = self.shared.turn_order.lock().await;
            if order.last() != Some(&native_turn) {
                order.push(native_turn);
            }
        }
        Ok(())
    }

    async fn steer_turn(&self, input: SteerTurnRequest) -> Result<(), ProviderError> {
        let native_thread = self
            .native_thread()
            .ok_or_else(|| ProviderError::Validation {
                message: "Codex thread is not bound yet.".to_string(),
            })?;
        self.request(
            "turn/steer",
            json!({
                "threadId": native_thread,
                "expectedTurnId": input.provider_turn_id.as_str(),
                "input": [{ "type": "text", "text": input.message.packed_prompt.text }],
            }),
        )
        .await
        .map(|_| ())
    }

    async fn interrupt_turn(&self, input: InterruptTurnRequest) -> Result<(), ProviderError> {
        let native_thread = self
            .native_thread()
            .ok_or_else(|| ProviderError::Validation {
                message: "Codex thread is not bound yet.".to_string(),
            })?;
        self.request(
            "turn/interrupt",
            json!({ "threadId": native_thread, "turnId": input.provider_turn_id.as_str() }),
        )
        .await
        .map(|_| ())
    }

    async fn respond_runtime_request(
        &self,
        input: RuntimeRequestResponse,
    ) -> Result<(), ProviderError> {
        let pending = self.shared.pending.lock().await.remove(&input.request_id);
        let Some(pending) = pending else {
            return Err(ProviderError::Validation {
                message: format!(
                    "No pending Codex request '{}'; it may have been resolved already.",
                    input.request_id
                ),
            });
        };
        match pending {
            CodexPendingRequest::Approval { rpc_id, .. } => {
                let decision = resolve_decision(&input);
                let wire = match decision {
                    ApprovalDecision::Accept => "accept",
                    ApprovalDecision::AcceptForSession | ApprovalDecision::AcceptAlways => {
                        "acceptForSession"
                    }
                    ApprovalDecision::Decline => "decline",
                    ApprovalDecision::Cancel => "cancel",
                };
                self.shared
                    .protocol
                    .respond(&rpc_id, json!({ "decision": wire }))?;
                emit(
                    &self.shared,
                    ProviderEvent::ApprovalResolved {
                        thread_id: self.thread_id.clone(),
                        request_id: input.request_id,
                        decision,
                        feedback: input.feedback,
                    },
                )
                .await;
            }
            CodexPendingRequest::UserInput {
                rpc_id,
                native_question_ids,
            } => {
                let answers = input.answers.unwrap_or_default();
                let mut wire = serde_json::Map::new();
                for (question_id, value) in &answers {
                    let Some(native) = native_question_ids.get(question_id) else {
                        continue;
                    };
                    let list = match value {
                        Value::Array(values) => values
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect::<Vec<_>>(),
                        Value::String(text) => vec![text.clone()],
                        _ => continue,
                    };
                    wire.insert(native.clone(), json!({ "answers": list }));
                }
                self.shared
                    .protocol
                    .respond(&rpc_id, json!({ "answers": wire }))?;
                emit(
                    &self.shared,
                    ProviderEvent::UserInputResolved {
                        thread_id: self.thread_id.clone(),
                        request_id: input.request_id,
                        answers,
                    },
                )
                .await;
            }
        }
        Ok(())
    }

    async fn rollback_thread(
        &self,
        input: RollbackThreadRequest,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        let native_thread = input
            .binding
            .native_thread_id
            .clone()
            .or_else(|| self.native_thread())
            .ok_or_else(|| ProviderError::Validation {
                message: "Codex thread is not bound yet.".to_string(),
            })?;
        let before = match &input.target {
            RollbackTarget::ThreadStart => self.shared.turn_order.lock().await.first().cloned(),
            RollbackTarget::ProviderTurn {
                provider_turn_id, ..
            } => {
                let order = self.shared.turn_order.lock().await.clone();
                let position = order
                    .iter()
                    .position(|native| native == provider_turn_id.as_str())
                    .ok_or_else(|| ProviderError::Validation {
                        message: format!(
                            "Codex returned no known turn '{}' to roll back before.",
                            provider_turn_id
                        ),
                    })?;
                let after = order.len().saturating_sub(position + 1);
                if after == 0 {
                    None
                } else {
                    // The oldest turn after the target becomes the exclusive revert boundary.
                    Some(order[position + 1].clone())
                }
            }
        };
        self.revert_before(&native_thread, before).await?;
        {
            let mut order = self.shared.turn_order.lock().await;
            if let RollbackTarget::ProviderTurn {
                provider_turn_id, ..
            } = &input.target
            {
                if let Some(position) = order
                    .iter()
                    .position(|native| native == provider_turn_id.as_str())
                {
                    order.truncate(position + 1);
                }
            } else {
                order.clear();
            }
        }
        self.snapshot(&native_thread).await
    }

    async fn fork_thread(
        &self,
        input: ForkThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        let native_thread = input
            .source_binding
            .native_thread_id
            .clone()
            .or_else(|| self.native_thread())
            .ok_or_else(|| ProviderError::Validation {
                message: "Codex thread is not bound yet.".to_string(),
            })?;
        let mut params = json!({ "threadId": native_thread });
        if let Some(turn) = input.provider_turn_id.as_ref() {
            params["lastTurnId"] = Value::String(turn.to_string());
        }
        let response = self.request("thread/fork", params).await?;
        let forked = response
            .get("thread")
            .and_then(|thread| thread.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| ProviderError::Protocol {
                operation: "thread/fork".to_string(),
                message: "Codex did not return a forked thread id.".to_string(),
                retryable: false,
            })?
            .to_string();
        Ok(ProviderThreadBinding {
            provider_thread_id: ProviderThreadId::parse(&forked).map_err(|error| {
                ProviderError::Validation {
                    message: error.to_string(),
                }
            })?,
            driver: agent_contracts::DriverKind::Codex,
            instance_id: self.shared.instance_id.clone(),
            native_thread_id: Some(forked),
            native_storage_root: None,
        })
    }

    async fn read_thread_snapshot(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        self.snapshot(provider_thread_id.as_str()).await
    }

    async fn has_pending_background_work(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<bool, ProviderError> {
        let response = self
            .request(
                "thread/backgroundTerminals/list",
                json!({ "threadId": provider_thread_id.as_str() }),
            )
            .await?;
        Ok(response
            .get("terminals")
            .and_then(Value::as_array)
            .is_some_and(|terminals| !terminals.is_empty()))
    }

    async fn wait_for_process_exit(&self, timeout: Duration) -> bool {
        self.shared.protocol.wait_for_exit(timeout).await
    }

    async fn close(&self) -> Result<(), ProviderError> {
        if self.shared.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.shared
            .fail_pending_requests(&self.thread_id, "Codex session closed.")
            .await;
        self.shared.protocol.kill().await;
        emit(
            &self.shared,
            ProviderEvent::SessionStateChanged {
                session_id: self.shared.session_id.clone(),
                status: ProviderSessionState::Stopped,
                capabilities: None,
                error: None,
            },
        )
        .await;
        Ok(())
    }
}

/// Parsed `account/rateLimits/read` payload.
pub(super) fn preferred_rate_limits(response: &Value) -> Option<CodexRateLimits> {
    if let Some(preferred) = response
        .get("rateLimitsByLimitId")
        .and_then(|value| value.get("codex"))
    {
        if let Ok(limits) = serde_json::from_value::<CodexRateLimits>(preferred.clone()) {
            return Some(limits);
        }
    }
    response
        .get("rateLimits")
        .and_then(|value| serde_json::from_value::<CodexRateLimits>(value.clone()).ok())
}

/// Injects tests with a fully scripted protocol without spawning a process.
#[cfg(test)]
pub(super) async fn open_with_protocol(
    input: OpenSessionRequest,
    protocol: CodexProtocol,
    native_thread: Option<String>,
) -> Result<CodexSession, ProviderError> {
    CodexSession::open(input, protocol, native_thread).await
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
