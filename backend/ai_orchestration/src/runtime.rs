//! Process-level in-memory runtime for `ai_orchestration` (no DB handles).

use std::sync::Arc;

use crate::capabilities::build_default_registry;
use crate::cli_policy::CliPolicyRegistry;
use crate::engine::{CapabilityRegistry, DefaultFollowAccountPolicy, PermissionPolicy};

/// Process-scoped orchestration state held by `AppHost`.
pub struct AiOrchestrationRuntime {
    registry: Arc<CapabilityRegistry>,
    cli_policies: Arc<CliPolicyRegistry>,
    permission_policy: Arc<dyn PermissionPolicy>,
}

impl AiOrchestrationRuntime {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            registry: Arc::new(build_default_registry()),
            cli_policies: Arc::new(CliPolicyRegistry::new()),
            permission_policy: Arc::new(DefaultFollowAccountPolicy),
        })
    }

    /// Creates a runtime backed by an explicit registry (used by tests and embedding seams).
    pub fn with_registry(registry: CapabilityRegistry) -> Arc<Self> {
        Arc::new(Self {
            registry: Arc::new(registry),
            cli_policies: Arc::new(CliPolicyRegistry::new()),
            permission_policy: Arc::new(DefaultFollowAccountPolicy),
        })
    }

    pub fn registry(&self) -> &Arc<CapabilityRegistry> {
        &self.registry
    }

    pub fn cli_policies(&self) -> &Arc<CliPolicyRegistry> {
        &self.cli_policies
    }

    pub fn permission_policy(&self) -> &Arc<dyn PermissionPolicy> {
        &self.permission_policy
    }
}
