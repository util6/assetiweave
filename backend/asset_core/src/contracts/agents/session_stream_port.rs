//! Narrow cross-slice port keeping `memory` free of any `agent_engine` dependency (ADR-0029).
//!
//! `asset_service` adapts `agent_engine`'s `AgentsRuntime` session-stream registry
//! to [`MemoryAgentSessionPort`] at composition time; `memory` unit tests inject
//! [`noop_memory_agent_session_port`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_contracts::{
    AgentExecutionObserver, AgentExecutionPhase, AgentSessionRef, ProviderEvent,
};

/// Owned descriptor used by `memory` when opening a session progress stream.
#[derive(Debug, Clone)]
pub struct MemoryAgentSessionSpec {
    pub scope: String,
    pub job_id: String,
    pub task_id: Option<String>,
    pub agent_id: String,
    pub display_name: Option<String>,
    pub model: Option<String>,
    pub prompt_summary: String,
    pub custom_session_ref: Option<AgentSessionRef>,
    pub persistent: bool,
}

/// Active session-stream handle controlled by `memory` without naming `AgentsRuntime`.
pub trait ActiveMemorySessionHandle: Send + Sync {
    fn session_ref(&self) -> &AgentSessionRef;

    fn observer(&self) -> Arc<dyn AgentExecutionObserver>;

    fn elapsed_since_active(&self) -> Duration;

    fn finish_succeeded(&self);

    fn finish_cancelled(&self);

    fn finish_failed(&self, code: &str, message: &str, retryable: bool);
}

/// Factory port for starting progress-tracked memory agent sessions.
pub trait MemoryAgentSessionPort: Send + Sync {
    fn start_session(&self, spec: MemoryAgentSessionSpec) -> Arc<dyn ActiveMemorySessionHandle>;
}

struct NoopExecutionObserver;

impl AgentExecutionObserver for NoopExecutionObserver {
    fn on_phase(&self, _phase: AgentExecutionPhase) {}

    fn on_event(&self, _event: &ProviderEvent) {}
}

struct NoopMemorySessionHandle {
    session_ref: AgentSessionRef,
    started_at: Instant,
}

impl ActiveMemorySessionHandle for NoopMemorySessionHandle {
    fn session_ref(&self) -> &AgentSessionRef {
        &self.session_ref
    }

    fn observer(&self) -> Arc<dyn AgentExecutionObserver> {
        Arc::new(NoopExecutionObserver)
    }

    fn elapsed_since_active(&self) -> Duration {
        self.started_at.elapsed()
    }

    fn finish_succeeded(&self) {}

    fn finish_cancelled(&self) {}

    fn finish_failed(&self, _code: &str, _message: &str, _retryable: bool) {}
}

/// No-op [`MemoryAgentSessionPort`] used in unit tests without `agent_engine`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopMemoryAgentSessionPort;

impl MemoryAgentSessionPort for NoopMemoryAgentSessionPort {
    fn start_session(&self, spec: MemoryAgentSessionSpec) -> Arc<dyn ActiveMemorySessionHandle> {
        let session_ref = spec.custom_session_ref.unwrap_or_else(|| AgentSessionRef {
            schema_version: 1,
            value: format!(
                "agent-session://{}-memory/{}",
                spec.scope,
                uuid::Uuid::new_v4()
            ),
        });
        Arc::new(NoopMemorySessionHandle {
            session_ref,
            started_at: Instant::now(),
        })
    }
}

/// Builds a no-op [`MemoryAgentSessionPort`] backed only by `agent_contracts`.
pub fn noop_memory_agent_session_port() -> Arc<dyn MemoryAgentSessionPort> {
    Arc::new(NoopMemoryAgentSessionPort)
}
