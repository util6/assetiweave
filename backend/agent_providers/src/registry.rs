use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

use agent_contracts::{DriverKind, ProviderAdapter};

/// Registry of driver adapters injected by the host composition root (S06).
#[derive(Clone, Default)]
pub struct ProviderAdapterRegistry {
    adapters: Arc<RwLock<HashMap<DriverKind, Arc<dyn ProviderAdapter>>>>,
}

impl std::fmt::Debug for ProviderAdapterRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderAdapterRegistry")
            .field("drivers", &self.drivers())
            .finish()
    }
}

impl ProviderAdapterRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, adapter: Arc<dyn ProviderAdapter>) {
        let driver = adapter.driver_kind();
        if let Ok(mut adapters) = self.adapters.write() {
            adapters.insert(driver, adapter);
        }
    }

    pub fn get(&self, driver: &DriverKind) -> Option<Arc<dyn ProviderAdapter>> {
        self.adapters
            .read()
            .ok()
            .and_then(|adapters| adapters.get(driver).cloned())
    }

    pub fn drivers(&self) -> Vec<DriverKind> {
        let mut drivers: Vec<_> = self
            .adapters
            .read()
            .map(|adapters| adapters.keys().cloned().collect())
            .unwrap_or_default();
        drivers.sort();
        drivers
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
