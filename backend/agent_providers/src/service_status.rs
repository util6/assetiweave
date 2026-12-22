//! Status hydration, probing and explicit refresh.
//!
//! Split out of `service.rs` purely for file size. These are inherent
//! [`ProviderService`] methods living in a child module of `service`, so they keep direct
//! access to the service's private state without widening any visibility.

use std::collections::HashMap;

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
    ProviderStatusSnapshot,
};

use crate::{
    acp_market::effective_runtime_driver,
    coordinator::MaintenanceScope,
    domain::{ProviderInstanceRecord, ProviderRuntimeRecord},
    error::ProviderServiceError,
    runtime::ProgressCallback,
};

use super::ProviderService;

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
        Ok(self
            .status_cache
            .hydrate(&record, runtime.as_ref(), cached.as_ref()))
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
            snapshots.push(self.status_cache.hydrate(
                record,
                runtime.as_ref(),
                statuses.get(record.instance_id()),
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
        let (_record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        self.status_cache
            .probe(
                &effective,
                runtime.as_ref(),
                agent_contracts::ProbeMode::Passive,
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
        let (_record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        let snapshot = self
            .status_cache
            .probe(
                &effective,
                runtime.as_ref(),
                agent_contracts::ProbeMode::ActiveRefresh,
            )
            .await?;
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
        let (_record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        self.status_cache
            .handshake(&effective, runtime.as_ref())
            .await
    }

    /// Explicit refresh. Duplicate clicks coalesce to the cached snapshot while a
    /// probe is already in flight.
    pub async fn refresh_status(
        &self,
        instance_id: &ProviderInstanceId,
        progress: Option<ProgressCallback>,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (_record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        let scope = MaintenanceScope::instance(instance_id.as_str());
        let result = self
            .coordinator
            .try_run_exclusive(&scope, || async {
                self.status_cache
                    .refresh(&effective, runtime.as_ref(), progress.as_ref())
                    .await
            })
            .await;
        match result {
            Ok(snapshot) => {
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
        if !matches!(
            effective.config.driver,
            DriverKind::GenericAcp
                | DriverKind::OpenCode
                | DriverKind::CodeBuddy
                | DriverKind::Custom(_)
        ) || effective.config.binary_override_path.is_some()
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

    pub async fn refresh_all_statuses(
        &self,
        progress: Option<ProgressCallback>,
    ) -> Result<Vec<ProviderStatusSnapshot>, ProviderServiceError> {
        let instances = self.repository.list_instances().await?;
        let total = instances.len() as u64;
        let mut snapshots = Vec::with_capacity(instances.len());
        for (index, record) in instances.iter().enumerate() {
            if let Some(progress) = progress.as_ref() {
                progress(crate::runtime::ProviderProgress {
                    phase: "provider".to_string(),
                    completed: index as u64,
                    total: Some(total),
                    message: Some(record.config.instance_id.to_string()),
                });
            }
            snapshots.push(
                self.refresh_status(&record.config.instance_id, progress.clone())
                    .await?,
            );
        }
        if let Some(progress) = progress.as_ref() {
            progress(crate::runtime::ProviderProgress {
                phase: "settled".to_string(),
                completed: total,
                total: Some(total),
                message: None,
            });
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
        let snapshot = self
            .status_cache
            .hydrate(record, runtime.as_ref(), cached.as_ref());
        self.status_cache.store(&snapshot).await
    }
}
