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

        let entry_handle = {
            let mut map = self.scoped_ephemeral.lock().await;
            if let Some(existing) = map.get(&scope_key).cloned() {
                existing
            } else {
                let leases = self.acquire_instance_leases(&record);
                let thread_id = thread_id_for(&scope_key)?;
                let workspace = self.resolve_workspace(&record).await?;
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
                                provider_thread_id: agent_contracts::ProviderThreadId::parse(
                                    format!("unbound-{}", uuid::Uuid::new_v4()),
                                )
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
                        return finish_with_cleanup(Err(err), ws_cleanup);
                    }
                };
                let handle = Arc::new(AsyncMutex::new(ScopedEphemeralEntry {
                    instance_id: record.config.instance_id.clone(),
                    driver: record.config.driver.clone(),
                    purpose: request.purpose,
                    session,
                    binding,
                    thread_id,
                    workspace: Some(workspace),
                    _leases: leases,
                    last_tracker: TurnTracker::default(),
                }));
                map.insert(scope_key.clone(), Arc::clone(&handle));
                handle
            }
        };

        let mut entry = entry_handle.lock().await;
        if entry.instance_id != record.config.instance_id {
            drop(entry);
            let _ = self
                .teardown_scoped_ephemeral(&scope_key, observer.as_deref())
                .await;
            return Err(AgentExecutionPortError::InvalidRequest {
                message: format!(
                    "scoped_ephemeral key '{scope_key}' is bound to a different provider instance"
                ),
            });
        }

        let mut tracker = TurnTracker::default();
        let outcome = self
            .drive_turn(
                request,
                entry.session.as_ref(),
                &entry.binding,
                entry.thread_id.clone(),
                &selection,
                true,
                &mut tracker,
                observer.as_deref(),
            )
            .await;
        entry.last_tracker = tracker;
        drop(entry);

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
                match teardown {
                    Ok(_) => Err(err),
                    Err(cleanup_err) => {
                        tracing::warn!(%cleanup_err, "scoped_ephemeral cleanup failed after error");
                        Err(err)
                    }
                }
            }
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
        let Some(entry_handle) = removed else {
            return Ok(None);
        };
        let mut entry = entry_handle.lock().await;
        let cleanup = teardown_session(
            entry.session.as_ref(),
            &entry.binding,
            &entry.last_tracker,
            observer,
        )
        .await;
        if let Some(native_id) = cleanup.native_session_id.clone() {
            self.service.emit_probe_session(ProbeSessionReceipt {
                driver: entry.driver.clone(),
                instance_id: entry.instance_id.clone(),
                native_session_id: native_id,
                origin: "internal_execution".to_string(),
                execution_purpose: Some(entry.purpose.as_str().to_string()),
                session_deleted: cleanup.session_deleted == Some(true),
                created_at: chrono::Utc::now(),
            });
        }
        let mut final_cleanup = cleanup;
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
        Ok(Some(final_cleanup))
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
                if let Some(entry_handle) = removed {
                    let mut entry = entry_handle.lock().await;
                    let cleanup = teardown_session(
                        entry.session.as_ref(),
                        &entry.binding,
                        &entry.last_tracker,
                        None,
                    )
                    .await;
                    if let Some(native_id) = cleanup.native_session_id {
                        service.emit_probe_session(ProbeSessionReceipt {
                            driver: entry.driver.clone(),
                            instance_id: entry.instance_id.clone(),
                            native_session_id: native_id,
                            origin: "internal_execution".to_string(),
                            execution_purpose: Some(entry.purpose.as_str().to_string()),
                            session_deleted: cleanup.session_deleted == Some(true),
                            created_at: chrono::Utc::now(),
                        });
                    }
                    if let Some(workspace) = entry.workspace.take() {
                        let _ = workspace.cleanup().await;
                    }
                }
            });
        }
    }

    pub(super) async fn teardown_all_scoped_in(
        scoped_ephemeral: Arc<
            AsyncMutex<std::collections::HashMap<String, Arc<AsyncMutex<ScopedEphemeralEntry>>>>,
        >,
    ) {
        let entries: Vec<_> = {
            let mut map = scoped_ephemeral.lock().await;
            map.drain().map(|(_, entry)| entry).collect()
        };
        for entry_handle in entries {
            let mut entry = entry_handle.lock().await;
            let _ = teardown_session(
                entry.session.as_ref(),
                &entry.binding,
                &entry.last_tracker,
                None,
            )
            .await;
            if let Some(workspace) = entry.workspace.take() {
                if let Err(error) = workspace.cleanup().await {
                    tracing::warn!(
                        error = %error,
                        "failed to clean scoped_ephemeral scratch workspace on shutdown"
                    );
                }
            }
        }
    }
}
