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

use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId};

use crate::error::ProviderServiceError;
use crate::service::ProviderService;

/// First-class built-in drivers that always receive a default instance.
pub const BUILTIN_PROVIDER_DRIVERS: [DriverKind; 3] = [
    DriverKind::Claude,
    DriverKind::Codex,
    DriverKind::Antigravity,
];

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
