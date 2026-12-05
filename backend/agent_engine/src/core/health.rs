//! Passive provider health checks.
//!
//! Background status polling must never spawn a full provider session: doing so can trigger
//! external MCP servers, hooks, login popups, or quota consumption. The passive probe only
//! resolves the executable and validates static configuration.

use agent_contracts::{
    DriverKind, ProbeMode, ProviderAuthStatus, ProviderCapabilities, ProviderHealthState,
    ProviderInstanceConfig, ProviderStatusSnapshot,
};
use chrono::Utc;

use crate::infrastructure::host_process::resolve_host_executable;

/// Builds a [`ProviderStatusSnapshot`] without launching the provider process.
pub fn passive_status(
    config: &ProviderInstanceConfig,
    capabilities: &ProviderCapabilities,
    binary: &str,
) -> ProviderStatusSnapshot {
    let config_error = config.validate().err();
    let executable = resolve_host_executable(binary);
    let installed = executable.is_some();
    let available = installed && config_error.is_none() && config.enabled;
    let state = if !config.enabled {
        ProviderHealthState::Disabled
    } else if available {
        ProviderHealthState::Ready
    } else {
        ProviderHealthState::Error
    };
    let message = if let Some(error) = config_error {
        Some(error.to_string())
    } else if !config.enabled {
        Some("instance is disabled".to_string())
    } else if !installed {
        Some(format!("executable '{binary}' was not found on PATH"))
    } else {
        None
    };
    ProviderStatusSnapshot {
        instance_id: config.instance_id.clone(),
        driver: config.driver.clone(),
        display_name: config.display_name.clone(),
        enabled: config.enabled,
        installed,
        available,
        state,
        auth_status: ProviderAuthStatus::Unknown,
        account_identifier: config.account_identifier.clone(),
        version: None,
        capabilities: capabilities.clone(),
        models: Vec::new(),
        models_retained: false,
        usage_limits: None,
        checked_at: Utc::now(),
        error_code: (!available).then(|| "provider_unavailable".to_string()),
        message,
    }
}

/// Documents the probe contract: passive mode never launches a session.
pub const fn mode_allows_process_spawn(mode: ProbeMode) -> bool {
    matches!(mode, ProbeMode::ActiveRefresh)
}

/// Convenience helper returning the driver kind of a configured instance.
pub fn configured_driver(config: &ProviderInstanceConfig) -> &DriverKind {
    &config.driver
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
