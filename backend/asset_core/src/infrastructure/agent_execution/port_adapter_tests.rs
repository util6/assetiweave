use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use agent_contracts::{
    AgentExecutionCleanup, AgentExecutionMode, AgentExecutionObserver, AgentExecutionPhase,
    AgentExecutionPortError, AgentExecutionPurpose, AgentExecutionRequest, AgentExecutionTarget,
    AgentRecallToolScope, ExecutionCancellation, ModelDescriptor, ProviderError, ProviderEvent,
    ProviderInstanceId, ThreadId, TurnId, TurnTerminalStatus,
};

use super::*;
use crate::backend::{
    domain::agents::{AgentCatalogEntry, AgentProtocol, DeclaredAgentCapabilities},
    infrastructure::agent_execution::{
        executor::BackendFuture, AgentAvailability, AgentExecutionRuntime, AgentProbeError,
        AiExecutionCleanupReport, AiExecutionError, AiExecutionPhase, AiExecutionRequest,
        AiExecutionResult, SessionCleanupStatus, SessionEvent, SessionEventDelivery,
        SessionEventIdentity, SessionEventKind, SessionProcessingState,
    },
};

struct RecordingRuntime {
    requests: Mutex<Vec<AiExecutionRequest>>,
    emit_events: bool,
    fail_with: Mutex<Option<AiExecutionError>>,
}

impl RecordingRuntime {
    fn ok(emit_events: bool) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            emit_events,
            fail_with: Mutex::new(None),
        }
    }

    fn failing(error: AiExecutionError) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            emit_events: false,
            fail_with: Mutex::new(Some(error)),
        }
    }
}

impl AgentExecutionRuntime for RecordingRuntime {
    fn execute<'a>(&'a self, request: AiExecutionRequest) -> BackendFuture<'a> {
        let emit = self.emit_events;
        let failure = self.fail_with.lock().expect("lock").take();
        if let Some(progress) = request.progress.as_ref() {
            progress.set_phase(AiExecutionPhase::Prompting);
            if emit {
                progress.emit_session_event(SessionEvent {
                    identity: SessionEventIdentity {
                        session_id: "sess-1".to_string(),
                        member_id: "mem-1".to_string(),
                        execution_id: request.execution_id.clone(),
                        turn_id: "turn-1".to_string(),
                        item_id: "item-1".to_string(),
                        event_id: "evt-1".to_string(),
                    },
                    sequence: 1,
                    delivery: SessionEventDelivery::Live,
                    kind: SessionEventKind::AssistantTextDelta {
                        text: "hello".to_string(),
                    },
                    truncation: None,
                });
                progress.set_cleanup_report(AiExecutionCleanupReport {
                    process_reaped: true,
                    workspace_removed: false,
                    failure_count: 0,
                    session_closed: Some(true),
                    session_deleted: None,
                    session_delete_method: None,
                });
            }
        }
        let agent_id = request.agent_id.clone();
        let requested_model = request.model.clone();
        self.requests.lock().expect("lock").push(request);

        Box::pin(async move {
            if let Some(err) = failure {
                return Err(err);
            }
            Ok(AiExecutionResult {
                text: "ok-response".to_string(),
                agent_id,
                protocol: AgentProtocol::Acp,
                requested_model,
                elapsed_ms: 12,
                persistent_binding: None,
                replay_text: None,
                session_cleanup: SessionCleanupStatus::Skipped,
            })
        })
    }

    fn list_agent_catalog(&self) -> Vec<AgentCatalogEntry> {
        vec![AgentCatalogEntry {
            id: "opencode".to_string(),
            display_name: "OpenCode".to_string(),
            command: "opencode".to_string(),
            args: vec![],
            availability_command: "opencode --version".to_string(),
            protocol: "acp".to_string(),
            capabilities: DeclaredAgentCapabilities::default(),
        }]
    }

    fn check_availability(&self, _agent_id: &AgentId) -> AgentAvailability {
        AgentAvailability {
            available: true,
            installed: true,
            version: Some("1.2.3".to_string()),
            error: None,
        }
    }

    fn discover_models(
        &self,
        _agent_id: &AgentId,
        _timeout: Duration,
    ) -> Result<Vec<u8>, AgentProbeError> {
        Ok(b"opencode models\nz-model\na-model\na-model\n".to_vec())
    }
}

#[derive(Default)]
struct RecordingObserver {
    phases: Mutex<Vec<AgentExecutionPhase>>,
    events: Mutex<Vec<ProviderEvent>>,
    cleanups: Mutex<Vec<AgentExecutionCleanup>>,
}

impl AgentExecutionObserver for RecordingObserver {
    fn on_phase(&self, phase: AgentExecutionPhase) {
        self.phases.lock().expect("lock").push(phase);
    }

    fn on_event(&self, event: &ProviderEvent) {
        self.events.lock().expect("lock").push(event.clone());
    }

    fn on_cleanup(&self, cleanup: AgentExecutionCleanup) {
        self.cleanups.lock().expect("lock").push(cleanup);
    }
}

#[tokio::test]
async fn legacy_port_executes_and_forwards_events_phases_and_cleanup() {
    let runtime = Arc::new(RecordingRuntime::ok(true));
    let port = execution_port_from_runtime(runtime.clone());
    let observer = Arc::new(RecordingObserver::default());

    let request = AgentExecutionRequest {
        execution_id: "exec-1".to_string(),
        target: AgentExecutionTarget::for_legacy_agent("opencode")
            .with_model(Some("gpt-5".to_string())),
        purpose: AgentExecutionPurpose::Recall,
        mode: AgentExecutionMode::Persistent {
            context_key: "ctx-1".to_string(),
            replay: false,
            restore_only: false,
        },
        prompt: "find notes".to_string(),
        tenant_id: Some("tenant-1".to_string()),
        limits: Default::default(),
        recall_tools: Some(AgentRecallToolScope {
            tenant_id: "tenant-1".to_string(),
            recall_session_id: "rs-1".to_string(),
            database_path: "/tmp/test.db".to_string(),
        }),
        cancellation: ExecutionCancellation::new(),
        observer: Some(observer.clone()),
    };

    let response = port.execute(request).await.expect("execution succeeds");
    assert_eq!(response.text, "ok-response");
    assert_eq!(response.resolved_agent_id, "opencode");
    assert_eq!(
        response
            .resolved_instance_id
            .as_ref()
            .map(ProviderInstanceId::as_str),
        Some("opencode")
    );
    assert_eq!(response.protocol, "acp");
    assert_eq!(response.requested_model.as_deref(), Some("gpt-5"));

    let recorded = runtime.requests.lock().expect("lock");
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].execution_context_key.as_deref(), Some("ctx-1"));
    assert!(recorded[0].recall_tools.is_some());

    assert_eq!(
        *observer.phases.lock().expect("lock"),
        vec![AgentExecutionPhase::Prompting]
    );
    let events = observer.events.lock().expect("lock");
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0], ProviderEvent::TextDelta { .. }));
    let cleanups = observer.cleanups.lock().expect("lock");
    assert_eq!(cleanups.len(), 1);
    assert!(cleanups[0].process_reaped);
}

#[tokio::test]
async fn legacy_port_discovers_models_checks_availability_and_maps_errors() {
    let runtime = Arc::new(RecordingRuntime::ok(false));
    let port = execution_port_from_runtime(runtime);
    let target = AgentExecutionTarget::for_legacy_agent("opencode");

    let snap = port.check_availability_cached(&target);
    assert!(snap.available);
    assert!(snap.installed);
    assert_eq!(snap.version.as_deref(), Some("1.2.3"));

    let models = port
        .discover_models_cached(&target)
        .expect("model discovery succeeds");
    let slugs: Vec<_> = models.into_iter().map(|m| m.slug).collect();
    assert_eq!(slugs, vec!["a-model".to_string(), "z-model".to_string()]);

    let targets = port.list_available_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].target_id, "opencode");

    let failing_runtime = Arc::new(RecordingRuntime::failing(
        AiExecutionError::ResumeUnavailable,
    ));
    let failing_port = execution_port_from_runtime(failing_runtime);
    let err = failing_port
        .execute(AgentExecutionRequest {
            execution_id: "exec-2".to_string(),
            target: AgentExecutionTarget::for_legacy_agent("opencode"),
            purpose: AgentExecutionPurpose::Translation,
            mode: AgentExecutionMode::OneShot,
            prompt: "hi".to_string(),
            tenant_id: None,
            limits: Default::default(),
            recall_tools: None,
            cancellation: ExecutionCancellation::new(),
            observer: None,
        })
        .await
        .expect_err("resume failure surfaces");
    assert_eq!(err.code(), "resume_unavailable");
    assert!(matches!(
        err,
        AgentExecutionPortError::ResumeUnavailable { .. }
    ));

    let agent_id = AgentId::parse("opencode").expect("valid");
    let roundtrip = ai_error_from_port(
        AgentExecutionPortError::Provider(ProviderError::usage_limit(None, "quota exceeded")),
        &agent_id,
    );
    assert!(roundtrip.to_view().message.contains("quota exceeded"));
}

#[test]
fn event_mapping_preserves_terminal_and_streaming_variants() {
    let evt = ProviderEvent::TurnTerminal {
        thread_id: ThreadId::parse("t1").expect("id"),
        turn_id: TurnId::parse("turn1").expect("id"),
        provider_turn_id: None,
        status: TurnTerminalStatus::Completed,
        error: None,
        prompt_dropped: false,
        thread_reusable: true,
    };
    let session_evt = map_provider_event_to_session_event("exec-9", &evt).expect("mapped");
    assert!(matches!(
        session_evt.kind,
        SessionEventKind::TerminalResult { text: None }
    ));

    let started = SessionEvent {
        identity: SessionEventIdentity {
            session_id: "s1".to_string(),
            member_id: "m1".to_string(),
            execution_id: "exec-9".to_string(),
            turn_id: "turn1".to_string(),
            item_id: "item1".to_string(),
            event_id: "e1".to_string(),
        },
        sequence: 1,
        delivery: SessionEventDelivery::Live,
        kind: SessionEventKind::Processing {
            state: SessionProcessingState::Started,
        },
        truncation: None,
    };
    let provider_evt = map_session_event_to_provider_event("exec-9", &started).expect("mapped");
    assert!(matches!(provider_evt, ProviderEvent::TurnStarted { .. }));
}

#[test]
fn parse_model_descriptors_reuses_trimmed_sorted_dedup_rules() {
    let models = parse_model_descriptors_from_bytes(b"\nopencode models\n b \n a \n b \n");
    assert_eq!(
        models,
        vec![
            ModelDescriptor::simple("a", "a"),
            ModelDescriptor::simple("b", "b")
        ]
    );
}

#[allow(dead_code)]
fn _assert_future_send<F: Future + Send>(_f: F) {}
#[allow(dead_code)]
fn _assert_pin_boxed(_f: Pin<Box<dyn Future<Output = ()> + Send>>) {}
