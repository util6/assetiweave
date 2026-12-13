//! Per-driver default account resolution and free-text `plan_label` precedence.
//!
//! Split out of `service.rs` so the control-plane defaults and label precedence live cleanly as
//! inherent [`ProviderService`] methods without widening private repository access.

use std::collections::HashMap;

use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId, StorageLayout};

use crate::{domain::ProviderInstanceRecord, error::ProviderServiceError};

use super::ProviderService;

/// Trims an optional free-text plan label, collapsing empty strings to `None`.
pub(crate) fn normalize_plan_label(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Applies a live-probed `plan_label` (`"probe"` tier — highest priority).
pub(crate) fn apply_probed_plan_label(
    config: &mut ProviderInstanceConfig,
    probed: Option<&str>,
) -> bool {
    let Some(label) = normalize_plan_label(probed) else {
        return false;
    };
    if config.plan_label.as_deref() == Some(label.as_str())
        && config.plan_label_source.as_deref() == Some("probe")
    {
        return false;
    }
    config.plan_label = Some(label);
    config.plan_label_source = Some("probe".to_string());
    true
}

/// Applies an imported `plan_label` (`"import"` tier — never overwrites `"manual"` or `"probe"`).
pub(crate) fn apply_imported_plan_label(
    config: &mut ProviderInstanceConfig,
    imported: Option<&str>,
) {
    let Some(label) = normalize_plan_label(imported) else {
        return;
    };
    if matches!(
        config.plan_label_source.as_deref(),
        Some("probe" | "manual")
    ) {
        return;
    }
    config.plan_label = Some(label);
    config.plan_label_source = Some("import".to_string());
}

/// Applies a user-entered free-text `plan_label` (`"manual"` tier), or clears it when blank/None.
pub fn apply_manual_plan_label(config: &mut ProviderInstanceConfig, manual: Option<&str>) {
    match normalize_plan_label(manual) {
        Some(label) => {
            config.plan_label = Some(label);
            config.plan_label_source = Some("manual".to_string());
        }
        None => {
            config.plan_label = None;
            config.plan_label_source = None;
        }
    }
}

/// Resolves one driver's effective default account from pre-loaded rows:
/// 1. Explicit `provider_driver_defaults` entry (if it still exists, matches driver, and is enabled).
/// 2. First enabled `StorageLayout::NativePrimary` instance for that driver.
/// 3. First enabled instance for that driver.
fn resolve_default_from_slices(
    driver: &DriverKind,
    explicit: Option<&ProviderInstanceId>,
    instances: &[ProviderInstanceRecord],
) -> Option<ProviderInstanceId> {
    if let Some(explicit_id) = explicit {
        if instances.iter().any(|record| {
            record.config.instance_id == *explicit_id
                && record.config.driver == *driver
                && record.config.enabled
        }) {
            return Some(explicit_id.clone());
        }
    }

    if let Some(native_primary) = instances.iter().find(|record| {
        record.config.driver == *driver
            && record.config.enabled
            && record.config.storage_layout == StorageLayout::NativePrimary
    }) {
        return Some(native_primary.config.instance_id.clone());
    }

    instances
        .iter()
        .find(|record| record.config.driver == *driver && record.config.enabled)
        .map(|record| record.config.instance_id.clone())
}

impl ProviderService {
    /// Persists the explicit default account for `driver`.
    ///
    /// Disabled instances and instances owned by a different driver are rejected. Never mutates
    /// [`StorageLayout::NativePrimary`].
    pub async fn set_driver_default_instance(
        &self,
        driver: &DriverKind,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let record = self.get_instance(instance_id).await?;
        if &record.config.driver != driver {
            return Err(ProviderServiceError::invalid(format!(
                "instance '{}' belongs to driver '{}', not '{}'",
                instance_id, record.config.driver, driver
            )));
        }
        if !record.config.enabled {
            return Err(ProviderServiceError::invalid(format!(
                "disabled instance '{}' cannot be set as default for '{}'",
                instance_id, driver
            )));
        }
        self.repository
            .set_driver_default_instance(driver, instance_id)
            .await?;
        Ok(record)
    }

    /// Resolves the effective default account id for `driver`.
    pub async fn resolve_driver_default_instance_id(
        &self,
        driver: &DriverKind,
    ) -> Result<Option<ProviderInstanceId>, ProviderServiceError> {
        let explicit = self.repository.get_driver_default_instance(driver).await?;
        let instances = self.repository.list_instances().await?;
        Ok(resolve_default_from_slices(
            driver,
            explicit.as_ref(),
            &instances,
        ))
    }

    /// Resolves the effective default account id for every driver that has at least one enabled instance.
    pub async fn list_resolved_driver_defaults(
        &self,
    ) -> Result<HashMap<DriverKind, ProviderInstanceId>, ProviderServiceError> {
        let explicits = self.repository.list_driver_default_instances().await?;
        let instances = self.repository.list_instances().await?;

        let mut drivers = Vec::new();
        for record in &instances {
            if !drivers.contains(&record.config.driver) {
                drivers.push(record.config.driver.clone());
            }
        }

        let mut resolved = HashMap::with_capacity(drivers.len());
        for driver in drivers {
            if let Some(id) =
                resolve_default_from_slices(&driver, explicits.get(&driver), &instances)
            {
                resolved.insert(driver, id);
            }
        }
        Ok(resolved)
    }

    /// Persists a probed `plan_label` with `"probe"` provenance if non-empty.
    pub(crate) async fn sync_probed_plan_label(
        &self,
        instance_id: &ProviderInstanceId,
        probed: Option<&str>,
    ) -> Result<(), ProviderServiceError> {
        if normalize_plan_label(probed).is_none() {
            return Ok(());
        }
        let record = self.get_instance(instance_id).await?;
        let mut config = record.config.clone();
        if !apply_probed_plan_label(&mut config, probed) {
            return Ok(());
        }
        self.update_instance(config, None).await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "service_defaults_tests.rs"]
mod tests;
