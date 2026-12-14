//! ACP market catalog synthesis: raw registry shapes, the first-party engine
//! identity table and the two-tier entry builder.
//!
//! Split out of [`crate::acp_market`] so the read-only catalog service stays
//! inside the 500–1000 line budget while the entry model grows the explicit
//! `catalog_tier` partition plus managed-install metadata.
//!
//! Two invariants live here and nowhere else:
//!
//! 1. The five first-party engines (`codex` / `claude` / `antigravity` /
//!    `opencode` / `codebuddy`) are **always** synthesized into the catalog,
//!    in that fixed order, even when the remote registry publishes nothing for
//!    them. A missing remote entry degrades to "no declared distributions and
//!    no managed install", never to "entry absent".
//! 2. Every registry id that maps onto one of those engines — including the
//!    wrapper aliases the CDN publishes (`codex-acp`, `claude-acp`,
//!    `antigravity-acp`, `opencode-v2`, `codebuddy-code`) — folds into the one
//!    canonical core entry, so a core engine can never render twice.

use std::collections::{BTreeMap, HashMap};

use agent_contracts::DriverKind;
use chrono::{DateTime, Utc};
use plugin_manager::{PackageRunnerKind, UpdateStatus};
use serde::Deserialize;

use crate::acp_market::{platform_key, trusted_icon_url_for_source};
use crate::domain::{ProviderRuntimeRecord, RuntimeForm, RuntimeSource};
use crate::runtime::{BinaryArchiveInstall, PackageRuntimeInstall};

// ---- raw registry snapshot (shape mirrors the public ACP registry) ----------

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct AcpRegistrySnapshot {
    pub(crate) agents: Vec<AcpAgent>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct AcpAgent {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) description: String,
    pub(crate) repository: Option<String>,
    pub(crate) website: Option<String>,
    pub(crate) authors: Vec<String>,
    pub(crate) license: Option<String>,
    pub(crate) license_url: Option<String>,
    pub(crate) icon: Option<String>,
    pub(crate) distribution: AcpDistribution,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct AcpDistribution {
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

// ---- catalog partition ------------------------------------------------------

/// Which region of the ACP market an entry belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpCatalogTier {
    /// One of the five first-party engines. Always present in the catalog.
    FirstClass,
    /// Everything else published by the official ACP registry (CDN).
    Registry,
}

impl AcpCatalogTier {
    /// Stable machine-readable code for the frontend.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstClass => "first_class",
            Self::Registry => "registry",
        }
    }
}

// ---- identity mapping (explainable, table-driven) --------------------------

/// Canonical catalog ids of the five first-party engines, in display order.
pub const CORE_ENGINE_IDS: [&str; 5] = ["codex", "claude", "antigravity", "opencode", "codebuddy"];

/// Maps a registry id to the first-class driver that owns the same upstream agent.
///
/// This is an explicit identity table, not a fuzzy string match: only the exact
/// ids a first-party driver ships for are folded onto that driver. The folded
/// registry entry is merged into the single canonical core entry instead of
/// being dropped or duplicated.
pub fn first_class_driver_for_registry_id(id: &str) -> Option<DriverKind> {
    match id {
        "codex" | "codex-acp" | "codex-app-server" => Some(DriverKind::Codex),
        "claude" | "claude-code" | "claude-acp" | "claude-agent" => Some(DriverKind::Claude),
        "antigravity" | "antigravity-acp" => Some(DriverKind::Antigravity),
        "opencode" | "opencode-v2" => Some(DriverKind::OpenCode),
        "codebuddy" | "codebuddy-code" | "codebuddy_code" => Some(DriverKind::CodeBuddy),
        _ => None,
    }
}

/// Runtime ledger identity for a marketplace entry.
///
/// Every first-party engine id — canonical or wrapper alias — resolves to its
/// built-in [`DriverKind`] ledger row, so `opencode` / `opencode-v2` share one
/// row and `codebuddy-code` lands on [`DriverKind::CodeBuddy`] instead of an
/// orphan `Custom("codebuddy-code")` family. Every other ACP agent keeps its own
/// `Custom(<id>)` runtime family so a per-entry installed version stays
/// unambiguous.
pub fn runtime_driver_for_agent(id: &str) -> DriverKind {
    first_class_driver_for_registry_id(id).unwrap_or_else(|| DriverKind::Custom(id.to_string()))
}

/// Whether the app itself can install / upgrade / uninstall this engine.
///
/// `OpenCode` and `CodeBuddy` are delivered as managed runtimes. `Codex`,
/// `Claude Code` and `Antigravity` are native engines provisioned by their own
/// upstream installers, so the app only ever observes them and must never
/// overwrite or remove them.
pub fn managed_install_supported(driver: &DriverKind) -> bool {
    matches!(driver, DriverKind::OpenCode | DriverKind::CodeBuddy)
}

/// Official installation guide for engines the app never installs itself.
pub fn install_guide_url(driver: &DriverKind) -> Option<&'static str> {
    match driver {
        DriverKind::Codex => Some("https://developers.openai.com/codex/cli"),
        DriverKind::Claude => Some("https://docs.claude.com/en/docs/claude-code/setup"),
        DriverKind::Antigravity => Some("https://antigravity.google/"),
        _ => None,
    }
}

/// Fallback blurb for a core engine the remote registry does not describe.
fn core_engine_description(id: &str) -> &'static str {
    match id {
        "codex" => "OpenAI Codex 原生引擎，由官方安装器维护；应用只探测系统环境与版本，不接管安装。",
        "claude" => "Anthropic Claude Code 原生引擎，由官方安装器维护；应用只探测系统环境与版本，不接管安装。",
        "antigravity" => "Google Antigravity 原生引擎，由官方安装器维护；应用只探测系统环境与版本，不接管安装。",
        "opencode" => "OpenCode ACP 引擎，支持应用受管安装、升级与安全卸载。",
        "codebuddy" => "CodeBuddy ACP 引擎，支持应用受管安装、升级与安全卸载。",
        _ => "核心原生引擎。",
    }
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
    /// Stable catalog id (also the runtime driver identity, see [`runtime_driver_for_agent`]).
    ///
    /// For a [`AcpCatalogTier::FirstClass`] entry this is always the canonical
    /// core engine id, never a registry wrapper alias.
    pub id: String,
    pub name: String,
    /// Version published by the registry snapshot (empty when unknown).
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
    /// Official-CDN icon URL, already filtered through the trusted-origin rule.
    pub icon_url: Option<String>,
    /// Declared usable forms for this host.
    pub distributions: Vec<AcpDistributionAvailability>,
    /// Which market region this entry belongs to.
    pub catalog_tier: AcpCatalogTier,
    /// Whether the app can install / upgrade / uninstall this entry itself.
    pub managed_install_supported: bool,
    /// Built-in driver owning this entry, for first-class engines only.
    pub builtin_driver: Option<DriverKind>,
    /// Official installation guide, for engines the app never installs itself.
    pub install_guide_url: Option<String>,
    /// Whether a runtime is recorded for this entry locally.
    pub installed: bool,
    /// Whether the recorded runtime is app-managed (upgradeable/removable).
    pub managed: bool,
    /// Locally installed version from the runtime ledger.
    pub local_version: Option<String>,
    /// Four-state verdict, present only for installed managed-install entries.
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

// ---- synthesis -------------------------------------------------------------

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

/// Local ledger projection for one catalog entry.
struct LedgerState {
    installed: bool,
    managed: bool,
    local_version: Option<String>,
}

fn ledger_state(
    driver: &DriverKind,
    installed: &HashMap<DriverKind, ProviderRuntimeRecord>,
) -> LedgerState {
    match installed.get(driver) {
        Some(record) => LedgerState {
            installed: true,
            managed: record.source == RuntimeSource::Managed,
            local_version: record.version.clone(),
        },
        None => LedgerState {
            installed: false,
            managed: false,
            local_version: None,
        },
    }
}

/// Four-state verdict for an installed entry.
///
/// `offline` reports [`UpdateStatus::Offline`] instead of comparing against a
/// stale remote version; a missing or unparsable remote version yields `None`
/// so the UI never claims an update it cannot name.
fn update_verdict(
    ledger: &LedgerState,
    remote_version: &str,
    source_offline: bool,
    cached_at: Option<DateTime<Utc>>,
    fetched_at: DateTime<Utc>,
) -> Option<UpdateStatus> {
    if !ledger.installed {
        return None;
    }
    if source_offline {
        return Some(UpdateStatus::Offline {
            cached_at: cached_at.unwrap_or(fetched_at),
        });
    }
    let local = ledger.local_version.as_deref()?;
    if remote_version.trim().is_empty() {
        return None;
    }
    UpdateStatus::evaluate(local, remote_version).ok()
}

fn trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Builds one entry from a registry agent plus the local ledger.
#[allow(clippy::too_many_arguments)]
fn build_entry(
    agent: AcpAgent,
    id: String,
    driver: DriverKind,
    tier: AcpCatalogTier,
    host: &str,
    registry_source: Option<&str>,
    installed: &HashMap<DriverKind, ProviderRuntimeRecord>,
    source_offline: bool,
    cached_at: Option<DateTime<Utc>>,
    fetched_at: DateTime<Utc>,
) -> AcpMarketEntry {
    let distributions = distributions_for(&agent.distribution, host);
    let ledger = ledger_state(&driver, installed);
    let installable = managed_install_supported(&driver);
    // A native engine the app never installs has no meaningful "update": its
    // local version and the registry wrapper version are unrelated lines.
    let update = if tier == AcpCatalogTier::FirstClass && !installable {
        None
    } else {
        update_verdict(
            &ledger,
            &agent.version,
            source_offline,
            cached_at,
            fetched_at,
        )
    };
    let name = if agent.name.trim().is_empty() {
        driver.display_name().to_string()
    } else {
        agent.name
    };
    let description = if agent.description.trim().is_empty() {
        core_engine_description(&id).to_string()
    } else {
        agent.description
    };
    AcpMarketEntry {
        id,
        name,
        version: agent.version,
        description,
        repository_url: trimmed(agent.repository.as_deref()),
        website_url: trimmed(agent.website.as_deref()),
        authors: agent
            .authors
            .into_iter()
            .map(|author| author.trim().to_string())
            .filter(|author| !author.is_empty())
            .collect(),
        license: trimmed(agent.license.as_deref()),
        license_url: trimmed(agent.license_url.as_deref()),
        icon_url: trusted_icon_url_for_source(agent.icon.as_deref(), registry_source),
        managed_install_supported: if tier == AcpCatalogTier::FirstClass {
            installable
        } else {
            !distributions.is_empty()
        },
        builtin_driver: (tier == AcpCatalogTier::FirstClass).then(|| driver.clone()),
        install_guide_url: if tier == AcpCatalogTier::FirstClass {
            install_guide_url(&driver).map(str::to_string)
        } else {
            None
        },
        catalog_tier: tier,
        distributions,
        installed: ledger.installed,
        managed: ledger.managed,
        local_version: ledger.local_version,
        update,
    }
}

/// Synthesizes every catalog entry from a parsed snapshot and the runtime ledger.
///
/// Core engines come first in [`CORE_ENGINE_IDS`] order; the remaining registry
/// agents follow in their original registry order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn synthesize_entries(
    snapshot: AcpRegistrySnapshot,
    source_offline: bool,
    registry_source: Option<&str>,
    fetched_at: DateTime<Utc>,
    cached_at: Option<DateTime<Utc>>,
    installed: &HashMap<DriverKind, ProviderRuntimeRecord>,
) -> Vec<AcpMarketEntry> {
    let host = platform_key();
    let mut core_sources: BTreeMap<String, AcpAgent> = BTreeMap::new();
    let mut registry_agents: Vec<AcpAgent> = Vec::with_capacity(snapshot.agents.len());
    for agent in snapshot.agents {
        let Some(driver) = first_class_driver_for_registry_id(&agent.id) else {
            registry_agents.push(agent);
            continue;
        };
        // `DriverKind::as_str` is the canonical catalog id for every first-party
        // engine, so a wrapper alias can never become a second core card.
        let canonical = driver.as_str().to_string();
        let is_canonical = agent.id == canonical;
        match core_sources.get(&canonical) {
            Some(existing) if existing.id == canonical => {}
            Some(_) if !is_canonical => {}
            _ => {
                core_sources.insert(canonical, agent);
            }
        }
    }

    let mut entries = Vec::with_capacity(CORE_ENGINE_IDS.len() + registry_agents.len());
    for core_id in CORE_ENGINE_IDS {
        let driver = first_class_driver_for_registry_id(core_id)
            .expect("every CORE_ENGINE_IDS entry is a first-class driver");
        let agent = core_sources.remove(core_id).unwrap_or_default();
        entries.push(build_entry(
            agent,
            core_id.to_string(),
            driver,
            AcpCatalogTier::FirstClass,
            host,
            registry_source,
            installed,
            source_offline,
            cached_at,
            fetched_at,
        ));
    }
    for agent in registry_agents {
        let id = agent.id.clone();
        let driver = runtime_driver_for_agent(&id);
        entries.push(build_entry(
            agent,
            id,
            driver,
            AcpCatalogTier::Registry,
            host,
            registry_source,
            installed,
            source_offline,
            cached_at,
            fetched_at,
        ));
    }
    entries
}
