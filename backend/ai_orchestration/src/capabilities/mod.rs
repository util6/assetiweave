//! Capability registrations populated progressively across Waves 2–4 (T04–T11).

mod context_handoff;
mod memory_cognition;
mod memory_recall;
mod prompt_optimization;
mod session_title;
mod topic_grouping;
mod translation;

use std::sync::Arc;

use agent_contracts::{InferenceStopReason, StructuredOutputMode};
use asset_core::contracts::{AppResult, CliCommandRule};

use crate::engine::{CapabilityContract, CapabilityRegistry};
use crate::types::{CapabilityId, CapabilitySchemaView, CapabilitySummaryView};

/// Shared read-only `aiwc` allowlist used by `memory.cognition` and `memory.recall`.
pub(crate) fn read_only_memory_tools() -> Vec<CliCommandRule> {
    vec![
        CliCommandRule::read(&["conversation", "list"]),
        CliCommandRule::read(&["conversation", "outline"]),
        CliCommandRule::read(&["conversation", "card", "get"]),
        CliCommandRule::read(&["conversation", "search"]),
        CliCommandRule::read(&["memory", "state", "get"]),
        CliCommandRule::read(&["memory", "recent", "get"]),
        CliCommandRule::read(&["memory", "project", "get"]),
    ]
}

pub(crate) fn structured_output_mode_str(mode: StructuredOutputMode) -> &'static str {
    match mode {
        StructuredOutputMode::PlainText => "plain_text",
        StructuredOutputMode::PromptJsonFallback => "prompt_json_fallback",
        StructuredOutputMode::NativeJsonObject => "native_json_object",
        StructuredOutputMode::NativeJsonSchema => "native_json_schema",
    }
}

pub(crate) fn stop_reason_str(reason: InferenceStopReason) -> &'static str {
    match reason {
        InferenceStopReason::Stop => "stop",
        InferenceStopReason::Length => "length",
        InferenceStopReason::ToolCalls => "tool_calls",
        InferenceStopReason::ContentFilter => "content_filter",
        InferenceStopReason::Other => "other",
    }
}

pub use context_handoff::{
    ContextHandoffCapability, ContextHandoffInput, ContextHandoffOutput,
    CONTEXT_HANDOFF_CAPABILITY_ID,
};
pub use memory_cognition::{
    run_memory_presync, MemoryCognitionBatchPreview, MemoryCognitionCapability,
    MemoryCognitionInput, MemoryCognitionOutput, MemoryPresyncOutcome,
    MEMORY_COGNITION_CAPABILITY_ID, MEMORY_COGNITION_GUIDANCE_VERSION,
};
pub use memory_recall::{
    MemoryRecallCapability, MemoryRecallInput, MemoryRecallOutput, MEMORY_RECALL_CAPABILITY_ID,
    MEMORY_RECALL_GUIDANCE_VERSION,
};
pub use prompt_optimization::{
    PromptOptimizationCapability, PromptOptimizationInput, PromptOptimizationOutput,
    PROMPT_OPTIMIZATION_CAPABILITY_ID,
};
pub use session_title::{
    SessionTitleCapability, SessionTitleInput, SessionTitleOutput, SESSION_TITLE_CAPABILITY_ID,
};
pub use topic_grouping::{
    TopicGroupProposal, TopicGroupingCapability, TopicGroupingInput, TopicGroupingOutput,
    CONVERSATION_TOPIC_GROUPING_CAPABILITY_ID, CONVERSATION_TOPIC_GROUPING_GUIDANCE_VERSION,
    TOPIC_GROUPING_GATE_KIND,
};
pub(crate) use translation::persist_translation;
pub use translation::{
    CardTranslationCapability, CardTranslationInput, CardTranslationOutput,
    CARD_TRANSLATION_CAPABILITY_ID,
};

/// Builds the default immutable capability registry for this release.
pub(crate) fn build_default_registry() -> CapabilityRegistry {
    let mut registry = CapabilityRegistry::new();
    registry
        .register(Arc::new(ContextHandoffCapability::new()))
        .expect("register context.handoff");
    registry
        .register(Arc::new(TopicGroupingCapability::new()))
        .expect("register conversation.topic_grouping");
    registry
        .register(Arc::new(MemoryCognitionCapability::new()))
        .expect("register memory.cognition");
    registry
        .register(Arc::new(MemoryRecallCapability::new()))
        .expect("register memory.recall");
    registry
        .register(Arc::new(PromptOptimizationCapability::new()))
        .expect("register prompt.optimization");
    registry
        .register(Arc::new(SessionTitleCapability::new()))
        .expect("register session.title");
    registry
        .register(Arc::new(CardTranslationCapability::new()))
        .expect("register translation.card");
    registry
}

/// Returns all built-in capability contracts in deterministic ID order (zero DB access).
pub fn builtin_capability_contracts() -> Vec<CapabilityContract> {
    build_default_registry().list_contracts()
}

/// Lists summary metadata for all built-in capabilities in deterministic ID order (zero DB access).
pub fn list_builtin_capabilities() -> Vec<CapabilitySummaryView> {
    build_default_registry().list_summaries()
}

/// Returns input/output JSON Schemas for one built-in capability (zero DB access).
pub fn get_builtin_capability_schema(capability_id: &str) -> AppResult<CapabilitySchemaView> {
    let id = CapabilityId::parse(capability_id)?;
    build_default_registry().schema_view(&id)
}
