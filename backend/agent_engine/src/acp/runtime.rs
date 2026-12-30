//! Long-lived generic ACP session runtime.
//!
//! One runtime owns one ACP child (or replay transport), one application thread, and the event
//! pump that applies text coalescing and terminal settlement before broadcasting normalized
//! [`ProviderEvent`] frames to consumers.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    NewSessionResponse, PromptResponse, SessionId, StopReason,
};
use agent_contracts::{
    CapabilityProbe, ProviderCapabilities, ProviderError, ProviderEvent, ProviderEventStream,
    ProviderInstanceId, ProviderSessionId, ProviderThreadBinding, ProviderThreadSnapshot,
    RuntimeRequestResponse, ThreadId, TurnId, TurnTerminalStatus,
};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinHandle;

use super::bridge::AcpBridge;
use super::capabilities;
use super::client::{AcpClientOptions, AcpConnection};
use super::flavor::{self, SharedAcpFlavorHook};
use super::protocol_log::{NdjsonProtocolLogger, NullProtocolLogger, ProtocolLogSink};
use super::transport::{
    exit_error, spawn_process_transport, AcpLines, AcpProcessHandle, AcpSpawnSpec,
};
use crate::primitives::{TextDeltaMerger, TurnSettlement};

/// Runtime construction options.
#[derive(Clone, Debug)]
pub struct AcpRuntimeOptions {
    /// Application thread served by this runtime.
    pub thread_id: ThreadId,
    /// Opaque session handle exposed to the contract.
    pub provider_session_id: ProviderSessionId,
    /// Owning provider instance (routing key for logs and diagnostics).
    pub instance_id: ProviderInstanceId,
    /// Canonical workspace directory.
    pub workspace_root: PathBuf,
    /// Capabilities advertised to consumers.
    pub capabilities: ProviderCapabilities,
    /// ACP handshake/session options.
    pub client: AcpClientOptions,
    /// Optional directory for raw NDJSON protocol logs.
    pub protocol_log_dir: Option<PathBuf>,
    /// Child environment (already scrubbed by the sandbox layer).
    pub child_environment: BTreeMap<String, String>,
    /// Maximum time to wait for a prompt dispatch before cancelling.
    pub cancel_timeout: Duration,
}

impl AcpRuntimeOptions {
    /// Builds options with conservative defaults.
    pub fn new(
        thread_id: ThreadId,
        provider_session_id: ProviderSessionId,
        instance_id: ProviderInstanceId,
        workspace_root: PathBuf,
    ) -> Self {
        Self {
            thread_id,
            provider_session_id,
            instance_id,
            workspace_root,
            capabilities: ProviderCapabilities::default(),
            client: AcpClientOptions::default(),
            protocol_log_dir: None,
            child_environment: BTreeMap::new(),
            cancel_timeout: Duration::from_secs(15),
        }
    }
}

/// A live ACP runtime bound to one thread.
pub struct AcpSessionRuntime {
    thread_id: ThreadId,
    provider_session_id: ProviderSessionId,
    capabilities: ProviderCapabilities,
    handshake: CapabilityProbe,
    client: Arc<AcpConnection>,
    bridge: AcpBridge,
    process: Option<AcpProcessHandle>,
    events: broadcast::Sender<ProviderEvent>,
    pump: JoinHandle<()>,
    background: Arc<AtomicUsize>,
    cancel_timeout: Duration,
}

/// JSON-RPC internal-error code an agent may answer with while still warming up.
const COLD_START_INTERNAL_ERROR: i32 = -32603;

/// Short backoff before the single cold-start `session/new` retry.
const COLD_START_RETRY_BACKOFF: Duration = Duration::from_millis(250);

impl AcpSessionRuntime {
    /// Spawns a real child process and connects to it.
    pub async fn spawn_process(
        options: AcpRuntimeOptions,
        spawn: AcpSpawnSpec,
    ) -> Result<Self, ProviderError> {
        Self::spawn_process_with_hook(options, spawn, None).await
    }

    /// Spawns a real child process and connects with an injected dialect hook.
    pub async fn spawn_process_with_hook(
        options: AcpRuntimeOptions,
        spawn: AcpSpawnSpec,
        flavor: Option<SharedAcpFlavorHook>,
    ) -> Result<Self, ProviderError> {
        let logger = protocol_logger(&options);
        let (transport, process) = spawn_process_transport(spawn, logger).await?;
        Self::connect_with_hook(options, transport, Some(process), flavor).await
    }

    /// Connects over an injected transport (used by replay fixtures).
    pub async fn connect(
        options: AcpRuntimeOptions,
        transport: AcpLines,
        process: Option<AcpProcessHandle>,
    ) -> Result<Self, ProviderError> {
        Self::connect_with_hook(options, transport, process, None).await
    }

    /// Connects over an injected transport with an optional dialect hook.
    pub async fn connect_with_hook(
        options: AcpRuntimeOptions,
        transport: AcpLines,
        process: Option<AcpProcessHandle>,
        flavor: Option<SharedAcpFlavorHook>,
    ) -> Result<Self, ProviderError> {
        let (raw_tx, raw_rx) = mpsc::unbounded_channel();
        let bridge = AcpBridge::new(
            options.thread_id.clone(),
            raw_tx,
            options.workspace_root.clone(),
            options.child_environment.clone(),
        );
        let connection = AcpConnection::connect(
            transport,
            bridge.clone(),
            options.client.clone(),
            flavor.clone(),
            options.instance_id.clone(),
        )
        .await?;
        let negotiated = serde_json::to_value(connection.agent_capabilities())
            .unwrap_or(serde_json::Value::Null);
        // Handshake truth is the base of the capability snapshot. A static default passed in
        // through `options.capabilities` may never overwrite what the agent actually
        // advertised, so it is deliberately not part of this merge.
        let handshake = capabilities::handshake_probe(connection.initialize_response());
        let capabilities = flavor::supplement_capabilities(
            flavor.as_deref(),
            handshake.capabilities.clone(),
            &negotiated,
        );
        let connection = Arc::new(connection);
        let (events, _) = broadcast::channel(512);
        let background = Arc::new(AtomicUsize::new(0));
        let pump = spawn_pump(
            raw_rx,
            events.clone(),
            connection.disconnect(),
            bridge.clone(),
            Arc::clone(&background),
            options.provider_session_id.clone(),
        );
        Ok(Self {
            thread_id: options.thread_id,
            provider_session_id: options.provider_session_id,
            capabilities,
            handshake,
            client: connection,
            bridge,
            process,
            events,
            pump,
            background,
            cancel_timeout: options.cancel_timeout,
        })
    }

    /// Returns the application thread ID.
    pub fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }

    /// Returns the session handle ID.
    pub fn provider_session_id(&self) -> &ProviderSessionId {
        &self.provider_session_id
    }

    /// Returns declared capabilities.
    pub fn capabilities(&self) -> &ProviderCapabilities {
        &self.capabilities
    }

    /// Returns the raw handshake projection, before any dialect-hook supplement.
    ///
    /// Active probes persist this: it is the agent's own answer, untouched by anything the
    /// client-side driver believes.
    pub fn handshake(&self) -> &CapabilityProbe {
        &self.handshake
    }

    /// Returns the child PID when this runtime owns a real process.
    pub fn process_id(&self) -> Option<u32> {
        self.process.as_ref().map(AcpProcessHandle::pid)
    }

    /// Waits until the owned child process has exited (immediately true for injected transports).
    ///
    /// Callers must await this **before** reclaiming a scratch directory, otherwise a child
    /// that is still writing into it can recreate files after deletion.
    pub async fn wait_for_process_exit(&self, timeout: Duration) -> bool {
        let Some(process) = self.process.as_ref() else {
            return true;
        };
        tokio::time::timeout(timeout, process.wait()).await.is_ok()
    }

    /// Returns the live normalized event stream.
    pub fn subscribe(&self) -> ProviderEventStream {
        let receiver = self.events.subscribe();
        Box::pin(futures::stream::unfold(
            receiver,
            |mut receiver| async move {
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

    /// Creates a new ACP session for `cwd`.
    pub async fn new_session(&self, cwd: PathBuf) -> Result<NewSessionResponse, ProviderError> {
        self.client.new_session(cwd).await
    }

    /// Creates a new ACP session, retrying **once** after a short backoff when the agent
    /// answers a cold-start `-32603`.
    ///
    /// Any other failure is returned immediately; a single retry is the whole tolerance, so a
    /// genuinely broken agent is never masked by a retry loop.
    pub async fn new_session_with_cold_start_retry(
        &self,
        cwd: PathBuf,
    ) -> Result<NewSessionResponse, ProviderError> {
        match self.client.new_session_typed(cwd.clone()).await {
            Ok(response) => Ok(response),
            Err(error) if i32::from(error.code) == COLD_START_INTERNAL_ERROR => {
                tracing::warn!(
                    action = "acp.session.new.cold_start_retry",
                    "the agent answered session/new with a transient internal error; retrying once"
                );
                tokio::time::sleep(COLD_START_RETRY_BACKOFF).await;
                self.client.new_session(cwd).await
            }
            Err(error) => Err(ProviderError::Protocol {
                operation: "session/new".to_string(),
                message: error.to_string(),
                retryable: true,
            }),
        }
    }

    /// Returns true when the negotiated agent advertises the `session/close` capability.
    pub fn supports_session_close(&self) -> bool {
        self.client
            .agent_capabilities()
            .session_capabilities
            .close
            .is_some()
    }

    /// Returns true when the negotiated agent advertises the `session/delete` capability.
    pub fn supports_session_delete(&self) -> bool {
        self.client
            .agent_capabilities()
            .session_capabilities
            .delete
            .is_some()
    }

    /// Closes an ACP session (only meaningful when [`Self::supports_session_close`] is true).
    pub async fn close_session(&self, session_id: SessionId) -> Result<(), ProviderError> {
        self.client.close_session(session_id).await
    }

    /// Deletes an ACP session with its own short deadline.
    ///
    /// Returns `Ok(false)` when the agent never declared `sessionCapabilities.delete`.
    pub async fn delete_session(
        &self,
        session_id: SessionId,
        timeout: Duration,
    ) -> Result<bool, ProviderError> {
        self.client.delete_session(session_id, timeout).await
    }

    /// Loads an existing ACP session.
    pub async fn load_session(
        &self,
        session_id: SessionId,
        cwd: PathBuf,
    ) -> Result<(), ProviderError> {
        self.client.load_session(session_id, cwd).await.map(|_| ())
    }

    /// Resumes an existing ACP session without replay.
    pub async fn resume_session(
        &self,
        session_id: SessionId,
        cwd: PathBuf,
    ) -> Result<(), ProviderError> {
        self.client
            .resume_session(session_id, cwd)
            .await
            .map(|_| ())
    }

    /// Starts a prompt turn. Events are delivered through [`Self::subscribe`].
    pub fn start_turn(
        self: &Arc<Self>,
        session_id: SessionId,
        turn_id: TurnId,
        prompt: String,
    ) -> Result<(), ProviderError> {
        if let Some(active) = self.bridge.current_turn() {
            return Err(ProviderError::Validation {
                message: format!("turn '{active}' is still running"),
            });
        }
        let _gate = self.bridge.begin_turn(&turn_id);
        let bridge = self.bridge.clone();
        let client = Arc::clone(&self.client);
        let thread_id = self.thread_id.clone();
        let provider_session_id = self.provider_session_id.clone();
        bridge.emit(ProviderEvent::TurnStarted {
            thread_id: thread_id.clone(),
            turn_id: turn_id.clone(),
            provider_turn_id: None,
            model: None,
        });
        tokio::spawn(async move {
            let outcome = client.prompt(session_id, prompt).await;
            match outcome {
                Ok(response) => {
                    let status = terminal_status(response.stop_reason);
                    let error = stop_reason_error(response.stop_reason);
                    bridge.emit(ProviderEvent::TurnTerminal {
                        thread_id,
                        turn_id: turn_id.clone(),
                        provider_turn_id: None,
                        status,
                        error,
                        prompt_dropped: false,
                        thread_reusable: !matches!(status, TurnTerminalStatus::Failed),
                    });
                }
                Err(error) => {
                    bridge.cancel_pending();
                    if is_runtime_fatal(&error) {
                        bridge.emit(ProviderEvent::SessionStateChanged {
                            session_id: provider_session_id.clone(),
                            status: agent_contracts::ProviderSessionState::Error,
                            capabilities: None,
                            error: Some(error.to_string()),
                        });
                    }
                    bridge.emit(ProviderEvent::TurnTerminal {
                        thread_id,
                        turn_id: turn_id.clone(),
                        provider_turn_id: None,
                        status: TurnTerminalStatus::Failed,
                        error: Some(error),
                        prompt_dropped: false,
                        thread_reusable: false,
                    });
                }
            }
            bridge.finish_turn(&turn_id);
        });
        Ok(())
    }

    /// Updates the session model through the ACP `config_option` channel.
    pub async fn set_model(&self, session_id: SessionId, model: &str) -> Result<(), ProviderError> {
        self.client.set_model(session_id, model).await.map(|_| ())
    }

    /// Sets any session config option by id.
    pub async fn set_config_option(
        &self,
        session_id: SessionId,
        config_id: &str,
        value: &str,
    ) -> Result<(), ProviderError> {
        self.client
            .set_config_option(session_id, config_id, value)
            .await
            .map(|_| ())
    }

    /// Requests cancellation, waiting until the prompt has been dispatched to the agent.
    pub async fn interrupt(&self, session_id: &SessionId) -> Result<(), ProviderError> {
        let turn_id = self
            .bridge
            .current_turn()
            .ok_or_else(|| ProviderError::Validation {
                message: "no active turn to interrupt".to_string(),
            })?;
        self.bridge.cancel_pending();
        let gate = self
            .bridge
            .prompt_gate(&turn_id)
            .ok_or_else(|| ProviderError::Validation {
                message: "active turn has no dispatch gate".to_string(),
            })?;
        let dispatched = self
            .bridge
            .wait_prompt_dispatched(gate, self.cancel_timeout)
            .await;
        if !dispatched {
            return Err(ProviderError::Timeout {
                message: "prompt was not dispatched before the cancel timeout".to_string(),
            });
        }
        self.client.cancel(session_id.clone())?;
        Ok(())
    }

    /// Routes an approval/questionnaire response to the pending ACP request.
    pub fn respond(&self, response: RuntimeRequestResponse) -> Result<(), ProviderError> {
        self.bridge.respond(response)
    }

    /// Captures the currently known transcript for a thread snapshot.
    pub fn thread_snapshot(
        &self,
        binding: ProviderThreadBinding,
        messages: Vec<serde_json::Value>,
    ) -> ProviderThreadSnapshot {
        ProviderThreadSnapshot {
            binding,
            messages,
            pending_requests: Vec::new(),
        }
    }

    /// Reports whether background subagents remain active.
    pub fn has_background_work(&self) -> bool {
        self.background.load(Ordering::Acquire) > 0
    }

    /// Injects an externally observed event (for provider flavors that surface background work).
    pub fn emit_external(&self, event: ProviderEvent) {
        self.bridge.emit(event);
    }

    /// Settles open state and shuts down the client/process.
    pub async fn close(&self) {
        self.bridge.cancel_pending();
        let _ = self.client.shutdown(Duration::from_secs(5)).await;
        if let Some(process) = &self.process {
            process.terminate();
        }
        self.pump.abort();
    }
}

impl Drop for AcpSessionRuntime {
    fn drop(&mut self) {
        if let Some(process) = &self.process {
            process.terminate();
        }
        self.pump.abort();
    }
}

fn protocol_logger(options: &AcpRuntimeOptions) -> Arc<dyn ProtocolLogSink> {
    match &options.protocol_log_dir {
        Some(dir) => Arc::new(NdjsonProtocolLogger::new(
            dir,
            format!("{}-{}", options.instance_id, options.thread_id),
        )),
        None => Arc::new(NullProtocolLogger),
    }
}

fn process_raw_event(
    event: ProviderEvent,
    merger: &mut TextDeltaMerger,
    settlements: &mut HashMap<TurnId, TurnSettlement>,
    settled_turns: &mut std::collections::HashSet<TurnId>,
    events: &broadcast::Sender<ProviderEvent>,
    background: &Arc<AtomicUsize>,
) {
    match &event {
        ProviderEvent::TextDelta { .. } => {
            for merged in merger.push(event) {
                publish(merged, events, background);
            }
        }
        ProviderEvent::TurnTerminal {
            thread_id,
            turn_id,
            status,
            error,
            prompt_dropped,
            thread_reusable,
            ..
        } => {
            for merged in merger.flush() {
                publish(merged, events, background);
            }
            if !settled_turns.insert(turn_id.clone()) {
                return;
            }
            let mut settlement = settlements
                .remove(turn_id)
                .unwrap_or_else(|| TurnSettlement::new(thread_id.clone(), turn_id.clone()));
            for settled in
                settlement.settle(*status, error.clone(), *prompt_dropped, *thread_reusable)
            {
                publish(settled, events, background);
            }
        }
        _ => {
            for merged in merger.flush() {
                publish(merged, events, background);
            }
            if let Some((thread_id, turn_id)) = event_turn(&event) {
                settlements
                    .entry(turn_id.clone())
                    .or_insert_with(|| TurnSettlement::new(thread_id, turn_id))
                    .observe(&event);
            }
            publish(event, events, background);
        }
    }
}

fn spawn_pump(
    mut raw_rx: mpsc::UnboundedReceiver<ProviderEvent>,
    events: broadcast::Sender<ProviderEvent>,
    mut disconnect: watch::Receiver<Option<ProviderError>>,
    bridge: AcpBridge,
    background: Arc<AtomicUsize>,
    provider_session_id: ProviderSessionId,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut merger = TextDeltaMerger::new(64, Duration::from_millis(33));
        let mut settlements: HashMap<TurnId, TurnSettlement> = HashMap::new();
        let mut settled_turns: std::collections::HashSet<TurnId> = std::collections::HashSet::new();
        let mut disconnect_seen = false;
        let mut interval = tokio::time::interval(Duration::from_millis(16));
        loop {
            tokio::select! {
                changed = disconnect.changed(), if !disconnect_seen => {
                    if changed.is_err() {
                        disconnect_seen = true;
                        continue;
                    }
                    if let Some(error) = disconnect.borrow().clone() {
                        disconnect_seen = true;
                        bridge.cancel_pending();
                        while let Ok(buffered) = raw_rx.try_recv() {
                            process_raw_event(
                                buffered,
                                &mut merger,
                                &mut settlements,
                                &mut settled_turns,
                                &events,
                                &background,
                            );
                        }
                        for event in merger.flush() {
                            publish(event, &events, &background);
                        }
                        for (turn_id, mut settlement) in settlements.drain() {
                            if !settled_turns.insert(turn_id) {
                                continue;
                            }
                            for event in settlement.settle(
                                TurnTerminalStatus::Failed,
                                Some(error.clone()),
                                false,
                                false,
                            ) {
                                publish(event, &events, &background);
                            }
                        }
                        let _ = events.send(ProviderEvent::SessionStateChanged {
                            session_id: provider_session_id.clone(),
                            status: agent_contracts::ProviderSessionState::Error,
                            capabilities: None,
                            error: Some(error.to_string()),
                        });
                    }
                }
                raw = raw_rx.recv() => {
                    let Some(event) = raw else { break };
                    process_raw_event(
                        event,
                        &mut merger,
                        &mut settlements,
                        &mut settled_turns,
                        &events,
                        &background,
                    );
                }
                _ = interval.tick() => {
                    for merged in merger.tick(std::time::Instant::now()) {
                        publish(merged, &events, &background);
                    }
                }
            }
        }
    })
}

fn publish(
    event: ProviderEvent,
    events: &broadcast::Sender<ProviderEvent>,
    background: &AtomicUsize,
) {
    update_background(&event, background);
    let _ = events.send(event);
}

fn update_background(event: &ProviderEvent, background: &AtomicUsize) {
    match event {
        ProviderEvent::BackgroundWorkUpdated { pending_count, .. } => {
            background.store(*pending_count, Ordering::Release);
        }
        ProviderEvent::SubagentUpdated { status, .. } => match status {
            agent_contracts::SubagentStatus::Running => {
                background.fetch_add(1, Ordering::AcqRel);
            }
            _ => {
                let _ = background.fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    Some(current.saturating_sub(1))
                });
            }
        },
        _ => {}
    }
}

fn event_turn(event: &ProviderEvent) -> Option<(ThreadId, TurnId)> {
    match event {
        ProviderEvent::TurnStarted {
            thread_id, turn_id, ..
        }
        | ProviderEvent::TextDelta {
            thread_id, turn_id, ..
        }
        | ProviderEvent::TextCompleted {
            thread_id, turn_id, ..
        }
        | ProviderEvent::ReasoningDelta {
            thread_id, turn_id, ..
        }
        | ProviderEvent::ToolCallStarted {
            thread_id, turn_id, ..
        }
        | ProviderEvent::ToolCallOutputDelta {
            thread_id, turn_id, ..
        }
        | ProviderEvent::ToolCallCompleted {
            thread_id, turn_id, ..
        }
        | ProviderEvent::FileChanged {
            thread_id, turn_id, ..
        }
        | ProviderEvent::PlanUpdated {
            thread_id, turn_id, ..
        }
        | ProviderEvent::TurnUsageReported {
            thread_id, turn_id, ..
        } => Some((thread_id.clone(), turn_id.clone())),
        _ => None,
    }
}

fn is_runtime_fatal(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::ProcessExited { .. }
            | ProviderError::SessionStopped { .. }
            | ProviderError::RuntimeUnavailable { .. }
    )
}

/// Maps a prompt stop reason onto a terminal status.
///
/// Only `end_turn` is a success. Every other variant — including any future one this build
/// does not know yet — is a failure, so a schema bump can never turn a truncated or refused
/// answer into a completed turn that silently yields partial text.
fn terminal_status(reason: StopReason) -> TurnTerminalStatus {
    match reason {
        StopReason::EndTurn => TurnTerminalStatus::Completed,
        StopReason::Cancelled => TurnTerminalStatus::Cancelled,
        StopReason::MaxTokens | StopReason::MaxTurnRequests | StopReason::Refusal => {
            TurnTerminalStatus::Failed
        }
        _ => TurnTerminalStatus::Failed,
    }
}

/// Explains a turn the agent ended for any reason other than `end_turn`.
///
/// The status alone would collapse a refusal, a token-limit truncation and a cancellation into
/// one opaque failure, so the wire name of the stop reason travels with the terminal event. A
/// truncated answer is never returned as text, and now it also says what truncated it.
fn stop_reason_error(reason: StopReason) -> Option<ProviderError> {
    if matches!(reason, StopReason::EndTurn) {
        return None;
    }
    let wire = serde_json::to_value(reason)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{reason:?}"));
    Some(ProviderError::Protocol {
        operation: "session/prompt".to_string(),
        message: format!(
            "the agent ended the turn with '{wire}' instead of 'end_turn'; a truncated answer is never returned"
        ),
        retryable: false,
    })
}

/// Returns the stop reason mapped by the runtime (public for flavor drivers).
pub fn stop_reason_status(reason: StopReason) -> TurnTerminalStatus {
    terminal_status(reason)
}

/// Returns a prompt response's terminal status.
pub fn response_status(response: &PromptResponse) -> TurnTerminalStatus {
    terminal_status(response.stop_reason)
}

/// Returns the structured error for an unexpected process exit.
pub fn process_error(process: &AcpProcessHandle) -> ProviderError {
    exit_error(process)
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
