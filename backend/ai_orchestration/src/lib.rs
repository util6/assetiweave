#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Unified internal AI orchestration vertical slice crate (ADR-0031).
//!
//! All submodules stay private; callers import curated symbols re-exported here.

mod capabilities;
mod cli_policy;
mod engine;
mod params;
mod runtime;
mod service;
#[cfg(test)]
mod test_support;
mod types;

pub use capabilities::{
    CardTranslationCapability, CardTranslationInput, CardTranslationOutput,
    ContextHandoffCapability, ContextHandoffInput, ContextHandoffOutput,
    PromptOptimizationCapability, PromptOptimizationInput, PromptOptimizationOutput,
    SessionTitleCapability, SessionTitleInput, SessionTitleOutput,
    CARD_TRANSLATION_CAPABILITY_ID, CONTEXT_HANDOFF_CAPABILITY_ID,
    PROMPT_OPTIMIZATION_CAPABILITY_ID, SESSION_TITLE_CAPABILITY_ID,
};
pub use cli_policy::CliPolicyRegistry;
pub use engine::{
    execute_single_shot, is_repair_forbidden_error, is_repair_forbidden_response,
    parse_json_payload, protect_markdown, resolve_capability_binding, resolve_slot_binding,
    verify_and_restore, ApprovalHandler, CapabilityContract, CapabilityExecContext,
    CapabilityRegistry, DefaultFollowAccountPolicy, DenyAllApprovalHandler, MarkdownChunk,
    OutputContract, PermissionPolicy, PermissionVerdict, PreparedDispatch, ProtectedMarkdown,
    RegisteredCapability, ReturnedSegment, SingleShotCapability, TranslatableSegment,
    VerificationOutcome,
};
pub use params::{CapabilityRunParams, CapabilitySchemaParams};
pub use runtime::AiOrchestrationRuntime;
pub use service::AiOrchestrationService;
pub use types::{
    CapabilityId, CapabilitySchemaView, CapabilitySummaryView, ExecutionShape,
    OrchestrationExecutionMeta, AI_BINDING_NEEDS_REPAIR_CODE,
};
