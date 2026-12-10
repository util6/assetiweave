use std::sync::Arc;

use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionCleanup, AgentExecutionLimits, AgentExecutionMode,
    AgentExecutionObserver, AgentExecutionPhase, AgentExecutionPort, AgentExecutionPortError,
    AgentExecutionRequest, AgentExecutionResponse, AgentExecutionTarget, AgentRecallToolScope,
    AgentTargetSummary, ModelDescriptor, ProviderEvent,
};
use async_trait::async_trait;

use crate::backend::domain::agents::{AgentId, AgentProtocol};

use super::event_bridge::map_provider_event_to_session_event;
use super::port_mapping::{
    ai_error_from_port, map_ai_purpose, map_port_phase_to_ai, unavailable_snapshot,
};
use super::{
    AgentSessionMode, AiExecutionCancellation, AiExecutionCleanupReport, AiExecutionError,
    AiExecutionProgressSink, AiExecutionRequest, AiExecutionResult, SessionCleanupStatus,
};

struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

/// Default [`AgentExecutionPort`] installed before a composition root wires the
/// provider control plane (`AssetCoreExecutionBridge`) or injects a test double.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnconfiguredExecutionPort;

/// Builds the default [`AgentExecutionPort`] used prior to control-plane binding.
pub fn unconfigured_execution_port() -> Arc<dyn AgentExecutionPort> {
    Arc::new(UnconfiguredExecutionPort)
}

#[async_trait]
impl AgentExecutionPort for UnconfiguredExecutionPort {
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        let target = request
            .target
            .preferred_target_id()
            .unwrap_or_default()
            .to_string();
        Err(AgentExecutionPortError::AgentNotFound { target })
    }

    fn check_availability_cached(
        &self,
        target: &AgentExecutionTarget,
    ) -> AgentAvailabilitySnapshot {
        let target_id = target.preferred_target_id().unwrap_or_default();
        unavailable_snapshot(
            target_id,
            "execution_port_unconfigured",
            "provider control plane execution port is not configured",
        )
    }

    async fn check_connection(&self, target: &AgentExecutionTarget) -> AgentAvailabilitySnapshot {
        self.check_availability_cached(target)
    }

    async fn discover_models(
        &self,
        target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        let target_id = target.preferred_target_id().unwrap_or_default().to_string();
        Err(AgentExecutionPortError::AgentNotFound { target: target_id })
    }

    fn list_available_targets(&self) -> Vec<AgentTargetSummary> {
        Vec::new()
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

/// Executes a bound [`AiExecutionRequest`] through an [`AgentExecutionPort`].
///
/// The target is addressed by `provider_instance_id` **only**: `legacy_agent_id` is left
/// unset so the execution bridge has no legacy/driver fallback to reach for. A caller that
/// passes an id the control plane does not know gets `agent_not_found`, never a different
/// instance (#407).
pub async fn execute_bound_via_port(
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
        target: AgentExecutionTarget::for_instance(
            agent_contracts::ProviderInstanceId::parse(fallback_agent_id.as_str()).map_err(
                |error| AiExecutionError::Output {
                    message: format!("invalid bound instance id: {error}"),
                },
            )?,
        )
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
