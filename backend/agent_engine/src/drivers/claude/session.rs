//! Live Claude Code stream-json session implementing the shared provider session contract.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use agent_contracts::{
    ApprovalDecision, DriverKind, EnsureThreadRequest, ForkThreadRequest, InterruptTurnRequest,
    OpenSessionRequest, ProviderCapabilities, ProviderError, ProviderEvent, ProviderEventStream,
    ProviderInstanceId, ProviderSession, ProviderSessionId, ProviderSessionState,
    ProviderThreadBinding, ProviderThreadId, ProviderThreadSnapshot, RollbackThreadRequest,
    RuntimeRequestId, RuntimeRequestResponse, StartTurnRequest, SteerTurnRequest, ThreadId, TurnId,
    TurnTerminalStatus,
};
use async_trait::async_trait;
use futures::stream;
use serde_json::{json, Value};
use tokio::sync::{broadcast, Mutex, Notify, RwLock};

use super::{
    events::{ClaudeEventMapper, ClaudePendingRequest, ClaudeServerRequest},
    protocol::{ClaudeIncoming, ClaudeProtocol},
};

const INIT_TIMEOUT: Duration = Duration::from_secs(20);

/// Shared runtime state used by the session and its frame reader.
pub(super) struct ClaudeSessionShared {
    pub instance_id: ProviderInstanceId,
    pub session_id: ProviderSessionId,
    pub capabilities: ProviderCapabilities,
    pub events: broadcast::Sender<ProviderEvent>,
    pub protocol: Arc<ClaudeProtocol>,
    pub mapper: Mutex<ClaudeEventMapper>,
    pub pending: Mutex<HashMap<RuntimeRequestId, ClaudePendingRequest>>,
    pub native_session: RwLock<Option<String>>,
    pub session_ready: Notify,
    pub active_turn: Mutex<Option<TurnId>>,
    pub closed: AtomicBool,
    /// True when the caller asked for a traceless single-turn session.
    pub ephemeral: bool,
}

/// Concrete [`ProviderSession`] backed by one Claude Code process.
pub struct ClaudeSession {
    shared: Arc<ClaudeSessionShared>,
    thread_id: ThreadId,
}

impl ClaudeSession {
    /// Builds the session and starts the frame reader.
    pub async fn open(
        input: OpenSessionRequest,
        protocol: ClaudeProtocol,
        native_session: Option<String>,
    ) -> Result<Self, ProviderError> {
        let thread_id = input.thread_id.clone();
        let capabilities = super::driver::claude_capabilities();
        let (events, _) = broadcast::channel(512);
        let environment = std::env::vars().collect::<HashMap<_, _>>();
        let mapper = ClaudeEventMapper::new(
            thread_id.clone(),
            input.instance_config.instance_id.clone(),
            &environment,
            &input.cwd,
        );
        let shared = Arc::new(ClaudeSessionShared {
            instance_id: input.instance_config.instance_id.clone(),
            session_id: input.provider_session_id.clone(),
            capabilities: capabilities.clone(),
            events,
            protocol: Arc::new(protocol),
            mapper: Mutex::new(mapper),
            pending: Mutex::new(HashMap::new()),
            native_session: RwLock::new(native_session.clone()),
            session_ready: Notify::new(),
            active_turn: Mutex::new(None),
            closed: AtomicBool::new(false),
            ephemeral: input.is_ephemeral(),
        });

        if let Some(session) = native_session {
            shared.mapper.lock().await.set_session_id(session);
        }
        let _ = shared.events.send(ProviderEvent::SessionStateChanged {
            session_id: shared.session_id.clone(),
            status: ProviderSessionState::Starting,
            capabilities: Some(capabilities),
            error: None,
        });

        let reader_shared = Arc::clone(&shared);
        tokio::spawn(async move {
            run_reader(reader_shared).await;
        });
        Ok(Self { shared, thread_id })
    }

    async fn wait_for_session(&self) -> Result<String, ProviderError> {
        if let Some(session) = self.shared.native_session.read().await.clone() {
            return Ok(session);
        }
        let notified = self.shared.session_ready.notified();
        tokio::pin!(notified);
        // Interest is registered before `closed` is read, so a CLI that dies in between still
        // wakes this wait instead of costing the full init timeout.
        notified.as_mut().enable();
        if !self.shared.closed.load(Ordering::SeqCst) {
            let _ = tokio::time::timeout(INIT_TIMEOUT, notified).await;
        }
        match self.shared.native_session.read().await.clone() {
            Some(session) => Ok(session),
            None => Err(self.startup_failure()),
        }
    }

    /// Explains why the CLI never reported a session id.
    ///
    /// An old build that rejects `--no-session-persistence` exits immediately, and a traceless
    /// request can never succeed against it — that is an unsupported capability, not a
    /// transient protocol hiccup, so it must not be reported as retryable.
    fn startup_failure(&self) -> ProviderError {
        let tail = self.shared.protocol.stderr_tail();
        if self.shared.ephemeral && mentions_unsupported_traceless_flag(&tail) {
            return ProviderError::UnsupportedCapability {
                capability: "no_session_persistence".to_string(),
                message: format!(
                    "this Claude Code build rejects --no-session-persistence, so a traceless \
                     one-shot execution is impossible: {tail}"
                ),
            };
        }
        ProviderError::Protocol {
            operation: "claude_init".to_string(),
            message: if tail.trim().is_empty() {
                "Claude Code did not report a session id.".to_string()
            } else {
                format!("Claude Code did not report a session id: {tail}")
            },
            retryable: true,
        }
    }

    fn user_frame(session_id: &str, text: &str) -> Value {
        json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": [{ "type": "text", "text": text }],
            },
            "parent_tool_use_id": null,
            "session_id": session_id,
        })
    }

    fn control_response(control_request_id: &str, response: Value) -> Value {
        json!({
            "type": "control_response",
            "response": {
                "subtype": "success",
                "request_id": control_request_id,
                "response": response,
            },
        })
    }

    async fn cancel_pending(&self, message: &str) {
        let mut pending = self.shared.pending.lock().await;
        for (_, request) in pending.drain() {
            let control_request_id = match request {
                ClaudePendingRequest::Approval {
                    control_request_id, ..
                }
                | ClaudePendingRequest::UserInput {
                    control_request_id, ..
                } => control_request_id,
            };
            let _ = self.shared.protocol.send(Self::control_response(
                &control_request_id,
                json!({ "behavior": "deny", "message": message }),
            ));
        }
    }
}

/// True when a CLI's own stderr says it does not know the traceless flag.
///
/// Both halves are required: a mention of the flag alone could be an unrelated warning, and an
/// "unknown option" alone could be about a different flag.
fn mentions_unsupported_traceless_flag(stderr_tail: &str) -> bool {
    let lowered = stderr_tail.to_lowercase();
    lowered.contains("--no-session-persistence")
        && [
            "unknown option",
            "unknown argument",
            "unrecognized",
            "invalid option",
            "no such option",
        ]
        .iter()
        .any(|marker| lowered.contains(marker))
}

async fn run_reader(shared: Arc<ClaudeSessionShared>) {
    while let Some(incoming) = shared.protocol.next_frame().await {
        match incoming {
            ClaudeIncoming::Frame(frame) => {
                let frame_type = frame
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if frame_type == "system"
                    && frame.get("subtype").and_then(Value::as_str) == Some("init")
                {
                    if let Some(session) = frame.get("session_id").and_then(Value::as_str) {
                        *shared.native_session.write().await = Some(session.to_string());
                        shared
                            .mapper
                            .lock()
                            .await
                            .set_session_id(session.to_string());
                        shared.session_ready.notify_waiters();
                        let _ = shared.events.send(ProviderEvent::SessionStateChanged {
                            session_id: shared.session_id.clone(),
                            status: ProviderSessionState::Ready,
                            capabilities: None,
                            error: None,
                        });
                    }
                }
                if frame_type == "control_request" {
                    let mapped = shared.mapper.lock().await.handle_control_request(&frame);
                    match mapped {
                        Some(ClaudeServerRequest { event, pending }) => {
                            let request_id = match &event {
                                ProviderEvent::ApprovalRequested { request_id, .. }
                                | ProviderEvent::UserInputRequested { request_id, .. } => {
                                    request_id.clone()
                                }
                                _ => continue,
                            };
                            shared.pending.lock().await.insert(request_id, pending);
                            let _ = shared.events.send(event);
                        }
                        None => {
                            if let Some(request_id) =
                                frame.get("request_id").and_then(Value::as_str)
                            {
                                let _ = shared.protocol.send(ClaudeSession::control_response(
                                    request_id,
                                    json!({ "ok": true }),
                                ));
                            }
                        }
                    }
                    continue;
                }
                if frame_type == "provider_parse_error" {
                    continue;
                }
                let events = shared.mapper.lock().await.handle_frame(&frame);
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
            ClaudeIncoming::Closed { message } => {
                if shared.closed.swap(true, Ordering::SeqCst) {
                    break;
                }
                let _ = shared.events.send(ProviderEvent::SessionStateChanged {
                    session_id: shared.session_id.clone(),
                    status: ProviderSessionState::Error,
                    capabilities: None,
                    error: Some(message),
                });
                if shared.active_turn.lock().await.is_some() {
                    if let Some(event) = shared.mapper.lock().await.process_exit_event() {
                        let _ = shared.events.send(event);
                    }
                }
                shared.session_ready.notify_waiters();
                break;
            }
        }
    }
}

#[async_trait]
impl ProviderSession for ClaudeSession {
    fn instance_id(&self) -> &ProviderInstanceId {
        &self.shared.instance_id
    }

    fn driver_kind(&self) -> DriverKind {
        DriverKind::Claude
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
        if input.force_new_native_thread {
            return Err(ProviderError::UnsupportedCapability {
                capability: "new_native_thread_per_process".to_string(),
                message: "Claude Code exposes one session per process; open a new provider session for a new thread."
                    .to_string(),
            });
        }
        let native = input
            .existing_binding
            .as_ref()
            .and_then(|binding| binding.native_thread_id.clone());
        let native = match native {
            Some(native) => native,
            None => self.wait_for_session().await?,
        };
        let event = ProviderEvent::ThreadBound {
            thread_id: self.thread_id.clone(),
            provider_thread_id: ProviderThreadId::parse(&native).map_err(|error| {
                ProviderError::Validation {
                    message: error.to_string(),
                }
            })?,
            native_thread_id: Some(native.clone()),
        };
        let _ = self.shared.events.send(event);
        Ok(ProviderThreadBinding {
            provider_thread_id: ProviderThreadId::parse(&native).map_err(|error| {
                ProviderError::Validation {
                    message: error.to_string(),
                }
            })?,
            driver: DriverKind::Claude,
            instance_id: self.shared.instance_id.clone(),
            native_thread_id: Some(native),
            native_storage_root: None,
        })
    }

    async fn start_turn(&self, input: StartTurnRequest) -> Result<(), ProviderError> {
        let native = match input.binding.native_thread_id.clone() {
            Some(native) => native,
            None => self.wait_for_session().await?,
        };
        self.shared
            .mapper
            .lock()
            .await
            .expect_turn(input.turn_id.clone());
        *self.shared.active_turn.lock().await = Some(input.turn_id.clone());
        let _ = self.shared.events.send(ProviderEvent::TurnStarted {
            thread_id: self.thread_id.clone(),
            turn_id: input.turn_id,
            provider_turn_id: None,
            model: Some(input.model_selection.model),
        });
        self.shared
            .protocol
            .send(Self::user_frame(&native, &input.message.packed_prompt.text))?;
        Ok(())
    }

    async fn steer_turn(&self, input: SteerTurnRequest) -> Result<(), ProviderError> {
        let native = self
            .shared
            .native_session
            .read()
            .await
            .clone()
            .ok_or_else(|| ProviderError::Validation {
                message: "Claude session is not ready.".to_string(),
            })?;
        self.shared
            .protocol
            .send(Self::user_frame(&native, &input.message.packed_prompt.text))?;
        Ok(())
    }

    async fn interrupt_turn(&self, _input: InterruptTurnRequest) -> Result<(), ProviderError> {
        let request_id = format!("interrupt-{}", uuid::Uuid::new_v4());
        self.shared.protocol.send(json!({
            "type": "control_request",
            "request_id": request_id,
            "request": { "subtype": "interrupt" },
        }))?;
        Ok(())
    }

    async fn respond_runtime_request(
        &self,
        input: RuntimeRequestResponse,
    ) -> Result<(), ProviderError> {
        let pending = self.shared.pending.lock().await.remove(&input.request_id);
        let Some(pending) = pending else {
            return Err(ProviderError::Validation {
                message: format!(
                    "No pending Claude request '{}'; it may have been resolved already.",
                    input.request_id
                ),
            });
        };
        match pending {
            ClaudePendingRequest::Approval {
                control_request_id, ..
            } => {
                let decision = input
                    .decision
                    .or(match input.option_id.as_deref() {
                        Some("allow") | Some("allow_once") | Some("accept")
                        | Some("accept_once") | Some("approve") => Some(ApprovalDecision::Accept),
                        Some("decline") | Some("deny") => Some(ApprovalDecision::Decline),
                        Some("cancel") => Some(ApprovalDecision::Cancel),
                        _ => Some(ApprovalDecision::Cancel),
                    })
                    .unwrap_or(ApprovalDecision::Cancel);
                let (behavior, message) = match decision {
                    ApprovalDecision::Accept
                    | ApprovalDecision::AcceptForSession
                    | ApprovalDecision::AcceptAlways => ("allow", None),
                    ApprovalDecision::Decline => (
                        "deny",
                        Some(
                            input
                                .feedback
                                .clone()
                                .unwrap_or_else(|| "Denied by user.".to_string()),
                        ),
                    ),
                    ApprovalDecision::Cancel => ("deny", Some("Cancelled by user.".to_string())),
                };
                let mut response = json!({ "behavior": behavior });
                if let Some(message) = message {
                    response["message"] = Value::String(message);
                }
                self.shared
                    .protocol
                    .send(Self::control_response(&control_request_id, response))?;
                let _ = self.shared.events.send(ProviderEvent::ApprovalResolved {
                    thread_id: self.thread_id.clone(),
                    request_id: input.request_id,
                    decision,
                    feedback: input.feedback,
                });
            }
            ClaudePendingRequest::UserInput {
                control_request_id,
                input: original,
            } => {
                let answers = input.answers.unwrap_or_default();
                let mut updated = original.clone();
                updated["answers"] = serde_json::to_value(&answers).unwrap_or(Value::Null);
                self.shared.protocol.send(Self::control_response(
                    &control_request_id,
                    json!({ "behavior": "allow", "updatedInput": updated }),
                ))?;
                let _ = self.shared.events.send(ProviderEvent::UserInputResolved {
                    thread_id: self.thread_id.clone(),
                    request_id: input.request_id,
                    answers,
                });
            }
        }
        Ok(())
    }

    async fn rollback_thread(
        &self,
        _input: RollbackThreadRequest,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "conversation_rollback".to_string(),
            message: "Claude Code does not support native conversation rollback; refusing before touching workspace files."
                .to_string(),
        })
    }

    async fn fork_thread(
        &self,
        _input: ForkThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "native_fork".to_string(),
            message: "Claude Code sessions cannot be forked in place by this driver.".to_string(),
        })
    }

    async fn read_thread_snapshot(
        &self,
        _provider_thread_id: &ProviderThreadId,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "thread_snapshot".to_string(),
            message: "Claude Code does not expose transcript snapshots to this driver.".to_string(),
        })
    }

    async fn has_pending_background_work(
        &self,
        _provider_thread_id: &ProviderThreadId,
    ) -> Result<bool, ProviderError> {
        Ok(self.shared.mapper.lock().await.background_count() > 0)
    }

    async fn wait_for_process_exit(&self, timeout: std::time::Duration) -> bool {
        self.shared.protocol.wait_for_exit(timeout).await
    }

    async fn close(&self) -> Result<(), ProviderError> {
        if self.shared.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.cancel_pending("Claude session closed.").await;
        self.shared.protocol.kill().await;
        let _ = self.shared.events.send(ProviderEvent::SessionStateChanged {
            session_id: self.shared.session_id.clone(),
            status: ProviderSessionState::Stopped,
            capabilities: None,
            error: None,
        });
        Ok(())
    }
}

#[cfg(test)]
pub(super) async fn open_with_protocol(
    input: OpenSessionRequest,
    protocol: ClaudeProtocol,
    native_session: Option<String>,
) -> Result<ClaudeSession, ProviderError> {
    ClaudeSession::open(input, protocol, native_session).await
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
