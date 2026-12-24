//! The four user-facing AI business binding slots and their declarative contract.
//!
//! This module is the single source of truth for "which AI business exists, which
//! workload class it belongs to, and which capabilities it hard-requires". It reads
//! [`AiWorkloadClass`] / [`Capability`] from [`crate::workload`] and never branches on a
//! driver kind or a runtime name: a slot earns an instance by capability, never by identity.
//!
//! Consumers:
//! - `asset_core` settings canonicalization + business boundary (#407);
//! - the frontend「AI 业务绑定」view, which renders the slot table and the greyed-out
//!   reasons straight from the admission verdicts computed here.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    execution_port::AgentExecutionPurpose,
    ids::ProviderInstanceId,
    workload::{AiWorkloadClass, Capability},
};

/// The four core AI business slots every user-facing binding is expressed as.
#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum AiBusinessSlot {
    /// Conversation card translation.
    TranslationCard,
    /// Prompt optimization — its own slot for the first time.
    PromptOptimization,
    /// Memory cognition extraction, merging the four retired memory-generation slots.
    MemoryCognition,
    /// Deep memory recall (multi-turn, host MCP tools).
    MemoryRecall,
    /// Dedicated atomic slot for external CLI tools (`aiwc ai run`).
    ExternalInference,
}

impl AiBusinessSlot {
    /// Every slot this build exposes, in display order.
    pub const ALL: [AiBusinessSlot; 5] = [
        AiBusinessSlot::TranslationCard,
        AiBusinessSlot::PromptOptimization,
        AiBusinessSlot::MemoryCognition,
        AiBusinessSlot::MemoryRecall,
        AiBusinessSlot::ExternalInference,
    ];

    /// Stable machine-readable slot id, safe to persist as a settings key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TranslationCard => "translation.card",
            Self::PromptOptimization => "prompt.optimization",
            Self::MemoryCognition => "memory.cognition",
            Self::MemoryRecall => "memory.recall",
            Self::ExternalInference => "external.inference",
        }
    }

    /// Parses a persisted slot id.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.as_str() == value)
    }

    /// The execution purpose this slot dispatches under.
    pub const fn purpose(self) -> AgentExecutionPurpose {
        match self {
            Self::TranslationCard => AgentExecutionPurpose::Translation,
            Self::PromptOptimization => AgentExecutionPurpose::PromptOptimization,
            // `MemoryGeneration` is the only memory-cognition purpose with a live
            // production read point; the three retired siblings folded into it.
            Self::MemoryCognition => AgentExecutionPurpose::MemoryGeneration,
            Self::MemoryRecall => AgentExecutionPurpose::Recall,
            Self::ExternalInference => AgentExecutionPurpose::ExternalInference,
        }
    }

    /// The workload class this slot belongs to.
    pub const fn workload_class(self) -> AiWorkloadClass {
        match self {
            Self::TranslationCard
            | Self::PromptOptimization
            | Self::MemoryCognition
            | Self::ExternalInference => AiWorkloadClass::StatelessEphemeral,
            Self::MemoryRecall => AiWorkloadClass::StatefulToolSession,
        }
    }

    /// The hard capability requirements of this slot.
    pub const fn required_capabilities(self) -> &'static [Capability] {
        self.workload_class().required_capabilities()
    }
}

/// One slot's persisted binding: a concrete instance plus an optional model override.
///
/// An empty `model_id` means "follow the bound instance's default model"; it is never
/// silently replaced by another instance's model.
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBusinessBinding {
    /// The bound runtime instance. `None` means the slot is not bound at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_instance_id: Option<ProviderInstanceId>,
    /// Model override; empty/`None` follows the instance default model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
}

impl AiBusinessBinding {
    /// Returns the trimmed model override, if the user actually pinned one.
    pub fn pinned_model(&self) -> Option<&str> {
        self.model_id
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
    }
}

/// Why a persisted binding cannot be used right now.
///
/// Every variant is an explicit, user-actionable state. None of them may be resolved by
/// switching to a different instance — that is the whole point of this enum.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiBindingRepairReason {
    /// No instance is bound to this slot yet.
    Unbound,
    /// The bound instance no longer exists in the control plane (uninstalled / renamed).
    InstanceMissing,
    /// The bound instance exists but is disabled by the user.
    InstanceDisabled,
    /// The bound instance exists but is not usable right now (not installed / not ready).
    InstanceUnavailable,
    /// The bound instance's capabilities were never confirmed by a handshake.
    CapabilityUnconfirmed,
    /// The bound instance's confirmed capabilities do not satisfy this slot's class.
    CapabilityMissing,
}

impl AiBindingRepairReason {
    /// Machine-readable code, safe to persist and to assert in tests.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unbound => "unbound",
            Self::InstanceMissing => "instance_missing",
            Self::InstanceDisabled => "instance_disabled",
            Self::InstanceUnavailable => "instance_unavailable",
            Self::CapabilityUnconfirmed => "capability_unconfirmed",
            Self::CapabilityMissing => "capability_missing",
        }
    }
}

#[cfg(test)]
#[path = "ai_binding_tests.rs"]
mod tests;
