//! Provider status hydration and probing.
//!
//! Hydration is deliberately sync and process-free: opening the settings page
//! must load offline manifest models plus the persisted cache instantly. Only
//! explicit refresh calls `ProbeMode::ActiveRefresh`.

use std::sync::Arc;

use agent_contracts::{
    DriverKind, ProbeMode, ProviderAuthStatus, ProviderCapabilities, ProviderHealthState,
    ProviderStatusSnapshot, UsageLimitsSnapshot,
};
use chrono::Utc;

use crate::{
    domain::{ProviderInstanceRecord, ProviderRuntimeRecord},
    error::ProviderServiceError,
    manifest::{merge_model_lists, ModelManifestStore},
    registry::ProviderAdapterRegistry,
    repository::ProviderRepository,
    runtime::ProgressCallback,
};

/// Cached/offline status projection and explicit probe orchestration.
#[derive(Clone)]
pub struct ProviderStatusCache {
    repository: ProviderRepository,
    registry: ProviderAdapterRegistry,
    manifest: Arc<ModelManifestStore>,
}

impl ProviderStatusCache {
    pub fn new(
        repository: ProviderRepository,
        registry: ProviderAdapterRegistry,
        manifest: Arc<ModelManifestStore>,
    ) -> Self {
        Self {
            repository,
            registry,
            manifest,
        }
    }

    /// Combines a persisted snapshot with offline manifest metadata without any I/O beyond
    /// the already-fetched cache row.
    pub fn hydrate(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
        cached: Option<&ProviderStatusSnapshot>,
    ) -> ProviderStatusSnapshot {
        let config = &instance.config;
        let fallback = self.fallback_snapshot(instance, runtime);

        let Some(cached) = cached else {
            return fallback;
        };
        if cached.instance_id != config.instance_id || cached.driver != config.driver {
            return fallback;
        }

        let static_models = self.manifest.models(&config.driver);
        let cached_extras: Vec<_> = cached
            .models
            .iter()
            .filter(|model| !model.is_custom)
            .cloned()
            .collect();
        let models = merge_model_lists(static_models, cached_extras);

        if !config.enabled || cached.enabled != config.enabled {
            return ProviderStatusSnapshot {
                display_name: config.display_name.clone(),
                enabled: config.enabled,
                models,
                ..fallback
            };
        }

        ProviderStatusSnapshot {
            instance_id: config.instance_id.clone(),
            driver: config.driver.clone(),
            display_name: config.display_name.clone(),
            enabled: config.enabled,
            installed: cached.installed,
            available: cached.available,
            state: cached.state,
            auth_status: cached.auth_status,
            account_identifier: cached
                .account_identifier
                .clone()
                .or_else(|| config.account_identifier.clone()),
            version: cached
                .version
                .clone()
                .or_else(|| runtime.and_then(|runtime| runtime.version.clone())),
            capabilities: cached.capabilities.clone(),
            models_retained: cached.models_retained
                || (cached.error_code.is_some() && !cached.models.is_empty()),
            models,
            usage_limits: cached.usage_limits.clone(),
            checked_at: cached.checked_at,
            error_code: cached.error_code.clone(),
            message: cached.message.clone(),
        }
    }

    /// Runs a driver probe without starting an interactive session.
    pub async fn probe(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let config = &instance.config;
        let adapter = self.registry.get(&config.driver).ok_or_else(|| {
            ProviderServiceError::AdapterUnavailable {
                driver: config.driver.as_str().to_string(),
            }
        })?;
        let mut snapshot = adapter.probe_status(config, mode).await?;
        self.normalize(instance, runtime, &mut snapshot);
        self.repository.upsert_status(&snapshot).await?;
        Ok(snapshot)
    }

    /// Explicit active refresh: probes status, discovers models, and reads usage.
    pub async fn refresh(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
        progress: Option<&ProgressCallback>,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let config = &instance.config;
        let adapter = self.registry.get(&config.driver).ok_or_else(|| {
            ProviderServiceError::AdapterUnavailable {
                driver: config.driver.as_str().to_string(),
            }
        })?;

        let mut snapshot = match adapter.probe_status(config, ProbeMode::ActiveRefresh).await {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let snapshot = self.error_snapshot(instance, runtime, &error);
                self.repository.upsert_status(&snapshot).await?;
                return Ok(snapshot);
            }
        };

        if let Some(progress) = progress {
            progress(crate::runtime::ProviderProgress {
                phase: "models".to_string(),
                completed: 1,
                total: Some(3),
                message: None,
            });
        }
        if let Ok(models) = adapter.discover_models(config).await {
            snapshot.models = models;
        }
        if let Some(progress) = progress {
            progress(crate::runtime::ProviderProgress {
                phase: "usage".to_string(),
                completed: 2,
                total: Some(3),
                message: None,
            });
        }
        if let Ok(Some(limits)) = adapter.read_usage_limits(config).await {
            snapshot.usage_limits = Some(limits);
        }

        self.normalize(instance, runtime, &mut snapshot);
        self.repository.upsert_status(&snapshot).await?;
        if let Some(progress) = progress {
            progress(crate::runtime::ProviderProgress {
                phase: "settled".to_string(),
                completed: 3,
                total: Some(3),
                message: None,
            });
        }
        Ok(snapshot)
    }

    /// Builds an offline fallback snapshot (no child processes).
    pub fn fallback_snapshot(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
    ) -> ProviderStatusSnapshot {
        let config = &instance.config;
        let installed = runtime.is_some() || config.binary_override_path.is_some();
        let enabled = config.enabled;
        let (state, available, error_code, message) = if !enabled {
            (ProviderHealthState::Disabled, false, None, None)
        } else if installed {
            (ProviderHealthState::Warning, true, None, None)
        } else {
            (
                ProviderHealthState::Error,
                false,
                Some("runtime_unavailable".to_string()),
                Some("Provider runtime is not installed.".to_string()),
            )
        };

        ProviderStatusSnapshot {
            instance_id: config.instance_id.clone(),
            driver: config.driver.clone(),
            display_name: config.display_name.clone(),
            enabled,
            installed,
            available,
            state,
            auth_status: ProviderAuthStatus::Unknown,
            account_identifier: config.account_identifier.clone(),
            version: runtime.and_then(|runtime| runtime.version.clone()),
            capabilities: ProviderCapabilities::default(),
            models: self.manifest.models(&config.driver),
            models_retained: false,
            usage_limits: None,
            checked_at: Utc::now(),
            error_code,
            message,
        }
    }

    fn error_snapshot(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
        error: &agent_contracts::ProviderError,
    ) -> ProviderStatusSnapshot {
        let mut snapshot = self.fallback_snapshot(instance, runtime);
        snapshot.state = ProviderHealthState::Error;
        snapshot.available = false;
        snapshot.error_code = Some(error.error_code().to_string());
        snapshot.message = Some(error.to_string());
        snapshot.checked_at = Utc::now();
        snapshot.models_retained = !snapshot.models.is_empty();
        snapshot
    }

    fn normalize(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
        snapshot: &mut ProviderStatusSnapshot,
    ) {
        let config = &instance.config;
        snapshot.instance_id = config.instance_id.clone();
        snapshot.driver = config.driver.clone();
        snapshot.enabled = config.enabled;
        if snapshot.display_name.is_none() {
            snapshot.display_name = config.display_name.clone();
        }
        if snapshot.account_identifier.is_none() {
            snapshot.account_identifier = config.account_identifier.clone();
        }
        if snapshot.version.is_none() {
            snapshot.version = runtime.and_then(|runtime| runtime.version.clone());
        }
        if !config.enabled {
            snapshot.state = ProviderHealthState::Disabled;
            snapshot.available = false;
        }
        snapshot.models = self
            .manifest
            .merge_models(&config.driver, snapshot.models.clone());
        if snapshot.usage_limits.is_none() {
            snapshot.usage_limits = None;
        }
    }

    /// Persists an externally produced snapshot (used after quota-only updates).
    pub async fn store(
        &self,
        snapshot: &ProviderStatusSnapshot,
    ) -> Result<(), ProviderServiceError> {
        self.repository.upsert_status(snapshot).await
    }

    /// Reads a cached usage snapshot for aggregation.
    pub fn usage_from_cache(
        cached: Option<&ProviderStatusSnapshot>,
    ) -> Option<UsageLimitsSnapshot> {
        cached.and_then(|snapshot| snapshot.usage_limits.clone())
    }
}

/// Returns whether the given driver is managed by the offline manifest.
pub fn manifest_has_driver(manifest: &ModelManifestStore, driver: &DriverKind) -> bool {
    !manifest.models(driver).is_empty()
}
