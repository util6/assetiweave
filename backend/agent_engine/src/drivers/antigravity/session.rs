//! Live Antigravity session over a thin ACP transport seam.
//!
//! The generic JSON-RPC transport belongs to the shared ACP runtime. This module depends only on
//! [`AntigravityTransport`], so recorded frame fixtures can replay a full turn without a real
//! process, and the driver never grows a second ACP implementation.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
};

use agent_client_protocol::schema::v1::{
    ContentBlock, SessionConfigOption, SessionNotification, StopReason, TextContent,
};
use agent_contracts::{
    ApprovalDecision, ChatAttachment, ChatAttachmentKind, DriverKind, EnsureThreadRequest,
    ForkThreadRequest, InterruptTurnRequest, PermissionMode, ProviderCapabilities, ProviderError,
    ProviderEvent, ProviderInstanceId, ProviderSession, ProviderSessionId, ProviderThreadBinding,
    ProviderThreadId, ProviderThreadSnapshot, RollbackThreadRequest, RuntimeRequestResponse,
    StartTurnRequest, SteerTurnRequest, ThreadId, TurnId, TurnMessageInput,
};
use async_trait::async_trait;
use chrono::Utc;
use tokio::sync::broadcast;

use super::{
    acp_flavor::{
        current_model, effective_session_mode, requested_session_mode, resolve_model_selection,
        steers_with_prompt, AntigravityClientInfo,
    },
    installation::AntigravityRuntimeLease,
    projection::AntigravityTurnProjector,
};

const EVENT_CHANNEL_CAPACITY: usize = 1024;

/// Native session state returned by `session/new` or `session/resume`.
#[derive(Clone, Debug, PartialEq)]
pub struct AntigravityNativeSession {
    pub session_id: String,
    pub config_options: Vec<SessionConfigOption>,
    pub available_modes: Vec<String>,
}

/// Input for `session/new`.
#[derive(Clone, Debug, PartialEq)]
pub struct AntigravityNewSessionRequest {
    pub cwd: PathBuf,
    pub extra_roots: Vec<PathBuf>,
    pub mcp_servers: Vec<serde_json::Value>,
}

/// Input for `session/resume`.
///
/// The driver never sends `session/load`: replaying historical frames would re-run old tool calls.
#[derive(Clone, Debug, PartialEq)]
pub struct AntigravityResumeSessionRequest {
    pub session_id: String,
    pub cwd: PathBuf,
    pub extra_roots: Vec<PathBuf>,
    pub mcp_servers: Vec<serde_json::Value>,
}

/// Facts negotiated by one ACP `initialize` handshake.
///
/// The driver fills its capability snapshot from this and nothing else, so an Antigravity
/// release that does not declare `sessionCapabilities.delete` honestly reports that it cannot
/// run a traceless single turn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AntigravityHandshake {
    /// `agentCapabilities` exactly as the agent advertised them.
    pub agent_capabilities: agent_client_protocol::schema::v1::AgentCapabilities,
    /// `agentInfo.version`, when advertised.
    pub agent_version: Option<String>,
    /// Identifier of the first advertised authentication method.
    pub auth_method: Option<String>,
}

/// Permission answer forwarded to the runtime.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityPermissionResponse {
    pub request_id: String,
    pub option_id: Option<String>,
    pub feedback: Option<String>,
}

/// Minimal ACP operation set required by one Antigravity session.
#[async_trait]
pub trait AntigravityTransport: Send + Sync {
    /// Performs the ACP handshake with this driver's client identity.
    async fn initialize(
        &self,
        client_info: AntigravityClientInfo,
    ) -> Result<AntigravityHandshake, ProviderError>;

    /// Creates a native session below the isolated profile.
    async fn new_session(
        &self,
        request: AntigravityNewSessionRequest,
    ) -> Result<AntigravityNativeSession, ProviderError>;

    /// Resumes an existing native session without replaying historical tool calls.
    async fn resume_session(
        &self,
        request: AntigravityResumeSessionRequest,
    ) -> Result<AntigravityNativeSession, ProviderError>;

    /// Sends prompt blocks and settles when the runtime finishes the turn.
    ///
    /// Every `session/update` for this turn must reach `updates` before this future resolves so
    /// text, tools, and subagents are projected ahead of the terminal event.
    async fn prompt(
        &self,
        session_id: &str,
        blocks: Vec<ContentBlock>,
        updates: AntigravityUpdateSink,
    ) -> Result<StopReason, ProviderError>;

    /// Requests cancellation; Antigravity settles the prompt with `Cancelled`.
    async fn cancel(&self, session_id: &str) -> Result<(), ProviderError>;

    /// Selects a native session mode.
    async fn set_session_mode(&self, session_id: &str, mode: &str) -> Result<(), ProviderError>;

    /// Sets a select session config option (for example `model`).
    async fn set_config_option(
        &self,
        session_id: &str,
        config_id: &str,
        value: &str,
    ) -> Result<(), ProviderError>;

    /// Answers a pending permission request.
    async fn respond_permission(
        &self,
        response: AntigravityPermissionResponse,
    ) -> Result<(), ProviderError>;

    /// Closes the native session while keeping its storage.
    async fn close_session(&self, session_id: &str) -> Result<(), ProviderError>;

    /// Deletes the native session, removing it from the agent's own history.
    ///
    /// Returns `Ok(false)` when the handshake never declared `sessionCapabilities.delete`, so
    /// callers can invoke it unconditionally. `timeout` is a short independent deadline: a
    /// wedged agent must never hold a probe teardown open.
    async fn delete_session(
        &self,
        _session_id: &str,
        _timeout: std::time::Duration,
    ) -> Result<bool, ProviderError> {
        Ok(false)
    }

    /// Shuts the connection down and waits for the child process to exit.
    ///
    /// Callers must await this before reclaiming a scratch directory, otherwise a child that is
    /// still writing into it can recreate files after deletion.
    async fn shutdown(&self) {}
}

/// Receives `session/update` frames for the turn currently being prompted.
pub type AntigravityUpdateSink = Arc<dyn Fn(SessionNotification) + Send + Sync>;

/// Construction input for one live session.
pub struct AntigravitySessionOptions {
    pub instance_id: ProviderInstanceId,
    pub provider_session_id: ProviderSessionId,
    pub capabilities: ProviderCapabilities,
    pub runtime_version: Option<String>,
    pub cwd: PathBuf,
    pub extra_roots: Vec<PathBuf>,
    pub profile_root: PathBuf,
    pub default_model: Option<String>,
}

struct ActiveTurn {
    turn_id: TurnId,
    native_session_id: String,
    projector: AntigravityTurnProjector,
}

struct SessionShared {
    events: broadcast::Sender<ProviderEvent>,
    native: Mutex<Option<AntigravityNativeSession>>,
    thread_id: Mutex<Option<ThreadId>>,
    active_turn: Mutex<Option<ActiveTurn>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn validation(message: impl Into<String>) -> ProviderError {
    ProviderError::Validation {
        message: message.into(),
    }
}

fn unsupported(capability: &str) -> ProviderError {
    ProviderError::UnsupportedCapability {
        capability: capability.to_string(),
        message: format!("Antigravity does not support {capability}."),
    }
}

fn attachment_label(kind: ChatAttachmentKind) -> &'static str {
    match kind {
        ChatAttachmentKind::Image => "image",
        ChatAttachmentKind::File => "file",
    }
}

fn attachment_note(attachment: &ChatAttachment) -> String {
    format!(
        "[attached {} \"{}\": {} ({})]",
        attachment_label(attachment.kind),
        attachment.name.trim(),
        attachment.stored_path.trim(),
        attachment.mime_type.trim()
    )
}

/// Builds the ACP prompt blocks for a turn.
///
/// Attachments are passed as explicit path references, matching Antigravity's workspace-relative
/// file access and keeping large payloads out of the JSON-RPC frame.
pub fn prompt_blocks(message: &TurnMessageInput) -> Vec<ContentBlock> {
    let mut text = message.packed_prompt.text.trim_end().to_string();
    for attachment in &message.attachments {
        text.push_str("\n\n");
        text.push_str(&attachment_note(attachment));
    }
    if text.trim().is_empty() {
        text = message.packed_prompt.raw_user_input.clone();
    }
    vec![ContentBlock::Text(TextContent::new(text))]
}

fn turn_update_sink(
    shared: Arc<SessionShared>,
    native_session_id: String,
    turn_id: TurnId,
) -> AntigravityUpdateSink {
    Arc::new(move |notification: SessionNotification| {
        if notification.session_id.0.as_ref() != native_session_id {
            return;
        }
        let events = {
            let mut active = lock(&shared.active_turn);
            match active.as_mut() {
                Some(turn)
                    if turn.turn_id == turn_id && turn.native_session_id == native_session_id =>
                {
                    turn.projector.project_notification(&notification)
                }
                _ => Vec::new(),
            }
        };
        for event in events {
            let _ = shared.events.send(event);
        }
    })
}

/// Live [`ProviderSession`] for one isolated Antigravity account process.
pub struct AntigravitySession {
    instance_id: ProviderInstanceId,
    provider_session_id: ProviderSessionId,
    capabilities: ProviderCapabilities,
    transport: Arc<dyn AntigravityTransport>,
    runtime_version: Option<String>,
    cwd: PathBuf,
    extra_roots: Vec<PathBuf>,
    profile_root: PathBuf,
    default_model: Option<String>,
    shared: Arc<SessionShared>,
    closed: AtomicBool,
    _runtime_lease: Option<AntigravityRuntimeLease>,
}

impl AntigravitySession {
    /// Builds a session and its control-plane event channel.
    pub fn new(
        options: AntigravitySessionOptions,
        transport: Arc<dyn AntigravityTransport>,
        runtime_lease: Option<AntigravityRuntimeLease>,
    ) -> Self {
        let (events, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let shared = Arc::new(SessionShared {
            events,
            native: Mutex::new(None),
            thread_id: Mutex::new(None),
            active_turn: Mutex::new(None),
        });
        Self {
            instance_id: options.instance_id,
            provider_session_id: options.provider_session_id,
            capabilities: options.capabilities,
            transport,
            runtime_version: options.runtime_version,
            cwd: options.cwd,
            extra_roots: options.extra_roots,
            profile_root: options.profile_root,
            default_model: options.default_model,
            shared,
            closed: AtomicBool::new(false),
            _runtime_lease: runtime_lease,
        }
    }

    fn binding_for(
        &self,
        native_id: &str,
        existing: Option<&ProviderThreadBinding>,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        let provider_thread_id = match existing {
            Some(binding) => binding.provider_thread_id.clone(),
            None => ProviderThreadId::parse(native_id).map_err(|error| {
                validation(format!(
                    "Antigravity returned an unusable thread id '{native_id}': {error}"
                ))
            })?,
        };
        Ok(ProviderThreadBinding {
            provider_thread_id,
            driver: DriverKind::Antigravity,
            instance_id: self.instance_id.clone(),
            native_thread_id: Some(native_id.to_string()),
            native_storage_root: Some(self.profile_root.to_string_lossy().to_string()),
        })
    }

    async fn open_native_thread(&self) -> Result<AntigravityNativeSession, ProviderError> {
        self.transport
            .new_session(AntigravityNewSessionRequest {
                cwd: self.cwd.clone(),
                extra_roots: self.extra_roots.clone(),
                mcp_servers: Vec::new(),
            })
            .await
    }

    async fn resume_native_thread(
        &self,
        native_id: &str,
    ) -> Result<AntigravityNativeSession, ProviderError> {
        self.transport
            .resume_session(AntigravityResumeSessionRequest {
                session_id: native_id.to_string(),
                cwd: self.cwd.clone(),
                extra_roots: self.extra_roots.clone(),
                mcp_servers: Vec::new(),
            })
            .await
    }

    async fn apply_model_selection(
        &self,
        native: &AntigravityNativeSession,
        requested: &str,
    ) -> Result<(), ProviderError> {
        let Some(model) = resolve_model_selection(
            &native.config_options,
            Some(requested),
            self.default_model.as_deref(),
        )?
        else {
            return Ok(());
        };
        if current_model(&native.config_options).as_deref() == Some(model.as_str()) {
            return Ok(());
        }
        self.transport
            .set_config_option(&native.session_id, "model", &model)
            .await
    }

    async fn apply_permission_mode(
        &self,
        native: &AntigravityNativeSession,
        requested: PermissionMode,
    ) -> Result<(), ProviderError> {
        let mode =
            effective_session_mode(requested_session_mode(requested), &native.available_modes);
        if mode == "default" {
            return Ok(());
        }
        self.transport
            .set_session_mode(&native.session_id, mode)
            .await
    }

    fn binding_native_id(binding: &ProviderThreadBinding) -> Result<String, ProviderError> {
        binding
            .native_thread_id
            .clone()
            .ok_or_else(|| validation("Antigravity thread has no native session id."))
    }
}

#[async_trait]
impl ProviderSession for AntigravitySession {
    fn instance_id(&self) -> &ProviderInstanceId {
        &self.instance_id
    }

    fn driver_kind(&self) -> DriverKind {
        DriverKind::Antigravity
    }

    fn provider_session_id(&self) -> &ProviderSessionId {
        &self.provider_session_id
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        &self.capabilities
    }

    fn subscribe_events(&self) -> agent_contracts::ProviderEventStream {
        let receiver = self.shared.events.subscribe();
        Box::pin(futures::stream::unfold(
            receiver,
            move |mut receiver| async move {
                loop {
                    match receiver.recv().await {
                        Ok(event) => return Some((Ok(event), receiver)),
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => return None,
                    }
                }
            },
        ))
    }

    async fn ensure_thread(
        &self,
        input: EnsureThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(ProviderError::SessionStopped {
                message: "The Antigravity session is closed.".to_string(),
            });
        }
        let resume_id = input
            .existing_binding
            .as_ref()
            .and_then(|binding| binding.native_thread_id.clone());
        let native = match (input.force_new_native_thread, resume_id) {
            (false, Some(native_id)) => self.resume_native_thread(&native_id).await?,
            _ => self.open_native_thread().await?,
        };
        self.apply_model_selection(&native, &input.model_selection.model)
            .await?;
        self.apply_permission_mode(&native, input.permission_mode)
            .await?;
        let binding = self.binding_for(&native.session_id, input.existing_binding.as_ref())?;
        *lock(&self.shared.native) = Some(native.clone());
        *lock(&self.shared.thread_id) = Some(input.thread_id.clone());
        let _ = self.shared.events.send(ProviderEvent::ThreadBound {
            thread_id: input.thread_id,
            provider_thread_id: binding.provider_thread_id.clone(),
            native_thread_id: binding.native_thread_id.clone(),
        });
        Ok(binding)
    }

    async fn start_turn(&self, input: StartTurnRequest) -> Result<(), ProviderError> {
        if input.binding.instance_id != self.instance_id {
            return Err(validation(
                "The Antigravity thread binding belongs to another account instance.",
            ));
        }
        let native_id = Self::binding_native_id(&input.binding)?;
        let native = lock(&self.shared.native)
            .clone()
            .filter(|native| native.session_id == native_id)
            .ok_or_else(|| validation("Antigravity thread is not bound yet."))?;
        self.apply_model_selection(&native, &input.model_selection.model)
            .await?;
        let turn_id = input.turn_id.clone();
        {
            let mut active = lock(&self.shared.active_turn);
            if active.is_some() {
                return Err(validation(
                    "An Antigravity turn is already running on this session.",
                ));
            }
            *active = Some(ActiveTurn {
                turn_id: turn_id.clone(),
                native_session_id: native_id.clone(),
                projector: AntigravityTurnProjector::new(input.thread_id.clone(), turn_id.clone()),
            });
        }
        let _ = self.shared.events.send(ProviderEvent::TurnStarted {
            thread_id: input.thread_id,
            turn_id: turn_id.clone(),
            provider_turn_id: None,
            model: Some(input.model_selection.model),
        });
        let receiver_session = native_id.clone();
        let updates =
            turn_update_sink(Arc::clone(&self.shared), native_id.clone(), turn_id.clone());
        let blocks = prompt_blocks(&input.message);
        let transport = Arc::clone(&self.transport);
        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move {
            let result = transport.prompt(&receiver_session, blocks, updates).await;
            let events = {
                let mut active = lock(&shared.active_turn);
                let Some(turn) = active.as_mut() else {
                    return;
                };
                if turn.turn_id != turn_id || turn.native_session_id != receiver_session {
                    return;
                }
                let events = match result {
                    Ok(stop_reason) => turn.projector.finish_prompt(stop_reason, None, Utc::now()),
                    Err(error) => turn.projector.finish_failure(error),
                };
                *active = None;
                events
            };
            for event in events {
                let _ = shared.events.send(event);
            }
        });
        Ok(())
    }

    async fn steer_turn(&self, input: SteerTurnRequest) -> Result<(), ProviderError> {
        if !steers_with_prompt(self.runtime_version.as_deref()) {
            return Err(unsupported("supports_active_steering"));
        }
        let turn_id = {
            let active = lock(&self.shared.active_turn);
            let Some(turn) = active.as_ref() else {
                return Err(validation("No Antigravity turn is running to steer."));
            };
            turn.turn_id.clone()
        };
        let native_id = Self::binding_native_id(&input.binding)?;
        let updates = turn_update_sink(Arc::clone(&self.shared), native_id.clone(), turn_id);
        let transport = Arc::clone(&self.transport);
        let blocks = prompt_blocks(&input.message);
        tokio::spawn(async move {
            let _ = transport.prompt(&native_id, blocks, updates).await;
        });
        Ok(())
    }

    async fn interrupt_turn(&self, input: InterruptTurnRequest) -> Result<(), ProviderError> {
        let native_id = Self::binding_native_id(&input.binding)?;
        self.transport.cancel(&native_id).await
    }

    async fn respond_runtime_request(
        &self,
        input: RuntimeRequestResponse,
    ) -> Result<(), ProviderError> {
        if input.answers.is_some() {
            return Err(unsupported("supports_structured_questions"));
        }
        let option_id = input.option_id.clone().or_else(|| {
            input
                .decision
                .and_then(permission_option)
                .map(str::to_string)
        });
        if option_id.is_none() && input.decision.is_none() {
            return Err(validation(
                "An Antigravity runtime response needs a decision or a native option id.",
            ));
        }
        self.transport
            .respond_permission(AntigravityPermissionResponse {
                request_id: input.request_id.to_string(),
                option_id,
                feedback: input.feedback.clone(),
            })
            .await?;
        if let (Some(decision), Some(thread_id)) =
            (input.decision, lock(&self.shared.thread_id).clone())
        {
            let _ = self.shared.events.send(ProviderEvent::ApprovalResolved {
                thread_id,
                request_id: input.request_id,
                decision,
                feedback: input.feedback,
            });
        }
        Ok(())
    }

    async fn rollback_thread(
        &self,
        _input: RollbackThreadRequest,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        Err(unsupported("supports_conversation_rollback"))
    }

    async fn fork_thread(
        &self,
        _input: ForkThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        Err(unsupported("supports_native_fork"))
    }

    async fn read_thread_snapshot(
        &self,
        _provider_thread_id: &ProviderThreadId,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        Err(unsupported("supports_thread_snapshot"))
    }

    async fn has_pending_background_work(
        &self,
        _provider_thread_id: &ProviderThreadId,
    ) -> Result<bool, ProviderError> {
        let pending = lock(&self.shared.active_turn)
            .as_ref()
            .is_some_and(|turn| turn.projector.running_subagent_count() > 0);
        Ok(pending)
    }

    async fn wait_for_process_exit(&self, _timeout: std::time::Duration) -> bool {
        // The transport owns the child process, and shutting it down is what actually waits for
        // the process to be gone. Reporting "already reaped" without asking the transport would
        // let a live child recreate files inside a scratch directory that was just removed.
        self.transport.shutdown().await;
        true
    }

    async fn delete_session(&self) -> Result<bool, ProviderError> {
        let native_id = lock(&self.shared.native)
            .as_ref()
            .map(|native| native.session_id.clone());
        let Some(native_id) = native_id else {
            return Ok(false);
        };
        self.transport
            .delete_session(&native_id, std::time::Duration::from_millis(2_500))
            .await
    }

    async fn close(&self) -> Result<(), ProviderError> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        *lock(&self.shared.active_turn) = None;
        let native_id = lock(&self.shared.native)
            .as_ref()
            .map(|native| native.session_id.clone());
        if let Some(native_id) = native_id {
            self.transport.close_session(&native_id).await?;
        }
        Ok(())
    }
}

fn permission_option(decision: ApprovalDecision) -> Option<&'static str> {
    match decision {
        ApprovalDecision::Accept
        | ApprovalDecision::AcceptForSession
        | ApprovalDecision::AcceptAlways => Some("accept"),
        ApprovalDecision::Decline => Some("decline"),
        ApprovalDecision::Cancel => None,
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
