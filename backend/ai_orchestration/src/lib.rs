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
mod types;

pub use cli_policy::CliPolicyRegistry;
pub use engine::{
    execute_single_shot, is_repair_forbidden_error, is_repair_forbidden_response,
    resolve_slot_binding, ApprovalHandler, CapabilityContract, CapabilityExecContext,
    CapabilityRegistry, DefaultFollowAccountPolicy, DenyAllApprovalHandler, OutputContract,
    PermissionPolicy, PermissionVerdict, PreparedDispatch, RegisteredCapability,
    SingleShotCapability, VerificationOutcome,
};
pub use params::{CapabilityRunParams, CapabilitySchemaParams};
pub use runtime::AiOrchestrationRuntime;
pub use service::AiOrchestrationService;
pub use types::{
    CapabilityId, CapabilitySchemaView, CapabilitySummaryView, ExecutionShape,
    OrchestrationExecutionMeta, AI_BINDING_NEEDS_REPAIR_CODE,
};
