//! `aiwc provider` 的 CLI 侧服务门面（#381）。
//!
//! Rust 侧 In-Process 直连 [`ProviderService`]，不碰 Engine RPC、不手写 SQLite。
//! 本层只做三件事：解析用户给的 id、把计划（preview）与生效（apply）分开、
//! 把 [`ProviderServiceError`] 映射成稳定的 CLI 错误码与可执行 Hint。

use std::sync::Arc;

use crate::args::provider::{ProviderKindFilter, RuntimeDistribution};
use crate::error::CliError;
use crate::view_models::{
    ProviderCheckViewModel, ProviderDetailViewModel, ProviderListViewModel,
    ProviderModelsViewModel, ProviderToggleViewModel,
};
use agent_contracts::{
    DriverKind, ModelDescriptor, ProviderInstanceConfig, ProviderInstanceId, ProviderStatusSnapshot,
};
use agent_providers::{
    acp_market::effective_runtime_driver, runtime_driver_for_agent, AcpMarketCatalog,
    AcpMarketEntry, ManagedRuntimeRequest, ProviderInstanceRecord, ProviderRuntimeRecord,
    ProviderService, ProviderServiceError, RuntimeSource, ACP_REGISTRY_SOURCE,
};

#[cfg(test)]
use super::provider_plan::preview_token;
use super::provider_plan::{map_error, not_found, parse_driver, plan_for, resolve_form};
pub use super::provider_plan::{InstallPlan, PlanAction, UninstallPlan};

/// Deploys against an explicit registry endpoint (tests, mirrors, air-gapped builds).
pub const MARKET_SOURCE_ENV: &str = "ASSETIWEAVE_ACP_MARKET_SOURCE";

/// `aiwc provider` 的操作集合。
pub struct ProviderOperations<'a> {
    service: &'a Arc<ProviderService>,
}

impl<'a> ProviderOperations<'a> {
    pub fn new(service: &'a Arc<ProviderService>) -> Self {
        Self { service }
    }

    // ---- read paths ----------------------------------------------------

    pub async fn list(
        &self,
        enabled_only: bool,
        kind: Option<ProviderKindFilter>,
    ) -> Result<ProviderListViewModel, CliError> {
        let runtimes = self.service.list_runtimes().await.map_err(map_error)?;
        let instances = self.service.list_instances().await.map_err(map_error)?;
        let mut statuses = Vec::new();
        for instance in &instances {
            if let Some(cached) = self
                .service
                .cached_status(instance.instance_id())
                .await
                .map_err(map_error)?
            {
                statuses.push(cached);
            }
        }
        Ok(ProviderListViewModel::from_parts(
            &runtimes,
            &instances,
            &statuses,
            enabled_only,
            kind,
        ))
    }

    pub async fn inspect(&self, id: &str) -> Result<ProviderDetailViewModel, CliError> {
        let instance = self.find_instance(id).await?;
        let driver = match &instance {
            Some(record) => effective_runtime_driver(&record.config),
            None => parse_driver(id).map_err(|err| *err)?,
        };
        let runtime = self.service.runtime_for(&driver).await.map_err(map_error)?;
        let status = match &instance {
            Some(record) => self
                .service
                .cached_status(record.instance_id())
                .await
                .map_err(map_error)?,
            None => None,
        };
        if instance.is_none() && runtime.is_none() {
            return Err(not_found(id));
        }
        let models = self.models_for(&driver, status.as_ref());
        Ok(ProviderDetailViewModel::from_parts(
            id.to_string(),
            instance.as_ref(),
            runtime.as_ref(),
            status.as_ref(),
            models,
        ))
    }

    pub async fn market_catalog(&self, offline: bool) -> Result<AcpMarketCatalog, CliError> {
        if offline {
            let source = self.market_source();
            return match self.service.acp_market_catalog_offline(&source).await {
                Ok(catalog) => Ok(catalog),
                Err(ProviderServiceError::NotFound {
                    entity: "acp market cache",
                    ..
                }) => Err(CliError::new_with_hint(
                    "MARKET_CACHE_MISSING",
                    "no cached ACP marketplace snapshot is available offline",
                    "run 'aiwc provider market list' once with network access, or 'aiwc provider market refresh --yes'",
                )),
                Err(error) => Err(map_error(error)),
            };
        }
        self.service
            .acp_market_catalog(&self.market_source())
            .await
            .map_err(map_error)
    }

    pub async fn market_entry(&self, id: &str) -> Result<AcpMarketEntry, CliError> {
        let catalog = self.market_catalog(false).await?;
        catalog
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
            .ok_or_else(|| {
                CliError::new_with_hint(
                    "PROVIDER_NOT_FOUND",
                    format!("ACP marketplace entry not found: {id}"),
                    "run 'aiwc provider market list' to see the available entry ids",
                )
            })
    }

    // ---- marketplace writes -------------------------------------------

    pub async fn refresh_market(&self) -> Result<AcpMarketCatalog, CliError> {
        self.service
            .acp_market_catalog(&self.market_source())
            .await
            .map_err(map_error)
    }

    // ---- install / upgrade / uninstall --------------------------------

    pub async fn plan_install(
        &self,
        id: &str,
        distribution: RuntimeDistribution,
        version: Option<String>,
    ) -> Result<InstallPlan, CliError> {
        let entry = self.market_entry(id).await?;
        let form = resolve_form(&entry, distribution, None).map_err(|err| *err)?;
        let version = version.unwrap_or_else(|| entry.version.clone());
        plan_for(PlanAction::Install, &entry, form, version).map_err(|err| *err)
    }

    pub async fn plan_upgrade(
        &self,
        id: &str,
        distribution: RuntimeDistribution,
        version: Option<String>,
    ) -> Result<InstallPlan, CliError> {
        let driver = runtime_driver_for_agent(id);
        let existing = self
            .service
            .runtime_for(&driver)
            .await
            .map_err(map_error)?
            .ok_or_else(|| {
                CliError::new_with_hint(
                    "RUNTIME_NOT_FOUND",
                    format!("no installed ACP runtime for '{id}'"),
                    format!("run 'aiwc provider install {id}' first"),
                )
            })?;
        let installed_form = existing.form.filter(|form| form.is_managed());
        let entry = self.market_entry(id).await?;
        let form = resolve_form(&entry, distribution, installed_form).map_err(|err| *err)?;
        let version = version.unwrap_or_else(|| entry.version.clone());
        plan_for(PlanAction::Upgrade, &entry, form, version).map_err(|err| *err)
    }

    pub async fn apply_install(
        &self,
        plan: &InstallPlan,
    ) -> Result<ProviderRuntimeRecord, CliError> {
        let request = plan.request().ok_or_else(|| {
            CliError::new("INVALID_PARAMETER", "install plan carries no artifact")
        })?;
        let record = if plan.action.is_upgrade() {
            self.service
                .upgrade_managed_runtime(&plan.driver, request, None)
                .await
                .map_err(map_error)?
        } else {
            match request {
                ManagedRuntimeRequest::Binary(spec) => self
                    .service
                    .install_binary_runtime(&plan.driver, spec, None)
                    .await
                    .map_err(map_error)?,
                ManagedRuntimeRequest::Package(spec) => self
                    .service
                    .install_package_runtime(&plan.driver, spec, None)
                    .await
                    .map_err(map_error)?,
            }
        };
        if !plan.action.is_upgrade() {
            self.ensure_default_acp_instance(plan).await?;
        }
        Ok(record)
    }

    async fn ensure_default_acp_instance(&self, plan: &InstallPlan) -> Result<(), CliError> {
        let DriverKind::Custom(agent_id) = &plan.driver else {
            return Ok(());
        };
        let existing = self.service.list_instances().await.map_err(map_error)?;
        if existing
            .iter()
            .any(|record| effective_runtime_driver(&record.config) == plan.driver)
        {
            return Ok(());
        }
        let instance_id = ProviderInstanceId::parse(agent_id.as_str()).map_err(|error| {
            CliError::new(
                "INVALID_PARAMETER",
                format!("ACP agent id '{agent_id}' is not a valid provider instance id: {error}"),
            )
        })?;
        if self.find_instance(instance_id.as_str()).await?.is_some() {
            return Ok(());
        }
        let mut config = ProviderInstanceConfig::new(instance_id, DriverKind::GenericAcp);
        config.display_name = Some(plan.entry_name.clone());
        config.driver_config = Some(serde_json::json!({ "agent": agent_id }));
        self.service
            .create_instance(config, None)
            .await
            .map_err(map_error)?;
        Ok(())
    }

    pub async fn plan_uninstall(&self, id: &str) -> Result<UninstallPlan, CliError> {
        let instance = self.find_instance(id).await?;
        let driver = match &instance {
            Some(record) => effective_runtime_driver(&record.config),
            None => parse_driver(id).map_err(|err| *err)?,
        };
        let runtime = self
            .service
            .runtime_for(&driver)
            .await
            .map_err(map_error)?
            .ok_or_else(|| {
                CliError::new_with_hint(
                    "RUNTIME_NOT_FOUND",
                    format!("no installed ACP runtime for '{id}'"),
                    "run 'aiwc provider list' to see what is installed",
                )
            })?;
        if runtime.source == RuntimeSource::SystemPath && runtime.managed_dir.is_none() {
            return Err(CliError::new_with_hint(
                "RUNTIME_MANUAL_ONLY",
                format!("runtime '{}' is manually maintained", driver.as_str()),
                "the app only removes runtimes it installed itself; nothing was changed",
            ));
        }
        let enabled_instances = self
            .service
            .count_enabled_instances_for_driver(&driver)
            .await
            .map_err(map_error)?;
        Ok(UninstallPlan {
            id: id.to_string(),
            driver,
            managed_dir: runtime.managed_dir,
            enabled_instances,
        })
    }

    pub async fn apply_uninstall(&self, plan: &UninstallPlan) -> Result<(), CliError> {
        self.service
            .uninstall_runtime(&plan.driver)
            .await
            .map_err(map_error)
    }

    // ---- instance state ------------------------------------------------

    pub async fn set_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<ProviderToggleViewModel, CliError> {
        let record = self.require_instance(id).await?;
        let updated = self
            .service
            .set_instance_enabled(record.instance_id(), enabled)
            .await
            .map_err(map_error)?;
        let snapshot = self
            .service
            .status_snapshot(updated.instance_id())
            .await
            .map_err(map_error)?;
        Ok(ProviderToggleViewModel::from_status(&snapshot))
    }

    pub async fn check(
        &self,
        id: Option<&str>,
        deep: bool,
    ) -> Result<ProviderCheckViewModel, CliError> {
        let instances = match id {
            Some(id) => vec![self.require_instance(id).await?],
            None => self
                .service
                .list_instances()
                .await
                .map_err(map_error)?
                .into_iter()
                .filter(|record| record.config.enabled)
                .collect(),
        };
        let mut snapshots = Vec::with_capacity(instances.len());
        for record in &instances {
            let probe = if deep {
                self.service
                    .refresh_status(record.instance_id(), None)
                    .await
            } else {
                self.service.probe_active(record.instance_id()).await
            };
            match probe {
                Ok(snapshot) => snapshots.push(snapshot),
                Err(error) => snapshots.push(self.failure_snapshot(record, &error).await?),
            }
        }
        Ok(ProviderCheckViewModel::from_snapshots(
            if deep { "deep" } else { "active" },
            &snapshots,
        ))
    }

    pub async fn models(
        &self,
        id: &str,
        refresh: bool,
    ) -> Result<ProviderModelsViewModel, CliError> {
        let record = self.require_instance(id).await?;
        let snapshot = if refresh {
            self.service
                .refresh_status(record.instance_id(), None)
                .await
        } else {
            self.service.status_snapshot(record.instance_id()).await
        }
        .map_err(map_error)?;
        let driver = effective_runtime_driver(&record.config);
        let models = self.models_for(&driver, Some(&snapshot));
        Ok(ProviderModelsViewModel::from_parts_with_status(
            record.instance_id().as_str().to_string(),
            &driver,
            if refresh { "probe" } else { "cache" },
            snapshot.connectivity_status().as_str(),
            snapshot.models_retained,
            models,
        ))
    }

    // ---- helpers ------------------------------------------------------

    // Explicit host/env/process entrypoint boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    fn market_source(&self) -> String {
        std::env::var(MARKET_SOURCE_ENV)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| ACP_REGISTRY_SOURCE.to_string())
    }

    async fn find_instance(&self, id: &str) -> Result<Option<ProviderInstanceRecord>, CliError> {
        let Ok(instance_id) = ProviderInstanceId::parse(id) else {
            return Ok(None);
        };
        match self.service.get_instance(&instance_id).await {
            Ok(record) => Ok(Some(record)),
            Err(ProviderServiceError::NotFound { .. }) => Ok(None),
            Err(error) => Err(map_error(error)),
        }
    }

    async fn require_instance(&self, id: &str) -> Result<ProviderInstanceRecord, CliError> {
        self.find_instance(id).await?.ok_or_else(|| {
            CliError::new_with_hint(
                "PROVIDER_NOT_FOUND",
                format!("provider instance not found: {id}"),
                "run 'aiwc provider list' to see the instance ids",
            )
        })
    }

    /// Enriches the cached/probed catalog with static manifest metadata (deduped by slug).
    fn models_for(
        &self,
        driver: &DriverKind,
        snapshot: Option<&ProviderStatusSnapshot>,
    ) -> Vec<ModelDescriptor> {
        let probed = snapshot
            .map(|snapshot| snapshot.models.clone())
            .unwrap_or_default();
        self.service.manifest().enrich_models(driver, probed)
    }

    async fn failure_snapshot(
        &self,
        record: &ProviderInstanceRecord,
        error: &ProviderServiceError,
    ) -> Result<ProviderStatusSnapshot, CliError> {
        let mut snapshot = self
            .service
            .status_snapshot(record.instance_id())
            .await
            .map_err(map_error)?;
        snapshot.state = agent_contracts::ProviderHealthState::Error;
        snapshot.available = false;
        snapshot.error_code = Some(error.code().to_string());
        snapshot.message = Some(error.user_message());
        Ok(snapshot)
    }
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
