//! Curated ACP agent registry.
//!
//! The registry mirrors the public `agentclientprotocol.com` snapshot shape so a downloaded
//! `registry.json` can be parsed verbatim, while a small built-in catalog lets users launch
//! well-known agents without any network access.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use agent_contracts::ProviderError;
use serde::Deserialize;

/// One launchable distribution for a registry agent.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpDistribution {
    /// Node package runner distribution.
    #[serde(default)]
    pub npx: Option<AcpPackage>,
    /// Python package runner distribution.
    #[serde(default)]
    pub uvx: Option<AcpPackage>,
    /// Prebuilt binary distributions keyed by platform (`darwin-aarch64`, ...).
    #[serde(default)]
    pub binary: Option<BTreeMap<String, AcpBinary>>,
}

/// Package-runner distribution (`npx` / `uvx`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AcpPackage {
    /// Package name, optionally version-pinned.
    pub package: String,
    /// Extra arguments passed after the package name.
    pub args: Vec<String>,
    /// Environment variables required to launch the agent.
    pub env: BTreeMap<String, String>,
}

/// Prebuilt binary distribution for a single platform.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AcpBinary {
    /// Archive URL the binary can be downloaded from.
    pub archive: String,
    /// Executable path relative to the install root.
    pub cmd: String,
    /// Extra launch arguments.
    pub args: Vec<String>,
    /// Environment variables required to launch the agent.
    pub env: BTreeMap<String, String>,
}

/// One registry agent entry.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AcpRegistryAgent {
    /// Stable registry identifier (also the `driver_config.agent` value).
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Published version.
    pub version: String,
    /// Short description.
    pub description: String,
    /// Available distributions.
    pub distribution: AcpDistribution,
}

/// Parsed registry snapshot.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AcpRegistry {
    /// Snapshot schema version.
    pub version: String,
    /// Agents published in this snapshot.
    pub agents: Vec<AcpRegistryAgent>,
}

/// Concrete launch command resolved from a registry entry or custom configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LaunchSpec {
    /// Executable name or absolute path.
    pub program: String,
    /// Arguments passed verbatim.
    pub args: Vec<String>,
    /// Environment variables the agent requires.
    pub env: BTreeMap<String, String>,
}

impl AcpRegistry {
    /// Parses a registry snapshot downloaded from the ACP registry.
    pub fn from_json(json: &str) -> Result<Self, ProviderError> {
        serde_json::from_str(json).map_err(|error| ProviderError::Validation {
            message: format!("invalid ACP registry snapshot: {error}"),
        })
    }

    /// Returns the built-in catalog shipped with the engine.
    pub fn builtin() -> Self {
        Self::from_json(include_str!("registry_builtin.json"))
            .expect("built-in ACP registry snapshot is valid")
    }

    /// Looks up an agent by registry ID.
    pub fn agent(&self, id: &str) -> Option<&AcpRegistryAgent> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    /// Returns every registry agent sorted by display name.
    pub fn catalog(&self) -> Vec<&AcpRegistryAgent> {
        let mut agents: Vec<&AcpRegistryAgent> = self.agents.iter().collect();
        agents.sort_by(|left, right| left.name.cmp(&right.name));
        agents
    }

    /// Resolves a registry agent into a launch command.
    ///
    /// `install_root` is where prebuilt binary distributions are expected to live. Package-runner
    /// distributions resolve without any installation.
    pub fn resolve(&self, id: &str, install_root: &Path) -> Result<LaunchSpec, ProviderError> {
        let agent = self.agent(id).ok_or_else(|| ProviderError::Validation {
            message: format!("ACP registry agent '{id}' is unknown"),
        })?;
        let distribution = &agent.distribution;
        if let Some(package) = &distribution.npx {
            if package.package.trim().is_empty() {
                return Err(invalid(id, "npx package name is empty"));
            }
            let mut args = vec!["-y".to_string(), package.package.clone()];
            args.extend(package.args.iter().cloned());
            return Ok(LaunchSpec {
                program: "npx".to_string(),
                args,
                env: package.env.clone(),
            });
        }
        if let Some(package) = &distribution.uvx {
            if package.package.trim().is_empty() {
                return Err(invalid(id, "uvx package name is empty"));
            }
            let mut args = vec![package.package.clone()];
            args.extend(package.args.iter().cloned());
            return Ok(LaunchSpec {
                program: "uvx".to_string(),
                args,
                env: package.env.clone(),
            });
        }
        let platform = platform_key();
        let binary = distribution
            .binary
            .as_ref()
            .and_then(|binaries| binaries.get(platform).or_else(|| binaries.get("universal")))
            .ok_or_else(|| {
                invalid(
                    id,
                    &format!("no npx/uvx distribution and no binary for '{platform}'"),
                )
            })?;
        let program = resolve_installed_binary(install_root, id, binary)?;
        Ok(LaunchSpec {
            program,
            args: binary.args.clone(),
            env: binary.env.clone(),
        })
    }
}

fn resolve_installed_binary(
    install_root: &Path,
    id: &str,
    binary: &AcpBinary,
) -> Result<String, ProviderError> {
    if binary.cmd.trim().is_empty() {
        return Err(invalid(id, "binary distribution is missing `cmd`"));
    }
    let relative = binary.cmd.trim_start_matches("./");
    let candidate: PathBuf = install_root.join("registry").join(id).join(relative);
    if candidate.is_file() {
        return Ok(candidate.to_string_lossy().into_owned());
    }
    Err(ProviderError::RuntimeUnavailable {
        message: format!(
            "ACP registry agent '{id}' ships a prebuilt binary; install it from {} first",
            binary.archive
        ),
    })
}

fn invalid(id: &str, detail: &str) -> ProviderError {
    ProviderError::Validation {
        message: format!("ACP registry agent '{id}': {detail}"),
    }
}

/// Returns the registry platform key for the running host.
pub fn platform_key() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", "x86_64") => "darwin-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("linux", "x86_64") => "linux-x86_64",
        ("windows", "x86_64") => "windows-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        _ => "universal",
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
