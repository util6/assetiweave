use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;

use agent_contracts::{AgentExecutionObserver, AgentExecutionPhase, ProviderEvent};
use agent_engine::domain::{
    AgentInfoView, AgentSessionContextView, AgentSessionRef, AgentSessionTerminalView,
};
use agent_engine::infrastructure::agent_execution::{
    map_provider_event_to_session_event, AiExecutionPhase, AiExecutionProgressSink, SessionEvent,
    SessionEventDelivery, SessionEventIdentity, SessionEventKind, SessionEventProjection,
};
use agent_engine::infrastructure::agents_runtime::AgentsRuntime;
use agent_engine::infrastructure::session_streams::{AgentSessionMetadata, SessionStreamKey};
use asset_core::contracts::agents::{
    ActiveMemorySessionHandle, MemoryAgentSessionPort, MemoryAgentSessionSpec,
};
use uuid::Uuid;

pub struct MemoryTurnProgressSink {
    projection: Arc<SessionEventProjection>,
    execution_id: String,
    sequence: Arc<AtomicU64>,
    terminal_emitted: Arc<AtomicBool>,
}

impl MemoryTurnProgressSink {
    pub fn new(projection: Arc<SessionEventProjection>, execution_id: String) -> Self {
        Self {
            projection,
            execution_id,
            sequence: Arc::new(AtomicU64::new(0)),
            terminal_emitted: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn finish_succeeded(&self) {
        if !self.terminal_emitted.swap(true, Ordering::AcqRel) {
            self.emit_control("terminal", SessionEventKind::TerminalResult { text: None });
        }
    }

    pub fn finish_cancelled(&self) {
        if !self.terminal_emitted.swap(true, Ordering::AcqRel) {
            self.emit_control("cancel", SessionEventKind::Cancel);
        }
    }

    pub fn finish_failed(&self, code: &str, retryable: bool) {
        if !self.terminal_emitted.swap(true, Ordering::AcqRel) {
            self.emit_control(
                "error",
                SessionEventKind::Error {
                    code: code.to_string(),
                    retryable,
                },
            );
        }
    }

    pub fn elapsed_since_active(&self) -> Duration {
        self.projection.elapsed_since_active()
    }

    pub fn emit_control(&self, suffix: &str, kind: SessionEventKind) {
        self.emit_session_event(SessionEvent {
            identity: SessionEventIdentity {
                session_id: self.execution_id.clone(),
                member_id: self.execution_id.clone(),
                execution_id: self.execution_id.clone(),
                turn_id: self.execution_id.clone(),
                item_id: format!("memory:{suffix}"),
                event_id: format!("memory:{}:{suffix}", self.execution_id),
            },
            sequence: 0,
            delivery: SessionEventDelivery::Live,
            kind,
            truncation: None,
        });
    }
}

impl AiExecutionProgressSink for MemoryTurnProgressSink {
    fn set_phase(&self, _phase: AiExecutionPhase) {
        self.projection.touch();
    }

    fn emit_session_event(&self, mut event: SessionEvent) {
        let observed_sequence = event.sequence;
        let mut current = self.sequence.load(Ordering::Acquire);
        let sequence = loop {
            let next = current.saturating_add(1).max(observed_sequence);
            match self
                .sequence
                .compare_exchange(current, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break next,
                Err(actual) => current = actual,
            }
        };
        event.sequence = sequence;
        event.identity.session_id = self.execution_id.clone();
        event.identity.member_id = self.execution_id.clone();
        event.identity.execution_id = self.execution_id.clone();
        event.identity.turn_id = self.execution_id.clone();
        if event.identity.item_id.trim().is_empty() {
            event.identity.item_id = format!("memory:item:{sequence}");
        }
        if event.identity.event_id.trim().is_empty() {
            event.identity.event_id = format!("memory:{}:{sequence}", self.execution_id);
        }
        event.delivery = SessionEventDelivery::Live;
        self.projection.apply(event);
    }
}

impl AgentExecutionObserver for MemoryTurnProgressSink {
    fn on_phase(&self, _phase: AgentExecutionPhase) {
        self.projection.touch();
    }

    fn on_event(&self, event: &ProviderEvent) {
        if let Some(session_event) = map_provider_event_to_session_event(&self.execution_id, event)
        {
            self.emit_session_event(session_event);
        }
    }
}

pub struct MemoryAgentSessionParams<'a> {
    pub tenant_id: &'a str,
    pub scope: &'a str, // "session" | "project" | "global" | "recall"
    pub job_id: &'a str,
    pub task_id: Option<&'a str>,
    pub agent_id: &'a str,
    pub display_name: Option<String>,
    pub model: Option<String>,
    pub prompt_summary: &'a str,
    pub custom_session_ref: Option<AgentSessionRef>,
    pub persistent: bool,
}

#[derive(Clone)]
pub struct ActiveMemoryAgentSession {
    pub session_ref: AgentSessionRef,
    pub sink: Arc<MemoryTurnProgressSink>,
    pub projection: Arc<SessionEventProjection>,
    pub key: SessionStreamKey,
}

impl ActiveMemoryAgentSession {
    pub fn start(agents: &AgentsRuntime, params: MemoryAgentSessionParams) -> Self {
        let session_ref = params
            .custom_session_ref
            .unwrap_or_else(|| AgentSessionRef {
                schema_version: 1,
                value: format!("agent-session://{}-memory/{}", params.scope, Uuid::new_v4()),
            });
        let execution_id = if params.scope == "recall" {
            format!("memory-recall-session:{}", params.job_id)
        } else {
            format!("{}-memory-job:{}", params.scope, params.job_id)
        };
        let key = SessionStreamKey {
            tenant_id: params.tenant_id.to_string(),
            scope_id: format!("{}_memory", params.scope),
            execution_id: execution_id.clone(),
        };
        let purpose = format!("{}_memory", params.scope);
        let metadata = AgentSessionMetadata {
            session_ref: session_ref.clone(),
            execution_id: key.execution_id.clone(),
            purpose,
            mode: if params.persistent {
                "persistent".to_string()
            } else {
                "oneshot".to_string()
            },
            tenant_id: Some(params.tenant_id.to_string()),
            agent: AgentInfoView {
                id: params.agent_id.to_string(),
                display_name: params.display_name,
                model: params.model,
                protocol: "builtin".to_string(),
            },
            context: AgentSessionContextView {
                memory_scope: Some(params.scope.to_string()),
                memory_job_id: Some(params.job_id.to_string()),
                task_id: params.task_id.map(str::to_string),
            },
            allow_stop: true,
        };
        let projection = agents
            .session_streams()
            .register_with_metadata(key.clone(), metadata);
        let sink = Arc::new(MemoryTurnProgressSink::new(
            projection.clone(),
            key.execution_id.clone(),
        ));
        sink.emit_control(
            "request",
            SessionEventKind::UserMessageAcknowledged {
                accepted: true,
                text: Some(params.prompt_summary.to_string()),
            },
        );
        Self {
            session_ref,
            sink,
            projection,
            key,
        }
    }

    pub fn finish_succeeded(&self, agents: &AgentsRuntime) {
        self.sink.finish_succeeded();
        agents.session_streams().mark_terminal_by_ref(
            &self.session_ref.value,
            Some(AgentSessionTerminalView {
                state: "succeeded".to_string(),
                code: None,
                message: None,
                retryable: false,
            }),
        );
    }

    pub fn finish_cancelled(&self, agents: &AgentsRuntime) {
        self.sink.finish_cancelled();
        agents.session_streams().mark_terminal_by_ref(
            &self.session_ref.value,
            Some(AgentSessionTerminalView {
                state: "canceled".to_string(),
                code: Some("canceled".to_string()),
                message: Some("任务已被取消".to_string()),
                retryable: false,
            }),
        );
    }

    pub fn finish_failed(
        &self,
        agents: &AgentsRuntime,
        code: &str,
        message: &str,
        retryable: bool,
    ) {
        self.sink.finish_failed(code, retryable);
        agents.session_streams().mark_terminal_by_ref(
            &self.session_ref.value,
            Some(AgentSessionTerminalView {
                state: "failed".to_string(),
                code: Some(code.to_string()),
                message: Some(message.to_string()),
                retryable,
            }),
        );
    }

    pub fn elapsed_since_active(&self) -> Duration {
        self.projection.elapsed_since_active()
    }
}

struct AgentsRuntimeSessionHandle {
    agents: Arc<AgentsRuntime>,
    session: ActiveMemoryAgentSession,
}

impl ActiveMemorySessionHandle for AgentsRuntimeSessionHandle {
    fn session_ref(&self) -> &AgentSessionRef {
        &self.session.session_ref
    }

    fn observer(&self) -> Arc<dyn AgentExecutionObserver> {
        self.session.sink.clone()
    }

    fn elapsed_since_active(&self) -> Duration {
        self.session.elapsed_since_active()
    }

    fn finish_succeeded(&self) {
        self.session.finish_succeeded(&self.agents);
    }

    fn finish_cancelled(&self) {
        self.session.finish_cancelled(&self.agents);
    }

    fn finish_failed(&self, code: &str, message: &str, retryable: bool) {
        self.session
            .finish_failed(&self.agents, code, message, retryable);
    }
}

/// Composition-root adapter binding `memory`'s narrow session port to `AgentsRuntime`.
pub struct AgentsRuntimeSessionPort {
    agents: Arc<AgentsRuntime>,
}

impl AgentsRuntimeSessionPort {
    pub fn new(agents: Arc<AgentsRuntime>) -> Self {
        Self { agents }
    }
}

impl MemoryAgentSessionPort for AgentsRuntimeSessionPort {
    fn start_session(&self, spec: MemoryAgentSessionSpec) -> Arc<dyn ActiveMemorySessionHandle> {
        let session = ActiveMemoryAgentSession::start(
            &self.agents,
            MemoryAgentSessionParams {
                tenant_id: "default",
                scope: &spec.scope,
                job_id: &spec.job_id,
                task_id: spec.task_id.as_deref(),
                agent_id: &spec.agent_id,
                display_name: spec.display_name,
                model: spec.model,
                prompt_summary: &spec.prompt_summary,
                custom_session_ref: spec.custom_session_ref,
                persistent: spec.persistent,
            },
        );
        Arc::new(AgentsRuntimeSessionHandle {
            agents: Arc::clone(&self.agents),
            session,
        })
    }
}
