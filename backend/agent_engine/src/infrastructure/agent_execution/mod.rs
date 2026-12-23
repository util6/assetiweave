pub use super::*;
pub use agent_contracts::AgentExecutionPort;
pub mod event_bridge;
pub mod port_adapter;
pub mod port_mapping;
pub use event_bridge::{map_provider_event_to_session_event, map_session_event_to_provider_event};
pub use port_adapter::{
    execute_bound_via_port, observer_from_progress_sink, parse_model_descriptors_from_bytes,
    ProgressSinkAsObserver,
};
pub use port_mapping::{ai_error_from_port, port_error_from_ai};

pub async fn execute_agent(
    runtime: std::sync::Arc<dyn AgentExecutionRuntime>,
    request: AiExecutionRequest,
) -> Result<AiExecutionResult, AiExecutionError> {
    runtime.execute(request).await
}

pub async fn check_agent_connection(
    runtime: std::sync::Arc<dyn AgentExecutionRuntime>,
    agent_id: crate::domain::AgentId,
    mode: crate::domain::AgentConnectionCheckMode,
) -> AgentConnectionResult {
    if matches!(mode, crate::domain::AgentConnectionCheckMode::Installation) {
        return runtime.check_agent_installation(&agent_id);
    }
    runtime.check_agent_connection(&agent_id).await
}

pub async fn discover_agent_models(
    runtime: std::sync::Arc<dyn AgentExecutionRuntime>,
    agent_id: crate::domain::AgentId,
) -> AgentModelsResult {
    runtime.discover_agent_models(&agent_id).await
}

#[cfg(test)]
#[path = "agent_execution_tests.rs"]
mod tests;
