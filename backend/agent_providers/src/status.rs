//! Provider status hydration and probing.
//!
//! Hydration is deliberately sync and process-free: opening the settings page
//! must load offline manifest models plus the persisted cache instantly. Only
//! explicit refresh calls `ProbeMode::ActiveRefresh`.

use std::sync::Arc;

use agent_contracts::{
    DriverKind, ModelDescriptor, ProbeMode, ProviderAuthStatus, ProviderCapabilities,
    ProviderError, ProviderHealthState, ProviderStatusSnapshot, UsageLimitsSnapshot,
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
        // The cached row carries the last write-back: discovered models plus the
        // instance's custom supplements, both of which take precedence over static fallbacks.
        let cached_extras = cached.models.clone();
        let models = merge_model_lists(cached_extras, static_models);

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
        let cached = self.repository.get_status(&config.instance_id).await?;
        let mut snapshot = adapter.probe_status(config, mode).await?;
        let custom = custom_supplements(&snapshot, cached.as_ref());
        if snapshot.models.is_empty() {
            if let Some(previous) = cached.as_ref() {
                snapshot.models = previous
                    .models
                    .iter()
                    .filter(|model| !model.is_custom)
                    .cloned()
                    .collect();
            }
        }
        snapshot.models = merge_model_lists(snapshot.models, custom);
        self.normalize(instance, runtime, &mut snapshot);
        self.repository.upsert_status(&snapshot).await?;
        Ok(snapshot)
    }

    /// Explicit active refresh: probes status, discovers models, and reads usage.
    ///
    /// The discovered catalog is merged with the bundled manifest and the instance's
    /// custom supplements (three-way, deduped by slug) before it is written back to
    /// the control plane. A failed or empty discovery never overwrites the last valid
    /// catalog: the previous list is retained and annotated with an error summary.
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
        // Read the previous write-back once so a failure can fall back to it.
        let cached = self.repository.get_status(&config.instance_id).await?;

        let mut snapshot = match adapter.probe_status(config, ProbeMode::ActiveRefresh).await {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let snapshot = self.error_snapshot(instance, runtime, cached.as_ref(), &error);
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
        let custom = custom_supplements(&snapshot, cached.as_ref());
        match self.discover(adapter.as_ref(), config).await {
            Ok(discovered) => {
                snapshot.models = merge_model_lists(discovered, custom);
                snapshot.models_retained = false;
            }
            Err(error) => {
                let retained = cached
                    .map(|snapshot| snapshot.models.clone())
                    .unwrap_or_default();
                snapshot.models = merge_model_lists(retained, custom);
                snapshot.models_retained = !snapshot.models.is_empty();
                snapshot.error_code = Some(error.error_code().to_string());
                snapshot.message = Some(format!("model discovery failed: {error}"));
            }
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

    /// Runs active model discovery, treating an empty catalog as a failed discovery so
    /// the caller can retain the previous write-back instead of wiping it.
    async fn discover(
        &self,
        adapter: &dyn agent_contracts::ProviderAdapter,
        config: &agent_contracts::ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        match adapter.discover_models(config).await {
            Ok(models) if models.is_empty() => Err(ProviderError::Protocol {
                operation: "session_model_catalog_empty".to_string(),
                message: "the provider advertised no models; keeping the last known catalog"
                    .to_string(),
                retryable: true,
            }),
            other => other,
        }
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
        cached: Option<&ProviderStatusSnapshot>,
        error: &ProviderError,
    ) -> ProviderStatusSnapshot {
        let mut snapshot = self.fallback_snapshot(instance, runtime);
        let retained: Vec<_> = cached
            .map(|cached| cached.models.clone())
            .unwrap_or_default();
        snapshot.models = merge_model_lists(retained, snapshot.models);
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

/// Collects the instance-scoped custom supplements out of a snapshot's model list.
///
/// Custom entries can arrive from either the fresh probe snapshot or the previous
/// write-back, so both sources are merged (deduped by slug) to keep them stable.
fn custom_supplements(
    probed: &ProviderStatusSnapshot,
    cached: Option<&ProviderStatusSnapshot>,
) -> Vec<ModelDescriptor> {
    let probed_custom: Vec<_> = probed
        .models
        .iter()
        .filter(|model| model.is_custom)
        .cloned()
        .collect();
    let cached_custom: Vec<_> = cached
        .map(|cached| {
            cached
                .models
                .iter()
                .filter(|model| model.is_custom)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    merge_model_lists(probed_custom, cached_custom)
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
