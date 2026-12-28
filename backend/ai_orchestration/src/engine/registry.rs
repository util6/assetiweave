//! Immutable startup registry for internal AI capabilities.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_core::contracts::{AppError, AppResult};

use crate::engine::capability::RegisteredCapability;
use crate::types::{CapabilityId, CapabilitySchemaView, CapabilitySummaryView};

/// Deterministic map of registered capabilities keyed by [`CapabilityId`].
#[derive(Default)]
pub struct CapabilityRegistry {
    entries: BTreeMap<CapabilityId, Arc<dyn RegisteredCapability>>,
}

impl CapabilityRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a capability, failing fast on duplicate capability IDs.
    pub fn register(&mut self, capability: Arc<dyn RegisteredCapability>) -> AppResult<()> {
        let id = capability.contract().id.clone();
        if self.entries.contains_key(&id) {
            return Err(AppError::Conflict(format!(
                "AI capability '{}' is already registered",
                id.as_str()
            )));
        }
        self.entries.insert(id, capability);
        Ok(())
    }

    pub fn get(&self, id: &CapabilityId) -> Option<Arc<dyn RegisteredCapability>> {
        self.entries.get(id).cloned()
    }

    pub fn list_summaries(&self) -> Vec<CapabilitySummaryView> {
        self.entries
            .values()
            .map(|cap| cap.contract().to_summary())
            .collect()
    }

    pub fn list_contracts(&self) -> Vec<crate::engine::CapabilityContract> {
        self.entries
            .values()
            .map(|cap| cap.contract().clone())
            .collect()
    }

    pub fn schema_view(&self, id: &CapabilityId) -> AppResult<CapabilitySchemaView> {
        let cap = self.get(id).ok_or_else(|| {
            AppError::NotFound(format!("unknown AI capability '{}'", id.as_str()))
        })?;
        let contract = cap.contract();
        Ok(CapabilitySchemaView {
            capability_id: contract.id.as_str().to_string(),
            guidance_version: contract.guidance_version.clone(),
            input_schema: cap.input_schema(),
            output_schema: cap.output_schema(),
            output_schema_name: contract.output_contract.schema_name.clone(),
        })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
