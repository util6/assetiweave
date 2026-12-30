//! Capability registrations populated progressively across Waves 2–4 (T04–T11).

mod context_handoff;
mod memory_cognition;
mod memory_recall;
mod memory_tools;
mod prompt_optimization;
mod registry;
mod run_labels;
mod session_title;
mod topic_grouping;
mod translation;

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
pub(crate) use memory_tools::read_only_memory_tools;
pub use prompt_optimization::{
    PromptOptimizationCapability, PromptOptimizationInput, PromptOptimizationOutput,
    PROMPT_OPTIMIZATION_CAPABILITY_ID,
};
pub(crate) use registry::build_default_registry;
pub use registry::{
    builtin_capability_contracts, get_builtin_capability_schema, list_builtin_capabilities,
};
pub(crate) use run_labels::{stop_reason_str, structured_output_mode_str};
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
