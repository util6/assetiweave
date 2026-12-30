//! Official ACP client connection with the full interactive handler set.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    CancelNotification, ClientCapabilities, CloseSessionRequest, CreateElicitationRequest,
    CreateElicitationResponse, CreateTerminalRequest, CreateTerminalResponse, DeleteSessionRequest,
    ElicitationAcceptAction, ElicitationAction, FileSystemCapabilities, Implementation,
    InitializeRequest, InitializeResponse, KillTerminalRequest, KillTerminalResponse,
    LoadSessionRequest, LoadSessionResponse, McpServer, NewSessionRequest, NewSessionResponse,
    PromptRequest, PromptResponse, ReadTextFileRequest, ReadTextFileResponse,
    ReleaseTerminalRequest, ReleaseTerminalResponse, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, ResumeSessionRequest,
    ResumeSessionResponse, SelectedPermissionOutcome, SessionId, SetSessionConfigOptionRequest,
    SetSessionConfigOptionResponse, TerminalOutputRequest, WaitForTerminalExitRequest,
    WaitForTerminalExitResponse,
};
use agent_client_protocol::{
    on_receive_notification, on_receive_request, Agent, Client, ConnectionTo, Handled,
    UntypedMessage,
};
use agent_contracts::{ProviderError, ProviderInstanceId};
use tokio::sync::{oneshot, watch};

use super::bridge::{answers_to_content, AcpBridge, InputChoice, PermissionChoice};
use super::events::normalize_notification;
use super::flavor::{self, SharedAcpFlavorHook};
use super::transport::AcpLines;

/// What one connection is allowed to do for the agent on the host.
///
/// This is a security control, so it has **no default variant**: a call site must state its
/// intent, and the safe side is the one an unstated policy lands on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolPolicy {
    /// Refuse every reverse RPC that could produce a tool side effect.
    ///
    /// This is the client half of the no-tool safety lock for a stateless one-shot task: no
    /// terminal is created, no host file is read or written, no MCP server is mounted, and no
    /// elicitation is answered. `session/request_permission` is the one exception — it is
    /// answered with the agent's own `reject_once` option so the agent learns the operation was
    /// refused instead of hanging on an unanswered request.
    LockedDown,
    /// Serve the full interactive client surface: terminals, host file reads and elicitation.
    ///
    /// Only a persistent session a human is driving may opt into this.
    Interactive,
}

impl ToolPolicy {
    /// True when every tool side effect must be refused.
    pub const fn is_locked_down(self) -> bool {
        matches!(self, Self::LockedDown)
    }
}

/// Static options for one ACP connection.
#[derive(Clone, Debug)]
pub struct AcpClientOptions {
    /// Client name sent in `initialize`.
    pub client_name: String,
    /// Client version sent in `initialize`.
    pub client_version: String,
    /// Handshake deadline.
    pub initialize_timeout: Duration,
    /// MCP servers injected on every session create/load/resume.
    pub mcp_servers: Vec<McpServer>,
    /// Additional workspace roots sent with session setup.
    pub extra_roots: Vec<PathBuf>,
    /// Reverse-RPC tool policy for this connection. See [`ToolPolicy`].
    pub tool_policy: ToolPolicy,
}

impl Default for AcpClientOptions {
    /// Fails **closed**: a call site that forgets to state a policy gets [`ToolPolicy::LockedDown`].
    fn default() -> Self {
        Self {
            client_name: "AssetIWeave".to_string(),
            client_version: env!("CARGO_PKG_VERSION").to_string(),
            initialize_timeout: Duration::from_secs(90),
            mcp_servers: Vec::new(),
            extra_roots: Vec::new(),
            tool_policy: ToolPolicy::LockedDown,
        }
    }
}

/// Live ACP connection bound to one application thread.
pub struct AcpConnection {
    connection: ConnectionTo<Agent>,
    initialize: InitializeResponse,
    shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    actor: Mutex<Option<tokio::task::JoinHandle<()>>>,
    actor_abort: tokio::task::AbortHandle,
    disconnect: watch::Receiver<Option<ProviderError>>,
    bridge: AcpBridge,
    options: AcpClientOptions,
    flavor: Option<SharedAcpFlavorHook>,
}

impl AcpConnection {
    /// Connects and performs the ACP handshake.
    pub async fn connect(
        transport: AcpLines,
        bridge: AcpBridge,
        options: AcpClientOptions,
        flavor: Option<SharedAcpFlavorHook>,
        instance_id: ProviderInstanceId,
    ) -> Result<Self, ProviderError> {
        let (initialize_tx, initialize_rx) = oneshot::channel();
        let (ready_tx, ready_rx) = oneshot::channel();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let (disconnect_tx, disconnect_rx) = watch::channel(None);
        // A locked-down connection must not advertise the very capabilities it will refuse:
        // an agent that sees `terminal: true` will plan around a host shell that can never run.
        let capabilities = if options.tool_policy.is_locked_down() {
            ClientCapabilities::new()
                .fs(FileSystemCapabilities::new().read_text_file(false))
                .terminal(false)
        } else {
            ClientCapabilities::new()
                .fs(FileSystemCapabilities::new().read_text_file(true))
                .terminal(true)
        };
        let initialize_request =
            InitializeRequest::new(agent_client_protocol::schema::ProtocolVersion::V1)
                .client_info(Implementation::new(
                    options.client_name.clone(),
                    options.client_version.clone(),
                ))
                .client_capabilities(capabilities);

        let handler_bridge = bridge.clone();
        let notification_bridge = bridge.clone();
        let notification_flavor = flavor.clone();
        let notification_instance = instance_id.clone();
        let ext_notification_bridge = bridge.clone();
        let ext_notification_flavor = flavor.clone();
        let ext_notification_instance = instance_id.clone();
        let tool_lockdown = options.tool_policy.is_locked_down();
        let permission_bridge = bridge.clone();
        let elicitation_bridge = bridge.clone();
        let terminal_create = bridge.clone();
        let terminal_output = bridge.clone();
        let terminal_wait = bridge.clone();
        let terminal_kill = bridge.clone();
        let terminal_release = bridge.clone();

        let actor = tokio::spawn(async move {
            let thread_id = handler_bridge.thread_id().clone();
            let ext_thread_id = thread_id.clone();
            let result = Client
                .builder()
                .on_receive_notification(
                    async move |notification, _cx| {
                        let turn_id = notification_bridge.current_turn();
                        let params =
                            serde_json::to_value(&notification).unwrap_or(serde_json::Value::Null);
                        let mut events =
                            normalize_notification(notification, &thread_id, turn_id.as_ref());
                        if events.is_empty() {
                            events = flavor::extension_events(
                                notification_flavor.as_deref(),
                                "session/update",
                                params,
                                &thread_id,
                                turn_id.as_ref(),
                                &notification_instance,
                            );
                        }
                        for event in events {
                            notification_bridge.emit(event);
                        }
                        Ok(())
                    },
                    on_receive_notification!(),
                )
                .on_receive_notification(
                    async move |message: UntypedMessage, cx| {
                        let turn_id = ext_notification_bridge.current_turn();
                        let events = flavor::extension_events(
                            ext_notification_flavor.as_deref(),
                            &message.method,
                            message.params.clone(),
                            &ext_thread_id,
                            turn_id.as_ref(),
                            &ext_notification_instance,
                        );
                        if events.is_empty() {
                            return Ok(Handled::No {
                                message: (message, cx),
                                retry: false,
                            });
                        }
                        for event in events {
                            ext_notification_bridge.emit(event);
                        }
                        Ok(Handled::Yes)
                    },
                    on_receive_notification!(),
                )
                .on_receive_request(
                    async move |request: RequestPermissionRequest, responder, _cx| {
                        if tool_lockdown {
                            // Refuse this one operation without teaching the agent a
                            // remembered decision: `reject_once` when offered, otherwise the
                            // protocol's own "no answer" outcome.
                            let outcome = match reject_once_option(&request) {
                                Some(option_id) => RequestPermissionOutcome::Selected(
                                    SelectedPermissionOutcome::new(option_id),
                                ),
                                None => RequestPermissionOutcome::Cancelled,
                            };
                            responder.respond(RequestPermissionResponse::new(outcome))?;
                            return Ok(());
                        }
                        let choice = permission_bridge.request_permission(&request).await;
                        let outcome = match choice {
                            PermissionChoice::Selected(option_id) => {
                                RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                                    option_id,
                                ))
                            }
                            PermissionChoice::Cancelled => RequestPermissionOutcome::Cancelled,
                        };
                        responder.respond(RequestPermissionResponse::new(outcome))?;
                        Ok(())
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: CreateElicitationRequest, responder, _cx| {
                        if tool_lockdown {
                            responder.respond_with_error(
                                agent_client_protocol::Error::method_not_found(),
                            )?;
                            return Ok(());
                        }
                        let choice = elicitation_bridge.request_input(&request).await;
                        let action = match choice {
                            InputChoice::Accept(answers) => ElicitationAction::Accept(
                                ElicitationAcceptAction::new()
                                    .content(answers_to_content(&answers)),
                            ),
                            InputChoice::Decline => ElicitationAction::Decline,
                            InputChoice::Cancel => ElicitationAction::Cancel,
                        };
                        responder.respond(CreateElicitationResponse::new(action))?;
                        Ok(())
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: CreateTerminalRequest, responder, _cx| {
                        if tool_lockdown {
                            responder.respond_with_error(
                                agent_client_protocol::Error::method_not_found(),
                            )?;
                            return Ok(());
                        }
                        match terminal_create.terminals().create(&request).await {
                            Ok(terminal_id) => {
                                responder.respond(CreateTerminalResponse::new(terminal_id))?;
                            }
                            Err(error) => {
                                responder.respond_with_internal_error(error.to_string())?;
                            }
                        }
                        Ok(())
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: TerminalOutputRequest, responder, _cx| {
                        if tool_lockdown {
                            responder.respond_with_error(
                                agent_client_protocol::Error::method_not_found(),
                            )?;
                            return Ok(());
                        }
                        match terminal_output
                            .terminals()
                            .output(&request.terminal_id)
                            .await
                        {
                            Ok(output) => {
                                responder.respond(output)?;
                            }
                            Err(error) => {
                                responder.respond_with_internal_error(error.to_string())?;
                            }
                        }
                        Ok(())
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: WaitForTerminalExitRequest, responder, _cx| {
                        if tool_lockdown {
                            responder.respond_with_error(
                                agent_client_protocol::Error::method_not_found(),
                            )?;
                            return Ok(());
                        }
                        match terminal_wait.terminals().wait(&request.terminal_id).await {
                            Ok(status) => {
                                responder.respond(WaitForTerminalExitResponse::new(status))?;
                            }
                            Err(error) => {
                                responder.respond_with_internal_error(error.to_string())?;
                            }
                        }
                        Ok(())
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: KillTerminalRequest, responder, _cx| {
                        if tool_lockdown {
                            responder.respond_with_error(
                                agent_client_protocol::Error::method_not_found(),
                            )?;
                            return Ok(());
                        }
                        match terminal_kill.terminals().kill(&request.terminal_id).await {
                            Ok(()) => {
                                responder.respond(KillTerminalResponse::new())?;
                            }
                            Err(error) => {
                                responder.respond_with_internal_error(error.to_string())?;
                            }
                        }
                        Ok(())
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: ReleaseTerminalRequest, responder, _cx| {
                        if tool_lockdown {
                            responder.respond_with_error(
                                agent_client_protocol::Error::method_not_found(),
                            )?;
                            return Ok(());
                        }
                        match terminal_release
                            .terminals()
                            .release(&request.terminal_id)
                            .await
                        {
                            Ok(()) => {
                                responder.respond(ReleaseTerminalResponse::new())?;
                            }
                            Err(error) => {
                                responder.respond_with_internal_error(error.to_string())?;
                            }
                        }
                        Ok(())
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: ReadTextFileRequest, responder, _cx| {
                        if tool_lockdown {
                            responder.respond_with_error(
                                agent_client_protocol::Error::method_not_found(),
                            )?;
                            return Ok(());
                        }
                        match read_text_file(&request).await {
                            Ok(content) => {
                                responder.respond(ReadTextFileResponse::new(content))?;
                            }
                            Err(error) => {
                                responder.respond_with_internal_error(error)?;
                            }
                        }
                        Ok(())
                    },
                    on_receive_request!(),
                )
                .connect_with(transport, async move |connection: ConnectionTo<Agent>| {
                    let initialize = connection
                        .send_request(initialize_request)
                        .block_task()
                        .await;
                    match initialize {
                        Ok(response) => {
                            let _ = initialize_tx.send(Ok(response));
                        }
                        Err(error) => {
                            let _ = initialize_tx.send(Err(ProviderError::Protocol {
                                operation: "initialize".to_string(),
                                message: error.to_string(),
                                retryable: true,
                            }));
                            return Ok(());
                        }
                    }
                    if ready_tx.send(connection).is_err() {
                        return Ok(());
                    }
                    let _ = shutdown_rx.await;
                    Ok(())
                })
                .await;

            let reason = match &result {
                Ok(()) => ProviderError::SessionStopped {
                    message: "ACP connection closed".to_string(),
                },
                Err(error) => ProviderError::Protocol {
                    operation: "transport".to_string(),
                    message: error.to_string(),
                    retryable: true,
                },
            };
            let _ = disconnect_tx.send(Some(reason));
        });
        let actor_abort = actor.abort_handle();

        let initialize = match tokio::time::timeout(options.initialize_timeout, initialize_rx).await
        {
            Ok(Ok(Ok(initialize))) => initialize,
            Ok(Ok(Err(error))) => {
                actor.abort();
                return Err(error);
            }
            Ok(Err(_)) => {
                actor.abort();
                return Err(ProviderError::Protocol {
                    operation: "initialize".to_string(),
                    message: "ACP actor closed during initialize".to_string(),
                    retryable: true,
                });
            }
            Err(_) => {
                actor.abort();
                return Err(ProviderError::Timeout {
                    message: "ACP initialize timed out".to_string(),
                });
            }
        };
        let connection = match ready_rx.await {
            Ok(connection) => connection,
            Err(_) => {
                actor.abort();
                return Err(ProviderError::Protocol {
                    operation: "initialize".to_string(),
                    message: "ACP connection was not established".to_string(),
                    retryable: true,
                });
            }
        };

        Ok(Self {
            connection,
            initialize,
            shutdown_tx: Mutex::new(Some(shutdown_tx)),
            actor: Mutex::new(Some(actor)),
            actor_abort,
            disconnect: disconnect_rx,
            bridge,
            options,
            flavor,
        })
    }

    /// Applies seam 3: orders configured servers so the hooked preferred transport leads.
    fn session_mcp_servers(&self) -> Vec<McpServer> {
        // A locked-down session mounts nothing: an MCP server is a tool surface, and the whole
        // point of the lock is that a one-shot task has none.
        if self.options.tool_policy.is_locked_down() {
            return Vec::new();
        }
        let offered = flavor::offered_mcp_transports(self.agent_capabilities());
        let preferred = self
            .flavor
            .as_deref()
            .and_then(|hook| hook.preferred_mcp_transport(&offered));
        flavor::order_mcp_servers(&self.options.mcp_servers, preferred)
    }

    /// Returns negotiated agent capabilities.
    pub fn initialize_response(&self) -> &InitializeResponse {
        &self.initialize
    }

    /// Returns the bridge bound to this connection.
    pub fn bridge(&self) -> &AcpBridge {
        &self.bridge
    }

    /// Subscribes to the connection-closed signal.
    pub fn disconnect(&self) -> watch::Receiver<Option<ProviderError>> {
        self.disconnect.clone()
    }

    /// Creates a new ACP session.
    pub async fn new_session(&self, cwd: PathBuf) -> Result<NewSessionResponse, ProviderError> {
        self.new_session_typed(cwd)
            .await
            .map_err(|error| request_error("session/new", error))
    }

    /// Creates a new ACP session, preserving the raw JSON-RPC error for code-level decisions.
    ///
    /// Some agents answer the first `session/new` with `-32603` while still warming up; only
    /// a typed error lets the caller retry exactly that case instead of matching on prose.
    pub async fn new_session_typed(
        &self,
        cwd: PathBuf,
    ) -> Result<NewSessionResponse, agent_client_protocol::Error> {
        let request = NewSessionRequest::new(cwd)
            .additional_directories(self.options.extra_roots.clone())
            .mcp_servers(self.session_mcp_servers());
        self.connection.send_request(request).block_task().await
    }

    /// Deletes an ACP session when the agent advertised `sessionCapabilities.delete`.
    ///
    /// Returns `Ok(false)` when the capability is absent, so callers can call this
    /// unconditionally. The request carries its own short deadline: a wedged agent must not
    /// hold a probe teardown open.
    pub async fn delete_session(
        &self,
        session_id: SessionId,
        timeout: Duration,
    ) -> Result<bool, ProviderError> {
        if self
            .initialize
            .agent_capabilities
            .session_capabilities
            .delete
            .is_none()
        {
            return Ok(false);
        }
        let request = DeleteSessionRequest::new(session_id);
        match tokio::time::timeout(timeout, self.connection.send_request(request).block_task())
            .await
        {
            Ok(Ok(_)) => Ok(true),
            Ok(Err(error)) => Err(request_error("session/delete", error)),
            Err(_) => Err(ProviderError::Timeout {
                message: format!("ACP session/delete timed out after {timeout:?}"),
            }),
        }
    }

    /// Closes an ACP session when the agent advertises the `session/close` capability.
    pub async fn close_session(&self, session_id: SessionId) -> Result<(), ProviderError> {
        let request = CloseSessionRequest::new(session_id);
        self.connection
            .send_request(request)
            .block_task()
            .await
            .map(|_| ())
            .map_err(|error| request_error("session/close", error))
    }

    /// Loads an existing ACP session (read-only replay semantics).
    pub async fn load_session(
        &self,
        session_id: SessionId,
        cwd: PathBuf,
    ) -> Result<LoadSessionResponse, ProviderError> {
        let request = LoadSessionRequest::new(session_id, cwd)
            .additional_directories(self.options.extra_roots.clone())
            .mcp_servers(self.session_mcp_servers());
        self.connection
            .send_request(request)
            .block_task()
            .await
            .map_err(|error| request_error("session/load", error))
    }

    /// Resumes an existing ACP session without replaying prior tool calls.
    pub async fn resume_session(
        &self,
        session_id: SessionId,
        cwd: PathBuf,
    ) -> Result<ResumeSessionResponse, ProviderError> {
        let request = ResumeSessionRequest::new(session_id, cwd)
            .additional_directories(self.options.extra_roots.clone())
            .mcp_servers(self.session_mcp_servers());
        self.connection
            .send_request(request)
            .block_task()
            .await
            .map_err(|error| request_error("session/resume", error))
    }

    /// Sends a prompt request and waits for the agent's turn response.
    pub async fn prompt(
        &self,
        session_id: SessionId,
        text: String,
    ) -> Result<PromptResponse, ProviderError> {
        let request = PromptRequest::new(
            session_id,
            vec![agent_client_protocol::schema::v1::ContentBlock::Text(
                agent_client_protocol::schema::v1::TextContent::new(text),
            )],
        );
        self.bridge.mark_prompt_dispatched();
        self.connection
            .send_request(request)
            .block_task()
            .await
            .map_err(|error| request_error("session/prompt", error))
    }

    /// Sends a cancel notification for the session.
    pub fn cancel(&self, session_id: SessionId) -> Result<(), ProviderError> {
        self.connection
            .send_notification(CancelNotification::new(session_id))
            .map_err(|error| ProviderError::Protocol {
                operation: "session/cancel".to_string(),
                message: error.to_string(),
                retryable: false,
            })
    }

    /// Sets an arbitrary session config option.
    ///
    /// The id is supplied by the caller rather than hardcoded, which is what lets the generic
    /// driver lock a permission selector the contract layer recognised without this file ever
    /// naming a driver or an agent.
    pub async fn set_config_option(
        &self,
        session_id: SessionId,
        config_id: &str,
        value: &str,
    ) -> Result<SetSessionConfigOptionResponse, ProviderError> {
        let request = SetSessionConfigOptionRequest::new(
            session_id,
            agent_client_protocol::schema::v1::SessionConfigId::new(config_id),
            value,
        );
        self.connection
            .send_request(request)
            .block_task()
            .await
            .map_err(|error| request_error("session/set_config_option", error))
    }

    /// Sets the `model` session config option (callers must clean sentinels first).
    pub async fn set_model(
        &self,
        session_id: SessionId,
        model: &str,
    ) -> Result<SetSessionConfigOptionResponse, ProviderError> {
        self.set_config_option(session_id, "model", model).await
    }

    /// Returns true when the agent advertised a capability flag.
    pub fn agent_capabilities(&self) -> &agent_client_protocol::schema::v1::AgentCapabilities {
        &self.initialize.agent_capabilities
    }

    /// Closes the connection and reaps the actor.
    pub async fn shutdown(&self, timeout: Duration) -> Result<(), ProviderError> {
        self.bridge.shutdown().await;
        self.bridge.cancel_pending();
        if let Ok(mut shutdown) = self.shutdown_tx.lock() {
            if let Some(shutdown) = shutdown.take() {
                let _ = shutdown.send(());
            }
        }
        let actor = self.actor.lock().ok().and_then(|mut actor| actor.take());
        if let Some(actor) = actor {
            if tokio::time::timeout(timeout, actor).await.is_err() {
                self.actor_abort.abort();
                return Err(ProviderError::Timeout {
                    message: "ACP shutdown timed out".to_string(),
                });
            }
        }
        Ok(())
    }
}

/// Returns the id of the agent's own「reject this once」permission option, when it offers one.
fn reject_once_option(request: &RequestPermissionRequest) -> Option<String> {
    request
        .options
        .iter()
        .find(|option| {
            matches!(
                option.kind,
                agent_client_protocol::schema::v1::PermissionOptionKind::RejectOnce
            )
        })
        .map(|option| option.option_id.to_string())
}

async fn read_text_file(request: &ReadTextFileRequest) -> Result<String, String> {
    let content = tokio::fs::read_to_string(&request.path)
        .await
        .map_err(|error| format!("cannot read {}: {error}", request.path.display()))?;
    let start = request.line.unwrap_or(1).max(1) as usize - 1;
    let limit = request.limit.map(|limit| limit as usize);
    let lines: Vec<&str> = content
        .lines()
        .skip(start)
        .take(limit.unwrap_or(usize::MAX))
        .collect();
    Ok(lines.join("\n"))
}

fn request_error(operation: &str, error: agent_client_protocol::Error) -> ProviderError {
    let message = error.to_string();
    let classified = crate::primitives::classify_failure(&message);
    if classified.is_usage_limit() || matches!(classified, ProviderError::AuthRequired { .. }) {
        return classified;
    }
    ProviderError::Protocol {
        operation: operation.to_string(),
        message,
        retryable: true,
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
