//! Capability registrations populated progressively across Waves 2–4 (T04–T11).

mod prompt_optimization;
mod translation;

use std::sync::Arc;

use crate::engine::CapabilityRegistry;

pub use prompt_optimization::{
    PromptOptimizationCapability, PromptOptimizationInput, PromptOptimizationOutput,
    PROMPT_OPTIMIZATION_CAPABILITY_ID,
};
pub use translation::{
    CardTranslationCapability, CardTranslationInput, CardTranslationOutput,
    CARD_TRANSLATION_CAPABILITY_ID,
};
pub(crate) use translation::persist_translation;

/// Builds the default immutable capability registry for this release.
pub(crate) fn build_default_registry() -> CapabilityRegistry {
    let mut registry = CapabilityRegistry::new();
    registry
        .register(Arc::new(PromptOptimizationCapability::new()))
        .expect("register prompt.optimization");
    registry
        .register(Arc::new(CardTranslationCapability::new()))
        .expect("register translation.card");
    registry
}
