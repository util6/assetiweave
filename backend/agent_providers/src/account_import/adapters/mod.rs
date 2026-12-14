//! Built-in import adapters.
//!
//! Adding a second external account source means adding one module here and one line in
//! [`default_registry`]. Nothing above this directory — not the registry, not the service,
//! not the host command surface — learns the new source's name or on-disk format.

pub(crate) mod cockpit_tools;

use std::sync::Arc;

use super::adapter::AccountImportRegistry;

/// The registry this build ships with.
///
/// Order is the order the source picker lists adapters in, so the built-in source stays
/// first while it is the only one.
pub fn default_registry() -> AccountImportRegistry {
    let mut registry = AccountImportRegistry::empty();
    registry.register(Arc::new(cockpit_tools::CockpitToolsAdapter));
    registry
}
