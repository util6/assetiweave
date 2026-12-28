#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Unified internal AI orchestration vertical slice crate (ADR-0031).
//!
//! All submodules stay private; callers import curated symbols re-exported here.

mod capabilities;
mod cli_policy;
mod engine;
mod params;
mod runs;
mod runtime;
mod service;
#[cfg(test)]
mod test_support;
mod types;

pub use capabilities::{
    CardTranslationCapability, CardTranslationInput, CardTranslationOutput,
    ContextHandoffCapability, ContextHandoffInput, ContextHandoffOutput,
    MemoryCognitionBatchPreview, MemoryCognitionCapability, MemoryCognitionInput,
    MemoryCognitionOutput, MemoryRecallCapability, MemoryRecallInput, MemoryRecallOutput,
    PromptOptimizationCapability, PromptOptimizationInput, PromptOptimizationOutput,
    SessionTitleCapability, SessionTitleInput, SessionTitleOutput, CARD_TRANSLATION_CAPABILITY_ID,
    CONTEXT_HANDOFF_CAPABILITY_ID, MEMORY_COGNITION_CAPABILITY_ID,
    MEMORY_COGNITION_GUIDANCE_VERSION, MEMORY_RECALL_CAPABILITY_ID, MEMORY_RECALL_GUIDANCE_VERSION,
    PROMPT_OPTIMIZATION_CAPABILITY_ID, SESSION_TITLE_CAPABILITY_ID,
};
pub use cli_policy::{
    execute_in_process_cli, CliPolicyRegistry, InProcessCliResult,
    IN_PROCESS_DEFAULT_MAX_OUTPUT_BYTES,
};
pub use engine::{
    execute_exploration, execute_single_shot, is_repair_forbidden_error,
    is_repair_forbidden_response, parse_json_payload, protect_markdown,
    resolve_capability_binding, resolve_slot_binding, select_exploration_channel,
    verify_and_restore, ApprovalHandler, CapabilityContract, CapabilityExecContext,
    CapabilityRegistry, DefaultFollowAccountPolicy, DenyAllApprovalHandler, ExplorationChannel,
    ExplorationResult, ExplorationSpec, MarkdownChunk, OutputContract, PermissionPolicy,
    PermissionVerdict, PolicyCliApprovalHook, PreparedDispatch, ProtectedMarkdown,
    RegisteredCapability, ReturnedSegment, SingleShotCapability, TranslatableSegment,
    VerificationOutcome,
};
pub use params::{CapabilityRunParams, CapabilitySchemaParams};
pub use runs::{
    cancel_run, create_run, create_run_gate, create_run_task, decide_gate, get_run_detail,
    list_gates, list_runs, record_run_attempt, transition_run, transition_run_task,
    CapabilityRunAttemptRecord, CapabilityRunDetail, CapabilityRunGateRecord, CapabilityRunRecord,
    CapabilityRunTaskRecord, GateDecideParams, GateDecision, GateDecisionOutcome, GateListParams,
    GateStatus, NewRunAttemptInput, NewRunGateInput, NewRunInput, NewRunTaskInput, RunIdParams,
    RunListParams, RunStatus, RunTaskStatus, RunTriggerKind,
};
pub use runtime::AiOrchestrationRuntime;
pub use service::AiOrchestrationService;
pub use types::{
    CapabilityId, CapabilitySchemaView, CapabilitySummaryView, ExecutionShape,
    OrchestrationExecutionMeta, AI_BINDING_NEEDS_REPAIR_CODE,
};
