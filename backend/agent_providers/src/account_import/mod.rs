//! Domain-neutral external account import.
//!
//! This module owns the **boundary** between AssetIWeave's control plane and third-party
//! account stores that already exist on the user's machine. It deliberately exposes a small,
//! vendor-neutral surface:
//!
//! * [`AccountImportAdapter`] / [`AccountImportRegistry`] — the pluggable source boundary;
//! * [`AccountImportService`] — the stateless discovery/classification entry point;
//! * [`AccountImportSourceKind`] — which engine a candidate belongs to;
//! * [`ExternalAccountCandidate`] — one discovered account before any database comparison;
//! * [`AccountImportPreview`] / [`AccountImportItemStatus`] — what applying the import would do;
//! * [`AccountImportReport`] — what applying the import actually did.
//!
//! Every third-party **on-disk format** lives behind an adapter under [`adapters`] and is
//! strictly read-only: this module never writes to, renames, or deletes anything inside a
//! source directory. Raw account snapshots leave discovery only through the control plane's
//! `0600` credential store, never through SQLite.
//!
//! # Identity is credential-anchored, not mailbox-anchored
//!
//! Two candidates are the same account when they agree on **target engine and credential
//! identity fingerprint** (see [`identity`]). That single choice carries the three properties
//! the product needs: one mailbox on two engines is two independent accounts, one mailbox on
//! one engine may hold an OAuth and an API-key account side by side, and only a genuine
//! same-engine/same-credential collision can ever be reported as a conflict.
//!
//! Provenance (`import_source`) is a deliberately *separate*, narrower concept: it records
//! which adapter last wrote a row and what upstream snapshot it saw, so a re-import can tell
//! "unchanged" from "moved" without ever being mistaken for identity.

mod adapter;
mod adapters;
mod claude_api_key;
pub(crate) mod identity;
mod materialize;

use std::{collections::HashSet, fmt, path::Path};

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
    StorageLayout,
};

use crate::{domain::ProviderInstanceRecord, error::ProviderServiceError, paths::PathAnchors};

pub use adapter::{
    AccountImportAdapter, AccountImportAdapterDescriptor, AccountImportCapabilities,
    AccountImportRegistry, AccountImportRoot, ExternalQuotaObservation, ExternalTotpEntry,
};
pub use adapters::default_registry;
pub use identity::{format_import_source, parse_import_source, ParsedImportSource};

pub(crate) use claude_api_key::plan as claude_api_key_plan;
pub(crate) use materialize::{
    ensure_materializable, materialize_native_credential, write_private_file,
};

/// Which external account store a candidate was discovered in.
///
/// The variants name *our* engines, never a third-party product: a source is identified by
/// the engine whose account it describes, and the on-disk layout behind it stays private to
/// [`adapters`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AccountImportSourceKind {
    /// External Codex account index.
    Codex,
    /// External Claude Code account index.
    Claude,
    /// External Antigravity account index.
    Antigravity,
    /// External CodeBuddy account index.
    CodeBuddy,
}

impl AccountImportSourceKind {
    /// Every source kind this build knows how to read.
    pub const ALL: [Self; 4] = [
        Self::Codex,
        Self::Claude,
        Self::Antigravity,
        Self::CodeBuddy,
    ];

    /// The engine an imported candidate belongs to.
    pub const fn driver(self) -> DriverKind {
        match self {
            Self::Codex => DriverKind::Codex,
            Self::Claude => DriverKind::Claude,
            Self::Antigravity => DriverKind::Antigravity,
            Self::CodeBuddy => DriverKind::CodeBuddy,
        }
    }

    /// Stable machine-readable identifier, safe to persist in `import_source` diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Antigravity => "antigravity",
            Self::CodeBuddy => "codebuddy",
        }
    }
}

impl fmt::Display for AccountImportSourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A discovered account candidate before any database comparison.
#[derive(Clone)]
pub struct ExternalAccountCandidate {
    /// The adapter that discovered this candidate; namespaces `import_source`.
    pub adapter_id: String,
    pub source_kind: AccountImportSourceKind,
    pub driver: DriverKind,
    pub instance_id: ProviderInstanceId,
    pub display_name: Option<String>,
    pub account_identifier: Option<String>,
    pub auth_method: Option<String>,
    pub shared_home_dir: Option<PortablePath>,
    pub isolated_dir: Option<PortablePath>,
    pub binary_override_path: Option<PortablePath>,
    pub default_model: Option<String>,
    pub accent_color: Option<String>,
    pub launch_args: Vec<String>,
    pub env_overrides: Vec<ProviderEnvVar>,
    /// Region the external store declared (`china` / `international`), when it has one.
    pub region: Option<String>,
    /// Plan / subscription label the external store declared, for the preview badge.
    pub plan_label: Option<String>,
    /// Raw account snapshot, written through the `0600` credential store only.
    pub credential: Option<Vec<u8>>,
    /// Decoded credential payload used to materialize the engine's native credential file.
    ///
    /// In memory only: it is never persisted, never logged and redacted by [`fmt::Debug`].
    pub secret: Option<serde_json::Value>,
    /// Neutral, stable digest of everything this candidate would persist.
    ///
    /// Persisted as the last segment of `provider_instances.import_source` so a later import
    /// can tell an unchanged account ([`AccountImportItemStatus::AlreadyUpToDate`]) from one
    /// whose upstream snapshot moved ([`AccountImportItemStatus::Refreshable`]).
    pub source_fingerprint: String,
    /// The external store's own key for this account, when it declares one.
    ///
    /// Only a fallback anchor: an account whose snapshot carries no mailbox is still
    /// de-duplicable through the store's own id.
    pub external_account_key: Option<String>,
    /// Human-readable origin for diagnostics (never a credential).
    pub source: String,
}

impl fmt::Debug for ExternalAccountCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalAccountCandidate")
            .field("adapter_id", &self.adapter_id)
            .field("source_kind", &self.source_kind)
            .field("driver", &self.driver)
            .field("instance_id", &self.instance_id)
            .field("display_name", &self.display_name)
            .field("account_identifier", &self.account_identifier)
            .field("auth_method", &self.auth_method)
            .field("source", &self.source)
            .field("source_fingerprint", &self.source_fingerprint)
            .field("region", &self.region)
            .field("plan_label", &self.plan_label)
            .field(
                "credential",
                &self
                    .credential
                    .as_ref()
                    .map(|bytes| format!("<{} bytes redacted>", bytes.len())),
            )
            .field(
                "secret",
                &self.secret.as_ref().map(|_| "<redacted>".to_string()),
            )
            .finish()
    }
}

impl ExternalAccountCandidate {
    /// Builds the persisted configuration.
    ///
    /// The storage layout is set **explicitly** rather than inherited from
    /// [`ProviderInstanceConfig::new`]: an imported account is always a managed account, and
    /// silently following the constructor default would make every import's directory policy
    /// depend on whatever that default happens to be.
    ///
    /// `shared_home_dir` and `isolated_dir` are set explicitly for the same reason. Without a
    /// shared home plus an isolated directory the Codex layout resolver falls back to
    /// `CodexHomeMode::Direct` on `~/.codex`, which is the machine's own login — exactly the
    /// native-primary slot an import must never claim.
    pub fn to_config(&self) -> ProviderInstanceConfig {
        let mut config = ProviderInstanceConfig::new(self.instance_id.clone(), self.driver.clone());
        config.display_name = self.display_name.clone();
        config.auth_method = self.auth_method.clone();
        config.account_identifier = self.account_identifier.clone();
        config.shared_home_dir = self.shared_home_dir.clone().or_else(|| {
            native_home_anchor(&self.driver).and_then(|home| PortablePath::parse(home).ok())
        });
        config.isolated_dir = self.isolated_dir.clone().or_else(|| {
            overlay_anchor(&self.driver, &self.instance_id)
                .and_then(|path| PortablePath::parse(path).ok())
        });
        config.binary_override_path = self.binary_override_path.clone();
        config.default_model = self.default_model.clone();
        config.accent_color = self.accent_color.clone();
        config.launch_args = self.launch_args.clone();
        config.env_overrides = self.env_overrides.clone();
        config.region = self.region.clone();
        if let Some(plan_label) = crate::service::normalize_plan_label(self.plan_label.as_deref()) {
            config.plan_label = Some(plan_label);
            config.plan_label_source = Some("import".to_string());
        }
        config.storage_layout = StorageLayout::AuthOverlay;
        config.import_source = Some(self.import_source());
        self.fold_claude_api_key_overlay(&mut config);
        self.fold_codebuddy_auth_token(&mut config);
        config
    }

    /// Declares a sensitive `CODEBUDDY_AUTH_TOKEN` override (no plaintext value) when an
    /// imported CodeBuddy secret carries an access token or API key.
    fn fold_codebuddy_auth_token(&self, config: &mut ProviderInstanceConfig) {
        if self.driver != DriverKind::CodeBuddy {
            return;
        }
        let Some(secret) = self.secret.as_ref() else {
            return;
        };
        let has_token = ["access_token", "accessToken", "api_key", "apiKey"]
            .iter()
            .any(|key| {
                secret
                    .get(*key)
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|value| !value.trim().is_empty())
            });
        if !has_token {
            return;
        }
        if !config
            .env_overrides
            .iter()
            .any(|var| var.name.eq_ignore_ascii_case("CODEBUDDY_AUTH_TOKEN"))
        {
            config.env_overrides.push(ProviderEnvVar {
                name: "CODEBUDDY_AUTH_TOKEN".to_string(),
                value: String::new(),
                sensitive: true,
                secret_ref: Some("CODEBUDDY_AUTH_TOKEN".to_string()),
            });
        }
    }

    /// The provenance string this candidate persists: `<adapter_id>:<engine>:<fingerprint>`.
    ///
    /// The adapter namespace is what makes "same account, different source" observable: two
    /// adapters that both discover one credential agree on identity but disagree here, and
    /// that is precisely the cross-source conflict the preview has to report.
    pub fn import_source(&self) -> String {
        format_import_source(
            &self.adapter_id,
            self.source_kind.as_str(),
            &self.source_fingerprint,
        )
    }

    /// The credential identity fingerprint this candidate is de-duplicated on.
    pub fn credential_fingerprint(&self) -> Option<String> {
        identity::credential_fingerprint(
            self.account_identifier.as_deref(),
            self.auth_method.as_deref(),
            self.external_account_key.as_deref(),
        )
    }

    /// Folds an API-key Claude account's environment overlay into the persisted configuration.
    ///
    /// Only the non-secret half: the key itself stays in the `0600` `<instance>.env.json` blob
    /// the apply writes, and the sensitive row keeps an empty value plus a `secret_ref`.
    ///
    /// A synthesis that refuses is deliberately swallowed here. `to_config` is also used to
    /// rebuild already-persisted rows for classification, and the honest refusal belongs to the
    /// apply path, which reports it **before** an instance row is ever created.
    fn fold_claude_api_key_overlay(&self, config: &mut ProviderInstanceConfig) {
        if self.driver != DriverKind::Claude {
            return;
        }
        let Some(secret) = self.secret.as_ref() else {
            return;
        };
        if let Ok(Some(synthesis)) = claude_api_key::plan(secret, &self.instance_id) {
            claude_api_key::apply(config, &synthesis);
        }
    }

    /// Identity used for de-duplication: an account is unique per
    /// `(target engine, credential fingerprint)`.
    ///
    /// The engine is part of the key so one mailbox across two engines never collides; the
    /// fingerprint folds in the credential shape so one engine may hold an OAuth and an
    /// API-key account for the same mailbox at once.
    fn identity_key(&self) -> Option<String> {
        self.credential_fingerprint()
            .map(|fingerprint| identity::identity_key(&self.driver, &fingerprint))
    }
}

/// What applying an import would do to one candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountImportItemStatus {
    /// No instance of this driver/account exists yet.
    New,
    /// The instance exists but its upstream snapshot has moved.
    Refreshable,
    /// The instance exists and already matches the upstream snapshot.
    AlreadyUpToDate,
    /// The instance id is taken by a different driver or account.
    Conflict,
}

/// One classified candidate in an [`AccountImportPreview`].
#[derive(Clone, Debug)]
pub struct AccountImportPreviewItem {
    pub instance_id: ProviderInstanceId,
    pub driver: DriverKind,
    pub source_kind: AccountImportSourceKind,
    pub display_name: Option<String>,
    pub account_identifier: Option<String>,
    pub region: Option<String>,
    pub plan_label: Option<String>,
    pub source: String,
    pub status: AccountImportItemStatus,
    pub message: Option<String>,
}

/// A discovered account this build refuses to import, and why.
///
/// Kept out of the four-state classification on purpose: an account whose credential cannot
/// be decoded without touching the OS keychain is neither new, refreshable, up to date nor a
/// conflict — it is simply not readable read-only, and hiding it would be worse than saying so.
#[derive(Clone, Debug)]
pub struct AccountImportUnreadable {
    pub source_kind: AccountImportSourceKind,
    pub account_identifier: Option<String>,
    pub source: String,
    pub reason: String,
}

/// Everything one read-only discovery pass produced.
#[derive(Clone, Debug, Default)]
pub struct AccountImportDiscovery {
    pub candidates: Vec<ExternalAccountCandidate>,
    pub unreadable: Vec<AccountImportUnreadable>,
}

/// Read-only classification of every discovered candidate.
#[derive(Clone, Debug, Default)]
pub struct AccountImportPreview {
    pub items: Vec<AccountImportPreviewItem>,
    pub unreadable: Vec<AccountImportUnreadable>,
    pub new_count: usize,
    pub refreshable_count: usize,
    pub already_up_to_date_count: usize,
    pub conflict_count: usize,
}

impl AccountImportPreview {
    /// Number of candidates that would be skipped by an apply.
    pub fn skipped_count(&self) -> usize {
        self.already_up_to_date_count + self.conflict_count
    }
}

/// One candidate an apply could not import.
#[derive(Clone, Debug)]
pub struct AccountImportFailure {
    pub instance_id: ProviderInstanceId,
    pub message: String,
}

/// Result of applying an import.
#[derive(Clone, Debug, Default)]
pub struct AccountImportReport {
    pub imported: Vec<ProviderInstanceId>,
    pub refreshed: Vec<ProviderInstanceId>,
    pub skipped: usize,
    pub failed: Vec<AccountImportFailure>,
    /// Instances whose native `AuthOverlay` credential was written and which the host must
    /// probe next.
    ///
    /// The two-stage lightweight handshake probe is **not** dispatched from this crate:
    /// `agent_providers` never links `asset_core`, so the host runs it as an ADR-0017 pipeline
    /// task with compile-time `stages::*` constants and RAII stage guards.
    pub probed: Vec<ProviderInstanceId>,
}

/// Stateless discovery and classification for external account stores.
#[derive(Clone, Debug)]
pub struct AccountImportService {
    anchors: PathAnchors,
}

impl AccountImportService {
    /// Builds a service that folds discovered absolute paths through `anchors`.
    pub fn new(anchors: PathAnchors) -> Self {
        Self { anchors }
    }

    /// The registry this service discovers through.
    pub fn registry(&self) -> AccountImportRegistry {
        default_registry()
    }

    /// Resolves one adapter by id, or `None` when this build registers no such source.
    pub fn adapter(&self, adapter_id: &str) -> Option<std::sync::Arc<dyn AccountImportAdapter>> {
        self.registry().get(adapter_id)
    }

    /// Probes one adapter's local data root.
    pub fn probe(
        &self,
        adapter_id: &str,
        explicit: Option<&Path>,
    ) -> Result<AccountImportRoot, ProviderServiceError> {
        let adapter = self.require_adapter(adapter_id)?;
        Ok(adapter.probe_root(&self.anchors.home, explicit))
    }

    /// Discovers every candidate one adapter can see.
    ///
    /// Discovery is strictly read-only: a missing or unreadable source directory yields no
    /// candidates rather than an error, because an import preview must work on a machine
    /// where only some of the stores exist.
    pub fn discover(
        &self,
        adapter_id: &str,
        root: &AccountImportRoot,
    ) -> Result<AccountImportDiscovery, ProviderServiceError> {
        let adapter = self.require_adapter(adapter_id)?;
        let mut discovery = adapter.discover(root, &self.anchors)?;
        discovery.candidates = dedupe_candidates(discovery.candidates);
        Ok(discovery)
    }

    fn require_adapter(
        &self,
        adapter_id: &str,
    ) -> Result<std::sync::Arc<dyn AccountImportAdapter>, ProviderServiceError> {
        self.adapter(adapter_id).ok_or_else(|| {
            ProviderServiceError::invalid(format!("unknown import adapter '{adapter_id}'"))
        })
    }

    /// Classifies discovered candidates against the instances already in the control plane.
    ///
    /// The anchor is **engine + credential fingerprint**, so a candidate only ever meets an
    /// existing row that is genuinely the same account. When it does, the adapter namespace
    /// recorded on that row decides between a plain refresh and a cross-source conflict.
    pub fn preview(
        &self,
        discovery: AccountImportDiscovery,
        existing: &[ProviderInstanceRecord],
    ) -> AccountImportPreview {
        let mut preview = AccountImportPreview {
            unreadable: discovery.unreadable,
            ..AccountImportPreview::default()
        };
        let mut seen_ids: HashSet<String> = HashSet::new();
        for candidate in discovery.candidates {
            let id = candidate.instance_id.clone();
            let id_text = id.to_string();
            let existing_by_id = existing
                .iter()
                .find(|record| record.config.instance_id == id);
            // Identity, not mailbox: a row only matches when it is the same engine holding the
            let existing_by_identity = find_existing_by_identity(existing, &candidate);

            let (status, message) = if let Some(record) = existing_by_identity {
                if let Some(conflict) = cross_source_conflict(record, &candidate) {
                    conflict
                } else {
                    classify_existing(
                        record,
                        &candidate,
                        "same engine and credential already imported as '{}'",
                        record.config.instance_id.as_str(),
                    )
                }
            } else if let Some(record) = existing_by_id {
                if same_driver_and_account(record, &candidate) {
                    // A match that could only be established through the instance id must still
                    // report a cross-source collision: an account anchored solely on the
                    // external store's own key never reaches the identity branch above, and
                    // letting it fall straight into `classify_existing` would silently
                    // re-point the row at a second upstream store.
                    if let Some(conflict) = cross_source_conflict(record, &candidate) {
                        conflict
                    } else {
                        classify_existing(
                            record,
                            &candidate,
                            "instance id '{}' is already imported",
                            id_text.as_str(),
                        )
                    }
                } else {
                    (
                        AccountImportItemStatus::Conflict,
                        Some(format!(
                            "instance id '{}' already belongs to driver '{}'",
                            record.config.instance_id, record.config.driver
                        )),
                    )
                }
            } else if seen_ids.contains(&id_text) {
                (
                    AccountImportItemStatus::Conflict,
                    Some("duplicate instance id across import sources".to_string()),
                )
            } else {
                (AccountImportItemStatus::New, None)
            };
            seen_ids.insert(id_text);

            match status {
                AccountImportItemStatus::New => preview.new_count += 1,
                AccountImportItemStatus::Refreshable => preview.refreshable_count += 1,
                AccountImportItemStatus::AlreadyUpToDate => preview.already_up_to_date_count += 1,
                AccountImportItemStatus::Conflict => preview.conflict_count += 1,
            }
            preview.items.push(AccountImportPreviewItem {
                instance_id: id,
                driver: candidate.driver,
                source_kind: candidate.source_kind,
                display_name: candidate.display_name,
                account_identifier: candidate.account_identifier,
                region: candidate.region,
                plan_label: candidate.plan_label,
                source: candidate.source,
                status,
                message,
            });
        }
        preview
    }
}

/// The identity key an already-persisted row presents, or `None` when it carries no anchor.
fn record_identity_key(record: &ProviderInstanceRecord) -> Option<String> {
    identity::credential_fingerprint(
        record.config.account_identifier.as_deref(),
        record.config.auth_method.as_deref(),
        None,
    )
    .map(|fingerprint| identity::identity_key(&record.config.driver, &fingerprint))
}

fn find_existing_by_identity<'a>(
    existing: &'a [ProviderInstanceRecord],
    candidate: &ExternalAccountCandidate,
) -> Option<&'a ProviderInstanceRecord> {
    let fingerprint = candidate.credential_fingerprint()?;
    let key = identity::identity_key(&candidate.driver, &fingerprint);
    existing
        .iter()
        .find(|record| record_identity_key(record).as_deref() == Some(key.as_str()))
}

/// Locates the persisted instance record matching `candidate`, preferring the
/// engine+credential identity anchor before falling back to `instance_id`
/// (only when [`same_driver_and_account`] holds).
pub(crate) fn find_matching_existing<'a>(
    existing: &'a [ProviderInstanceRecord],
    candidate: &ExternalAccountCandidate,
) -> Option<&'a ProviderInstanceRecord> {
    find_existing_by_identity(existing, candidate).or_else(|| {
        existing.iter().find(|record| {
            record.config.instance_id == candidate.instance_id
                && same_driver_and_account(record, candidate)
        })
    })
}

/// True when `record` already describes exactly this candidate's engine and credential.
///
/// "Cannot prove it is the same account" and "known to be the same account whose anchor the
/// record side cannot rebuild" are deliberately different answers:
///
/// * both sides anchored — compare engine + credential fingerprint;
/// * neither side anchored — engine alone is all there is, so they agree;
/// * only the candidate is anchored — a hand-created row and a machine-native slot row carry
///   no provenance and no account identifier, so an import must never claim them. Only a row
///   that *was itself imported* may match here: an account anchored solely on the external
///   store's own key persists no `account_identifier`, so the record side cannot rebuild the
///   candidate's fingerprint and the instance id is the only thing left to match on;
/// * only the record is anchored — nothing on the candidate can prove it is that account.
fn same_driver_and_account(
    record: &ProviderInstanceRecord,
    candidate: &ExternalAccountCandidate,
) -> bool {
    if record.config.driver != candidate.driver {
        return false;
    }
    if regions_conflict(record.config.region.as_deref(), candidate.region.as_deref()) {
        return false;
    }
    match (
        candidate.credential_fingerprint(),
        record_identity_key(record),
    ) {
        (Some(left), Some(right)) => identity::identity_key(&candidate.driver, &left) == right,
        (None, None) => true,
        (Some(_), None) => record.config.import_source.is_some(),
        (None, Some(_)) => false,
    }
}

/// Reports the conflict that arises when two sources both claim one credential.
///
/// A row written by a *different* adapter already owns this engine+credential anchor, so
/// importing it again would silently re-point the instance at a second upstream store. The
/// historical two-segment provenance carries no adapter namespace and is therefore treated
/// as "not yet namespaced" — it migrates on the next import rather than alarming.
fn cross_source_conflict(
    record: &ProviderInstanceRecord,
    candidate: &ExternalAccountCandidate,
) -> Option<(AccountImportItemStatus, Option<String>)> {
    let stored = record.config.import_source.as_deref()?;
    let parsed = parse_import_source(stored)?;
    let adapter_id = parsed.adapter_id?;
    if adapter_id == candidate.adapter_id {
        return None;
    }
    Some((
        AccountImportItemStatus::Conflict,
        Some(format!(
            "instance '{}' already holds this credential from import source '{}'",
            record.config.instance_id, adapter_id
        )),
    ))
}

/// Decides between "unchanged" and "moved upstream" for an already-imported candidate.
///
/// The persisted `import_source` is compared against the three-segment value this candidate
/// would write. A row still carrying the historical two-segment form, or one imported before
/// the field existed at all, reads as `Refreshable` **once**: the first re-import adopts the
/// namespaced provenance and every later one is a no-op.
fn classify_existing(
    record: &ProviderInstanceRecord,
    candidate: &ExternalAccountCandidate,
    template: &str,
    argument: &str,
) -> (AccountImportItemStatus, Option<String>) {
    let expected = candidate.import_source();
    let unchanged = record.config.import_source.as_deref() == Some(expected.as_str());
    let status = if unchanged {
        AccountImportItemStatus::AlreadyUpToDate
    } else {
        AccountImportItemStatus::Refreshable
    };
    let suffix = if unchanged {
        ""
    } else {
        "; the upstream snapshot has changed"
    };
    (
        status,
        Some(format!("{}{suffix}", template.replace("{}", argument))),
    )
}

/// The vendor-native home an imported account projects from, as an ADR-0020 anchor.
pub(crate) fn native_home_anchor(driver: &DriverKind) -> Option<String> {
    match driver {
        DriverKind::Codex => Some("~/.codex".to_string()),
        DriverKind::Claude => Some("~/.claude".to_string()),
        DriverKind::Antigravity => Some("~/.gemini".to_string()),
        DriverKind::CodeBuddy => Some("~/.codebuddy".to_string()),
        _ => None,
    }
}

/// The app-owned `AuthOverlay` directory an imported account writes its private credential to.
///
/// The path is the one every engine driver defaults to
/// (`@local-data/provider-accounts/<driver>/<instance_id>`), spelled out here so an import and
/// a hand-created instance can never diverge.
pub(crate) fn overlay_anchor(
    driver: &DriverKind,
    instance_id: &ProviderInstanceId,
) -> Option<String> {
    match driver {
        DriverKind::Codex
        | DriverKind::Claude
        | DriverKind::Antigravity
        | DriverKind::CodeBuddy => Some(format!(
            "@local-data/provider-accounts/{}/{}",
            driver.as_str(),
            instance_id.as_str()
        )),
        _ => None,
    }
}

/// True when both sides declare a region and the two disagree.
fn regions_conflict(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => !left.eq_ignore_ascii_case(right),
        _ => false,
    }
}

fn dedupe_candidates(candidates: Vec<ExternalAccountCandidate>) -> Vec<ExternalAccountCandidate> {
    let mut seen_ids = HashSet::new();
    let mut seen_accounts = HashSet::new();
    let mut deduped = Vec::new();
    for candidate in candidates {
        let id = candidate.instance_id.to_string();
        if seen_ids.contains(&id) {
            continue;
        }
        if let Some(identity) = candidate.identity_key() {
            if !seen_accounts.insert(identity) {
                continue;
            }
        }
        seen_ids.insert(id);
        deduped.push(candidate);
    }
    deduped
}

/// Normalizes an external auth-mode spelling onto the control plane's vocabulary.
pub(super) fn normalize_auth_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chatgpt" | "oauth" | "oauth_personal" | "oauth-personal" | "clerk" => "oauth".to_string(),
        "api_key" | "api-key" | "apikey" => "api_key".to_string(),
        "" => "oauth".to_string(),
        other => other.to_string(),
    }
}

/// Rejects account identifiers that could escape the source directory.
pub(super) fn is_safe_identifier(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 128
        && !raw.contains(['/', '\\'])
        && !raw.contains("..")
        && raw
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
}

/// Derives a safe instance id from an external account id.
pub(super) fn sanitize_instance_id(raw: &str, driver: &DriverKind) -> ProviderInstanceId {
    let mut normalized = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            normalized.push(ch);
        } else if !normalized.ends_with('-') {
            normalized.push('-');
        }
    }
    let normalized = normalized.trim_matches('-');
    let mut candidate = if normalized.is_empty() {
        driver.as_str().to_string()
    } else if normalized.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
        normalized.to_string()
    } else {
        format!("p-{normalized}")
    };
    candidate.truncate(64);
    ProviderInstanceId::parse(candidate)
        .unwrap_or_else(|_| ProviderInstanceId::default_for_driver(driver))
}

#[cfg(test)]
#[path = "account_import_tests.rs"]
mod tests;
