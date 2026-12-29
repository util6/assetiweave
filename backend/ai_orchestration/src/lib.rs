#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Unified internal AI orchestration vertical slice crate (ADR-0031).
//!
//! All submodules stay private; callers import curated symbols re-exported here.

mod capabilities;
mod cli_policy;
mod engine;
mod memory_cognition_pipeline;
mod params;
mod runs;
mod runtime;
mod service;
#[cfg(test)]
mod test_support;
mod types;

pub use capabilities::{
    builtin_capability_contracts, get_builtin_capability_schema, list_builtin_capabilities,
    run_memory_presync, CardTranslationCapability, CardTranslationInput, CardTranslationOutput,
    ContextHandoffCapability, ContextHandoffInput, ContextHandoffOutput,
    MemoryCognitionBatchPreview, MemoryCognitionCapability, MemoryCognitionInput,
    MemoryCognitionOutput, MemoryPresyncOutcome, MemoryRecallCapability, MemoryRecallInput,
    MemoryRecallOutput, PromptOptimizationCapability, PromptOptimizationInput,
    PromptOptimizationOutput, SessionTitleCapability, SessionTitleInput, SessionTitleOutput,
    TopicGroupProposal, TopicGroupingCapability, TopicGroupingInput, TopicGroupingOutput,
    CARD_TRANSLATION_CAPABILITY_ID, CONTEXT_HANDOFF_CAPABILITY_ID,
    CONVERSATION_TOPIC_GROUPING_CAPABILITY_ID, CONVERSATION_TOPIC_GROUPING_GUIDANCE_VERSION,
    MEMORY_COGNITION_CAPABILITY_ID, MEMORY_COGNITION_GUIDANCE_VERSION, MEMORY_RECALL_CAPABILITY_ID,
    MEMORY_RECALL_GUIDANCE_VERSION, PROMPT_OPTIMIZATION_CAPABILITY_ID, SESSION_TITLE_CAPABILITY_ID,
    TOPIC_GROUPING_GATE_KIND,
};
pub use cli_policy::{
    execute_in_process_cli, CliPolicyRegistry, InProcessCliResult,
    IN_PROCESS_DEFAULT_MAX_OUTPUT_BYTES,
};
pub use engine::{
    execute_exploration, execute_single_shot, is_repair_forbidden_error,
    is_repair_forbidden_response, parse_json_payload, protect_markdown, resolve_capability_binding,
    resolve_compatible_aiwc_bin, resolve_slot_binding, select_exploration_channel,
    verify_and_restore, AiwcBinaryProbe, AiwcBinaryResolution, ApprovalHandler, CapabilityContract,
    CapabilityExecContext, CapabilityRegistry, DefaultFollowAccountPolicy, DenyAllApprovalHandler,
    ExplorationChannel, ExplorationResult, ExplorationSpec, HostAiwcBinaryProbe, MarkdownChunk,
    OutputContract, PermissionPolicy, PermissionVerdict, PolicyCliApprovalHook, PreparedDispatch,
    ProtectedMarkdown, RegisteredCapability, ReturnedSegment, SingleShotCapability,
    TranslatableSegment, VerificationOutcome,
};
pub use params::{CapabilityRunParams, CapabilitySchemaParams};
pub use runs::{
    cancel_run, create_automation, create_run, create_run_gate, create_run_task, decide_gate,
    evaluate_automation_precheck, get_automation, get_run_detail, list_automations, list_gates,
    list_runs, record_automation_check, record_run_attempt, set_automation_enabled, transition_run,
    transition_run_task, trigger_automation, AutomationListParams, AutomationToggleParams,
    AutomationTriggerOutcome, AutomationTriggerParams, CapabilityAutomationRecord,
    CapabilityRunAttemptRecord, CapabilityRunDetail, CapabilityRunGateRecord, CapabilityRunRecord,
    CapabilityRunTaskRecord, CreateAutomationParams, GateDecideParams, GateDecision,
    GateDecisionOutcome, GateListParams, GateStatus, NewRunAttemptInput, NewRunGateInput,
    NewRunInput, NewRunTaskInput, RunIdParams, RunListParams, RunStatus, RunTaskStatus,
    RunTriggerKind,
};
pub use runtime::AiOrchestrationRuntime;
pub use service::AiOrchestrationService;
pub use types::{
    CapabilityId, CapabilitySchemaView, CapabilitySummaryView, ExecutionShape,
    OrchestrationExecutionMeta, AI_BINDING_NEEDS_REPAIR_CODE,
};
