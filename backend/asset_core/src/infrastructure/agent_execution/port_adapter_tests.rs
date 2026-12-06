use agent_contracts::{
    AgentExecutionMode, AgentExecutionPortError, AgentExecutionPurpose, AgentExecutionRequest,
    AgentExecutionTarget, ExecutionCancellation, ModelDescriptor, ProviderError, ProviderEvent,
    ProviderInstanceId, ThreadId, TurnId, TurnTerminalStatus,
};

use super::*;
use crate::backend::{
    domain::agents::AgentId,
    infrastructure::agent_execution::{
        event_bridge::map_session_event_to_provider_event, SessionEvent, SessionEventDelivery,
        SessionEventIdentity, SessionEventKind, SessionProcessingState,
    },
};

#[tokio::test]
async fn unconfigured_execution_port_reports_unavailable_and_empty_targets() {
    let port = unconfigured_execution_port();
    assert!(port.list_available_targets().is_empty());

    let target = AgentExecutionTarget::for_legacy_agent("opencode");
    let availability = port.check_availability_cached(&target);
    assert!(!availability.available);
    assert_eq!(
        availability.error_code.as_deref(),
        Some("execution_port_unconfigured")
    );

    let model_err = port
        .discover_models(&target)
        .await
        .expect_err("unconfigured port rejects model discovery");
    assert!(matches!(
        model_err,
        AgentExecutionPortError::AgentNotFound { .. }
    ));

    let exec_err = port
        .execute(AgentExecutionRequest {
            execution_id: "exec-unconfigured".to_string(),
            target,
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
        .expect_err("unconfigured port rejects execution");
    assert!(matches!(
        exec_err,
        AgentExecutionPortError::AgentNotFound { .. }
    ));

    let agent_id = AgentId::parse("opencode").expect("valid");
    let roundtrip = ai_error_from_port(
        AgentExecutionPortError::Provider(ProviderError::usage_limit(None, "quota exceeded")),
        &agent_id,
    );
    assert!(roundtrip.to_view().message.contains("quota exceeded"));
    let _ = ProviderInstanceId::parse("opencode").expect("valid instance id");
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
