//! Core 3-element execution engine for `ai_orchestration` (ADR-0031 Decision 2).

mod capability;
mod contract;
mod executor;
mod permission;
mod registry;

pub use capability::{
    CapabilityExecContext, PreparedDispatch, RegisteredCapability, SingleShotCapability,
    VerificationOutcome,
};
pub use contract::{CapabilityContract, OutputContract};
pub use executor::{
    execute_single_shot, is_repair_forbidden_error, is_repair_forbidden_response,
    resolve_slot_binding,
};
pub use permission::{
    ApprovalHandler, DefaultFollowAccountPolicy, DenyAllApprovalHandler, PermissionPolicy,
    PermissionVerdict,
};
pub use registry::CapabilityRegistry;
