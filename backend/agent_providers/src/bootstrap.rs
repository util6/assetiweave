//! Idempotent seeding of the built-in provider default instances.
//!
//! The M001 control-plane migration only creates the `provider_instances` table;
//! it seeds no rows. Every host boot (desktop resident host, startup self-check,
//! and the `aiwc` CLI) must therefore materialize one default instance per
//! first-class built-in driver (Claude / Codex / Antigravity) so the execution
//! bridge and the provider workspace always have something to address.
//!
//! Seeding is strictly additive and **driver-scoped**: if *any* instance already
//! exists for a driver, the user has already configured it, so nothing is created
//! and their edits are never overwritten or duplicated.

use std::sync::Arc;

use agent_contracts::{DriverKind, ProviderAdapter, ProviderInstanceConfig, ProviderInstanceId};

use crate::error::ProviderServiceError;
use crate::execution_bridge::AssetCoreExecutionBridge;
use crate::paths::ControlPlanePaths;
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
            .discover_all_runtimes(&BUILTIN_PROVIDER_DRIVERS)
            .await
        {
            tracing::warn!(
                action = "providers.bootstrap.discover_runtimes",
                error = %error,
                "best-effort runtime discovery failed during control-plane boot"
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
            self.create_instance(config, None).await?;
            created.push(instance_id);
        }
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
