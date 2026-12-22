pub use agent_contracts::AgentExecutionPort;
pub use agent_engine::infrastructure::*;
pub mod event_bridge;
pub mod port_adapter;
pub mod port_mapping;
pub use event_bridge::{map_provider_event_to_session_event, map_session_event_to_provider_event};
pub use port_adapter::{
    execute_bound_via_port, observer_from_progress_sink, parse_model_descriptors_from_bytes,
    unconfigured_execution_port, ProgressSinkAsObserver, UnconfiguredExecutionPort,
};
pub use port_mapping::{ai_error_from_port, port_error_from_ai};

// Explicit host/env/process boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
pub fn resolve_agent_execution_workspace_root() -> std::path::PathBuf {
    if let Ok(override_dir) = std::env::var("ASSETIWEAVE_AGENT_RUNS_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return std::path::PathBuf::from(trimmed);
        }
    }
    if let Ok(assetiweave_home) = std::env::var("ASSETIWEAVE_HOME") {
        let trimmed = assetiweave_home.trim();
        if !trimmed.is_empty() {
            return std::path::PathBuf::from(trimmed).join("agent-runs");
        }
    }
    dirs::home_dir()
        .map(|home| home.join(".assetiweave").join("agent-runs"))
        .unwrap_or_else(|| std::env::temp_dir().join(".assetiweave").join("agent-runs"))
}

pub fn agent_execution_workspace_root(_db_path: &std::path::Path) -> String {
    resolve_agent_execution_workspace_root()
        .to_string_lossy()
        .to_string()
}

pub async fn execute_agent(
    runtime: std::sync::Arc<dyn AgentExecutionRuntime>,
    request: AiExecutionRequest,
) -> Result<AiExecutionResult, AiExecutionError> {
    runtime.execute(request).await
}

pub async fn check_agent_connection(
    runtime: std::sync::Arc<dyn AgentExecutionRuntime>,
    agent_id: crate::backend::domain::agents::AgentId,
    mode: crate::backend::domain::agents::AgentConnectionCheckMode,
) -> AgentConnectionResult {
    if matches!(
        mode,
        crate::backend::domain::agents::AgentConnectionCheckMode::Installation
    ) {
        return runtime.check_agent_installation(&agent_id);
    }
    runtime.check_agent_connection(&agent_id).await
}

pub async fn discover_agent_models(
    runtime: std::sync::Arc<dyn AgentExecutionRuntime>,
    agent_id: crate::backend::domain::agents::AgentId,
) -> AgentModelsResult {
    runtime.discover_agent_models(&agent_id).await
}

#[cfg(test)]
#[path = "agent_execution_tests.rs"]
mod tests;
