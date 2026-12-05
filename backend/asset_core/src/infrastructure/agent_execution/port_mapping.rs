use std::{path::PathBuf, time::Duration};

use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionPhase, AgentExecutionPortError, AgentExecutionPurpose,
    ProviderError,
};

use crate::backend::domain::agents::AgentId;

use super::{AgentProbeError, AiExecutionError, AiExecutionPhase, AiExecutionPurpose};

/// Maps a legacy [`AiExecutionError`] into [`AgentExecutionPortError`] while preserving code/retryability.
pub fn port_error_from_ai(error: AiExecutionError) -> AgentExecutionPortError {
    let view = error.to_view();
    match error {
        AiExecutionError::UnsupportedSessionMode { .. }
        | AiExecutionError::InvalidContextKey
        | AiExecutionError::InvalidReplayMode
        | AiExecutionError::InvalidPrompt(_)
        | AiExecutionError::InvalidModel(_) => AgentExecutionPortError::InvalidRequest {
            message: view.message,
        },
        AiExecutionError::AgentNotFound { agent_id } => AgentExecutionPortError::AgentNotFound {
            target: agent_id.to_string(),
        },
        AiExecutionError::ResumeUnavailable => AgentExecutionPortError::ResumeUnavailable {
            message: view.message,
        },
        AiExecutionError::RecallToolsUnavailable => {
            AgentExecutionPortError::RecallToolsUnavailable {
                message: view.message,
            }
        }
        AiExecutionError::Cancelled { .. } => AgentExecutionPortError::Cancelled {
            message: view.message,
        },
        AiExecutionError::Timeout { .. } => AgentExecutionPortError::Timeout {
            message: view.message,
        },
        AiExecutionError::EmptyOutput { .. } => AgentExecutionPortError::EmptyOutput {
            message: view.message,
        },
        AiExecutionError::OutputLimit { limit } => AgentExecutionPortError::OutputLimit { limit },
        AiExecutionError::RuntimeUnavailable { .. }
        | AiExecutionError::Spawn { .. }
        | AiExecutionError::Output { .. }
        | AiExecutionError::PermissionDenied
        | AiExecutionError::ToolUseDenied
        | AiExecutionError::Protocol { .. }
        | AiExecutionError::ProtocolDetail { .. }
        | AiExecutionError::ModelSelectionFailed { .. }
        | AiExecutionError::ModelUnavailable { .. }
        | AiExecutionError::AgentExited { .. }
        | AiExecutionError::Workspace { .. }
        | AiExecutionError::CleanupFailed { .. } => AgentExecutionPortError::ExecutionFailed {
            code: view.code,
            message: view.message,
            retryable: view.retryable,
        },
    }
}

/// Maps an [`AgentExecutionPortError`] back into [`AiExecutionError`] for legacy desktop bridges.
pub fn ai_error_from_port(
    error: AgentExecutionPortError,
    fallback_agent_id: &AgentId,
) -> AiExecutionError {
    match error {
        AgentExecutionPortError::InvalidRequest { message } => {
            AiExecutionError::InvalidPrompt(message)
        }
        AgentExecutionPortError::AgentNotFound { target } => AiExecutionError::AgentNotFound {
            agent_id: AgentId::parse(&target).unwrap_or_else(|_| fallback_agent_id.clone()),
        },
        AgentExecutionPortError::ResumeUnavailable { .. } => AiExecutionError::ResumeUnavailable,
        AgentExecutionPortError::RecallToolsUnavailable { .. } => {
            AiExecutionError::RecallToolsUnavailable
        }
        AgentExecutionPortError::Cancelled { message } => AiExecutionError::Cancelled {
            program: PathBuf::from(message),
        },
        AgentExecutionPortError::Timeout { .. } => AiExecutionError::Timeout {
            program: PathBuf::from(fallback_agent_id.as_str()),
            timeout: Duration::from_secs(0),
        },
        AgentExecutionPortError::EmptyOutput { .. } => {
            AiExecutionError::EmptyOutput { program: None }
        }
        AgentExecutionPortError::OutputLimit { limit } => AiExecutionError::OutputLimit { limit },
        AgentExecutionPortError::Provider(ProviderError::RuntimeUnavailable { message }) => {
            AiExecutionError::RuntimeUnavailable {
                command_name: message,
            }
        }
        AgentExecutionPortError::Provider(other) => AiExecutionError::ProtocolDetail {
            operation: "provider",
            detail: other.to_string(),
        },
        AgentExecutionPortError::ExecutionFailed { code, message, .. } => match code.as_str() {
            "agent_unavailable" => AiExecutionError::RuntimeUnavailable {
                command_name: fallback_agent_id.to_string(),
            },
            "permission_denied" => AiExecutionError::PermissionDenied,
            "tool_use_denied" => AiExecutionError::ToolUseDenied,
            "model_unavailable" => AiExecutionError::ModelUnavailable { detail: message },
            "model_selection_failed" => AiExecutionError::ModelSelectionFailed {
                detail: Some(message),
            },
            _ => AiExecutionError::Output { message },
        },
    }
}

pub(super) fn port_error_from_probe(error: AgentProbeError) -> AgentExecutionPortError {
    match &error {
        AgentProbeError::AgentNotFound { agent_id } => AgentExecutionPortError::AgentNotFound {
            target: agent_id.to_string(),
        },
        AgentProbeError::Timeout { .. } => AgentExecutionPortError::Timeout {
            message: error.to_string(),
        },
        _ => AgentExecutionPortError::ExecutionFailed {
            code: error.code().to_string(),
            message: error.to_string(),
            retryable: false,
        },
    }
}

pub(super) fn unavailable_snapshot(
    target_id: &str,
    code: &str,
    message: &str,
) -> AgentAvailabilitySnapshot {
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

pub(super) fn map_port_purpose(purpose: AgentExecutionPurpose) -> AiExecutionPurpose {
    match purpose {
        AgentExecutionPurpose::Translation => AiExecutionPurpose::Translation,
        AgentExecutionPurpose::PromptOptimization => AiExecutionPurpose::PromptOptimization,
        AgentExecutionPurpose::SessionMemory => AiExecutionPurpose::SessionMemory,
        AgentExecutionPurpose::MemoryGeneration => AiExecutionPurpose::MemoryGeneration,
        AgentExecutionPurpose::ProjectMemory => AiExecutionPurpose::ProjectMemory,
        AgentExecutionPurpose::GlobalMemory => AiExecutionPurpose::GlobalMemory,
        AgentExecutionPurpose::Recall => AiExecutionPurpose::Recall,
        AgentExecutionPurpose::ConnectionTest => AiExecutionPurpose::ConnectionTest,
        AgentExecutionPurpose::ModelDiscovery => AiExecutionPurpose::ModelDiscovery,
    }
}

pub(super) fn map_ai_purpose(purpose: AiExecutionPurpose) -> AgentExecutionPurpose {
    match purpose {
        AiExecutionPurpose::Translation => AgentExecutionPurpose::Translation,
        AiExecutionPurpose::PromptOptimization => AgentExecutionPurpose::PromptOptimization,
        AiExecutionPurpose::SessionMemory => AgentExecutionPurpose::SessionMemory,
        AiExecutionPurpose::MemoryGeneration => AgentExecutionPurpose::MemoryGeneration,
        AiExecutionPurpose::ProjectMemory => AgentExecutionPurpose::ProjectMemory,
        AiExecutionPurpose::GlobalMemory => AgentExecutionPurpose::GlobalMemory,
        AiExecutionPurpose::Recall => AgentExecutionPurpose::Recall,
        AiExecutionPurpose::ConnectionTest => AgentExecutionPurpose::ConnectionTest,
        AiExecutionPurpose::ModelDiscovery => AgentExecutionPurpose::ModelDiscovery,
    }
}

pub(super) fn map_ai_phase_to_port(phase: AiExecutionPhase) -> AgentExecutionPhase {
    match phase {
        AiExecutionPhase::Queued => AgentExecutionPhase::Queued,
        AiExecutionPhase::Resolving => AgentExecutionPhase::Resolving,
        AiExecutionPhase::Spawning => AgentExecutionPhase::Spawning,
        AiExecutionPhase::Initializing => AgentExecutionPhase::Initializing,
        AiExecutionPhase::CreatingSession => AgentExecutionPhase::CreatingSession,
        AiExecutionPhase::Configuring => AgentExecutionPhase::Configuring,
        AiExecutionPhase::Prompting => AgentExecutionPhase::Prompting,
        AiExecutionPhase::Cancelling => AgentExecutionPhase::Cancelling,
        AiExecutionPhase::Closing => AgentExecutionPhase::Closing,
        AiExecutionPhase::CleaningUp => AgentExecutionPhase::CleaningUp,
    }
}

pub(super) fn map_port_phase_to_ai(phase: AgentExecutionPhase) -> AiExecutionPhase {
    match phase {
        AgentExecutionPhase::Queued => AiExecutionPhase::Queued,
        AgentExecutionPhase::Resolving => AiExecutionPhase::Resolving,
        AgentExecutionPhase::Spawning => AiExecutionPhase::Spawning,
        AgentExecutionPhase::Initializing => AiExecutionPhase::Initializing,
        AgentExecutionPhase::CreatingSession => AiExecutionPhase::CreatingSession,
        AgentExecutionPhase::Configuring => AiExecutionPhase::Configuring,
        AgentExecutionPhase::Prompting => AiExecutionPhase::Prompting,
        AgentExecutionPhase::Cancelling => AiExecutionPhase::Cancelling,
        AgentExecutionPhase::Closing => AiExecutionPhase::Closing,
        AgentExecutionPhase::CleaningUp => AiExecutionPhase::CleaningUp,
    }
}
