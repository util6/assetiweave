//! Core 3-element execution engine for `ai_orchestration` (ADR-0031 Decision 2).

mod capability;
mod contract;
mod executor;
mod exploration;
mod exploration_bin;
mod json_extract;
mod markdown_protect;
mod permission;
mod registry;

pub use capability::{
    CapabilityExecContext, PreparedDispatch, RegisteredCapability, SingleShotCapability,
    VerificationOutcome,
};
pub use contract::{CapabilityContract, OutputContract};
pub use executor::{
    execute_single_shot, is_repair_forbidden_error, is_repair_forbidden_response,
    resolve_capability_binding, resolve_slot_binding,
};
pub use exploration::{
    execute_exploration, execute_exploration_async, select_exploration_channel, ExplorationChannel,
    ExplorationResult, ExplorationSpec, PolicyCliApprovalHook,
};
pub use exploration_bin::{
    resolve_compatible_aiwc_bin, AiwcBinaryProbe, AiwcBinaryResolution, HostAiwcBinaryProbe,
};
pub use json_extract::parse_json_payload;
pub use markdown_protect::{
    protect_markdown, verify_and_restore, MarkdownChunk, ProtectedMarkdown, ReturnedSegment,
    TranslatableSegment,
};
pub use permission::{
    ApprovalHandler, DefaultFollowAccountPolicy, DenyAllApprovalHandler, PermissionPolicy,
    PermissionVerdict,
};
pub use registry::CapabilityRegistry;
