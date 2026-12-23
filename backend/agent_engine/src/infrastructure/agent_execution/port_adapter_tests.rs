use agent_contracts::{
    AgentExecutionPortError, ModelDescriptor, ProviderError, ProviderEvent, ProviderInstanceId,
    ThreadId, TurnId, TurnTerminalStatus,
};

use super::*;

use crate::domain::AgentId;
use crate::infrastructure::agent_execution::{
    event_bridge::map_session_event_to_provider_event, SessionEvent, SessionEventDelivery,
    SessionEventIdentity, SessionEventKind, SessionProcessingState,
};

#[test]
fn ai_error_from_port_preserves_provider_message() {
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

#[test]
fn parse_model_descriptors_stays_stable_and_capped() {
    let over_limit = (0..501)
        .rev()
        .map(|index| format!("model/{index:03}\n"))
        .collect::<String>();
    let parsed = parse_model_descriptors_from_bytes(over_limit.as_bytes());
    assert_eq!(parsed.len(), 500);
    assert_eq!(parsed.first().map(|d| d.slug.as_str()), Some("model/000"));
    assert_eq!(parsed.last().map(|d| d.slug.as_str()), Some("model/499"));
}
