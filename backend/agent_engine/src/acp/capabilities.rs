//! Projection of a real ACP `initialize` response onto the control-plane capability contract.
//!
//! This is the only place allowed to turn handshake truth into [`ProviderCapabilities`].
//! It never consults a driver name or a [`agent_contracts::DriverKind`]: every optional
//! capability is read from what the agent actually advertised, so an agent that does not
//! declare `sessionCapabilities.delete` honestly reports `supports_ephemeral_session ==
//! false` instead of inheriting a static default.
//!
//! Two kinds of fields exist and they are treated differently on purpose:
//!
//! * **Agent-advertised** fields (session lifecycle, multimodal prompt inputs) come straight
//!   from `agentCapabilities`. Nothing may override them.
//! * **Client-side protocol guarantees** (streaming, permission/elicitation answering,
//!   cancellation) are properties of the ACP client we run, not of the agent. ACP mandates
//!   them, so they stay `true` for any conformant agent and are documented as such.

use agent_client_protocol::schema::v1::{AgentCapabilities, InitializeResponse};
use agent_contracts::{
    CapabilityProbe, CapabilityProbeState, PermissionMode, ProviderCapabilities,
};

/// Projects negotiated `agentCapabilities` onto the control-plane contract.
pub fn capabilities_from_handshake(negotiated: &AgentCapabilities) -> ProviderCapabilities {
    let session = &negotiated.session_capabilities;
    let prompt = &negotiated.prompt_capabilities;
    // An ACP agent can run a traceless single turn iff it can delete the session afterwards.
    let can_delete = session.delete.is_some();

    ProviderCapabilities {
        // --- client-side protocol guarantees -------------------------------
        supports_streaming: true,
        supports_reasoning_stream: true,
        supports_tool_output_stream: true,
        supports_tool_approval: true,
        supports_file_read_approval: true,
        supports_file_change_approval: true,
        supports_structured_questions: true,
        supports_text_generation: true,
        supports_agent_session: true,
        supports_interrupt: true,
        supports_mcp_tools: true,
        supports_plan_mode: true,
        emits_proposed_plan: true,
        supports_background_work_wait: true,
        supported_permission_modes: vec![PermissionMode::Supervised],
        // --- agent-advertised truth ---------------------------------------
        // `session/resume` keeps a session usable across turns without replaying history;
        // `session/load` reaches the same outcome by replaying it. Either satisfies
        // "can resume an existing native session across restarts".
        supports_native_resume: session.resume.is_some() || negotiated.load_session,
        supports_native_session_delete: can_delete,
        supports_ephemeral_session: can_delete,
        supports_native_session_list: session.list.is_some(),
        supports_image_input: prompt.image,
        supports_audio_input: prompt.audio,
        supports_embedded_context: prompt.embedded_context,
        // Requires the `unstable_session_fork` schema feature (enabled in
        // `agent_engine/Cargo.toml`): without it the field does not exist and this build
        // could not honestly answer at all.
        supports_native_fork: negotiated.session_capabilities.fork.is_some(),
        probe_state: CapabilityProbeState::Confirmed,
        ..ProviderCapabilities::default()
    }
}

/// Returns the runtime version the agent reported in `agentInfo.version`.
pub fn probed_version(response: &InitializeResponse) -> Option<String> {
    response
        .agent_info
        .as_ref()
        .map(|info| info.version.trim().to_string())
        .filter(|version| !version.is_empty())
}

/// Returns the first authentication method the agent advertised.
pub fn auth_method(response: &InitializeResponse) -> Option<String> {
    response
        .auth_methods
        .first()
        .and_then(|method| serde_json::to_value(method).ok())
        .and_then(|value| {
            value
                .get("id")
                .and_then(|id| id.as_str())
                .map(str::to_string)
        })
        .filter(|id| !id.trim().is_empty())
}

/// Projects a full `initialize` response into a persistable capability probe.
pub fn handshake_probe(response: &InitializeResponse) -> CapabilityProbe {
    CapabilityProbe {
        capabilities: capabilities_from_handshake(&response.agent_capabilities),
        probed_version: probed_version(response),
        auth_method: auth_method(response),
    }
}

#[cfg(test)]
#[path = "capabilities_tests.rs"]
mod tests;
