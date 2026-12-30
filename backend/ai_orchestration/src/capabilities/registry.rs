use std::sync::Arc;

use asset_core::contracts::AppResult;

use super::{
    CardTranslationCapability, ContextHandoffCapability, MemoryCognitionCapability,
    MemoryRecallCapability, PromptOptimizationCapability, SessionTitleCapability,
    TopicGroupingCapability,
};
use crate::engine::{CapabilityContract, CapabilityRegistry};
use crate::types::{CapabilityId, CapabilitySchemaView, CapabilitySummaryView};

/// Builds the default immutable capability registry for this release.
pub(crate) fn build_default_registry() -> CapabilityRegistry {
    let mut registry = CapabilityRegistry::new();
    registry
        .register(Arc::new(ContextHandoffCapability::new()))
        .expect("register context.handoff");
    registry
        .register(Arc::new(TopicGroupingCapability::new()))
        .expect("register conversation.topic_grouping");
    registry
        .register(Arc::new(MemoryCognitionCapability::new()))
        .expect("register memory.cognition");
    registry
        .register(Arc::new(MemoryRecallCapability::new()))
        .expect("register memory.recall");
    registry
        .register(Arc::new(PromptOptimizationCapability::new()))
        .expect("register prompt.optimization");
    registry
        .register(Arc::new(SessionTitleCapability::new()))
        .expect("register session.title");
    registry
        .register(Arc::new(CardTranslationCapability::new()))
        .expect("register translation.card");
    registry
}

/// Returns all built-in capability contracts in deterministic ID order (zero DB access).
pub fn builtin_capability_contracts() -> Vec<CapabilityContract> {
    build_default_registry().list_contracts()
}

/// Lists summary metadata for all built-in capabilities in deterministic ID order (zero DB access).
pub fn list_builtin_capabilities() -> Vec<CapabilitySummaryView> {
    build_default_registry().list_summaries()
}

/// Returns input/output JSON Schemas for one built-in capability (zero DB access).
pub fn get_builtin_capability_schema(capability_id: &str) -> AppResult<CapabilitySchemaView> {
    let id = CapabilityId::parse(capability_id)?;
    build_default_registry().schema_view(&id)
}
