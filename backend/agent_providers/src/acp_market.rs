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

use agent_contracts::{DriverKind, ProviderInstanceConfig};
use chrono::{DateTime, Utc};
use plugin_manager::{PackageRunnerKind, RegistryClient, RegistryDocumentOrigin, UpdateStatus};
use serde::Deserialize;

use crate::{
    domain::{ProviderRuntimeRecord, RuntimeForm, RuntimeSource},
    error::ProviderServiceError,
    repository::ProviderRepository,
    runtime::{BinaryArchiveInstall, PackageRuntimeInstall},
};

/// Dedicated cache namespace so ACP snapshots never collide with the
/// conversation-adapter market or a future MCP market.
pub const ACP_MARKET_NAMESPACE: &str = "com.assetiweave.acp-market";

/// Default official ACP registry endpoint.
///
/// This is the CDN-hosted, versioned registry that carries the full long-tail
/// agent catalog (46+ entries as of 2026-12) plus brand metadata and SVG icons.
/// The un-versioned marketing-site path (`agentclientprotocol.com/registry.json`)
/// only ever served a handful of entries and must never be reintroduced.
pub const ACP_REGISTRY_SOURCE: &str =
    "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

/// Host that is allowed to serve marketplace brand icons.
///
/// Icons are rendered as remote images, so only the official CDN may supply
/// them. Any other host/scheme (including lookalike domains) is treated as
/// "no icon" and the UI degrades to its monogram badge.
pub const ACP_TRUSTED_ICON_PREFIX: &str = "https://cdn.agentclientprotocol.com/";

/// Returns `raw` only when it is an `https` asset on the official icon CDN.
pub fn trusted_icon_url(raw: Option<&str>) -> Option<String> {
    trusted_icon_url_for_source(raw, None)
}

/// Returns `raw` when it is served from the official icon CDN or matches the
/// same `scheme://authority/` origin as a controlled custom registry `source`.
pub fn trusted_icon_url_for_source(
    raw: Option<&str>,
    registry_source: Option<&str>,
) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    if trimmed.starts_with(ACP_TRUSTED_ICON_PREFIX) {
        return Some(trimmed.to_string());
    }
    let source = registry_source?.trim();
    let origin = url_origin_prefix(source)?;
    trimmed.starts_with(&origin).then(|| trimmed.to_string())
}

pub fn url_origin_prefix(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    let is_https = parsed.scheme() == "https";
    let is_loopback_http = parsed.scheme() == "http" && matches!(host, "localhost" | "127.0.0.1");
    if !is_https && !is_loopback_http {
        return None;
    }
    let port_suffix = parsed
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    Some(format!("{}://{}{}/", parsed.scheme(), host, port_suffix))
}

/// Curated snapshot shipped for offline cold-start so the catalog is never empty.
pub const ACP_MARKET_BUILTIN: &str = include_str!("acp_market_builtin.json");

/// Environment override for the registry source (tests and headless scripts).
///
/// It outranks the persisted user setting so integration tests can point the
/// market at a loopback mock without touching `control_plane.sqlite`.
pub const ACP_MARKET_SOURCE_ENV: &str = "ASSETIWEAVE_ACP_REGISTRY_SOURCE";

/// `control_plane_settings` key holding the user's custom registry source.
pub const ACP_REGISTRY_SOURCE_SETTING_KEY: &str = "acp_market.registry_source";

/// Longest accepted registry source, in bytes.
const MAX_REGISTRY_SOURCE_LEN: usize = 2048;

/// Where the effective registry source came from, surfaced to the UI so the
/// settings row can explain why the address is not editable via the database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpRegistrySourceOrigin {
    /// Passed explicitly by the caller for one call.
    Explicit,
    /// Taken from [`ACP_MARKET_SOURCE_ENV`].
    Environment,
    /// Persisted custom value in `control_plane_settings`.
    Database,
    /// The official CDN default.
    Default,
}

impl AcpRegistrySourceOrigin {
    /// Stable machine-readable code for the frontend.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Environment => "env",
            Self::Database => "database",
            Self::Default => "default",
        }
    }
}

/// The registry source in effect plus the reason it won.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcpRegistrySource {
    /// Effective source (an `https` URL or an absolute local path).
    pub source: String,
    /// Which precedence rung supplied it.
    pub origin: AcpRegistrySourceOrigin,
}

impl AcpRegistrySource {
    /// Pure precedence resolution: explicit > environment > database > default.
    pub fn resolve(
        explicit: Option<&str>,
        environment: Option<&str>,
        stored: Option<&str>,
    ) -> Self {
        let pick = |value: Option<&str>| {
            value
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        if let Some(source) = pick(explicit) {
            return Self {
                source,
                origin: AcpRegistrySourceOrigin::Explicit,
            };
        }
        if let Some(source) = pick(environment) {
            return Self {
                source,
                origin: AcpRegistrySourceOrigin::Environment,
            };
        }
        if let Some(source) = pick(stored) {
            return Self {
                source,
                origin: AcpRegistrySourceOrigin::Database,
            };
        }
        Self {
            source: ACP_REGISTRY_SOURCE.to_string(),
            origin: AcpRegistrySourceOrigin::Default,
        }
    }

    /// Resolves against an already-read environment value (keeps tests free of
    /// process-global environment mutation).
    pub async fn load_from(
        repository: &ProviderRepository,
        explicit: Option<&str>,
        environment: Option<&str>,
    ) -> Result<Self, ProviderServiceError> {
        let stored = repository
            .get_setting(ACP_REGISTRY_SOURCE_SETTING_KEY)
            .await?;
        Ok(Self::resolve(explicit, environment, stored.as_deref()))
    }

    /// Resolves using the process environment, the persisted setting and the
    /// official default.
    pub async fn load(
        repository: &ProviderRepository,
        explicit: Option<&str>,
    ) -> Result<Self, ProviderServiceError> {
        let environment = std::env::var(ACP_MARKET_SOURCE_ENV).ok();
        Self::load_from(repository, explicit, environment.as_deref()).await
    }
}

/// Validates and normalizes a user-supplied registry source.
///
/// Accepts only an `https://` URL or an existing absolute local path. The
/// registry client would happily consume `http://` and any path, but a desktop
/// setting that silently accepts plaintext or a nonexistent directory produces
/// an unexplainable empty market, so the save path is stricter than the reader.
pub fn validate_registry_source(raw: &str) -> Result<String, ProviderServiceError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProviderServiceError::invalid("注册表源地址不能为空"));
    }
    if trimmed.len() > MAX_REGISTRY_SOURCE_LEN {
        return Err(ProviderServiceError::invalid(format!(
            "注册表源地址不能超过 {MAX_REGISTRY_SOURCE_LEN} 字节"
        )));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ProviderServiceError::invalid(
            "注册表源地址不能包含空白或控制字符",
        ));
    }
    if let Some(rest) = trimmed.strip_prefix("https://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if authority.is_empty() || authority.contains('@') || !authority.contains('.') {
            return Err(ProviderServiceError::invalid(
                "注册表源地址必须是合法的 HTTPS URL",
            ));
        }
        return Ok(trimmed.to_string());
    }
    if trimmed.contains("://") {
        return Err(ProviderServiceError::invalid(
            "注册表源地址只支持 HTTPS URL 或本地路径",
        ));
    }
    let path = std::path::Path::new(trimmed);
    if !path.is_absolute() {
        return Err(ProviderServiceError::invalid("本地注册表源必须是绝对路径"));
    }
    if !path.exists() {
        return Err(ProviderServiceError::invalid("本地注册表源路径不存在"));
    }
    Ok(trimmed.to_string())
}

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
    repository: Option<String>,
    website: Option<String>,
    #[serde(default)]
    authors: Vec<String>,
    license: Option<String>,
    license_url: Option<String>,
    icon: Option<String>,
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

/// One declared distribution form with its host-platform verdict.
///
/// The `kind` reuses the ledger's [`RuntimeForm`] so the marketplace and the
/// managed-runtime ledger agree on one set of four install forms instead of two
/// parallel enums that had to be kept in sync by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcpDistributionAvailability {
    /// Which form this is.
    pub kind: RuntimeForm,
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
    /// Upstream source repository URL, when the registry declares one.
    pub repository_url: Option<String>,
    /// Upstream project website, when the registry declares one.
    pub website_url: Option<String>,
    /// Declared authors/maintainers (order preserved).
    pub authors: Vec<String>,
    /// SPDX-style license identifier, when declared.
    pub license: Option<String>,
    /// URL of the full license text, when declared.
    pub license_url: Option<String>,
    /// Official-CDN icon URL, already filtered through [`trusted_icon_url`].
    pub icon_url: Option<String>,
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
            form.kind == RuntimeForm::BinaryArchive
                && form.platform_matched
                && form.archive.is_some()
                && form.command.is_some()
        })
    }

    /// The first declared package form of `kind`.
    pub fn package_form(&self, kind: RuntimeForm) -> Option<&AcpDistributionAvailability> {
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
            PackageRunnerKind::Npx => RuntimeForm::Npx,
            PackageRunnerKind::Uvx => RuntimeForm::Uvx,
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
    /// Human-readable reason a degraded snapshot was served (for example the
    /// remote document failed to parse and an offline cache or the builtin was
    /// used instead). `None` for a clean live/revalidated read.
    pub notice: Option<String>,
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
///
/// OpenCode is a first-class driver, so both registry ids fold onto the single
/// [`DriverKind::OpenCode`] ledger row: `opencode-v2` is a compatibility alias published for
/// hosts that already installed it under the older id and ships the exact same binary. Without
/// the fold it would show up as a second, perpetually "not installed" entry, and the seeded
/// local instance would look up a runtime row that no marketplace entry ever writes.
pub fn runtime_driver_for_agent(id: &str) -> DriverKind {
    match id {
        "opencode" | "opencode-v2" => DriverKind::OpenCode,
        _ => DriverKind::Custom(id.to_string()),
    }
}

/// Extracts a trimmed non-empty `driver_config.agent` identifier if present.
pub(crate) fn extract_generic_acp_agent_id(
    driver_config: Option<&serde_json::Value>,
) -> Option<&str> {
    extract_non_empty_field(driver_config, "agent")
}

fn has_generic_acp_custom_command(driver_config: Option<&serde_json::Value>) -> bool {
    extract_non_empty_field(driver_config, "command").is_some()
}

/// Trims an optional registry string, collapsing blank values to `None`.
fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn extract_non_empty_field<'a>(
    driver_config: Option<&'a serde_json::Value>,
    field: &str,
) -> Option<&'a str> {
    driver_config
        .and_then(|value| value.get(field))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Resolves the runtime ledger key referenced by an instance config.
///
/// - A [`DriverKind::GenericAcp`] instance with `driver_config.agent = <id>` runs
///   the marketplace runtime stored under `DriverKind::Custom(<id>)`.
/// - A [`DriverKind::GenericAcp`] instance with `driver_config.command = <cmd>`
///   runs the custom command runtime stored under `DriverKind::Custom(<instance_id>)`.
pub fn effective_runtime_driver(config: &ProviderInstanceConfig) -> DriverKind {
    if config.driver == DriverKind::GenericAcp {
        if let Some(agent_id) = extract_generic_acp_agent_id(config.driver_config.as_ref()) {
            return runtime_driver_for_agent(agent_id);
        }
        if has_generic_acp_custom_command(config.driver_config.as_ref()) {
            return runtime_driver_for_agent(config.instance_id.as_str());
        }
    }
    config.driver.clone()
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
            kind: RuntimeForm::Npx,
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
            kind: RuntimeForm::Uvx,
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
            kind: RuntimeForm::BinaryArchive,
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
#[cfg(test)]
fn synthesize(
    snapshot: AcpRegistrySnapshot,
    source: AcpMarketSourceState,
    fetched_at: DateTime<Utc>,
    cached_at: Option<DateTime<Utc>>,
    installed: &HashMap<DriverKind, ProviderRuntimeRecord>,
) -> AcpMarketCatalog {
    synthesize_with_source(snapshot, source, None, fetched_at, cached_at, installed)
}

fn synthesize_with_source(
    snapshot: AcpRegistrySnapshot,
    source: AcpMarketSourceState,
    registry_source: Option<&str>,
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
            repository_url: non_empty(agent.repository.as_deref()),
            website_url: non_empty(agent.website.as_deref()),
            authors: agent
                .authors
                .into_iter()
                .map(|author| author.trim().to_string())
                .filter(|author| !author.is_empty())
                .collect(),
            license: non_empty(agent.license.as_deref()),
            license_url: non_empty(agent.license_url.as_deref()),
            icon_url: trusted_icon_url_for_source(agent.icon.as_deref(), registry_source),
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
        notice: None,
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
        let (snapshot, state, cached_at, notice) = self.load_snapshot(source).await;
        let installed = self.installed_runtimes().await?;
        let mut catalog = synthesize_with_source(
            snapshot,
            state,
            Some(source),
            fetched_at,
            cached_at,
            &installed,
        );
        catalog.notice = notice;
        Ok(catalog)
    }

    /// Reads the cached ACP marketplace snapshot directly without making any
    /// network request, falling back to the curated builtin snapshot on cold
    /// start. The cache is scoped to `source`, so a freshly switched source
    /// reads as a cold start instead of replaying the previous source.
    pub async fn catalog_passive(
        &self,
        source: &str,
    ) -> Result<AcpMarketCatalog, ProviderServiceError> {
        let (snapshot, state, cached_at) = self.disk_cache_or_builtin(source).await;
        let installed = self.installed_runtimes().await?;
        Ok(synthesize_with_source(
            snapshot,
            state,
            Some(source),
            Utc::now(),
            cached_at,
            &installed,
        ))
    }

    /// Reads the cached ACP marketplace snapshot for `source` directly without
    /// making any network request or falling back to the builtin snapshot.
    pub async fn catalog_offline(
        &self,
        source: &str,
    ) -> Result<AcpMarketCatalog, ProviderServiceError> {
        let namespace = cache_namespace(source);
        let entry = self
            .client
            .cache()
            .load(&namespace)
            .await
            .map_err(|error| {
                ProviderServiceError::invalid(format!("failed to read ACP market cache: {error}"))
            })?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "acp market cache",
                id: namespace.clone(),
            })?;
        let snapshot = parse_snapshot(&entry.bytes)?;
        let installed = self.installed_runtimes().await?;
        Ok(synthesize_with_source(
            snapshot,
            AcpMarketSourceState::CachedOffline,
            Some(source),
            Utc::now(),
            Some(entry.meta.fetched_at),
            &installed,
        ))
    }

    async fn load_snapshot(
        &self,
        source: &str,
    ) -> (
        AcpRegistrySnapshot,
        AcpMarketSourceState,
        Option<DateTime<Utc>>,
        Option<String>,
    ) {
        let namespace = cache_namespace(source);
        // Capture the last known-good snapshot *before* the fetch can overwrite
        // it, so an unparsable upstream response can be rolled back instead of
        // poisoning the cache for the next passive read.
        let previous = self
            .client
            .cache()
            .load(&namespace)
            .await
            .ok()
            .flatten()
            .filter(|entry| parse_snapshot(&entry.bytes).is_ok());
        match self.client.fetch(&namespace, source).await {
            Ok(document) => {
                let state = source_state_from_origin(document.origin());
                let cached_at = document.cached_at();
                match parse_snapshot(document.bytes()) {
                    Ok(snapshot) => (snapshot, state, cached_at, None),
                    Err(error) => {
                        // A downloadable but unparsable document must not drop
                        // straight to the curated snapshot: the previous good
                        // cache for this same source is preferable. Carry the
                        // parse reason so the degradation is diagnosable.
                        let reason =
                            format!("remote ACP registry snapshot was unparsable: {error}");
                        if let Some(entry) = previous {
                            let snapshot = parse_snapshot(&entry.bytes).unwrap_or_default();
                            // Restore the good bytes the failed fetch replaced.
                            let _ = self
                                .client
                                .cache()
                                .store(&namespace, &entry.bytes, &entry.meta)
                                .await;
                            return (
                                snapshot,
                                AcpMarketSourceState::CachedOffline,
                                Some(entry.meta.fetched_at),
                                Some(format!("{reason}; served offline disk cache")),
                            );
                        }
                        let (snapshot, state, cached_at) = self.disk_cache_or_builtin(source).await;
                        let notice = match state {
                            AcpMarketSourceState::CachedOffline => {
                                format!("{reason}; served offline disk cache")
                            }
                            _ => format!("{reason}; served builtin snapshot"),
                        };
                        (snapshot, state, cached_at, Some(notice))
                    }
                }
            }
            // The substrate absorbs transport failures into a cached document;
            // a hard error means there was no usable cache, so fall back to the
            // disk cache directly and then to the curated snapshot.
            Err(error) => {
                let (snapshot, state, cached_at) = self.disk_cache_or_builtin(source).await;
                let notice = match state {
                    AcpMarketSourceState::CachedOffline => None,
                    _ => Some(format!(
                        "ACP registry unavailable ({error}); served builtin snapshot"
                    )),
                };
                (snapshot, state, cached_at, notice)
            }
        }
    }

    async fn disk_cache_or_builtin(
        &self,
        source: &str,
    ) -> (
        AcpRegistrySnapshot,
        AcpMarketSourceState,
        Option<DateTime<Utc>>,
    ) {
        let namespace = cache_namespace(source);
        if let Ok(Some(entry)) = self.client.cache().load(&namespace).await {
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

/// Source-scoped cache namespace.
///
/// The plain [`ACP_MARKET_NAMESPACE`] stays the human-facing identity, but every
/// disk read/write goes through a namespace that also fingerprints `source`, so
/// switching the registry source can never revalidate or replay another
/// source's cached document.
fn cache_namespace(source: &str) -> String {
    plugin_manager::scoped_namespace(ACP_MARKET_NAMESPACE, source)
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
