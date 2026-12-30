use std::sync::Arc;

use super::cockpit_tools;
use crate::account_import::adapter::AccountImportRegistry;

/// The registry this build ships with.
///
/// Order is the order the source picker lists adapters in, so the built-in source stays
/// first while it is the only one.
pub fn default_registry() -> AccountImportRegistry {
    let mut registry = AccountImportRegistry::empty();
    registry.register(Arc::new(cockpit_tools::CockpitToolsAdapter));
    registry
}
