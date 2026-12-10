use agent_client_protocol::schema::v1::InitializeResponse;
use serde_json::json;

use super::*;

fn response(agent_capabilities: serde_json::Value) -> InitializeResponse {
    serde_json::from_value(json!({
        "protocolVersion": 1,
        "agentCapabilities": agent_capabilities,
        "authMethods": [{ "type": "agent", "id": "oauth", "name": "OAuth" }],
        "agentInfo": { "name": "opencode", "version": "0.9.3" }
    }))
    .expect("initialize response")
}

#[test]
fn declared_session_delete_unlocks_traceless_execution() {
    let negotiated = response(json!({
        "loadSession": false,
        "sessionCapabilities": { "resume": {}, "close": {}, "delete": {} }
    }));
    let capabilities = capabilities_from_handshake(&negotiated.agent_capabilities);

    assert!(capabilities.supports_native_session_delete);
    assert!(
        capabilities.supports_ephemeral_session,
        "an agent that can delete the session can run a traceless single turn"
    );
    assert!(capabilities.supports_native_resume);
}

#[test]
fn absent_session_delete_never_reads_as_traceless() {
    let negotiated = response(json!({
        "loadSession": true,
        "sessionCapabilities": { "resume": {} }
    }));
    let capabilities = capabilities_from_handshake(&negotiated.agent_capabilities);

    assert!(!capabilities.supports_native_session_delete);
    assert!(!capabilities.supports_ephemeral_session);
    assert!(
        capabilities.supports_native_resume,
        "`session/load` also reaches a resumed session"
    );
    assert!(!capabilities.supports_native_session_list);
}

#[test]
fn multimodal_prompt_capabilities_come_from_the_handshake() {
    let negotiated = response(json!({
        "promptCapabilities": { "image": true, "audio": false, "embeddedContext": true }
    }));
    let capabilities = capabilities_from_handshake(&negotiated.agent_capabilities);

    assert!(capabilities.supports_image_input);
    assert!(!capabilities.supports_audio_input);
    assert!(capabilities.supports_embedded_context);
}

#[test]
fn an_empty_handshake_denies_every_optional_capability() {
    let negotiated = response(json!({}));
    let capabilities = capabilities_from_handshake(&negotiated.agent_capabilities);

    assert!(!capabilities.supports_ephemeral_session);
    assert!(!capabilities.supports_native_session_delete);
    assert!(!capabilities.supports_native_resume);
    assert!(!capabilities.supports_native_session_list);
    assert!(!capabilities.supports_native_fork);
    assert!(!capabilities.supports_image_input);
    assert!(!capabilities.supports_audio_input);
    assert!(!capabilities.supports_embedded_context);
    // Client-side protocol guarantees stay true for any conformant agent.
    assert!(capabilities.supports_streaming);
    assert!(capabilities.supports_text_generation);
    assert!(capabilities.supports_mcp_tools);
}

#[test]
fn handshake_probe_carries_version_and_auth_method() {
    let negotiated = response(json!({ "sessionCapabilities": { "delete": {} } }));
    let probe = handshake_probe(&negotiated);

    assert_eq!(probe.probed_version.as_deref(), Some("0.9.3"));
    assert_eq!(probe.auth_method.as_deref(), Some("oauth"));
    assert!(probe.capabilities.supports_ephemeral_session);
}

#[test]
fn missing_agent_info_yields_no_probed_version() {
    let negotiated: InitializeResponse = serde_json::from_value(json!({
        "protocolVersion": 1,
        "agentCapabilities": {}
    }))
    .expect("initialize response");

    assert_eq!(probed_version(&negotiated), None);
    assert_eq!(auth_method(&negotiated), None);
}

#[test]
fn session_list_is_reported_only_when_declared() {
    let negotiated = response(json!({
        "sessionCapabilities": { "list": {} }
    }));
    assert!(
        capabilities_from_handshake(&negotiated.agent_capabilities).supports_native_session_list
    );
}

#[test]
fn session_fork_is_read_from_the_handshake() {
    let negotiated = response(json!({
        "sessionCapabilities": { "resume": {}, "fork": {} }
    }));
    assert!(capabilities_from_handshake(&negotiated.agent_capabilities).supports_native_fork);
}

#[test]
fn an_absent_or_null_fork_is_not_support() {
    for session in [json!({ "resume": {} }), json!({ "fork": null })] {
        let negotiated = response(json!({ "sessionCapabilities": session }));
        assert!(!capabilities_from_handshake(&negotiated.agent_capabilities).supports_native_fork);
    }
}

#[test]
fn a_handshake_projection_is_marked_confirmed() {
    let negotiated = response(json!({ "sessionCapabilities": { "delete": {} } }));
    assert_eq!(
        capabilities_from_handshake(&negotiated.agent_capabilities).probe_state,
        agent_contracts::CapabilityProbeState::Confirmed
    );
}
