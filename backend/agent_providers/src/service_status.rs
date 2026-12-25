//! Status hydration, probing and explicit refresh.
//!
//! Split out of `service.rs` purely for file size. These are inherent
//! [`ProviderService`] methods living in a child module of `service`, so they keep direct
//! access to the service's private state without widening any visibility.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use agent_contracts::{
    CapabilityProbeState, ConnectivityStatus, DriverKind, PortablePath, ProviderAuthStatus,
    ProviderEnvVar, ProviderError, ProviderHealthState, ProviderInstanceConfig, ProviderInstanceId,
    ProviderStatusSnapshot,
};
use chrono::Utc;
use futures_util::stream::{self, StreamExt};

use crate::{
    acp_market::effective_runtime_driver,
    coordinator::MaintenanceScope,
    domain::{ProviderInstanceRecord, ProviderRuntimeRecord, RuntimeForm, RuntimeSource},
    error::ProviderServiceError,
    runtime::ProgressCallback,
};

use super::ProviderService;

/// Bounded concurrency for batch active probes to avoid saturating the host or upstream APIs.
const BATCH_REFRESH_CONCURRENCY: usize = 3;

/// Per-instance outcome produced by [`ProviderService::refresh_statuses`].
#[derive(Clone, Debug)]
pub struct BatchRefreshItem {
    pub instance_id: ProviderInstanceId,
    pub snapshot: Option<ProviderStatusSnapshot>,
    pub connectivity: ConnectivityStatus,
    pub error: Option<String>,
}

impl ProviderService {
    // ---- status ---------------------------------------------------------

    pub async fn cached_status(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<ProviderStatusSnapshot>, ProviderServiceError> {
        self.repository.get_status(instance_id).await
    }

    pub async fn status_snapshot(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let record = self.get_instance(instance_id).await?;
        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        let cached = self.repository.get_status(instance_id).await?;
        let fp = self.instance_config_fingerprint(&record.config);
        Ok(self.status_cache.hydrate_with_fingerprint(
            &record,
            runtime.as_ref(),
            cached.as_ref(),
            Some(&fp),
        ))
    }

    pub async fn list_status_snapshots(
        &self,
    ) -> Result<Vec<ProviderStatusSnapshot>, ProviderServiceError> {
        let instances = self.repository.list_instances().await?;
        let statuses: HashMap<_, _> = self
            .repository
            .list_statuses()
            .await?
            .into_iter()
            .map(|snapshot| (snapshot.instance_id.clone(), snapshot))
            .collect();
        let mut snapshots = Vec::with_capacity(instances.len());
        for record in &instances {
            let runtime = self
                .repository
                .get_runtime(&effective_runtime_driver(&record.config))
                .await?;
            let fp = self.instance_config_fingerprint(&record.config);
            snapshots.push(self.status_cache.hydrate_with_fingerprint(
                record,
                runtime.as_ref(),
                statuses.get(record.instance_id()),
                Some(&fp),
            ));
        }
        Ok(snapshots)
    }

    async fn resolve_effective_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<
        (
            ProviderInstanceRecord,
            Option<ProviderRuntimeRecord>,
            ProviderInstanceRecord,
        ),
        ProviderServiceError,
    > {
        let record = self.get_instance(instance_id).await?;
        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        let effective = self.attach_runtime_binary(&record, runtime.as_ref())?;
        Ok((record, runtime, effective))
    }

    /// Runs a passive probe (must not start an interactive session) and caches it.
    pub async fn probe_passive(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        let fp = self.instance_config_fingerprint(&record.config);
        self.status_cache
            .probe_with_fingerprint(
                &effective,
                runtime.as_ref(),
                agent_contracts::ProbeMode::Passive,
                Some(&fp),
            )
            .await
    }

    /// Persists a `plan_label` carried on a live probe snapshot, if present.
    async fn sync_probed_plan_label_from_snapshot(
        &self,
        instance_id: &ProviderInstanceId,
        snapshot: &ProviderStatusSnapshot,
    ) {
        if let Some(probed_plan) = snapshot
            .usage_limits
            .as_ref()
            .and_then(|limits| limits.plan_label.as_deref())
        {
            let _ = self
                .sync_probed_plan_label(instance_id, Some(probed_plan))
                .await;
        }
    }

    /// Runs an active handshake probe (`ProbeMode::ActiveRefresh`) without
    /// replacing custom model supplements, and caches the result.
    pub async fn probe_active(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        let fp = self.instance_config_fingerprint(&record.config);
        let snapshot = self
            .status_cache
            .probe_with_fingerprint(
                &effective,
                runtime.as_ref(),
                agent_contracts::ProbeMode::ActiveRefresh,
                Some(&fp),
            )
            .await?;
        if let Some(receipt) = snapshot.last_probe_session.clone() {
            self.emit_probe_session(receipt);
        }
        self.sync_probed_plan_label_from_snapshot(instance_id, &snapshot)
            .await;
        Ok(snapshot)
    }

    /// Runs the lightweight, **zero-session** `initialize` handshake and caches the confirmed
    /// capability snapshot.
    ///
    /// This is what a marketplace install or a custom ACP registration calls to light up the
    /// capability matrix without creating a session in the agent's own history.
    pub async fn handshake_capabilities(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        let fp = self.instance_config_fingerprint(&record.config);
        self.status_cache
            .handshake_with_fingerprint(&effective, runtime.as_ref(), Some(&fp))
            .await
    }

    /// Explicit refresh. Duplicate clicks coalesce to the cached snapshot while a
    /// probe is already in flight.
    pub async fn refresh_status(
        &self,
        instance_id: &ProviderInstanceId,
        progress: Option<ProgressCallback>,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        let fp = self.instance_config_fingerprint(&record.config);
        let scope = MaintenanceScope::instance(instance_id.as_str());
        let result = self
            .coordinator
            .try_run_exclusive(&scope, || async {
                self.status_cache
                    .refresh_with_fingerprint(
                        &effective,
                        runtime.as_ref(),
                        progress.as_ref(),
                        Some(&fp),
                    )
                    .await
            })
            .await;
        match result {
            Ok(snapshot) => {
                if let Some(receipt) = snapshot.last_probe_session.clone() {
                    self.emit_probe_session(receipt);
                }
                self.sync_probed_plan_label_from_snapshot(instance_id, &snapshot)
                    .await;
                Ok(snapshot)
            }
            Err(ProviderServiceError::MaintenanceBusy { .. }) => {
                self.coordinator
                    .run_serialized(&scope, || async { self.status_snapshot(instance_id).await })
                    .await
            }
            Err(error) => Err(error),
        }
    }

    /// Invalidates cached connectivity and model-verification truth when connection-critical
    /// configuration changed between writes.
    pub(crate) async fn invalidate_status_if_config_changed(
        &self,
        instance_id: &ProviderInstanceId,
        previous_fp: &str,
        next_fp: &str,
    ) -> Result<(), ProviderServiceError> {
        if previous_fp == next_fp {
            return Ok(());
        }
        let Some(mut snapshot) = self.repository.get_status(instance_id).await? else {
            return Ok(());
        };
        if snapshot.capabilities.probe_state.is_confirmed() {
            snapshot.capabilities.probe_state =
                CapabilityProbeState::ConfigChangedNeedsRevalidation;
        }
        snapshot.state = if snapshot.enabled {
            ProviderHealthState::Warning
        } else {
            ProviderHealthState::Disabled
        };
        snapshot.available = snapshot.enabled && snapshot.installed;
        snapshot.error_code = None;
        snapshot.retryable = None;
        snapshot.cooldown_until = None;
        snapshot.model_verifications.clear();
        snapshot.message = Some("连接配置已变更，请重新探活确认".to_string());
        snapshot.models_retained = snapshot.models.iter().any(|model| !model.is_custom);
        snapshot.checked_at = Utc::now();
        self.status_cache.store(&snapshot).await
    }

    /// Records a live runtime `AuthRequired` or `UsageLimit` failure into the control-plane
    /// status cache so Account Center, AI bindings, and the dispatch gate immediately reflect
    /// reality instead of waiting for a manual probe click.
    pub async fn record_runtime_failure(
        &self,
        instance_id: &ProviderInstanceId,
        error: &ProviderError,
    ) -> Result<(), ProviderServiceError> {
        match error {
            ProviderError::AuthRequired { .. } => {
                let mut snapshot = self.status_snapshot(instance_id).await?;
                snapshot.auth_status = ProviderAuthStatus::Unauthenticated;
                snapshot.state = if snapshot.enabled {
                    ProviderHealthState::Error
                } else {
                    ProviderHealthState::Disabled
                };
                snapshot.available = false;
                snapshot.error_code = Some("auth_required".to_string());
                snapshot.retryable = Some(false);
                snapshot.cooldown_until = None;
                snapshot.message = Some(error.to_string());
                snapshot.models_retained = snapshot.models.iter().any(|model| !model.is_custom);
                snapshot.checked_at = Utc::now();
                self.status_cache.store(&snapshot).await
            }
            ProviderError::UsageLimit {
                resets_at,
                message,
                code,
                ..
            } => {
                let mut snapshot = self.status_snapshot(instance_id).await?;
                snapshot.state = if snapshot.enabled {
                    ProviderHealthState::Warning
                } else {
                    ProviderHealthState::Disabled
                };
                snapshot.available = false;
                snapshot.cooldown_until = *resets_at;
                snapshot.error_code =
                    Some(code.clone().unwrap_or_else(|| "usage_limit".to_string()));
                snapshot.retryable = Some(true);
                snapshot.message = Some(message.clone());
                snapshot.models_retained = snapshot.models.iter().any(|model| !model.is_custom);
                snapshot.checked_at = Utc::now();
                self.status_cache.store(&snapshot).await
            }
            _ => Ok(()),
        }
    }

    /// Clears a residual rate-limit cooldown after a live execution succeeds.
    pub async fn record_runtime_recovery(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<(), ProviderServiceError> {
        let Some(mut snapshot) = self.repository.get_status(instance_id).await? else {
            return Ok(());
        };
        if !snapshot.enabled || snapshot.auth_status == ProviderAuthStatus::Unauthenticated {
            return Ok(());
        }
        let is_rate_limited = snapshot.error_code.as_deref() == Some("usage_limit")
            || snapshot.cooldown_until.is_some();
        if !is_rate_limited {
            return Ok(());
        }
        snapshot.cooldown_until = None;
        snapshot.error_code = None;
        snapshot.retryable = None;
        snapshot.message = None;
        if snapshot.installed && snapshot.capabilities.probe_state.is_confirmed() {
            snapshot.state = ProviderHealthState::Ready;
            snapshot.available = true;
        }
        snapshot.checked_at = Utc::now();
        self.status_cache.store(&snapshot).await
    }

    /// Resolves the runtime-bound ephemeral instance config without mutating the
    /// persisted `provider_instances` row.
    pub(crate) async fn effective_instance_config(
        &self,
        record: &ProviderInstanceRecord,
    ) -> Result<ProviderInstanceConfig, ProviderServiceError> {
        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        Ok(self.attach_runtime_binary(record, runtime.as_ref())?.config)
    }

    /// Resolves the runtime-bound config and injects decrypted sensitive env values.
    ///
    /// This is the only path that hands [`ProviderInstanceConfig`] to the engine, so
    /// keeping both hydration steps here guarantees probes, refreshes and live turns
    /// all see the same effective configuration.
    fn attach_runtime_binary(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let mut effective = instance.clone();
        let is_antigravity_override = effective.config.driver == DriverKind::Antigravity
            && runtime.is_some_and(|record| {
                record.form == Some(RuntimeForm::CustomCommand)
                    || record.source == RuntimeSource::Managed
            });
        if (!matches!(
            effective.config.driver,
            DriverKind::GenericAcp
                | DriverKind::OpenCode
                | DriverKind::CodeBuddy
                | DriverKind::Custom(_)
        ) && !is_antigravity_override)
            || effective.config.binary_override_path.is_some()
        {
            self.inject_sensitive_env(&mut effective.config)?;
            return Ok(effective);
        }
        let Some(runtime) = runtime else {
            self.inject_sensitive_env(&mut effective.config)?;
            return Ok(effective);
        };
        if let Some(raw_binary) = runtime
            .binary_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let expanded = self.anchors.expand(raw_binary);
            if let Ok(path) = PortablePath::parse(expanded.to_string_lossy().as_ref()) {
                effective.config.binary_override_path = Some(path);
            }
        }
        if effective.config.launch_args.is_empty() && !runtime.launch_args.is_empty() {
            effective.config.launch_args = runtime.launch_args.clone();
        }
        // Distribution environment declared by the ledger (for example a market package's
        // runner prefixes) is merged below the instance's own overrides: a user-declared
        // value for the same name always wins.
        for (name, value) in &runtime.env {
            if effective
                .config
                .env_overrides
                .iter()
                .any(|variable| variable.name.eq_ignore_ascii_case(name))
            {
                continue;
            }
            effective.config.env_overrides.push(ProviderEnvVar {
                name: name.clone(),
                value: value.clone(),
                sensitive: false,
                secret_ref: None,
            });
        }
        self.inject_sensitive_env(&mut effective.config)?;
        Ok(effective)
    }

    /// Actively refreshes a batch of instances with bounded concurrency and per-instance error
    /// isolation (one broken account never aborts the rest of the batch).
    pub async fn refresh_statuses(
        &self,
        instance_ids: &[ProviderInstanceId],
        progress: Option<ProgressCallback>,
    ) -> Result<Vec<BatchRefreshItem>, ProviderServiceError> {
        let total = instance_ids.len() as u64;
        let completed = AtomicU64::new(0);
        let service = self.clone();
        let indexed: Vec<(usize, ProviderInstanceId)> =
            instance_ids.iter().cloned().enumerate().collect();

        let mut results: Vec<(usize, BatchRefreshItem)> = stream::iter(indexed)
            .map(|(index, instance_id)| {
                let service = service.clone();
                let progress = progress.clone();
                let completed = &completed;
                async move {
                    let item = match service.refresh_status(&instance_id, None).await {
                        Ok(snapshot) => {
                            let connectivity = snapshot.connectivity_status();
                            let error = match connectivity {
                                ConnectivityStatus::AuthRequired | ConnectivityStatus::Error => {
                                    snapshot
                                        .message
                                        .clone()
                                        .or_else(|| snapshot.error_code.clone())
                                }
                                _ => None,
                            };
                            BatchRefreshItem {
                                instance_id,
                                snapshot: Some(snapshot),
                                connectivity,
                                error,
                            }
                        }
                        Err(error) => BatchRefreshItem {
                            instance_id,
                            snapshot: None,
                            connectivity: ConnectivityStatus::Error,
                            error: Some(error.user_message()),
                        },
                    };
                    let done = completed.fetch_add(1, Ordering::AcqRel) + 1;
                    if let Some(progress) = progress.as_ref() {
                        progress(crate::runtime::ProviderProgress {
                            phase: "provider".to_string(),
                            completed: done,
                            total: Some(total),
                            message: Some(format!("已完成 {done} / {total}：{}", item.instance_id)),
                        });
                    }
                    (index, item)
                }
            })
            .buffer_unordered(BATCH_REFRESH_CONCURRENCY)
            .collect()
            .await;

        results.sort_by_key(|(index, _)| *index);
        if let Some(progress) = progress.as_ref() {
            progress(crate::runtime::ProviderProgress {
                phase: "settled".to_string(),
                completed: total,
                total: Some(total),
                message: None,
            });
        }
        Ok(results.into_iter().map(|(_, item)| item).collect())
    }

    pub async fn refresh_all_statuses(
        &self,
        progress: Option<ProgressCallback>,
    ) -> Result<Vec<ProviderStatusSnapshot>, ProviderServiceError> {
        let instances = self.repository.list_instances().await?;
        let ids: Vec<ProviderInstanceId> = instances
            .iter()
            .map(|record| record.config.instance_id.clone())
            .collect();
        let outcomes = self.refresh_statuses(&ids, progress).await?;
        let mut snapshots = Vec::with_capacity(outcomes.len());
        for outcome in outcomes {
            if let Some(snapshot) = outcome.snapshot {
                snapshots.push(snapshot);
            } else if let Ok(fallback) = self.status_snapshot(&outcome.instance_id).await {
                snapshots.push(fallback);
            }
        }
        Ok(snapshots)
    }

    pub(super) async fn rehydrate_status(
        &self,
        record: &ProviderInstanceRecord,
    ) -> Result<(), ProviderServiceError> {
        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        let cached = self.repository.get_status(record.instance_id()).await?;
        let fp = self.instance_config_fingerprint(&record.config);
        let snapshot = self.status_cache.hydrate_with_fingerprint(
            record,
            runtime.as_ref(),
            cached.as_ref(),
            Some(&fp),
        );
        self.status_cache.store(&snapshot).await
    }
}
