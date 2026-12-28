//! Extensible permission & approval seams reserved by ADR-0031 Decision 4.
//!
//! Current pragmatic policy follows the bound ACP account's own permission mode for
//! declared capability actions, while refusing actions on toolless capabilities.

use agent_contracts::{ApprovalDecision, ProviderEvent};
use async_trait::async_trait;

use crate::types::CapabilityId;

/// Three-state policy decision reserved for future runtime permission orchestration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionVerdict {
    AutoAllow,
    AskUser,
    AutoDeny,
}

/// Extension trait deciding whether a capability may execute a given tool action.
pub trait PermissionPolicy: Send + Sync {
    fn evaluate(&self, capability: &CapabilityId, action: &str) -> PermissionVerdict;
}

/// Extension trait handling interactive provider approval callbacks.
#[async_trait]
pub trait ApprovalHandler: Send + Sync {
    async fn handle_approval(&self, event: &ProviderEvent) -> Option<ApprovalDecision>;
}

/// Default Wave 1–2 policy: defer to the bound ACP account's native permission mode.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultFollowAccountPolicy;

impl PermissionPolicy for DefaultFollowAccountPolicy {
    fn evaluate(&self, _capability: &CapabilityId, action: &str) -> PermissionVerdict {
        if action.trim().is_empty() {
            PermissionVerdict::AutoDeny
        } else {
            PermissionVerdict::AutoAllow
        }
    }
}

/// Fail-closed default approval handler for non-interactive/toolless capabilities.
#[derive(Clone, Copy, Debug, Default)]
pub struct DenyAllApprovalHandler;

#[async_trait]
impl ApprovalHandler for DenyAllApprovalHandler {
    async fn handle_approval(&self, _event: &ProviderEvent) -> Option<ApprovalDecision> {
        Some(ApprovalDecision::Decline)
    }
}

#[cfg(test)]
#[path = "permission_tests.rs"]
mod tests;
