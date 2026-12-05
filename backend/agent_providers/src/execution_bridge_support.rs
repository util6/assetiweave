//! Protocol-plumbing helpers for [`crate::execution_bridge`].
//!
//! These are stateless functions shared by the one-shot and persistent execution
//! paths: phase notification, session teardown, interrupt, id derivation, and the
//! mapping from contract/service errors (and thread snapshots) to bridge outputs.

use std::time::Instant;

use agent_contracts::{
    AgentExecutionCleanup, AgentExecutionObserver, AgentExecutionPhase, AgentExecutionPortError,
    ContractValidationError, InterruptTurnRequest, ProviderSession, ProviderThreadBinding,
    ProviderTurnId, ThreadId,
};

use crate::error::ProviderServiceError;

pub(crate) async fn close_session(
    session: &dyn ProviderSession,
    observer: Option<&dyn AgentExecutionObserver>,
) -> AgentExecutionCleanup {
    notify_phase(observer, AgentExecutionPhase::Closing);
    let closed = session.close().await.is_ok();
    notify_phase(observer, AgentExecutionPhase::CleaningUp);
    AgentExecutionCleanup {
        process_reaped: closed,
        workspace_removed: false,
        failure_count: usize::from(!closed),
        session_closed: Some(closed),
        session_deleted: None,
    }
}

pub(crate) async fn interrupt_if_possible(
    session: &dyn ProviderSession,
    binding: &ProviderThreadBinding,
    provider_turn_id: Option<&ProviderTurnId>,
) {
    let Some(provider_turn_id) = provider_turn_id else {
        return;
    };
    let _ = session
        .interrupt_turn(InterruptTurnRequest {
            binding: binding.clone(),
            provider_turn_id: provider_turn_id.clone(),
            request_runtime_restart: false,
        })
        .await;
}

pub(crate) fn notify_phase(
    observer: Option<&dyn AgentExecutionObserver>,
    phase: AgentExecutionPhase,
) {
    if let Some(observer) = observer {
        observer.on_phase(phase);
    }
}

pub(crate) fn thread_id_for(raw: &str) -> Result<ThreadId, AgentExecutionPortError> {
    if let Ok(id) = ThreadId::parse(raw) {
        return Ok(id);
    }
    ThreadId::parse(format!("thread-{}", uuid::Uuid::new_v4())).map_err(port_contract_error)
}

pub(crate) fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) fn snapshot_text(snapshot: &agent_contracts::ProviderThreadSnapshot) -> String {
    for message in snapshot.messages.iter().rev() {
        if let Some(text) = message_text(message) {
            return text;
        }
    }
    String::new()
}

fn message_text(value: &serde_json::Value) -> Option<String> {
    if let Some(text) = value.get("text").and_then(serde_json::Value::as_str) {
        return Some(text.to_string());
    }
    let content = value.get("content")?;
    if let Some(text) = content.as_str() {
        return Some(text.to_string());
    }
    let parts = content.as_array()?;
    let mut text = String::new();
    for part in parts {
        if let Some(chunk) = part.get("text").and_then(serde_json::Value::as_str) {
            text.push_str(chunk);
        }
    }
    (!text.is_empty()).then_some(text)
}

pub(crate) fn port_contract_error(error: ContractValidationError) -> AgentExecutionPortError {
    AgentExecutionPortError::ExecutionFailed {
        code: "invalid_request".to_string(),
        message: error.to_string(),
        retryable: false,
    }
}

pub(crate) fn port_error(error: ProviderServiceError) -> AgentExecutionPortError {
    match error {
        ProviderServiceError::Provider(error) => AgentExecutionPortError::Provider(error),
        ProviderServiceError::NotFound { id, .. } => {
            AgentExecutionPortError::AgentNotFound { target: id }
        }
        other => AgentExecutionPortError::ExecutionFailed {
            code: other.code().to_string(),
            message: other.user_message(),
            retryable: false,
        },
    }
}
