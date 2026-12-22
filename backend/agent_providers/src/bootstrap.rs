//! Idempotent seeding of the built-in provider default instances.
//!
//! The M001 control-plane migration only creates the `provider_instances` table;
//! it seeds no rows. Every host boot (desktop resident host, startup self-check,
//! and the `aiwc` CLI) must therefore materialize one default instance per
//! first-class built-in driver (Claude / Codex / Antigravity) so the execution
//! bridge and the provider workspace always have something to address.
//!
//! Default instances are seeded as [`StorageLayout::NativePrimary`]: a single local
//! machine reuses the developer's real `~/.codex` / `~/.claude` / Antigravity home.
//! Isolating an empty directory there does not isolate anything — it hides the login
//! state and breaks every live handshake.
//!
//! Seeding is strictly additive and **driver-scoped**: if *any* instance already
//! exists for a driver, the user has already configured it, so nothing is created
//! and their edits are never overwritten or duplicated.

use std::sync::Arc;

use agent_contracts::{
    DriverKind, ProviderAdapter, ProviderInstanceConfig, ProviderInstanceId, StorageLayout,
};

use crate::error::ProviderServiceError;
use crate::execution_bridge::AssetCoreExecutionBridge;
use crate::paths::ControlPlanePaths;
use crate::runtime::OPENCODE_AGENT_ID;
use crate::service::{ProviderService, ProviderServiceOptions};

/// Booted control plane shared by desktop and CLI composition roots.
pub struct ControlPlaneBootstrap {
    pub service: Arc<ProviderService>,
    pub execution_bridge: Arc<AssetCoreExecutionBridge>,
}

/// First-class built-in drivers that always receive a default instance.
pub const BUILTIN_PROVIDER_DRIVERS: [DriverKind; 3] = [
    DriverKind::Claude,
    DriverKind::Codex,
    DriverKind::Antigravity,
];

/// Locally provisioned engines the boot sequence discovers on the host `PATH`.
///
/// Derived from [`BUILTIN_PROVIDER_DRIVERS`] plus the two engines that have no first-class
/// driver: `opencode` speaks ACP natively (`opencode acp`) and is therefore served by the
/// generic ACP driver through a registry agent reference. Keeping one source means adding a
/// built-in driver cannot silently leave it out of PATH discovery.
pub fn local_runtime_drivers() -> Vec<DriverKind> {
    let mut drivers = BUILTIN_PROVIDER_DRIVERS.to_vec();
    drivers.push(DriverKind::OpenCode);
    drivers.push(DriverKind::CodeBuddy);
    drivers
}

/// Opens `control_plane.sqlite`, registers host-supplied adapters, seeds default
/// built-in instances, optionally discovers local host runtimes, and primes the
/// execution bridge cache.
pub async fn bootstrap_control_plane<F>(
    options: ProviderServiceOptions,
    discover_builtin_runtimes: bool,
    build_adapters: F,
) -> Result<ControlPlaneBootstrap, ProviderServiceError>
where
    F: FnOnce(&ControlPlanePaths) -> Vec<Arc<dyn ProviderAdapter>>,
{
    let service = Arc::new(ProviderService::open(options).await?);
    for adapter in build_adapters(service.paths()) {
        service.register_adapter(adapter);
    }
    service.ensure_builtin_provider_instances().await?;
    if discover_builtin_runtimes {
        if let Err(error) = service
            .discover_all_runtimes(&local_runtime_drivers())
            .await
        {
            tracing::warn!(
                action = "providers.bootstrap.discover_runtimes",
                error = %error,
                "best-effort runtime discovery failed during control-plane boot"
            );
        }
        if let Err(error) = service.ensure_local_opencode_instance().await {
            tracing::warn!(
                action = "providers.bootstrap.ensure_local_instances",
                error = %error,
                "best-effort local OpenCode instance seeding failed during control-plane boot"
            );
        }
        if let Err(error) = service.ensure_local_codebuddy_instance().await {
            tracing::warn!(
                action = "providers.bootstrap.ensure_local_instances",
                error = %error,
                "best-effort local CodeBuddy instance seeding failed during control-plane boot"
            );
        }
    }
    let execution_bridge = service.execution_bridge();
    execution_bridge.refresh_cache().await?;
    Ok(ControlPlaneBootstrap {
        service,
        execution_bridge,
    })
}

impl ProviderService {
    /// Ensures one default instance exists for every built-in driver.
    ///
    /// Returns the ids of the instances created by *this* call (empty when
    /// nothing was needed), so a caller can observe first-boot seeding without a
    /// second query. Safe to call on every boot: a driver that already owns any
    /// instance is skipped wholesale, preserving user configuration.
    pub async fn ensure_builtin_provider_instances(
        &self,
    ) -> Result<Vec<ProviderInstanceId>, ProviderServiceError> {
        let mut created = Vec::new();
        for driver in BUILTIN_PROVIDER_DRIVERS {
            if self
                .repository()
                .count_instances_for_driver(&driver)
                .await?
                > 0
            {
                continue;
            }
            let instance_id = default_instance_id(&driver)?;
            let mut config = ProviderInstanceConfig::new(instance_id.clone(), driver.clone());
            config.display_name = Some(driver.display_name().to_string());
            config.storage_layout = StorageLayout::NativePrimary;
            self.create_instance(config, None).await?;
            created.push(instance_id);
        }
        Ok(created)
    }

    /// Seeds the default instance of the locally discovered OpenCode runtime.
    ///
    /// OpenCode is the only engine seeded here: it has no first-class driver, so when the
    /// host `PATH` probe recorded an `opencode` runtime, a single generic-ACP instance is
    /// prepared idempotently. Its binary, the `acp` sub-command and the runtime environment
    /// are hydrated from the ledger at probe/session time, so the instance row never
    /// duplicates launch details.
    pub async fn ensure_local_opencode_instance(
        &self,
    ) -> Result<Vec<ProviderInstanceId>, ProviderServiceError> {
        let mut created = Vec::new();
        let opencode = DriverKind::OpenCode;
        if self.repository().get_runtime(&opencode).await?.is_none() {
            return Ok(created);
        }
        let instance_id = ProviderInstanceId::parse(OPENCODE_AGENT_ID).map_err(|error| {
            ProviderServiceError::invalid(format!(
                "default OpenCode instance id is invalid: {error}"
            ))
        })?;
        if self
            .repository()
            .get_instance(&instance_id)
            .await?
            .is_some()
        {
            return Ok(created);
        }
        let mut config = ProviderInstanceConfig::new(instance_id.clone(), DriverKind::OpenCode);
        config.display_name = Some("OpenCode".to_string());
        config.storage_layout = StorageLayout::NativePrimary;
        config.driver_config = Some(serde_json::json!({ "agent": OPENCODE_AGENT_ID }));
        self.create_instance(config, None).await?;
        created.push(instance_id);
        Ok(created)
    }

    /// Seeds the machine's native-primary CodeBuddy slot once the `codebuddy` runtime is
    /// discovered on `PATH`.
    ///
    /// Imported CodeBuddy accounts are `AuthOverlay` instances, so we check specifically for a
    /// `NativePrimary` slot (or the canonical `codebuddy` instance id) before creating one.
    pub async fn ensure_local_codebuddy_instance(
        &self,
    ) -> Result<Vec<ProviderInstanceId>, ProviderServiceError> {
        let mut created = Vec::new();
        let codebuddy = DriverKind::CodeBuddy;
        if self.repository().get_runtime(&codebuddy).await?.is_none() {
            return Ok(created);
        }
        if self
            .repository()
            .find_native_primary_instance_id(&codebuddy)
            .await?
            .is_some()
        {
            return Ok(created);
        }
        let instance_id = default_instance_id(&codebuddy)?;
        if self
            .repository()
            .get_instance(&instance_id)
            .await?
            .is_some()
        {
            return Ok(created);
        }
        let mut config = ProviderInstanceConfig::new(instance_id.clone(), codebuddy);
        config.display_name = Some("CodeBuddy".to_string());
        config.storage_layout = StorageLayout::NativePrimary;
        self.create_instance(config, None).await?;
        created.push(instance_id);
        Ok(created)
    }
}

fn default_instance_id(driver: &DriverKind) -> Result<ProviderInstanceId, ProviderServiceError> {
    ProviderInstanceId::parse(driver.as_str()).map_err(|error| {
        ProviderServiceError::invalid(format!(
            "default provider instance id '{}' is invalid: {error}",
            driver.as_str()
        ))
    })
}

#[cfg(test)]
#[path = "bootstrap_tests.rs"]
mod tests;
