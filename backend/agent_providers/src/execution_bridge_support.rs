//! Protocol-plumbing helpers for [`crate::execution_bridge`].
//!
//! These are stateless functions shared by the one-shot and persistent execution
//! paths: phase notification, session teardown, interrupt, id derivation, and the
//! mapping from contract/service errors (and thread snapshots) to bridge outputs.

use std::time::{Duration, Instant};

use agent_contracts::{
    AgentExecutionCleanup, AgentExecutionObserver, AgentExecutionPhase, AgentExecutionPortError,
    ContractValidationError, InterruptTurnRequest, ProviderSession, ProviderThreadBinding,
    ProviderTurnId, ThreadId,
};

use crate::error::ProviderServiceError;

/// Short deadline for each teardown step.
///
/// Teardown runs after the answer is already decided, so a wedged agent must never be allowed
/// to hold a scratch directory open: every step is bounded and a failure only degrades the
/// cleanup report.
const TEARDOWN_STEP_TIMEOUT: Duration = Duration::from_secs(3);

/// Tracks one turn's lifecycle so teardown knows whether it still has to cancel.
#[derive(Debug, Default)]
pub(crate) struct TurnTracker {
    /// Provider turn id, once the provider reported one.
    pub(crate) provider_turn_id: Option<ProviderTurnId>,
    /// True once a terminal turn event was observed.
    pub(crate) settled: bool,
}

/// Tears one session down in the only order that cannot leave a trace behind.
///
/// 1. cancel a turn that never settled (otherwise `session/delete` races an in-flight prompt);
/// 2. `session/delete`, so the agent forgets the session before its process goes away;
/// 3. close the connection;
/// 4. wait for the owned child process to actually exit — only after this may the caller
///    reclaim the scratch directory, because a live child can recreate files inside it.
pub(crate) async fn teardown_session(
    session: &dyn ProviderSession,
    binding: &ProviderThreadBinding,
    tracker: &TurnTracker,
    observer: Option<&dyn AgentExecutionObserver>,
) -> AgentExecutionCleanup {
    let mut failures = 0usize;

    if !tracker.settled {
        notify_phase(observer, AgentExecutionPhase::Cancelling);
        let cancel = tokio::time::timeout(
            TEARDOWN_STEP_TIMEOUT,
            session.interrupt_turn(InterruptTurnRequest {
                binding: binding.clone(),
                provider_turn_id: tracker
                    .provider_turn_id
                    .clone()
                    .unwrap_or_else(fallback_provider_turn_id),
                request_runtime_restart: false,
            }),
        )
        .await;
        if !matches!(cancel, Ok(Ok(()))) {
            failures += 1;
        }
    }

    notify_phase(observer, AgentExecutionPhase::Closing);
    let deleted = match tokio::time::timeout(TEARDOWN_STEP_TIMEOUT, session.delete_session()).await
    {
        Ok(Ok(deleted)) => Some(deleted),
        Ok(Err(error)) => {
            tracing::warn!(%error, "session deletion failed during teardown");
            failures += 1;
            None
        }
        Err(_) => {
            tracing::warn!("session deletion timed out during teardown");
            failures += 1;
            None
        }
    };

    let closed = match tokio::time::timeout(TEARDOWN_STEP_TIMEOUT, session.close()).await {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            tracing::warn!(%error, "session close failed during teardown");
            false
        }
        Err(_) => {
            tracing::warn!("session close timed out during teardown");
            false
        }
    };
    if !closed {
        failures += 1;
    }

    let reaped = session.wait_for_process_exit(TEARDOWN_STEP_TIMEOUT).await;
    if !reaped {
        failures += 1;
    }

    notify_phase(observer, AgentExecutionPhase::CleaningUp);
    AgentExecutionCleanup {
        process_reaped: reaped,
        workspace_removed: false,
        failure_count: failures,
        session_closed: Some(closed),
        session_deleted: deleted,
        native_session_id: binding
            .native_thread_id
            .clone()
            .or_else(|| Some(binding.provider_thread_id.as_str().to_string())),
    }
}

/// Teardown-only turn id for the rare case where a turn must be cancelled before the provider
/// ever reported one. The provider rejects an unknown id, which is the honest answer.
fn fallback_provider_turn_id() -> ProviderTurnId {
    ProviderTurnId::parse("turn-teardown").unwrap_or_else(|_| {
        ProviderTurnId::parse(format!("turn-{}", uuid::Uuid::new_v4())).expect("generated turn id")
    })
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

#[cfg(test)]
#[path = "execution_bridge_support_tests.rs"]
mod tests;
