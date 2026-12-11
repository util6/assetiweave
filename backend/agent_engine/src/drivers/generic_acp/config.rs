//! Instance configuration parsing for the strict generic ACP driver.
//!
//! A generic instance launches either a curated ACP registry agent (`driver_config.agent`) or a
//! user-provided local command (`driver_config.command`). No vendor-specific branching lives here.

use std::collections::BTreeMap;

use agent_contracts::{DriverKind, ProviderError, ProviderInstanceConfig};
use serde::Deserialize;

use super::registry::{AcpRegistry, DistributionPreference, LaunchSpec};
use crate::sandbox::SandboxPlan;

/// `driver_config` payload accepted by the generic ACP driver.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GenericAcpConfig {
    /// ACP registry agent ID (for example `example-agent`).
    #[serde(default)]
    pub agent: Option<String>,
    /// Custom local ACP executable; mutually exclusive with `agent`.
    #[serde(default)]
    pub command: Option<String>,
    /// Extra arguments appended after the resolved command arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Additional environment variables merged into the launch environment.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Which ACP distribution to launch (`auto` / `binary` / `npx` / `uvx`).
    ///
    /// This struct is `deny_unknown_fields`: every key the detail panel writes MUST be
    /// declared here, otherwise saving succeeds and the next launch fails to parse.
    #[serde(default)]
    pub distribution_preference: Option<String>,
    /// Informational authentication method surfaced to the child process. ACP has no
    /// standardized auth-method field, so it is exported as `ASSETIWEAVE_ACP_AUTH_METHOD`.
    #[serde(default)]
    pub auth_method: Option<String>,
}

/// Parses and validates the instance `driver_config` payload for a neutral generic instance.
pub fn parse_instance_config(
    config: &ProviderInstanceConfig,
) -> Result<GenericAcpConfig, ProviderError> {
    parse_instance_config_for(config, &[])
}

/// Parses and validates the instance `driver_config` payload.
///
/// `extra_drivers` are the driver kinds a first-class wrapper owns and delegates here. The list
/// is supplied by the caller so this module never names a vendor: the protocol is shared, the
/// vendor policy is not.
pub fn parse_instance_config_for(
    config: &ProviderInstanceConfig,
    extra_drivers: &[DriverKind],
) -> Result<GenericAcpConfig, ProviderError> {
    let neutral = matches!(
        config.driver,
        DriverKind::GenericAcp | DriverKind::Custom(_)
    );
    if !neutral && !extra_drivers.contains(&config.driver) {
        return Err(invalid(format!(
            "driver '{}' is not served by the generic ACP driver",
            config.driver
        )));
    }
    let payload = config.driver_config.as_ref().ok_or_else(|| {
        invalid("generic ACP instances require `driver_config` with `agent` or `command`")
    })?;
    let parsed: GenericAcpConfig =
        serde_json::from_value(payload.clone()).map_err(|error| invalid(error.to_string()))?;
    if parsed.agent.is_some() && parsed.command.is_some() {
        return Err(invalid(
            "`driver_config.agent` and `driver_config.command` are mutually exclusive",
        ));
    }
    if parsed.agent.is_none() && parsed.command.is_none() && config.binary_override_path.is_none() {
        return Err(invalid(
            "generic ACP instances require `agent`, `command`, or `binary_override_path`",
        ));
    }
    if let Some(command) = &parsed.command {
        if command.trim().is_empty() || command.contains('\0') {
            return Err(invalid(
                "`driver_config.command` must be a non-empty executable",
            ));
        }
    }
    for argument in &parsed.args {
        if argument.contains('\0') {
            return Err(invalid("launch arguments must not contain NUL bytes"));
        }
    }
    // Fail fast on a bad preference instead of launching with an unexpected runner.
    DistributionPreference::parse(parsed.distribution_preference.as_deref())?;
    if let Some(method) = parsed.auth_method.as_deref() {
        if method.contains('\0') {
            return Err(invalid("`driver_config.authMethod` must not contain NUL"));
        }
    }
    Ok(parsed)
}

/// Resolves the final launch command, honoring binary overrides and portable path anchors.
pub fn resolve_launch(
    config: &ProviderInstanceConfig,
    parsed: &GenericAcpConfig,
    registry: &AcpRegistry,
    plan: &SandboxPlan,
) -> Result<LaunchSpec, ProviderError> {
    let install_root = plan.data().join("acp-registry");
    let mut spec = match (&parsed.command, &parsed.agent) {
        (Some(command), _) => LaunchSpec {
            program: expand_anchor(command, plan),
            args: Vec::new(),
            env: BTreeMap::new(),
        },
        (None, Some(agent)) => match registry.resolve(
            agent,
            &install_root,
            DistributionPreference::parse(parsed.distribution_preference.as_deref())?,
        ) {
            Ok(resolved) => resolved,
            Err(_) if config.binary_override_path.is_some() => LaunchSpec {
                program: String::new(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            Err(error) => return Err(error),
        },
        (None, None) => LaunchSpec {
            program: String::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
        },
    };
    if let Some(override_path) = &config.binary_override_path {
        spec.program = expand_anchor(override_path.as_str(), plan);
    }
    if spec.program.trim().is_empty() {
        return Err(invalid("resolved ACP executable is empty"));
    }
    spec.args.extend(config.launch_args.iter().cloned());
    spec.args.extend(parsed.args.iter().cloned());
    for (key, value) in &parsed.env {
        spec.env.insert(key.clone(), value.clone());
    }
    // `authMethod` has no ACP launch flag; expose it to the child process as an env hint
    // so a driver-specific wrapper can honor it without a new argv convention.
    if let Some(method) = parsed.auth_method.as_deref().map(str::trim) {
        if !method.is_empty() {
            spec.env.insert(
                "ASSETIWEAVE_ACP_AUTH_METHOD".to_string(),
                method.to_string(),
            );
        }
    }
    Ok(spec)
}

/// Expands ADR-0020 portable anchors against the instance sandbox.
fn expand_anchor(raw: &str, plan: &SandboxPlan) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return plan.home().to_string_lossy().into_owned();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return plan.home().join(rest).to_string_lossy().into_owned();
    }
    for (anchor, root) in [
        ("@config", plan.config()),
        ("@local-data", plan.data()),
        ("@data", plan.data()),
        ("@cache", plan.cache()),
    ] {
        if trimmed == anchor {
            return root.to_string_lossy().into_owned();
        }
        if let Some(rest) = trimmed.strip_prefix(&format!("{anchor}/")) {
            return root.join(rest).to_string_lossy().into_owned();
        }
    }
    trimmed.to_string()
}

fn invalid(message: impl Into<String>) -> ProviderError {
    ProviderError::Validation {
        message: message.into(),
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
