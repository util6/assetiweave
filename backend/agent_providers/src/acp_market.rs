//! Read-only ACP marketplace catalog synthesis.
//!
//! `agent_providers` owns the independent ACP business domain. This module
//! parses the official ACP `registry.json` snapshot (fetched through
//! [`plugin_manager::RegistryClient`] under a dedicated cache namespace),
//! filters agents that are already deep-managed by a first-class driver,
//! declares each entry's usable distribution forms for the current host, and
//! combines the local runtime ledger with [`plugin_manager::UpdateStatus`] into
//! a complete four-state catalog view.
//!
//! The synthesis is deliberately read-only: installing, upgrading and removing
//! runtimes belongs to a later ticket. All remote access is asynchronous and is
//! delegated to the substrate so this crate never hand-rolls HTTP streams or
//! compares version strings by hand.

use std::collections::{BTreeMap, HashMap};

use agent_contracts::DriverKind;
use chrono::{DateTime, Utc};
use plugin_manager::{PackageRunnerKind, RegistryClient, RegistryDocumentOrigin, UpdateStatus};
use serde::Deserialize;

use crate::{
    domain::{ProviderRuntimeRecord, RuntimeSource},
    error::ProviderServiceError,
    repository::ProviderRepository,
    runtime::{BinaryArchiveInstall, PackageRuntimeInstall},
};

/// Dedicated cache namespace so ACP snapshots never collide with the
/// conversation-adapter market or a future MCP market.
pub const ACP_MARKET_NAMESPACE: &str = "com.assetiweave.acp-market";

/// Default official ACP registry endpoint.
pub const ACP_REGISTRY_SOURCE: &str = "https://agentclientprotocol.com/registry.json";

/// Curated snapshot shipped for offline cold-start so the catalog is never empty.
pub const ACP_MARKET_BUILTIN: &str = include_str!("acp_market_builtin.json");

// ---- raw registry snapshot (shape mirrors the public ACP registry) ----------

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct AcpRegistrySnapshot {
    agents: Vec<AcpAgent>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct AcpAgent {
    id: String,
    name: String,
    version: String,
    description: String,
    distribution: AcpDistribution,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct AcpDistribution {
    npx: Option<AcpPackage>,
    uvx: Option<AcpPackage>,
    binary: Option<BTreeMap<String, AcpBinary>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct AcpPackage {
    package: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct AcpBinary {
    archive: String,
    cmd: String,
    sha256: Option<String>,
    size: Option<u64>,
    args: Vec<String>,
    env: BTreeMap<String, String>,
}

// ---- synthesized catalog view ----------------------------------------------

/// Usable launch/install form declared by a catalog entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpDistributionKind {
    /// Prebuilt binary archive selected per host platform.
    Binary,
    /// Node package runner (`npx`).
    Npx,
    /// Python package runner (`uvx`).
    Uvx,
    /// Locally registered custom command (never produced by a registry snapshot;
    /// populated when a user pilots their own build in a later ticket).
    CustomCommand,
}

impl AcpDistributionKind {
    /// Stable machine-readable code for the frontend.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Npx => "npx",
            Self::Uvx => "uvx",
            Self::CustomCommand => "custom_command",
        }
    }
}

/// One declared distribution form with its host-platform verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcpDistributionAvailability {
    /// Which form this is.
    pub kind: AcpDistributionKind,
    /// Host platform key considered for a binary distribution (`None` otherwise).
    pub platform: Option<String>,
    /// Whether a launchable build exists for this host. Non-binary forms are
    /// always matched; a binary with no build for the host is flagged `false`.
    pub platform_matched: bool,
    /// Every platform key the binary distribution declares (binary only).
    pub available_platforms: Vec<String>,
    /// Package spec for `npx` / `uvx`.
    pub package: Option<String>,
    /// Archive URL for a host-matched binary.
    pub archive: Option<String>,
    /// Executable path for a host-matched binary.
    pub command: Option<String>,
    /// Upstream SHA-256 declared by the registry, when present.
    pub sha256: Option<String>,
    /// Declared archive size (progress hint only).
    pub size: Option<u64>,
    /// Literal launch arguments declared for this form.
    pub args: Vec<String>,
    /// Launch environment declared for this form.
    pub env: BTreeMap<String, String>,
}

/// One synthesized ACP marketplace entry.
#[derive(Clone, Debug, PartialEq)]
pub struct AcpMarketEntry {
    /// Stable registry id (also the runtime driver identity, see [`runtime_driver_for_agent`]).
    pub id: String,
    pub name: String,
    /// Version published by the registry snapshot.
    pub version: String,
    pub description: String,
    /// Declared usable forms for this host.
    pub distributions: Vec<AcpDistributionAvailability>,
    /// Whether a runtime is recorded for this entry locally.
    pub installed: bool,
    /// Whether the recorded runtime is app-managed (upgradeable/removable).
    pub managed: bool,
    /// Locally installed version from the runtime ledger.
    pub local_version: Option<String>,
    /// Four-state verdict, present only for installed entries.
    pub update: Option<UpdateStatus>,
}

impl AcpMarketEntry {
    /// The host-matched binary build declared by this entry, if any.
    pub fn usable_binary(&self) -> Option<&AcpDistributionAvailability> {
        self.distributions.iter().find(|form| {
            form.kind == AcpDistributionKind::Binary
                && form.platform_matched
                && form.archive.is_some()
                && form.command.is_some()
        })
    }

    /// The first declared package form of `kind`.
    pub fn package_form(&self, kind: AcpDistributionKind) -> Option<&AcpDistributionAvailability> {
        self.distributions
            .iter()
            .find(|form| form.kind == kind && form.package.is_some())
    }

    /// Builds the binary/archive install request for this entry's host build.
    ///
    /// A missing upstream digest is preserved as `None`; the installer then
    /// applies [`plugin_manager::VerificationPolicy::AllowUnsigned`].
    pub fn binary_install(&self) -> Option<BinaryArchiveInstall> {
        let form = self.usable_binary()?;
        Some(BinaryArchiveInstall {
            archive_url: form.archive.clone()?,
            sha256: form.sha256.clone(),
            size: form.size,
            command: form.command.clone()?,
            version: self.version.clone(),
            args: form.args.clone(),
            env: form.env.clone(),
        })
    }

    /// Builds an `npx` / `uvx` install request for this entry.
    pub fn package_install(&self, kind: PackageRunnerKind) -> Option<PackageRuntimeInstall> {
        let distribution = match kind {
            PackageRunnerKind::Npx => AcpDistributionKind::Npx,
            PackageRunnerKind::Uvx => AcpDistributionKind::Uvx,
        };
        let form = self.package_form(distribution)?;
        Some(PackageRuntimeInstall {
            kind,
            package: form.package.clone()?,
            version: Some(self.version.clone()),
            args: form.args.clone(),
            env: form.env.clone(),
        })
    }
}

/// Provenance of a synthesized catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpMarketSourceState {
    /// Freshly downloaded.
    Remote,
    /// Revalidated with `304`; bytes served from the disk cache.
    Revalidated,
    /// The network failed and a valid disk cache was reused.
    CachedOffline,
    /// No network and no usable cache; the curated snapshot is shown instead.
    BuiltinFallback,
}

impl AcpMarketSourceState {
    /// Whether the catalog was produced without a live registry response.
    pub fn is_offline(self) -> bool {
        matches!(self, Self::CachedOffline | Self::BuiltinFallback)
    }

    /// Stable machine-readable code for the frontend.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Remote => "remote",
            Self::Revalidated => "revalidated",
            Self::CachedOffline => "cached_offline",
            Self::BuiltinFallback => "builtin_fallback",
        }
    }
}

/// Complete ACP marketplace catalog view.
#[derive(Clone, Debug, PartialEq)]
pub struct AcpMarketCatalog {
    /// Provenance of the underlying snapshot.
    pub source: AcpMarketSourceState,
    /// When the snapshot was resolved.
    pub fetched_at: DateTime<Utc>,
    /// Disk-cache age when an offline fallback reused a cached snapshot.
    pub cached_at: Option<DateTime<Utc>>,
    /// Synthesized entries, in registry order minus first-class duplicates.
    pub entries: Vec<AcpMarketEntry>,
}

impl AcpMarketCatalog {
    /// Whether the catalog was produced without a live registry response.
    pub fn is_offline(&self) -> bool {
        self.source.is_offline()
    }

    /// Whether no entries survived synthesis (only possible from a corrupt build).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// ---- identity mapping (explainable, table-driven) --------------------------

/// Maps a registry id to the first-class driver that already deep-manages the
/// same upstream agent.
///
/// This is an explicit identity table, not a fuzzy string match: only the exact
/// ids a first-party driver ships for are considered duplicates. The matching
/// entry is then dropped from the marketplace so the built-in engine and the
/// long-tail market stay disjoint.
pub fn first_class_driver_for_registry_id(id: &str) -> Option<DriverKind> {
    match id {
        "codex" | "codex-acp" | "codex-app-server" => Some(DriverKind::Codex),
        "claude" | "claude-code" | "claude-acp" | "claude-agent" => Some(DriverKind::Claude),
        "antigravity" | "antigravity-acp" => Some(DriverKind::Antigravity),
        _ => None,
    }
}

/// Runtime ledger identity for a marketplace entry.
///
/// Each ACP agent is recorded as its own `Custom(<id>)` runtime family so the
/// per-entry installed version is unambiguous (a single shared `GenericAcp`
/// row could not carry one version per agent).
pub fn runtime_driver_for_agent(id: &str) -> DriverKind {
    DriverKind::Custom(id.to_string())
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

// ---- synthesis -------------------------------------------------------------

fn parse_snapshot(bytes: &[u8]) -> Result<AcpRegistrySnapshot, ProviderServiceError> {
    serde_json::from_slice(bytes).map_err(|error| {
        ProviderServiceError::invalid(format!("invalid ACP registry snapshot: {error}"))
    })
}

fn distributions_for(
    distribution: &AcpDistribution,
    host: &str,
) -> Vec<AcpDistributionAvailability> {
    let mut forms = Vec::new();
    if let Some(npx) = &distribution.npx {
        forms.push(AcpDistributionAvailability {
            kind: AcpDistributionKind::Npx,
            platform: None,
            platform_matched: true,
            available_platforms: Vec::new(),
            package: Some(npx.package.clone()).filter(|value| !value.is_empty()),
            archive: None,
            command: None,
            sha256: None,
            size: None,
            args: npx.args.clone(),
            env: npx.env.clone(),
        });
    }
    if let Some(uvx) = &distribution.uvx {
        forms.push(AcpDistributionAvailability {
            kind: AcpDistributionKind::Uvx,
            platform: None,
            platform_matched: true,
            available_platforms: Vec::new(),
            package: Some(uvx.package.clone()).filter(|value| !value.is_empty()),
            archive: None,
            command: None,
            sha256: None,
            size: None,
            args: uvx.args.clone(),
            env: uvx.env.clone(),
        });
    }
    if let Some(binaries) = &distribution.binary {
        let matched = binaries.get(host).or_else(|| binaries.get("universal"));
        forms.push(AcpDistributionAvailability {
            kind: AcpDistributionKind::Binary,
            platform: Some(host.to_string()),
            platform_matched: matched.is_some(),
            available_platforms: binaries.keys().cloned().collect(),
            package: None,
            archive: matched
                .map(|binary| binary.archive.clone())
                .filter(|value| !value.is_empty()),
            command: matched
                .map(|binary| binary.cmd.clone())
                .filter(|value| !value.is_empty()),
            sha256: matched
                .and_then(|binary| binary.sha256.clone())
                .filter(|value| !value.trim().is_empty()),
            size: matched.and_then(|binary| binary.size),
            args: matched
                .map(|binary| binary.args.clone())
                .unwrap_or_default(),
            env: matched.map(|binary| binary.env.clone()).unwrap_or_default(),
        });
    }
    forms
}

/// Synthesizes the catalog from a parsed snapshot and the runtime ledger.
///
/// `source`/`cached_at` drive the offline verdict: while offline every installed
/// entry reports [`UpdateStatus::Offline`] instead of comparing against a stale
/// remote version.
fn synthesize(
    snapshot: AcpRegistrySnapshot,
    source: AcpMarketSourceState,
    fetched_at: DateTime<Utc>,
    cached_at: Option<DateTime<Utc>>,
    installed: &HashMap<DriverKind, ProviderRuntimeRecord>,
) -> AcpMarketCatalog {
    let host = platform_key();
    let mut entries = Vec::with_capacity(snapshot.agents.len());
    for agent in snapshot.agents {
        if first_class_driver_for_registry_id(&agent.id).is_some() {
            continue;
        }
        let record = installed.get(&runtime_driver_for_agent(&agent.id));
        let (is_installed, managed, local_version) = match record {
            Some(record) => (
                true,
                record.source == RuntimeSource::Managed,
                record.version.clone(),
            ),
            None => (false, false, None),
        };
        let update = if !is_installed {
            None
        } else if source.is_offline() {
            Some(UpdateStatus::Offline {
                cached_at: cached_at.unwrap_or(fetched_at),
            })
        } else {
            local_version
                .as_deref()
                .and_then(|local| UpdateStatus::evaluate(local, &agent.version).ok())
        };
        entries.push(AcpMarketEntry {
            id: agent.id,
            name: agent.name,
            version: agent.version,
            description: agent.description,
            distributions: distributions_for(&agent.distribution, host),
            installed: is_installed,
            managed,
            local_version,
            update,
        });
    }
    AcpMarketCatalog {
        source,
        fetched_at,
        cached_at,
        entries,
    }
}

fn source_state_from_origin(origin: RegistryDocumentOrigin) -> AcpMarketSourceState {
    match origin {
        RegistryDocumentOrigin::Remote => AcpMarketSourceState::Remote,
        RegistryDocumentOrigin::RemoteNotModified => AcpMarketSourceState::Revalidated,
        RegistryDocumentOrigin::CachedAfterFailure => AcpMarketSourceState::CachedOffline,
        // A local developer source is treated as a live snapshot.
        RegistryDocumentOrigin::LocalDirectory => AcpMarketSourceState::Remote,
    }
}

// ---- async catalog service -------------------------------------------------

/// Read-only ACP marketplace catalog reader.
pub struct AcpMarketService {
    client: RegistryClient,
    repository: ProviderRepository,
}

impl AcpMarketService {
    /// Builds the reader over a registry client and the control-plane repository.
    pub fn new(client: RegistryClient, repository: ProviderRepository) -> Self {
        Self { client, repository }
    }

    /// Fetches (with ETag revalidation and offline fallback) and synthesizes the
    /// catalog for `source`.
    pub async fn catalog(&self, source: &str) -> Result<AcpMarketCatalog, ProviderServiceError> {
        let fetched_at = Utc::now();
        let (snapshot, state, cached_at) = self.load_snapshot(source).await;
        let installed = self.installed_runtimes().await?;
        Ok(synthesize(
            snapshot, state, fetched_at, cached_at, &installed,
        ))
    }

    async fn load_snapshot(
        &self,
        source: &str,
    ) -> (
        AcpRegistrySnapshot,
        AcpMarketSourceState,
        Option<DateTime<Utc>>,
    ) {
        match self.client.fetch(ACP_MARKET_NAMESPACE, source).await {
            Ok(document) => {
                let state = source_state_from_origin(document.origin());
                let cached_at = document.cached_at();
                match parse_snapshot(document.bytes()) {
                    Ok(snapshot) => (snapshot, state, cached_at),
                    Err(_) => builtin_snapshot(),
                }
            }
            // The substrate absorbs transport failures into a cached document;
            // a hard error means there was no usable cache, so fall back to the
            // disk cache directly and then to the curated snapshot.
            Err(_) => self.disk_cache_or_builtin().await,
        }
    }

    async fn disk_cache_or_builtin(
        &self,
    ) -> (
        AcpRegistrySnapshot,
        AcpMarketSourceState,
        Option<DateTime<Utc>>,
    ) {
        if let Ok(Some(entry)) = self.client.cache().load(ACP_MARKET_NAMESPACE).await {
            if let Ok(snapshot) = parse_snapshot(&entry.bytes) {
                return (
                    snapshot,
                    AcpMarketSourceState::CachedOffline,
                    Some(entry.meta.fetched_at),
                );
            }
        }
        builtin_snapshot()
    }

    async fn installed_runtimes(
        &self,
    ) -> Result<HashMap<DriverKind, ProviderRuntimeRecord>, ProviderServiceError> {
        let records = self.repository.list_runtimes().await?;
        Ok(records
            .into_iter()
            .map(|record| (record.driver.clone(), record))
            .collect())
    }
}

/// Parses the shipped curated snapshot so the catalog is never empty.
fn builtin_snapshot() -> (
    AcpRegistrySnapshot,
    AcpMarketSourceState,
    Option<DateTime<Utc>>,
) {
    // The curated snapshot is a compile-time constant validated by tests; if it
    // were ever corrupt, an empty catalog is still a hard failure not a silent
    // success, so callers can distinguish it from a real offline cache.
    let snapshot = parse_snapshot(ACP_MARKET_BUILTIN.as_bytes()).unwrap_or_default();
    (snapshot, AcpMarketSourceState::BuiltinFallback, None)
}

#[cfg(test)]
#[path = "acp_market_tests.rs"]
mod tests;
