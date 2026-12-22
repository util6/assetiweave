//! Provider status hydration and probing.
//!
//! Hydration is deliberately sync and process-free: opening the settings page
//! must load offline manifest models plus the persisted cache instantly. Only
//! explicit refresh calls `ProbeMode::ActiveRefresh`.

use std::sync::Arc;

use agent_contracts::{
    CapabilityProbeState, DriverKind, ModelDescriptor, ProbeMode, ProviderAuthStatus,
    ProviderCapabilities, ProviderError, ProviderHealthState, ProviderStatusSnapshot,
    UsageLimitsSnapshot,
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

        // Only enrich models that were actually discovered or added as custom
        // supplements; never inject unprobed static manifest slugs.
        let models = self
            .manifest
            .enrich_models(&config.driver, cached.models.clone());

        if !config.enabled || cached.enabled != config.enabled {
            let models = if cached.capabilities.probe_state == CapabilityProbeState::Unprobed {
                models.into_iter().filter(|model| model.is_custom).collect()
            } else {
                models
            };
            return ProviderStatusSnapshot {
                display_name: config.display_name.clone(),
                enabled: config.enabled,
                models,
                models_retained: false,
                ..fallback
            };
        }

        let mut snapshot = ProviderStatusSnapshot {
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
            probed_version: cached.probed_version.clone(),
            capabilities: cached.capabilities.clone(),
            models_retained: cached.models_retained
                || (cached.error_code.is_some()
                    && cached.models.iter().any(|model| !model.is_custom)),
            models,
            usage_limits: cached.usage_limits.clone(),
            checked_at: cached.checked_at,
            error_code: cached.error_code.clone(),
            message: cached.message.clone(),
        };
        // Passive hydration is where an upgraded binary is first noticed: the cached verdicts
        // belong to `probed_version`, so a different detected version must stop them from
        // being read as current truth.
        invalidate_stale_capability_truth(
            &mut snapshot,
            runtime.and_then(|runtime| runtime.version.as_deref()),
        );
        enforce_probed_model_truth(&mut snapshot);
        snapshot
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
        carry_capability_truth(&mut snapshot, cached.as_ref());
        let custom = custom_supplements(&snapshot, cached.as_ref());
        if snapshot.models.is_empty() {
            snapshot.models = retained_models_from_cache(cached.as_ref())
                .into_iter()
                .filter(|model| !model.is_custom)
                .collect();
        }
        snapshot.models = merge_model_lists(snapshot.models, custom);
        self.normalize(instance, runtime, &mut snapshot);
        // Writing this row is what advances the `providers` domain: that domain has no
        // `state_revisions` row of its own and is derived from `PRAGMA data_version` on
        // `control_plane.sqlite` (see `desktop/src/state_invalidation/provider_pump.rs`), so a
        // committed capability-cache write is the invalidation.
        self.repository.upsert_status(&snapshot).await?;
        Ok(snapshot)
    }

    /// Runs the **zero-session** `initialize` handshake and persists only the capability truth.
    ///
    /// This is the「零会话污染」seam a marketplace install or a custom ACP registration uses to
    /// light up the capability matrix: no `session/new` is sent, so nothing can be written into
    /// the agent's own history. Everything else in the previous write-back (models, usage,
    /// health) is preserved, and a failed handshake writes nothing at all.
    pub async fn handshake(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let config = &instance.config;
        let adapter = self.registry.get(&config.driver).ok_or_else(|| {
            ProviderServiceError::AdapterUnavailable {
                driver: config.driver.as_str().to_string(),
            }
        })?;
        let cached = self.repository.get_status(&config.instance_id).await?;
        let probe = adapter.probe_capabilities(config).await?;

        let mut snapshot = match cached {
            Some(cached) => {
                let was_unprobed =
                    cached.capabilities.probe_state == CapabilityProbeState::Unprobed;
                let mut next = cached;
                if was_unprobed {
                    next.models.retain(|model| model.is_custom);
                    next.models_retained = false;
                }
                next
            }
            None => self.fallback_snapshot(instance, runtime),
        };
        snapshot.capabilities = probe.capabilities;
        snapshot.probed_version = probe
            .probed_version
            .or_else(|| runtime.and_then(|runtime| runtime.version.clone()));
        self.normalize(instance, runtime, &mut snapshot);
        // Same `providers`-domain invalidation semantics as [`Self::probe`].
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

        let custom = custom_supplements(&snapshot, cached.as_ref());
        // Short-circuit when the active probe already reported a failure snapshot: do not
        // launch a second subprocess or overwrite the driver's original error code/message.
        if !snapshot.available
            || snapshot.state == ProviderHealthState::Error
            || snapshot.error_code.is_some()
        {
            carry_capability_truth(&mut snapshot, cached.as_ref());
            let retained = retained_models_from_cache(cached.as_ref());
            snapshot.models = merge_model_lists(retained, custom);
            snapshot.models_retained = snapshot.models.iter().any(|model| !model.is_custom);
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
            return Ok(snapshot);
        }

        if let Some(progress) = progress {
            progress(crate::runtime::ProviderProgress {
                phase: "models".to_string(),
                completed: 1,
                total: Some(3),
                message: None,
            });
        }
        let probe_returned_models = snapshot.models.iter().any(|model| !model.is_custom);
        if probe_returned_models {
            snapshot.models = merge_model_lists(snapshot.models, custom);
            snapshot.models_retained = false;
        } else {
            match self.discover(adapter.as_ref(), config).await {
                Ok(discovered) => {
                    snapshot.models = merge_model_lists(discovered, custom);
                    snapshot.models_retained = false;
                }
                Err(error) => {
                    let retained = retained_models_from_cache(cached.as_ref());
                    snapshot.models = merge_model_lists(retained, custom);
                    snapshot.models_retained = snapshot.models.iter().any(|model| !model.is_custom);
                    snapshot.error_code = Some(error.error_code().to_string());
                    snapshot.message = Some(format!("model discovery failed: {error}"));
                }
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
        // A status refresh is an *automatic* quota context: it must never reach a driver
        // bound to `RefreshPolicy::ManualOnly`. Only the dedicated quota refresh path with
        // `UsageRefreshTrigger::Manual` may read such an account's quota.
        if snapshot.available && snapshot.usage_limits.is_none() {
            if let Ok(Some(limits)) = adapter
                .read_usage_limits_for(config, agent_contracts::UsageRefreshTrigger::Auto)
                .await
            {
                snapshot.usage_limits = Some(limits);
            }
        }

        self.normalize(instance, runtime, &mut snapshot);
        // Same `providers`-domain invalidation semantics as [`Self::probe`].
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
            probed_version: None,
            capabilities: ProviderCapabilities::default(),
            models: Vec::new(),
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
        carry_capability_truth(&mut snapshot, cached);
        let retained = retained_models_from_cache(cached);
        snapshot.models = self
            .manifest
            .enrich_models(&instance.config.driver, retained);
        snapshot.state = ProviderHealthState::Error;
        snapshot.available = false;
        snapshot.error_code = Some(error.error_code().to_string());
        snapshot.message = Some(error.to_string());
        snapshot.checked_at = Utc::now();
        snapshot.models_retained = snapshot.models.iter().any(|model| !model.is_custom);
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
        let detected = runtime
            .and_then(|runtime| runtime.version.clone())
            .or_else(|| snapshot.version.clone());
        invalidate_stale_capability_truth(snapshot, detected.as_deref());
        enforce_probed_model_truth(snapshot);
        if !config.enabled {
            snapshot.state = ProviderHealthState::Disabled;
            snapshot.available = false;
        }
        snapshot.models = self
            .manifest
            .enrich_models(&config.driver, snapshot.models.clone());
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

/// Returns models that may legitimately be retained from the previous cache row.
///
/// Only a snapshot that previously passed a probe/handshake may retain non-custom discovered
/// models; an unprobed snapshot can only carry explicit user-added custom supplements.
fn retained_models_from_cache(cached: Option<&ProviderStatusSnapshot>) -> Vec<ModelDescriptor> {
    let Some(cached) = cached else {
        return Vec::new();
    };
    if cached.capabilities.probe_state == CapabilityProbeState::Unprobed {
        cached
            .models
            .iter()
            .filter(|model| model.is_custom)
            .cloned()
            .collect()
    } else {
        cached.models.clone()
    }
}

/// Hard invariant: an unprobed snapshot must never expose non-custom (static/legacy) models.
fn enforce_probed_model_truth(snapshot: &mut ProviderStatusSnapshot) {
    if snapshot.capabilities.probe_state == CapabilityProbeState::Unprobed {
        snapshot.models.retain(|model| model.is_custom);
        snapshot.models_retained = false;
    }
}

/// Keeps previously confirmed capability truth when a fresh probe did not shake hands.
///
/// A passive probe must never erase a confirmed snapshot — that would make every background
/// health check silently downgrade an instance back to「待探活确认」. It may only *invalidate*
/// it, which [`invalidate_stale_capability_truth`] does when the binary version moved.
fn carry_capability_truth(
    snapshot: &mut ProviderStatusSnapshot,
    cached: Option<&ProviderStatusSnapshot>,
) {
    if snapshot.capabilities.probe_state.is_confirmed() {
        return;
    }
    let Some(previous) = cached else { return };
    snapshot.capabilities = previous.capabilities.clone();
    snapshot.probed_version = previous.probed_version.clone();
}

/// Marks a confirmed capability snapshot as needing revalidation when the binary on disk no
/// longer matches the version its verdicts were observed against.
///
/// Only a *confirmed* snapshot can go stale: an unprobed one already refuses admission, and a
/// snapshot already flagged must stay flagged until a real handshake replaces it.
fn invalidate_stale_capability_truth(
    snapshot: &mut ProviderStatusSnapshot,
    detected: Option<&str>,
) {
    if !snapshot.capabilities.probe_state.is_confirmed() {
        return;
    }
    let Some(probed) = snapshot.probed_version.as_deref() else {
        return;
    };
    let Some(detected) = detected
        .map(str::trim)
        .filter(|version| !version.is_empty())
    else {
        return;
    };
    if detected != probed.trim() {
        snapshot.capabilities.probe_state = CapabilityProbeState::VersionChangedNeedsRevalidation;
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
