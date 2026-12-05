use std::{sync::Arc, time::Duration};

use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionCleanup, AgentExecutionLimits, AgentExecutionMode,
    AgentExecutionObserver, AgentExecutionPhase, AgentExecutionPort, AgentExecutionPortError,
    AgentExecutionRequest, AgentExecutionResponse, AgentExecutionTarget, AgentRecallToolScope,
    AgentTargetSummary, ModelDescriptor, ProviderEvent, ProviderInstanceId,
};
use async_trait::async_trait;

use crate::backend::domain::agents::{AgentId, AgentProtocol};

use super::event_bridge::{
    map_provider_event_to_session_event, map_session_event_to_provider_event,
};
use super::port_mapping::{
    ai_error_from_port, map_ai_phase_to_port, map_ai_purpose, map_port_phase_to_ai,
    map_port_purpose, port_error_from_ai, port_error_from_probe, unavailable_snapshot,
};
use super::{
    AgentAvailability, AgentConnectionResult, AgentExecutionRuntime, AgentSessionMode,
    AiExecutionCancellation, AiExecutionCleanupReport, AiExecutionError, AiExecutionLimits,
    AiExecutionPhase, AiExecutionProgressSink, AiExecutionRequest, AiExecutionResult,
    AiRecallTools, SessionCleanupStatus, SessionEvent,
};

struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

/// Transitional adapter bridging `agent_contracts::AgentExecutionPort` onto the legacy
/// `AgentExecutionRuntime` until Wave 2 switches `AppRuntime` onto `ProviderRegistry`.
pub struct LegacyAgentExecutionPort {
    runtime: Arc<dyn AgentExecutionRuntime>,
}

impl LegacyAgentExecutionPort {
    /// Wraps an existing `AgentExecutionRuntime` behind [`AgentExecutionPort`].
    pub fn new(runtime: Arc<dyn AgentExecutionRuntime>) -> Self {
        Self { runtime }
    }
}

/// Creates a boxed [`AgentExecutionPort`] backed by a legacy `AgentExecutionRuntime`.
pub fn execution_port_from_runtime(
    runtime: Arc<dyn AgentExecutionRuntime>,
) -> Arc<dyn AgentExecutionPort> {
    Arc::new(LegacyAgentExecutionPort::new(runtime))
}

#[async_trait]
impl AgentExecutionPort for LegacyAgentExecutionPort {
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        request.validate()?;
        let target_raw = request.target.preferred_target_id().ok_or_else(|| {
            AgentExecutionPortError::InvalidRequest {
                message: "execution target requires provider_instance_id or legacy_agent_id"
                    .to_string(),
            }
        })?;
        let agent_id = AgentId::parse(target_raw).map_err(|error| {
            AgentExecutionPortError::InvalidRequest {
                message: error.to_string(),
            }
        })?;

        let (session_mode, execution_context_key, replay, restore_only) = match request.mode {
            AgentExecutionMode::OneShot => (AgentSessionMode::OneShot, None, false, false),
            AgentExecutionMode::Persistent {
                context_key,
                replay,
                restore_only,
            } => (
                AgentSessionMode::Persistent,
                Some(context_key),
                replay,
                restore_only,
            ),
        };

        let cancellation = AiExecutionCancellation::default();
        let _cancel_guard = bridge_port_cancellation(&request.cancellation, &cancellation);

        let progress: Option<Arc<dyn AiExecutionProgressSink>> = request.observer.map(|observer| {
            Arc::new(ObserverAsProgressSink {
                execution_id: request.execution_id.clone(),
                observer,
            }) as Arc<dyn AiExecutionProgressSink>
        });

        let ai_request = AiExecutionRequest {
            execution_id: request.execution_id,
            agent_id,
            purpose: map_port_purpose(request.purpose),
            session_mode,
            prompt: request.prompt,
            model: request.target.model.clone(),
            limits: AiExecutionLimits {
                total_timeout: Duration::from_millis(request.limits.total_timeout_ms),
                text_bytes: request.limits.text_bytes,
                ..AiExecutionLimits::default()
            },
            cancellation,
            progress,
            tenant_id: request.tenant_id,
            execution_context_key,
            binding: None,
            replay,
            restore_only,
            recall_tools: request.recall_tools.map(|scope| AiRecallTools {
                tenant_id: scope.tenant_id,
                recall_session_id: scope.recall_session_id,
                database_path: scope.database_path,
            }),
            account: None,
        };

        let result = self
            .runtime
            .execute(ai_request)
            .await
            .map_err(port_error_from_ai)?;
        let resolved_agent_id = result.agent_id.to_string();
        let resolved_instance_id = ProviderInstanceId::parse(&resolved_agent_id)
            .ok()
            .or(request.target.provider_instance_id);

        Ok(AgentExecutionResponse {
            text: result.text,
            resolved_instance_id,
            resolved_agent_id,
            protocol: result.protocol.as_str().to_string(),
            requested_model: result.requested_model,
            elapsed_ms: result.elapsed_ms,
            replay_text: result.replay_text,
            usage: None,
        })
    }

    fn check_availability_cached(
        &self,
        target: &AgentExecutionTarget,
    ) -> AgentAvailabilitySnapshot {
        let Some(raw) = target.preferred_target_id() else {
            return unavailable_snapshot("", "invalid_request", "missing target agent id");
        };
        let Ok(agent_id) = AgentId::parse(raw) else {
            return unavailable_snapshot(raw, "invalid_request", "invalid target agent id");
        };
        let availability: AgentAvailability = self.runtime.check_availability(&agent_id);
        AgentAvailabilitySnapshot {
            target_id: agent_id.to_string(),
            available: availability.available,
            installed: availability.installed,
            connected: availability.available,
            version: availability.version,
            error_code: availability
                .error
                .as_ref()
                .map(|error| error.code().to_string()),
            error: availability.error.map(|error| error.to_string()),
        }
    }

    fn discover_models_cached(
        &self,
        target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        let raw = target.preferred_target_id().ok_or_else(|| {
            AgentExecutionPortError::InvalidRequest {
                message: "missing target agent id".to_string(),
            }
        })?;
        let agent_id =
            AgentId::parse(raw).map_err(|error| AgentExecutionPortError::InvalidRequest {
                message: error.to_string(),
            })?;
        match self
            .runtime
            .discover_models(&agent_id, Duration::from_secs(20))
        {
            Ok(bytes) => Ok(parse_model_descriptors_from_bytes(&bytes)),
            Err(probe_error) => Err(port_error_from_probe(probe_error)),
        }
    }

    async fn check_connection(&self, target: &AgentExecutionTarget) -> AgentAvailabilitySnapshot {
        let Some(raw) = target.preferred_target_id() else {
            return unavailable_snapshot("", "invalid_request", "missing target agent id");
        };
        let Ok(agent_id) = AgentId::parse(raw) else {
            return unavailable_snapshot(raw, "invalid_request", "invalid target agent id");
        };
        let conn: AgentConnectionResult = self.runtime.check_agent_connection(&agent_id).await;
        AgentAvailabilitySnapshot {
            target_id: conn.agent_id,
            available: conn.available,
            installed: conn.installed,
            connected: conn.connected,
            version: conn.version,
            error_code: conn.error_code,
            error: conn.error,
        }
    }

    async fn discover_models(
        &self,
        target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        let raw = target.preferred_target_id().ok_or_else(|| {
            AgentExecutionPortError::InvalidRequest {
                message: "missing target agent id".to_string(),
            }
        })?;
        let agent_id =
            AgentId::parse(raw).map_err(|error| AgentExecutionPortError::InvalidRequest {
                message: error.to_string(),
            })?;
        let res = self.runtime.discover_agent_models(&agent_id).await;
        if !res.available {
            let code = res
                .error_code
                .unwrap_or_else(|| "model_discovery_failed".to_string());
            let message = res
                .error
                .unwrap_or_else(|| "agent model discovery failed".to_string());
            if code == "agent_not_found" {
                return Err(AgentExecutionPortError::AgentNotFound {
                    target: agent_id.to_string(),
                });
            }
            return Err(AgentExecutionPortError::ExecutionFailed {
                code,
                message,
                retryable: true,
            });
        }
        Ok(res
            .models
            .into_iter()
            .map(|item| ModelDescriptor {
                short_name: None,
                sub_provider: None,
                aliases: Vec::new(),
                badge: item.description,
                is_custom: false,
                is_default: res.current_model_id.as_deref() == Some(item.id.as_str()),
                is_legacy: false,
                supports_text_generation: true,
                context_window: None,
                option_descriptors: Vec::new(),
                slug: item.id,
                name: item.label,
            })
            .collect())
    }

    fn list_available_targets(&self) -> Vec<AgentTargetSummary> {
        self.runtime
            .list_agent_catalog()
            .into_iter()
            .map(|entry| AgentTargetSummary {
                provider_instance_id: ProviderInstanceId::parse(&entry.id).ok(),
                target_id: entry.id,
                display_name: entry.display_name,
                available: true,
            })
            .collect()
    }

    fn cancel_all(&self) {
        self.runtime.cancel_all();
    }
}

/// Parses newline-delimited CLI model output into sorted, deduplicated [`ModelDescriptor`] items.
pub fn parse_model_descriptors_from_bytes(bytes: &[u8]) -> Vec<ModelDescriptor> {
    let mut models = String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| !line.starts_with("opencode models"))
        .map(str::to_string)
        .collect::<Vec<_>>();
    models.sort();
    models.dedup();
    models.truncate(500);
    models
        .into_iter()
        .map(|slug| ModelDescriptor::simple(slug.clone(), slug))
        .collect()
}

/// Executes a legacy [`AiExecutionRequest`] through an [`AgentExecutionPort`] so callers such as
/// desktop background tasks keep their existing error and result contracts during migration.
pub async fn execute_legacy_compat_via_port(
    port: &dyn AgentExecutionPort,
    request: AiExecutionRequest,
) -> Result<AiExecutionResult, AiExecutionError> {
    let fallback_agent_id = request.agent_id.clone();
    let port_cancel = agent_contracts::ExecutionCancellation::new();
    let _cancel_guard = bridge_ai_cancellation(&request.cancellation, &port_cancel);
    let observer = observer_from_progress_sink(request.execution_id.clone(), request.progress);
    let mode = match request.session_mode {
        AgentSessionMode::OneShot => AgentExecutionMode::OneShot,
        AgentSessionMode::Persistent => AgentExecutionMode::Persistent {
            context_key: request.execution_context_key.unwrap_or_default(),
            replay: request.replay,
            restore_only: request.restore_only,
        },
    };
    let port_request = AgentExecutionRequest {
        execution_id: request.execution_id,
        target: AgentExecutionTarget::for_legacy_agent(fallback_agent_id.as_str())
            .with_model(request.model),
        purpose: map_ai_purpose(request.purpose),
        mode,
        prompt: request.prompt,
        tenant_id: request.tenant_id,
        limits: AgentExecutionLimits {
            total_timeout_ms: request
                .limits
                .total_timeout
                .as_millis()
                .min(u128::from(u64::MAX)) as u64,
            text_bytes: request.limits.text_bytes,
        },
        recall_tools: request.recall_tools.map(|scope| AgentRecallToolScope {
            tenant_id: scope.tenant_id,
            recall_session_id: scope.recall_session_id,
            database_path: scope.database_path,
        }),
        cancellation: port_cancel,
        observer,
    };

    let response = port
        .execute(port_request)
        .await
        .map_err(|err| ai_error_from_port(err, &fallback_agent_id))?;

    let agent_id = AgentId::parse(&response.resolved_agent_id).unwrap_or(fallback_agent_id);
    Ok(AiExecutionResult {
        text: response.text,
        agent_id,
        protocol: AgentProtocol::Acp,
        requested_model: response.requested_model,
        elapsed_ms: response.elapsed_ms,
        persistent_binding: None,
        replay_text: response.replay_text,
        session_cleanup: SessionCleanupStatus::Skipped,
    })
}

/// Wraps a legacy [`AiExecutionProgressSink`] as an [`AgentExecutionObserver`].
pub struct ProgressSinkAsObserver {
    execution_id: String,
    sink: Arc<dyn AiExecutionProgressSink>,
}

/// Builds an [`AgentExecutionObserver`] from an optional legacy progress sink.
pub fn observer_from_progress_sink(
    execution_id: String,
    sink: Option<Arc<dyn AiExecutionProgressSink>>,
) -> Option<Arc<dyn AgentExecutionObserver>> {
    sink.map(|sink| Arc::new(ProgressSinkAsObserver { execution_id, sink }) as _)
}

impl AgentExecutionObserver for ProgressSinkAsObserver {
    fn on_phase(&self, phase: AgentExecutionPhase) {
        self.sink.set_phase(map_port_phase_to_ai(phase));
    }

    fn on_event(&self, event: &ProviderEvent) {
        if let Some(session_event) = map_provider_event_to_session_event(&self.execution_id, event)
        {
            self.sink.emit_session_event(session_event);
        }
    }

    fn on_cleanup(&self, cleanup: AgentExecutionCleanup) {
        self.sink.set_cleanup_report(AiExecutionCleanupReport {
            process_reaped: cleanup.process_reaped,
            workspace_removed: cleanup.workspace_removed,
            failure_count: cleanup.failure_count,
            session_closed: cleanup.session_closed,
            session_deleted: cleanup.session_deleted,
            session_delete_method: None,
        });
    }
}

struct ObserverAsProgressSink {
    execution_id: String,
    observer: Arc<dyn AgentExecutionObserver>,
}

impl AiExecutionProgressSink for ObserverAsProgressSink {
    fn set_phase(&self, phase: AiExecutionPhase) {
        self.observer.on_phase(map_ai_phase_to_port(phase));
    }

    fn emit_session_event(&self, event: SessionEvent) {
        if let Some(provider_event) =
            map_session_event_to_provider_event(&self.execution_id, &event)
        {
            self.observer.on_event(&provider_event);
        }
    }

    fn set_cleanup_report(&self, report: AiExecutionCleanupReport) {
        self.observer.on_cleanup(AgentExecutionCleanup {
            process_reaped: report.process_reaped,
            workspace_removed: report.workspace_removed,
            failure_count: report.failure_count,
            session_closed: report.session_closed,
            session_deleted: report.session_deleted,
        });
    }
}

fn bridge_port_cancellation(
    port_cancel: &agent_contracts::ExecutionCancellation,
    ai_cancel: &AiExecutionCancellation,
) -> Option<AbortOnDrop> {
    if port_cancel.is_cancelled() {
        ai_cancel.cancel();
        return None;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return None;
    };
    let port_cancel = port_cancel.clone();
    let ai_cancel = ai_cancel.clone();
    Some(AbortOnDrop(Some(handle.spawn(async move {
        port_cancel.cancelled().await;
        ai_cancel.cancel();
    }))))
}

fn bridge_ai_cancellation(
    ai_cancel: &AiExecutionCancellation,
    port_cancel: &agent_contracts::ExecutionCancellation,
) -> Option<AbortOnDrop> {
    if ai_cancel.is_cancelled() {
        port_cancel.cancel();
        return None;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return None;
    };
    let ai_cancel = ai_cancel.clone();
    let port_cancel = port_cancel.clone();
    Some(AbortOnDrop(Some(handle.spawn(async move {
        ai_cancel.cancelled().await;
        port_cancel.cancel();
    }))))
}

#[cfg(test)]
#[path = "port_adapter_tests.rs"]
mod tests;
