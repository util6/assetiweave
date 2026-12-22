//! Passive provider health checks.
//!
//! Background status polling must never spawn a full provider session: doing so can trigger
//! external MCP servers, hooks, login popups, or quota consumption. The passive probe only
//! resolves the executable and validates static configuration.

use agent_contracts::{
    CapabilityProbeState, DriverKind, ProbeMode, ProviderAuthStatus, ProviderCapabilities,
    ProviderHealthState, ProviderInstanceConfig, ProviderStatusSnapshot,
};
use chrono::Utc;

use crate::infrastructure::host_process::resolve_host_executable;

/// Confirmation state for a driver whose capabilities are a pure function of the detected
/// binary version.
///
/// A declaration is only as trustworthy as the version it was made for. With no detected
/// version there is nothing to bind the verdict to, so the snapshot stays unprobed instead of
/// claiming confirmation it cannot back.
pub fn declared_probe_state(version: Option<&str>) -> CapabilityProbeState {
    match version.map(str::trim).filter(|version| !version.is_empty()) {
        Some(_) => CapabilityProbeState::Confirmed,
        None => CapabilityProbeState::Unprobed,
    }
}

/// Builds a [`ProviderStatusSnapshot`] without launching the provider process.
///
/// `capabilities` is taken verbatim from the caller, but its confirmation state is forced to
/// [`CapabilityProbeState::Unprobed`]: nothing here shook hands, so a caller must never be
/// able to hand a passive snapshot a set of pre-filled `true`s and have them read as truth.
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
        // Passive checks never perform a live handshake or auth validation.
        ProviderHealthState::Warning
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
        probed_version: None,
        probed_config_fingerprint: None,
        capabilities: ProviderCapabilities {
            probe_state: CapabilityProbeState::Unprobed,
            ..capabilities.clone()
        },
        models: Vec::new(),
        models_retained: false,
        usage_limits: None,
        checked_at: Utc::now(),
        error_code: (!available).then(|| "provider_unavailable".to_string()),
        message,
        retryable: None,
        cooldown_until: None,
        model_verifications: Default::default(),
        last_probe_session: None,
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
