//! AI business workload classes and the declarative capability gate.
//!
//! This module is the single source of truth for "which protocol capabilities does this
//! business need". Admission decisions read [`ProviderCapabilities`] contract fields and
//! [`CapabilityProbeState`] only — there is deliberately **no** branch on [`crate::DriverKind`]
//! or on any runtime/agent name anywhere in this file. A driver earns admission by
//! advertising capabilities, never by being the driver it is.
//!
//! Consumers:
//! - `agent_providers::execution_bridge` (#406) hard-gates before spawning a child process;
//! - the frontend「AI 业务绑定」view (#407) greys out candidates and names the missing items.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    execution_port::AgentExecutionPurpose,
    provider::{CapabilityProbeState, ProviderCapabilities},
};

/// One named protocol capability a business workload may require.
///
/// Each variant maps onto exactly one (or one documented union of) [`ProviderCapabilities`]
/// field, so `is_supported_by` is a pure projection with no hidden heuristics.
#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// One-shot application text generation.
    TextGeneration,
    /// Native stateless structured inference (no `cwd` or session lifecycle).
    StatelessInference,
    /// Stateful workspace agent session (`open_session`).
    AgentSession,
    /// Traceless single-turn execution (native ephemeral mode, or ACP `session/delete`).
    EphemeralSession,
    /// Protocol-level session deletion (`sessionCapabilities.delete`).
    NativeSessionDelete,
    /// Cross-turn session resume (`sessionCapabilities.resume`).
    NativeResume,
    /// Native session enumeration (`sessionCapabilities.list`).
    NativeSessionList,
    /// Native session forking.
    NativeFork,
    /// Host-injected MCP tool servers.
    McpTools,
    /// Structured questions / elicitation back to the client.
    StructuredQuestions,
    /// Interactive permission approval channel (tool / file read / file change).
    PermissionApproval,
    /// Plan interaction mode.
    PlanMode,
    /// Image content blocks as prompt context.
    ImageInput,
    /// Audio content blocks as prompt context.
    AudioInput,
    /// Embedded context / resource blocks as prompt context.
    EmbeddedContext,
    /// Dedicated native system instruction channel.
    NativeSystemInstruction,
    /// Native wire-level structured JSON output (`json_schema` / `json_object`).
    StructuredJsonOutput,
}

impl Capability {
    /// Every capability this build knows about, in declaration order.
    pub const ALL: [Capability; 17] = [
        Capability::TextGeneration,
        Capability::StatelessInference,
        Capability::AgentSession,
        Capability::EphemeralSession,
        Capability::NativeSessionDelete,
        Capability::NativeResume,
        Capability::NativeSessionList,
        Capability::NativeFork,
        Capability::McpTools,
        Capability::StructuredQuestions,
        Capability::PermissionApproval,
        Capability::PlanMode,
        Capability::ImageInput,
        Capability::AudioInput,
        Capability::EmbeddedContext,
        Capability::NativeSystemInstruction,
        Capability::StructuredJsonOutput,
    ];

    /// Stable machine-readable identifier, safe to persist and to show in diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TextGeneration => "text_generation",
            Self::StatelessInference => "stateless_inference",
            Self::AgentSession => "agent_session",
            Self::EphemeralSession => "ephemeral_session",
            Self::NativeSessionDelete => "native_session_delete",
            Self::NativeResume => "native_resume",
            Self::NativeSessionList => "native_session_list",
            Self::NativeFork => "native_fork",
            Self::McpTools => "mcp_tools",
            Self::StructuredQuestions => "structured_questions",
            Self::PermissionApproval => "permission_approval",
            Self::PlanMode => "plan_mode",
            Self::ImageInput => "image_input",
            Self::AudioInput => "audio_input",
            Self::EmbeddedContext => "embedded_context",
            Self::NativeSystemInstruction => "native_system_instruction",
            Self::StructuredJsonOutput => "structured_json_output",
        }
    }

    /// Reads the contract field(s) backing this capability. Pure, no driver branching.
    pub fn is_supported_by(self, capabilities: &ProviderCapabilities) -> bool {
        match self {
            Self::TextGeneration => capabilities.supports_text_generation,
            Self::StatelessInference => capabilities.supports_stateless_inference,
            Self::AgentSession => capabilities.supports_agent_session,
            Self::EphemeralSession => capabilities.supports_ephemeral_session,
            Self::NativeSessionDelete => capabilities.supports_native_session_delete,
            Self::NativeResume => capabilities.supports_native_resume,
            Self::NativeSessionList => capabilities.supports_native_session_list,
            Self::NativeFork => capabilities.supports_native_fork,
            Self::McpTools => capabilities.supports_mcp_tools,
            Self::StructuredQuestions => capabilities.supports_structured_questions,
            // There is no single aggregate approval flag on the contract; the union of the
            // three approval channels is the honest answer and avoids a redundant field that
            // could silently drift from its parts.
            Self::PermissionApproval => {
                capabilities.supports_tool_approval
                    || capabilities.supports_file_read_approval
                    || capabilities.supports_file_change_approval
            }
            Self::PlanMode => capabilities.supports_plan_mode,
            Self::ImageInput => capabilities.supports_image_input,
            Self::AudioInput => capabilities.supports_audio_input,
            Self::EmbeddedContext => capabilities.supports_embedded_context,
            Self::NativeSystemInstruction => capabilities.supports_native_system_instruction,
            Self::StructuredJsonOutput => capabilities.supports_native_structured_output,
        }
    }
}

/// The three AI workload classes every business purpose is classified into.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiWorkloadClass {
    /// One question, one answer, no context worth keeping (translation, prompt optimization,
    /// memory cognition extraction).
    StatelessEphemeral,
    /// Multi-turn context that must survive, plus host tools (deep recall).
    StatefulToolSession,
    /// Reserved extension class for future businesses that depend on specific protocol
    /// fields (structured questions, multimodal input, session fork). It declares its own
    /// capability combination through [`evaluate_requirements`].
    SpecializedInteractive,
}

impl AiWorkloadClass {
    /// The hard capability requirements of this class — the single source-of-truth table.
    pub const fn required_capabilities(self) -> &'static [Capability] {
        match self {
            Self::StatelessEphemeral => &[Capability::TextGeneration, Capability::EphemeralSession],
            Self::StatefulToolSession => &[
                Capability::AgentSession,
                Capability::NativeResume,
                Capability::McpTools,
            ],
            Self::SpecializedInteractive => &[],
        }
    }

    /// Every class admits only handshake-confirmed snapshots.
    ///
    /// This is intentionally uniform rather than "generic ACP instances must be probed": a
    /// capability verdict that was never observed, or that belongs to an older binary, must
    /// never unlock a business — and expressing that as a class property keeps the rule free
    /// of driver-name special cases.
    pub const fn requires_probe_confirmation(self) -> bool {
        true
    }

    /// Stable machine-readable identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StatelessEphemeral => "stateless_ephemeral",
            Self::StatefulToolSession => "stateful_tool_session",
            Self::SpecializedInteractive => "specialized_interactive",
        }
    }
}

/// Outcome of evaluating one capability requirement set against one capability snapshot.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CapabilityAdmission {
    /// True only when every requirement is met **and** the snapshot is confirmed.
    pub allowed: bool,
    /// Requirements that were evaluated, in declaration order.
    pub required: Vec<Capability>,
    /// Requirements the snapshot does not satisfy.
    pub missing: Vec<Capability>,
    /// Confirmation state the verdict was computed against.
    pub probe_state: CapabilityProbeState,
    /// True when admission was refused purely because the snapshot is not confirmed.
    ///
    /// The UI uses this to say「尚未探活确认能力」instead of listing phantom missing items.
    pub unconfirmed: bool,
}

impl CapabilityAdmission {
    /// Returns the machine-readable identifiers of the missing capabilities.
    pub fn missing_ids(&self) -> Vec<&'static str> {
        self.missing
            .iter()
            .map(|capability| capability.as_str())
            .collect()
    }
}

/// Evaluates an arbitrary declared requirement set against a capability snapshot.
///
/// This is the seam the reserved [`AiWorkloadClass::SpecializedInteractive`] class and any
/// future business use to declare its own combination without touching this file.
pub fn evaluate_requirements(
    required: &[Capability],
    capabilities: &ProviderCapabilities,
) -> CapabilityAdmission {
    let probe_state = capabilities.probe_state;
    let missing: Vec<Capability> = required
        .iter()
        .copied()
        .filter(|capability| !capability.is_supported_by(capabilities))
        .collect();
    let unconfirmed = !probe_state.is_confirmed();
    CapabilityAdmission {
        allowed: missing.is_empty() && !unconfirmed,
        required: required.to_vec(),
        missing,
        probe_state,
        unconfirmed,
    }
}

impl AgentExecutionPurpose {
    /// Classifies this purpose into one of the three AI workload classes.
    ///
    /// Control-plane pseudo-purposes (`ConnectionTest`, `ModelDiscovery`) are not AI
    /// businesses and therefore have no class; they are never capability-gated. #407 retires
    /// them as user-facing slots, which is orthogonal to this classification.
    pub const fn workload_class(self) -> Option<AiWorkloadClass> {
        match self {
            Self::Translation
            | Self::PromptOptimization
            | Self::ExternalInference
            | Self::SessionMemory
            | Self::MemoryGeneration
            | Self::ProjectMemory
            | Self::GlobalMemory => Some(AiWorkloadClass::StatelessEphemeral),
            Self::Recall => Some(AiWorkloadClass::StatefulToolSession),
            Self::ConnectionTest | Self::ModelDiscovery => None,
        }
    }

    /// The hard capability requirements of this purpose's workload class.
    pub fn required_capabilities(self) -> &'static [Capability] {
        match self.workload_class() {
            Some(class) => class.required_capabilities(),
            None => &[],
        }
    }
}

/// Evaluates the admission of one purpose against one capability snapshot.
pub fn admission_for_purpose(
    purpose: AgentExecutionPurpose,
    capabilities: &ProviderCapabilities,
) -> CapabilityAdmission {
    match purpose.workload_class() {
        // An ungated control-plane purpose is always admitted; it carries no requirements
        // and must not be blocked by an unprobed snapshot.
        None => CapabilityAdmission {
            allowed: true,
            required: Vec::new(),
            missing: Vec::new(),
            probe_state: capabilities.probe_state,
            unconfirmed: false,
        },
        Some(class) => evaluate_requirements(class.required_capabilities(), capabilities),
    }
}

/// Returns the capabilities a purpose needs that the snapshot does not provide.
///
/// The unconfirmed case reports an empty list on purpose: an unprobed snapshot has not
/// *denied* anything, so callers must consult [`CapabilityAdmission::unconfirmed`] to tell
///「尚未探活确认」apart from「实测不支持」.
pub fn missing_capabilities(
    purpose: AgentExecutionPurpose,
    capabilities: &ProviderCapabilities,
) -> Vec<Capability> {
    admission_for_purpose(purpose, capabilities).missing
}

#[cfg(test)]
#[path = "workload_tests.rs"]
mod tests;
