//! Default execution-port seam used before a composition root wires the
//! provider control plane. Depends only on `agent_contracts` (ADR-0029).

use std::sync::Arc;

use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, AgentExecutionTarget, AgentTargetSummary, ModelDescriptor,
};
use async_trait::async_trait;

/// Default [`AgentExecutionPort`] installed before a composition root wires the
/// provider control plane or injects a test double.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnconfiguredExecutionPort;

/// Builds the default [`AgentExecutionPort`] used prior to control-plane binding.
pub fn unconfigured_execution_port() -> Arc<dyn AgentExecutionPort> {
    Arc::new(UnconfiguredExecutionPort)
}

fn unavailable_snapshot(target_id: &str, code: &str, message: &str) -> AgentAvailabilitySnapshot {
    AgentAvailabilitySnapshot {
        target_id: target_id.to_string(),
        available: false,
        installed: false,
        connected: false,
        version: None,
        error_code: Some(code.to_string()),
        error: Some(message.to_string()),
    }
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

#[cfg(test)]
#[path = "execution_tests.rs"]
mod tests;
