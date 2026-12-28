//! Task-scoped traceless multi-turn lifecycle (`AgentExecutionMode::ScopedEphemeral`).
//!
//! Keeps one ephemeral provider session alive across turns inside a single task or batch
//! so context and prompt caches are reused without cold-starting subprocesses, then tears
//! it down unconditionally on completion, error, cancellation, or shutdown.

use std::{sync::Arc, time::Instant};

use agent_contracts::{
    AgentExecutionCleanup, AgentExecutionObserver, AgentExecutionPortError, AgentExecutionPurpose,
    AgentExecutionRequest, AgentExecutionResponse, DriverKind, InferenceStopReason,
    ProbeSessionReceipt, ProviderInstanceId, ProviderSession, ProviderThreadBinding, ThreadId,
};
use tokio::sync::Mutex as AsyncMutex;

use crate::{
    domain::ProviderInstanceRecord,
    execution_bridge_support::{
        elapsed_ms, port_error, teardown_session, thread_id_for, TurnTracker,
    },
    execution_workspace::{finish_with_cleanup, ExecutionWorkspace},
    session_leases::SessionLease,
};

use super::{turn_structured_output_mode, AssetCoreExecutionBridge};

pub(super) struct ScopedEphemeralEntry {
    pub(super) instance_id: ProviderInstanceId,
    pub(super) driver: DriverKind,
    pub(super) purpose: AgentExecutionPurpose,
    pub(super) session: Box<dyn ProviderSession>,
    pub(super) binding: ProviderThreadBinding,
    pub(super) thread_id: ThreadId,
    pub(super) workspace: Option<ExecutionWorkspace>,
    pub(super) _leases: Vec<SessionLease>,
    pub(super) last_tracker: TurnTracker,
    pub(super) turn_count: usize,
}

pub(super) type ScopedEphemeralSlot = Arc<AsyncMutex<Option<ScopedEphemeralEntry>>>;
pub(super) type ScopedEphemeralMap =
    Arc<AsyncMutex<std::collections::HashMap<String, ScopedEphemeralSlot>>>;

async fn teardown_scoped_entry(
    mut entry: ScopedEphemeralEntry,
    service: &crate::service::ProviderService,
    observer: Option<&dyn AgentExecutionObserver>,
) -> Result<AgentExecutionCleanup, AgentExecutionPortError> {
    let mut final_cleanup = teardown_session(
        entry.session.as_ref(),
        &entry.binding,
        &entry.last_tracker,
        observer,
    )
    .await;
    if let Some(native_id) = final_cleanup.native_session_id.clone() {
        service.emit_probe_session(ProbeSessionReceipt {
            driver: entry.driver.clone(),
            instance_id: entry.instance_id.clone(),
            native_session_id: native_id,
            origin: "internal_execution".to_string(),
            execution_purpose: Some(entry.purpose.as_str().to_string()),
            session_deleted: final_cleanup.session_deleted == Some(true),
            created_at: chrono::Utc::now(),
        });
    }
    if let Some(workspace) = entry.workspace.take() {
        match workspace.cleanup().await {
            Ok(()) => {
                final_cleanup.workspace_removed = true;
            }
            Err(error) => {
                if let Some(obs) = observer {
                    obs.on_cleanup(final_cleanup);
                }
                return Err(error);
            }
        }
    }
    if let Some(obs) = observer {
        obs.on_cleanup(final_cleanup.clone());
    }
    Ok(final_cleanup)
}

impl AssetCoreExecutionBridge {
    pub(super) async fn run_scoped_ephemeral(
        &self,
        request: &AgentExecutionRequest,
        record: ProviderInstanceRecord,
        scope_key: String,
        observer: Option<Arc<dyn AgentExecutionObserver>>,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        let started = Instant::now();
        let selection = self.model_selection(&record, &request.target);

        if let Some(adapter) = self.service.registry().get(record.driver()) {
            let effective_config = self
                .service
                .effective_instance_config(&record)
                .await
                .map_err(port_error)?;
            let declared = adapter
                .capabilities(&effective_config)
                .await
                .unwrap_or_default();
            if declared.supports_stateless_inference {
                let thread_id = thread_id_for(&scope_key)?;
                return self
                    .run_stateless_inference(
                        adapter.as_ref(),
                        effective_config,
                        &record,
                        &declared,
                        request,
                        selection,
                        thread_id,
                        observer.as_deref(),
                        started,
                    )
                    .await;
            }
        }

        // Acquire the global map lock strictly for the slot lookup/insertion, never across I/O.
        let slot: ScopedEphemeralSlot = {
            let mut map = self.scoped_ephemeral.lock().await;
            map.entry(scope_key.clone())
                .or_insert_with(|| Arc::new(AsyncMutex::new(None)))
                .clone()
        };

        let mut slot_guard = slot.lock().await;
        if slot_guard.is_none() {
            let leases = self.acquire_instance_leases(&record);
            let thread_id = match thread_id_for(&scope_key) {
                Ok(id) => id,
                Err(err) => {
                    drop(slot_guard);
                    self.remove_slot_if_same(&scope_key, &slot).await;
                    return Err(err);
                }
            };
            let workspace = match self.resolve_workspace(&record).await {
                Ok(ws) => ws,
                Err(err) => {
                    drop(slot_guard);
                    self.remove_slot_if_same(&scope_key, &slot).await;
                    return Err(err);
                }
            };
            let session = match self
                .open_session(
                    &record,
                    &selection,
                    thread_id.clone(),
                    workspace.cwd(),
                    &request.mode,
                    &request.extra_env,
                    observer.as_deref(),
                )
                .await
            {
                Ok(session) => session,
                Err(err) => {
                    let cleanup = workspace.cleanup().await;
                    drop(slot_guard);
                    self.remove_slot_if_same(&scope_key, &slot).await;
                    return finish_with_cleanup(Err(err), cleanup);
                }
            };
            let binding = match self
                .ensure_thread(session.as_ref(), thread_id.clone(), &selection, None)
                .await
            {
                Ok(binding) => binding,
                Err(err) => {
                    let tracker = TurnTracker::default();
                    let cleanup = teardown_session(
                        session.as_ref(),
                        &ProviderThreadBinding {
                            driver: record.config.driver.clone(),
                            instance_id: record.config.instance_id.clone(),
                            provider_thread_id: agent_contracts::ProviderThreadId::parse(format!(
                                "unbound-{}",
                                uuid::Uuid::new_v4()
                            ))
                            .expect("valid fallback thread id"),
                            native_thread_id: None,
                            native_storage_root: None,
                        },
                        &tracker,
                        observer.as_deref(),
                    )
                    .await;
                    if let Some(obs) = observer.as_deref() {
                        obs.on_cleanup(cleanup);
                    }
                    let ws_cleanup = workspace.cleanup().await;
                    drop(slot_guard);
                    self.remove_slot_if_same(&scope_key, &slot).await;
                    return finish_with_cleanup(Err(err), ws_cleanup);
                }
            };
            *slot_guard = Some(ScopedEphemeralEntry {
                instance_id: record.config.instance_id.clone(),
                driver: record.config.driver.clone(),
                purpose: request.purpose,
                session,
                binding,
                thread_id,
                workspace: Some(workspace),
                _leases: leases,
                last_tracker: TurnTracker::default(),
                turn_count: 0,
            });
        }

        let entry = slot_guard
            .as_mut()
            .expect("slot initialized immediately above");
        if entry.instance_id != record.config.instance_id {
            drop(slot_guard);
            let _ = self
                .teardown_scoped_ephemeral(&scope_key, observer.as_deref())
                .await;
            return Err(AgentExecutionPortError::InvalidRequest {
                message: format!(
                    "scoped_ephemeral key '{scope_key}' is bound to a different provider instance"
                ),
            });
        }

        let is_followup_turn = entry.turn_count > 0;
        let mut tracker = TurnTracker::default();
        let outcome = self
            .drive_turn(
                request,
                entry.session.as_ref(),
                &entry.binding,
                entry.thread_id.clone(),
                &selection,
                true,
                is_followup_turn,
                &mut tracker,
                observer.as_deref(),
            )
            .await;
        entry.last_tracker = tracker;
        if outcome.is_ok() {
            entry.turn_count += 1;
        }
        drop(slot_guard);

        match outcome {
            Ok(outcome) => Ok(AgentExecutionResponse {
                text: outcome.text,
                resolved_instance_id: Some(record.config.instance_id.clone()),
                resolved_agent_id: record.config.instance_id.to_string(),
                protocol: record.config.driver.as_str().to_string(),
                requested_model: Some(selection.model),
                elapsed_ms: elapsed_ms(started),
                replay_text: None,
                usage: outcome.usage,
                stop_reason: Some(InferenceStopReason::Stop),
                structured_output_mode: Some(turn_structured_output_mode(request)),
            }),
            Err(err) => {
                // Any turn failure or cancellation immediately tears down the ephemeral session
                // and removes its scratch workspace so nothing can leak.
                let teardown = self
                    .teardown_scoped_ephemeral(&scope_key, observer.as_deref())
                    .await;
                if let Err(cleanup_err) = teardown {
                    tracing::warn!(%cleanup_err, "scoped_ephemeral cleanup failed after error");
                }
                Err(err)
            }
        }
    }

    async fn remove_slot_if_same(&self, scope_key: &str, expected: &ScopedEphemeralSlot) {
        let mut map = self.scoped_ephemeral.lock().await;
        if map
            .get(scope_key)
            .is_some_and(|existing| Arc::ptr_eq(existing, expected))
        {
            map.remove(scope_key);
        }
    }

    pub(super) async fn teardown_scoped_ephemeral(
        &self,
        scope_key: &str,
        observer: Option<&dyn AgentExecutionObserver>,
    ) -> Result<Option<AgentExecutionCleanup>, AgentExecutionPortError> {
        let removed = {
            let mut map = self.scoped_ephemeral.lock().await;
            map.remove(scope_key)
        };
        let Some(slot) = removed else {
            return Ok(None);
        };
        let entry = slot.lock().await.take();
        let Some(entry) = entry else {
            return Ok(None);
        };
        teardown_scoped_entry(entry, &self.service, observer)
            .await
            .map(Some)
    }

    pub(super) fn spawn_drop_scoped_ephemeral(&self, scope_key: &str) {
        let map = Arc::clone(&self.scoped_ephemeral);
        let service = Arc::clone(&self.service);
        let key = scope_key.to_string();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let removed = {
                    let mut guard = map.lock().await;
                    guard.remove(&key)
                };
                if let Some(slot) = removed {
                    let entry = slot.lock().await.take();
                    if let Some(entry) = entry {
                        if let Err(error) = teardown_scoped_entry(entry, &service, None).await {
                            tracing::warn!(
                                error = %error,
                                "failed to clean scoped_ephemeral scratch workspace on drop"
                            );
                        }
                    }
                }
            });
        }
    }

    pub(super) async fn teardown_all_scoped_in(
        scoped_ephemeral: Arc<AsyncMutex<std::collections::HashMap<String, ScopedEphemeralSlot>>>,
        service: Arc<crate::service::ProviderService>,
    ) {
        let slots: Vec<_> = {
            let mut map = scoped_ephemeral.lock().await;
            map.drain().map(|(_, slot)| slot).collect()
        };
        for slot in slots {
            let entry = slot.lock().await.take();
            if let Some(entry) = entry {
                if let Err(error) = teardown_scoped_entry(entry, &service, None).await {
                    tracing::warn!(
                        error = %error,
                        "failed to clean scoped_ephemeral scratch workspace on shutdown"
                    );
                }
            }
        }
    }
}
