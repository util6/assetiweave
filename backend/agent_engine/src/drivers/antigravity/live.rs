//! Production Antigravity transport: a real `agy acp` child over the official ACP SDK.
//!
//! The driver above this module only knows [`AntigravityTransport`]; this file is the one
//! place that turns a fully resolved [`AntigravityLaunchPlan`] into a live process. It owns
//! the child, routes `session/update` frames to the per-turn sink, and answers permission
//! requests so a tool call can never wedge the process forever.
//!
//! Connection is lazy: [`AntigravityTransportFactory::spawn`] is synchronous, so the child
//! process and the ACP handshake are created on the first `initialize` call.
//!
//! Approval surface: the Antigravity projection has no approval event today, so a pending
//! permission request is remembered but never surfaced to the UI. It is cancelled after
//! [`PERMISSION_TIMEOUT`] rather than blocking the turn, and `respond_permission` can still
//! answer it by id (or resolve the only outstanding request) once that surface exists.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use agent_client_protocol::schema::v1::{
    CancelNotification, ClientCapabilities, CloseSessionRequest, DeleteSessionRequest,
    FileSystemCapabilities, McpServer, NewSessionRequest, PromptRequest, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, ResumeSessionRequest,
    SelectedPermissionOutcome, SessionConfigOptionValue, SessionConfigValueId, SessionId,
    SessionModeId, SessionNotification, SetSessionConfigOptionRequest, SetSessionModeRequest,
    StopReason,
};
use agent_client_protocol::{
    on_receive_notification, on_receive_request, Agent, Client, ConnectionTo, JsonRpcRequest,
};
use agent_contracts::ProviderError;
use tokio::sync::{oneshot, Mutex as AsyncMutex};

use crate::acp::{
    spawn_process_transport, AcpProcessHandle, AcpSpawnSpec, NullProtocolLogger, ProtocolLogSink,
};

use super::{
    acp_flavor::AntigravityClientInfo,
    driver::AntigravityTransportFactory,
    session::{
        AntigravityHandshake, AntigravityNativeSession, AntigravityNewSessionRequest,
        AntigravityPermissionResponse, AntigravityResumeSessionRequest, AntigravityTransport,
        AntigravityUpdateSink,
    },
    spawn::AntigravityLaunchPlan,
};

/// Deadline for one ACP request (`session/new`, `session/prompt`, …).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Deadline for the ACP `initialize` handshake.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(60);
/// Deadline before an unanswered permission request is cancelled.
const PERMISSION_TIMEOUT: Duration = Duration::from_secs(120);
/// Deadline for waiting for the child process to exit before reclaiming its scratch directory.
const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Monotonic permission-request identifier.
static PERMISSION_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Spawns one live `agy acp` process per launch plan.
#[derive(Debug, Default)]
pub struct AgyAcpTransportFactory;

impl AntigravityTransportFactory for AgyAcpTransportFactory {
    fn spawn(
        &self,
        plan: &AntigravityLaunchPlan,
    ) -> Result<Arc<dyn AntigravityTransport>, ProviderError> {
        if plan.command.as_os_str().is_empty() {
            return Err(ProviderError::RuntimeUnavailable {
                message: "the Antigravity launch plan has no executable".to_string(),
            });
        }
        Ok(Arc::new(AgyAcpTransport::new(plan.clone())))
    }
}

/// Live transport bound to one prepared Antigravity process.
pub struct AgyAcpTransport {
    plan: AntigravityLaunchPlan,
    link: AsyncMutex<Option<Arc<LiveLink>>>,
}

impl std::fmt::Debug for AgyAcpTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AgyAcpTransport")
            .field("command", &self.plan.command)
            .field("args", &self.plan.args)
            .finish_non_exhaustive()
    }
}

impl Drop for AgyAcpTransport {
    fn drop(&mut self) {
        // The async close path may never run (the session may be dropped mid-turn); make
        // sure the child process cannot outlive the transport.
        if let Ok(mut link) = self.link.try_lock() {
            if let Some(link) = link.take() {
                link.terminate();
            }
        }
    }
}

/// One established ACP connection plus the routing tables it needs.
struct LiveLink {
    connection: ConnectionTo<Agent>,
    process: AcpProcessHandle,
    sinks: Arc<Mutex<HashMap<String, AntigravityUpdateSink>>>,
    permissions: Arc<Mutex<Vec<PendingPermission>>>,
    shutdown: Mutex<Option<oneshot::Sender<()>>>,
    actor: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Negotiated handshake facts, recorded by `initialize` so later calls can honour the
    /// agent's own capability declarations instead of a static default.
    handshake: Mutex<Option<AntigravityHandshake>>,
}

struct PendingPermission {
    request_id: String,
    sender: oneshot::Sender<Option<String>>,
}

impl LiveLink {
    fn terminate(&self) {
        if let Ok(mut shutdown) = self.shutdown.lock() {
            if let Some(shutdown) = shutdown.take() {
                let _ = shutdown.send(());
            }
        }
        if let Ok(mut actor) = self.actor.lock() {
            if let Some(actor) = actor.take() {
                actor.abort();
            }
        }
        self.process.terminate();
    }

    /// Sends one typed request and maps protocol failures onto `ProviderError`.
    async fn request<Req>(
        &self,
        operation: &str,
        request: Req,
    ) -> Result<Req::Response, ProviderError>
    where
        Req: JsonRpcRequest + Send + 'static,
        Req::Response: Send + 'static,
    {
        let pending = self.connection.send_request(request).block_task();
        match tokio::time::timeout(REQUEST_TIMEOUT, pending).await {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(error)) => Err(request_error_with_stderr(
                operation,
                error,
                &self.process.stderr_tail(),
            )),
            Err(_) => Err(ProviderError::Timeout {
                message: format!("Antigravity {operation} timed out"),
            }),
        }
    }
}

impl AgyAcpTransport {
    /// Builds a transport that connects on first use.
    pub fn new(plan: AntigravityLaunchPlan) -> Self {
        Self {
            plan,
            link: AsyncMutex::new(None),
        }
    }

    async fn link(&self) -> Result<Arc<LiveLink>, ProviderError> {
        let mut guard = self.link.lock().await;
        if let Some(link) = guard.as_ref() {
            return Ok(Arc::clone(link));
        }
        let link = Arc::new(connect(&self.plan).await?);
        *guard = Some(Arc::clone(&link));
        Ok(link)
    }

    async fn native_session(
        &self,
        options: &[agent_client_protocol::schema::v1::SessionConfigOption],
        modes: Option<&agent_client_protocol::schema::v1::SessionModeState>,
        session_id: String,
    ) -> AntigravityNativeSession {
        AntigravityNativeSession {
            session_id,
            config_options: options.to_vec(),
            available_modes: modes
                .map(|modes| {
                    modes
                        .available_modes
                        .iter()
                        .map(|mode| mode.id.0.to_string())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

async fn connect(plan: &AntigravityLaunchPlan) -> Result<LiveLink, ProviderError> {
    let spec = AcpSpawnSpec {
        program: plan.command.to_string_lossy().into_owned(),
        args: plan.args.clone(),
        env: plan.env.clone(),
        cwd: plan.cwd.clone(),
    };
    let logger: Arc<dyn ProtocolLogSink> = Arc::new(NullProtocolLogger);
    let (lines, process) = spawn_process_transport(spec, logger).await?;

    let sinks: Arc<Mutex<HashMap<String, AntigravityUpdateSink>>> = Arc::default();
    let permissions: Arc<Mutex<Vec<PendingPermission>>> = Arc::default();
    let (ready_tx, ready_rx) = oneshot::channel();
    let (shutdown_tx, shutdown_rx) = oneshot::channel();

    let notification_sinks = Arc::clone(&sinks);
    let permission_slots = Arc::clone(&permissions);
    let actor = tokio::spawn(async move {
        let result = Client
            .builder()
            .on_receive_notification(
                async move |notification: SessionNotification, _cx| {
                    let key = notification.session_id.0.to_string();
                    let sink = notification_sinks
                        .lock()
                        .ok()
                        .and_then(|sinks| sinks.get(&key).cloned());
                    if let Some(sink) = sink {
                        sink(notification);
                    }
                    Ok(())
                },
                on_receive_notification!(),
            )
            .on_receive_request(
                async move |_request: RequestPermissionRequest, responder, _cx| {
                    let request_id = format!(
                        "permission-{}",
                        PERMISSION_SEQUENCE.fetch_add(1, Ordering::Relaxed)
                    );
                    let (sender, receiver) = oneshot::channel();
                    if let Ok(mut slots) = permission_slots.lock() {
                        slots.push(PendingPermission {
                            request_id: request_id.clone(),
                            sender,
                        });
                    }
                    let choice = tokio::time::timeout(PERMISSION_TIMEOUT, receiver)
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .flatten();
                    if let Ok(mut slots) = permission_slots.lock() {
                        slots.retain(|slot| slot.request_id != request_id);
                    }
                    let outcome = match choice {
                        Some(option_id) => RequestPermissionOutcome::Selected(
                            SelectedPermissionOutcome::new(option_id),
                        ),
                        None => RequestPermissionOutcome::Cancelled,
                    };
                    // A dropped responder only means the connection already closed.
                    let _ = responder.respond(RequestPermissionResponse::new(outcome));
                    Ok(())
                },
                on_receive_request!(),
            )
            .connect_with(lines, async move |connection: ConnectionTo<Agent>| {
                if ready_tx.send(connection).is_err() {
                    return Ok(());
                }
                let _ = shutdown_rx.await;
                Ok(())
            })
            .await;
        if let Err(error) = result {
            tracing::warn!(
                action = "antigravity.transport.actor_failed",
                error = %error,
                "Antigravity ACP connection closed with a protocol error"
            );
        }
    });

    let connection = ready_rx.await.map_err(|_| ProviderError::Protocol {
        operation: "antigravity_connect".to_string(),
        message: "the Antigravity ACP connection was never established".to_string(),
        retryable: true,
    })?;

    Ok(LiveLink {
        connection,
        process,
        sinks,
        permissions,
        shutdown: Mutex::new(Some(shutdown_tx)),
        actor: Mutex::new(Some(actor)),
        handshake: Mutex::new(None),
    })
}

#[async_trait::async_trait]
impl AntigravityTransport for AgyAcpTransport {
    async fn initialize(
        &self,
        client_info: AntigravityClientInfo,
    ) -> Result<AntigravityHandshake, ProviderError> {
        let link = self.link().await?;
        let request = agent_client_protocol::schema::v1::InitializeRequest::new(
            agent_client_protocol::schema::ProtocolVersion::V1,
        )
        .client_info(agent_client_protocol::schema::v1::Implementation::new(
            client_info.name,
            client_info.version,
        ))
        .client_capabilities(
            ClientCapabilities::new().fs(FileSystemCapabilities::new().read_text_file(true)),
        );
        let pending = link.connection.send_request(request).block_task();
        let response = match tokio::time::timeout(INITIALIZE_TIMEOUT, pending).await {
            Ok(Ok(response)) => response,
            Ok(Err(error)) => {
                return Err(request_error_with_stderr(
                    "initialize",
                    error,
                    &link.process.stderr_tail(),
                ))
            }
            Err(_) => {
                return Err(ProviderError::Timeout {
                    message: "Antigravity did not answer the ACP initialize handshake".to_string(),
                })
            }
        };
        let handshake = AntigravityHandshake {
            agent_version: crate::acp::probed_version(&response),
            auth_method: crate::acp::auth_method(&response),
            agent_capabilities: response.agent_capabilities,
        };
        if let Ok(mut slot) = link.handshake.lock() {
            *slot = Some(handshake.clone());
        }
        Ok(handshake)
    }

    async fn new_session(
        &self,
        request: AntigravityNewSessionRequest,
    ) -> Result<AntigravityNativeSession, ProviderError> {
        let link = self.link().await?;
        let mut native = NewSessionRequest::new(request.cwd.clone())
            .additional_directories(request.extra_roots.clone());
        let servers: Vec<McpServer> = request
            .mcp_servers
            .iter()
            .filter_map(|server| serde_json::from_value(server.clone()).ok())
            .collect();
        if !servers.is_empty() {
            native = native.mcp_servers(servers);
        }
        let response = link.request("session/new", native).await?;
        let session_id = response.session_id.0.to_string();
        Ok(self
            .native_session(
                response.config_options.as_deref().unwrap_or(&[]),
                response.modes.as_ref(),
                session_id,
            )
            .await)
    }

    async fn resume_session(
        &self,
        request: AntigravityResumeSessionRequest,
    ) -> Result<AntigravityNativeSession, ProviderError> {
        let link = self.link().await?;
        let native = ResumeSessionRequest::new(
            SessionId::new(request.session_id.clone()),
            request.cwd.clone(),
        )
        .additional_directories(request.extra_roots.clone());
        let response = link.request("session/resume", native).await?;
        Ok(self
            .native_session(
                response.config_options.as_deref().unwrap_or(&[]),
                response.modes.as_ref(),
                request.session_id,
            )
            .await)
    }

    async fn prompt(
        &self,
        session_id: &str,
        blocks: Vec<agent_client_protocol::schema::v1::ContentBlock>,
        updates: AntigravityUpdateSink,
    ) -> Result<StopReason, ProviderError> {
        let link = self.link().await?;
        if let Ok(mut sinks) = link.sinks.lock() {
            sinks.insert(session_id.to_string(), updates);
        }
        let outcome = link
            .request(
                "session/prompt",
                PromptRequest::new(SessionId::new(session_id.to_string()), blocks),
            )
            .await;
        if let Ok(mut sinks) = link.sinks.lock() {
            sinks.remove(session_id);
        }
        outcome.map(|response| response.stop_reason)
    }

    async fn cancel(&self, session_id: &str) -> Result<(), ProviderError> {
        let link = self.link().await?;
        link.connection
            .send_notification(CancelNotification::new(SessionId::new(
                session_id.to_string(),
            )))
            .map_err(|error| ProviderError::Protocol {
                operation: "session/cancel".to_string(),
                message: error.to_string(),
                retryable: false,
            })
    }

    async fn set_session_mode(&self, session_id: &str, mode: &str) -> Result<(), ProviderError> {
        let link = self.link().await?;
        link.request(
            "session/set_mode",
            SetSessionModeRequest::new(
                SessionId::new(session_id.to_string()),
                SessionModeId::new(mode),
            ),
        )
        .await
        .map(|_| ())
    }

    async fn set_config_option(
        &self,
        session_id: &str,
        config_id: &str,
        value: &str,
    ) -> Result<(), ProviderError> {
        let link = self.link().await?;
        link.request(
            "session/set_config_option",
            SetSessionConfigOptionRequest::new(
                SessionId::new(session_id.to_string()),
                config_id.to_string(),
                SessionConfigOptionValue::ValueId {
                    value: SessionConfigValueId::new(value.to_string()),
                },
            ),
        )
        .await
        .map(|_| ())
    }

    async fn respond_permission(
        &self,
        response: AntigravityPermissionResponse,
    ) -> Result<(), ProviderError> {
        let link = self.link().await?;
        let mut slots = link
            .permissions
            .lock()
            .map_err(|_| ProviderError::SessionStopped {
                message: "the Antigravity permission table is unavailable".to_string(),
            })?;
        let index = slots
            .iter()
            .position(|slot| slot.request_id == response.request_id)
            .or_else(|| (slots.len() == 1).then_some(0));
        let Some(index) = index else {
            return Err(ProviderError::Validation {
                message: format!(
                    "no Antigravity permission request matches '{}'",
                    response.request_id
                ),
            });
        };
        let slot = slots.remove(index);
        if slot.sender.send(response.option_id).is_err() {
            return Err(ProviderError::SessionStopped {
                message: "the Antigravity permission request already settled".to_string(),
            });
        }
        Ok(())
    }

    async fn close_session(&self, session_id: &str) -> Result<(), ProviderError> {
        let link = self.link().await?;
        link.request(
            "session/close",
            CloseSessionRequest::new(SessionId::new(session_id.to_string())),
        )
        .await
        .map(|_| ())
    }

    async fn delete_session(
        &self,
        session_id: &str,
        timeout: Duration,
    ) -> Result<bool, ProviderError> {
        let link = self.link().await?;
        let supports_delete = link
            .handshake
            .lock()
            .ok()
            .and_then(|slot| {
                slot.as_ref().map(|handshake| {
                    handshake
                        .agent_capabilities
                        .session_capabilities
                        .delete
                        .is_some()
                })
            })
            .unwrap_or(false);
        if !supports_delete {
            return Ok(false);
        }
        let pending = link
            .connection
            .send_request(DeleteSessionRequest::new(SessionId::new(
                session_id.to_string(),
            )))
            .block_task();
        match tokio::time::timeout(timeout, pending).await {
            Ok(Ok(_)) => Ok(true),
            Ok(Err(error)) => Err(request_error("session/delete", error)),
            Err(_) => Err(ProviderError::Timeout {
                message: format!("Antigravity session/delete timed out after {timeout:?}"),
            }),
        }
    }

    async fn shutdown(&self) {
        let link = {
            let mut guard = self.link.lock().await;
            guard.take()
        };
        let Some(link) = link else { return };
        link.terminate();
        // Wait for the child to really be gone before the caller reclaims its scratch directory.
        let _ = tokio::time::timeout(PROCESS_EXIT_TIMEOUT, link.process.wait()).await;
    }
}

fn request_error_with_stderr(
    operation: &str,
    error: agent_client_protocol::Error,
    stderr_tail: &str,
) -> ProviderError {
    let base = request_error(operation, error);
    match base {
        ProviderError::Protocol {
            operation,
            mut message,
            retryable,
        } => {
            let trimmed = stderr_tail.trim();
            if !trimmed.is_empty() && !message.contains(trimmed) {
                let tail: String = {
                    let chars: Vec<char> = trimmed.chars().collect();
                    let start = chars.len().saturating_sub(400);
                    chars[start..].iter().collect()
                };
                message = format!("{message} (stderr: {tail})");
            }
            ProviderError::Protocol {
                operation,
                message,
                retryable,
            }
        }
        other => other,
    }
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
#[path = "live_tests.rs"]
mod tests;
