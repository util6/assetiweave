use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{Arc, Mutex},
};

use tokio::sync::Mutex as AsyncMutex;

use crate::error::ProviderServiceError;

/// Granularity at which maintenance operations are serialized or de-duplicated.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct MaintenanceScope {
    target: String,
}

impl MaintenanceScope {
    /// Shared runtime scope, e.g. `runtime:codex`.
    pub fn runtime(driver: impl AsRef<str>) -> Self {
        Self {
            target: format!("runtime:{}", driver.as_ref()),
        }
    }

    /// Per-instance scope, e.g. `instance:codex-work`.
    pub fn instance(instance_id: impl AsRef<str>) -> Self {
        Self {
            target: format!("instance:{}", instance_id.as_ref()),
        }
    }

    pub fn target(&self) -> &str {
        &self.target
    }
}

/// Serializes maintenance per `(runtime | instance)` and rejects duplicate refreshes.
#[derive(Clone, Default)]
pub struct ProviderMaintenanceCoordinator {
    locks: Arc<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    running: Arc<Mutex<HashSet<String>>>,
}

impl std::fmt::Debug for ProviderMaintenanceCoordinator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderMaintenanceCoordinator")
            .field("running", &self.running_targets())
            .finish()
    }
}

impl ProviderMaintenanceCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues behind any in-flight operation on the same scope.
    pub async fn run_serialized<T, F, Fut>(
        &self,
        scope: &MaintenanceScope,
        operation: F,
    ) -> Result<T, ProviderServiceError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, ProviderServiceError>>,
    {
        let lock = self.lock_for(scope);
        let _guard = lock.lock().await;
        operation().await
    }

    /// Runs only when no other exclusive operation holds the same scope.
    ///
    /// This is the singleflight gate used by explicit status refresh: repeated
    /// clicks return [`ProviderServiceError::MaintenanceBusy`] instead of
    /// spawning duplicate probes.
    pub async fn try_run_exclusive<T, F, Fut>(
        &self,
        scope: &MaintenanceScope,
        operation: F,
    ) -> Result<T, ProviderServiceError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, ProviderServiceError>>,
    {
        let _running = self.mark_running(scope)?;
        let lock = self.lock_for(scope);
        let _guard = lock.lock().await;
        operation().await
    }

    pub fn running_targets(&self) -> Vec<String> {
        let mut targets: Vec<_> = self
            .running
            .lock()
            .map(|running| running.iter().cloned().collect())
            .unwrap_or_default();
        targets.sort();
        targets
    }

    pub fn is_running(&self, scope: &MaintenanceScope) -> bool {
        self.running
            .lock()
            .map(|running| running.contains(scope.target()))
            .unwrap_or(false)
    }

    fn lock_for(&self, scope: &MaintenanceScope) -> Arc<AsyncMutex<()>> {
        let mut locks = match self.locks.lock() {
            Ok(locks) => locks,
            Err(poisoned) => poisoned.into_inner(),
        };
        locks
            .entry(scope.target().to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    fn mark_running(&self, scope: &MaintenanceScope) -> Result<RunningGuard, ProviderServiceError> {
        let mut running = match self.running.lock() {
            Ok(running) => running,
            Err(poisoned) => poisoned.into_inner(),
        };
        if !running.insert(scope.target().to_string()) {
            return Err(ProviderServiceError::MaintenanceBusy {
                target: scope.target().to_string(),
            });
        }
        Ok(RunningGuard {
            running: Arc::clone(&self.running),
            target: scope.target().to_string(),
        })
    }
}

struct RunningGuard {
    running: Arc<Mutex<HashSet<String>>>,
    target: String,
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        if let Ok(mut running) = self.running.lock() {
            running.remove(&self.target);
        }
    }
}

#[cfg(test)]
#[path = "coordinator_tests.rs"]
mod tests;
