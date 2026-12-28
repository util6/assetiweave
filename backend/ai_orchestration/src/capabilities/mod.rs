//! Capability registrations populated progressively across Waves 2–4 (T04–T11).

use crate::engine::CapabilityRegistry;

/// Builds the default immutable capability registry for this release.
///
/// Empty in Wave 1 (T03); capabilities migrate in one ticket at a time in T04–T11.
pub(crate) fn build_default_registry() -> CapabilityRegistry {
    CapabilityRegistry::new()
}
