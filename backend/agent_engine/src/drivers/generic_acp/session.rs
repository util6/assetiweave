//! [`ProviderSession`] implementation backed by the strict generic ACP runtime.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent_client_protocol::schema::v1::SessionId;
use async_trait::async_trait;

use agent_contracts::adapter::{
    EnsureThreadRequest, ForkThreadRequest, InterruptTurnRequest, ProviderSession,
    ProviderThreadBinding, RollbackThreadRequest, RuntimeRequestResponse, StartTurnRequest,
    SteerTurnRequest,
};
use agent_contracts::{
    DriverKind, ProviderCapabilities, ProviderError, ProviderEvent, ProviderEventStream,
    ProviderInstanceId, ProviderSessionId, ProviderThreadId, ProviderThreadSnapshot,
};

use crate::acp::AcpSessionRuntime;
use crate::primitives::AdapterRuntime;

/// Independent short deadline for the teardown `session/delete`.
///
/// A wedged agent must never hold an execution teardown open: the answer is already decided by
/// the time teardown runs.
const SESSION_DELETE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(2_500);

/// Live generic ACP session bound to one application thread.
pub struct GenericAcpSession {
    runtime: Arc<AcpSessionRuntime>,
    adapter: AdapterRuntime,
    workspace: PathBuf,
    native_session: Mutex<Option<String>>,
}

impl GenericAcpSession {
    pub(super) fn new(
        runtime: Arc<AcpSessionRuntime>,
        adapter: AdapterRuntime,
        workspace: PathBuf,
        session_id: SessionId,
    ) -> Self {
        Self {
            runtime,
            adapter,
            workspace,
            native_session: Mutex::new(Some(session_id.to_string())),
        }
    }

    fn native_session_id(&self) -> Result<String, ProviderError> {
        self.native_session
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .ok_or_else(|| ProviderError::Validation {
                message: "generic ACP session has no native session id".to_string(),
            })
    }

    fn store_native_session(&self, session_id: &SessionId) {
        if let Ok(mut slot) = self.native_session.lock() {
            *slot = Some(session_id.to_string());
        }
    }

    fn binding_for(&self, native: String) -> Result<ProviderThreadBinding, ProviderError> {
        let thread_id =
            ProviderThreadId::parse(&native).map_err(|error| ProviderError::Validation {
                message: format!("invalid ACP session id: {error}"),
            })?;
        Ok(self.adapter.binding(thread_id, Some(native)))
    }
}

#[async_trait]
impl ProviderSession for GenericAcpSession {
    fn instance_id(&self) -> &ProviderInstanceId {
        self.adapter.instance_id()
    }

    fn driver_kind(&self) -> DriverKind {
        self.adapter.driver_kind().clone()
    }

    fn provider_session_id(&self) -> &ProviderSessionId {
        self.runtime.provider_session_id()
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        self.adapter.capabilities()
    }

    fn subscribe_events(&self) -> ProviderEventStream {
        self.runtime.subscribe()
    }

    async fn ensure_thread(
        &self,
        input: EnsureThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        if !input.force_new_native_thread {
            if let Some(existing) = &input.existing_binding {
                if let Some(native) = &existing.native_thread_id {
                    if self
                        .native_session
                        .lock()
                        .map(|slot| slot.as_deref() == Some(native.as_str()))
                        .unwrap_or(false)
                    {
                        return Ok(existing.clone());
                    }
                }
            }
            // `open_session` already created exactly one native session (and, for an internal
            // one-shot task, permission-relocked it). Creating a second one here would orphan
            // the first: teardown can only delete the id this slot holds, so the agent's own
            // history would keep a session nobody can ever remove — the exact residue the
            // traceless-execution contract forbids. Reuse the live session instead.
            if let Ok(native) = self.native_session_id() {
                let binding = self.binding_for(native)?;
                self.runtime.emit_external(ProviderEvent::ThreadBound {
                    thread_id: input.thread_id,
                    provider_thread_id: binding.provider_thread_id.clone(),
                    native_thread_id: binding.native_thread_id.clone(),
                });
                return Ok(binding);
            }
        }
        let response = self.runtime.new_session(self.workspace.clone()).await?;
        self.store_native_session(&response.session_id);
        let binding = self.binding_for(response.session_id.to_string())?;
        self.runtime.emit_external(ProviderEvent::ThreadBound {
            thread_id: input.thread_id,
            provider_thread_id: binding.provider_thread_id.clone(),
            native_thread_id: binding.native_thread_id.clone(),
        });
        Ok(binding)
    }

    async fn start_turn(&self, input: StartTurnRequest) -> Result<(), ProviderError> {
        let native = input
            .binding
            .native_thread_id
            .clone()
            .unwrap_or(self.native_session_id()?);
        let session_id = SessionId::new(native);
        self.adapter.assert_instance(&input.binding.instance_id)?;
        let model = input.model_selection.model.trim();
        if !model.is_empty() && !agent_contracts::is_default_model_sentinel(model) {
            self.runtime.set_model(session_id.clone(), model).await?;
        }
        self.runtime
            .start_turn(session_id, input.turn_id, input.message.packed_prompt.text)
    }

    async fn steer_turn(&self, input: SteerTurnRequest) -> Result<(), ProviderError> {
        let _ = input;
        Err(ProviderError::UnsupportedCapability {
            capability: "active_steering".to_string(),
            message: "the ACP protocol has no in-flight steering primitive".to_string(),
        })
    }

    async fn interrupt_turn(&self, input: InterruptTurnRequest) -> Result<(), ProviderError> {
        let native = input
            .binding
            .native_thread_id
            .clone()
            .unwrap_or(self.native_session_id()?);
        self.runtime.interrupt(&SessionId::new(native)).await
    }

    async fn respond_runtime_request(
        &self,
        input: RuntimeRequestResponse,
    ) -> Result<(), ProviderError> {
        self.runtime.respond(input)
    }

    async fn rollback_thread(
        &self,
        input: RollbackThreadRequest,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        let _ = input;
        Err(ProviderError::UnsupportedCapability {
            capability: "conversation_rollback".to_string(),
            message: "ACP sessions cannot be rolled back".to_string(),
        })
    }

    async fn fork_thread(
        &self,
        input: ForkThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        let _ = input;
        Err(ProviderError::UnsupportedCapability {
            capability: "native_fork".to_string(),
            message: "ACP sessions cannot be forked".to_string(),
        })
    }

    async fn read_thread_snapshot(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        let native = self.native_session_id()?;
        let binding = self.binding_for(native)?;
        Ok(ProviderThreadSnapshot {
            binding: ProviderThreadBinding {
                provider_thread_id: provider_thread_id.clone(),
                ..binding
            },
            messages: Vec::new(),
            pending_requests: Vec::new(),
        })
    }

    async fn has_pending_background_work(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<bool, ProviderError> {
        let _ = provider_thread_id;
        Ok(self.runtime.has_background_work())
    }

    async fn delete_session(&self) -> Result<bool, ProviderError> {
        let native = self.native_session_id()?;
        self.runtime
            .delete_session(SessionId::new(native), SESSION_DELETE_TIMEOUT)
            .await
    }

    async fn wait_for_process_exit(&self, timeout: std::time::Duration) -> bool {
        self.runtime.wait_for_process_exit(timeout).await
    }

    async fn close(&self) -> Result<(), ProviderError> {
        self.runtime.close().await;
        Ok(())
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
