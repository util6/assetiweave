//! Live provider-session leases.
//!
//! A managed runtime must not be removed while a session is still using its
//! bytes, even if every instance that referenced it has since been disabled.
//! This module is the single registry of live sessions: the execution bridge
//! holds a [`SessionLease`] for the lifetime of a one-shot turn or a persistent
//! session, and `uninstall_runtime` reads the count under the runtime
//! single-flight gate.
//!
//! Leases are RAII: dropping the handle decrements the count, so success,
//! failure, cancellation and unwinding all release it. There is deliberately no
//! manual release method to forget to call.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// Counts how many live sessions each driver family (managed runtime) holds.
#[derive(Clone, Default)]
pub struct SessionLeaseRegistry {
    counts: Arc<Mutex<HashMap<String, usize>>>,
}

impl std::fmt::Debug for SessionLeaseRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionLeaseRegistry")
            .field("sessions", &self.snapshot())
            .finish()
    }
}

impl SessionLeaseRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one live session for `driver` and returns its RAII lease.
    pub fn acquire(&self, driver: impl Into<String>) -> SessionLease {
        let driver = driver.into();
        *self.lock().entry(driver.clone()).or_insert(0) += 1;
        SessionLease {
            registry: Arc::clone(&self.counts),
            driver,
        }
    }

    /// Number of live sessions currently bound to `driver`.
    pub fn count(&self, driver: &str) -> usize {
        self.lock().get(driver).copied().unwrap_or(0)
    }

    /// Total number of live sessions across every driver.
    pub fn total(&self) -> usize {
        self.lock().values().sum()
    }

    fn snapshot(&self) -> HashMap<String, usize> {
        self.lock().clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        match self.counts.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// RAII handle for one live session. Dropping it releases the lease.
pub struct SessionLease {
    registry: Arc<Mutex<HashMap<String, usize>>>,
    driver: String,
}

impl std::fmt::Debug for SessionLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionLease")
            .field("driver", &self.driver)
            .finish()
    }
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        let mut counts = match self.registry.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(count) = counts.get_mut(&self.driver) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.remove(&self.driver);
            }
        }
    }
}

#[cfg(test)]
#[path = "session_leases_tests.rs"]
mod tests;
