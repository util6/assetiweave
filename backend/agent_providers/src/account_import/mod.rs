//! Domain-neutral external account import.
//!
//! This module owns the **boundary** between AssetIWeave's control plane and third-party
//! account stores that already exist on the user's machine. It deliberately exposes a small,
//! vendor-neutral surface:
//!
//! * [`AccountImportService`] — the stateless discovery/classification entry point;
//! * [`AccountImportSourceKind`] — which external store a candidate came from;
//! * [`ExternalAccountCandidate`] — one discovered account before any database comparison;
//! * [`AccountImportPreview`] / [`AccountImportItemStatus`] — what applying the import would do;
//! * [`AccountImportReport`] — what applying the import actually did.
//!
//! Every third-party **on-disk format** lives behind the private [`sources`] adapter and is
//! strictly read-only: this module never writes to, renames, or deletes anything inside a
//! source directory. Raw account snapshots leave discovery only through the control plane's
//! `0600` credential store, never through SQLite.
//!
//! Scope note: this module establishes the boundary only. Richer source coverage (SQLite
//! summary indexes, encrypted local envelopes, `.bak` fallbacks, pending-OAuth filtering and
//! dual-region CodeBuddy stores) is a follow-up ticket; the adapter is where it lands.

mod sources;

use std::{collections::HashSet, fmt, path::Path};

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
    StorageLayout,
};

use crate::{domain::ProviderInstanceRecord, error::ProviderServiceError, paths::PathAnchors};

pub use sources::AccountImportSourceRoots;

/// Which external account store a candidate was discovered in.
///
/// The variants name *our* engines, never a third-party product: a source is identified by
/// the engine whose account it describes, and the on-disk layout behind it stays private to
/// [`sources`].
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
    /// Raw account snapshot, written through the `0600` credential store only.
    pub credential: Option<Vec<u8>>,
    /// Neutral, stable digest of everything this candidate would persist.
    ///
    /// Persisted as `provider_instances.import_source` so a later import can tell an
    /// unchanged account ([`AccountImportItemStatus::AlreadyUpToDate`]) from one whose
    /// upstream snapshot moved ([`AccountImportItemStatus::Refreshable`]).
    pub source_fingerprint: String,
    /// Human-readable origin for diagnostics (never a credential).
    pub source: String,
}

impl fmt::Debug for ExternalAccountCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalAccountCandidate")
            .field("source_kind", &self.source_kind)
            .field("driver", &self.driver)
            .field("instance_id", &self.instance_id)
            .field("display_name", &self.display_name)
            .field("account_identifier", &self.account_identifier)
            .field("auth_method", &self.auth_method)
            .field("source", &self.source)
            .field("source_fingerprint", &self.source_fingerprint)
            .field(
                "credential",
                &self
                    .credential
                    .as_ref()
                    .map(|bytes| format!("<{} bytes redacted>", bytes.len())),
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
    pub fn to_config(&self) -> ProviderInstanceConfig {
        let mut config = ProviderInstanceConfig::new(self.instance_id.clone(), self.driver.clone());
        config.display_name = self.display_name.clone();
        config.auth_method = self.auth_method.clone();
        config.account_identifier = self.account_identifier.clone();
        config.shared_home_dir = self.shared_home_dir.clone();
        config.isolated_dir = self.isolated_dir.clone();
        config.binary_override_path = self.binary_override_path.clone();
        config.default_model = self.default_model.clone();
        config.accent_color = self.accent_color.clone();
        config.launch_args = self.launch_args.clone();
        config.env_overrides = self.env_overrides.clone();
        config.storage_layout = StorageLayout::AuthOverlay;
        config.import_source = Some(format!("{}:{}", self.source_kind, self.source_fingerprint));
        config
    }

    fn account_key(&self) -> Option<String> {
        self.account_identifier
            .as_deref()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty())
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
    pub source: String,
    pub status: AccountImportItemStatus,
    pub message: Option<String>,
}

/// Read-only classification of every discovered candidate.
#[derive(Clone, Debug, Default)]
pub struct AccountImportPreview {
    pub items: Vec<AccountImportPreviewItem>,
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

    /// Discovers every candidate visible under `roots`.
    ///
    /// Discovery is strictly read-only: a missing or unreadable source directory yields no
    /// candidates rather than an error, because an import preview must work on a machine
    /// where only some of the stores exist.
    pub fn discover(
        &self,
        roots: &AccountImportSourceRoots,
    ) -> Result<Vec<ExternalAccountCandidate>, ProviderServiceError> {
        let mut candidates = Vec::new();
        for kind in AccountImportSourceKind::ALL {
            let Some(root) = roots.root_for(kind) else {
                continue;
            };
            candidates.extend(sources::read_account_index(self, kind, root)?);
        }
        Ok(dedupe_candidates(candidates))
    }

    /// Classifies discovered candidates against the instances already in the control plane.
    pub fn preview(
        &self,
        candidates: Vec<ExternalAccountCandidate>,
        existing: &[ProviderInstanceRecord],
    ) -> AccountImportPreview {
        let mut preview = AccountImportPreview::default();
        let mut seen_ids: HashSet<String> = HashSet::new();
        for candidate in candidates {
            let id = candidate.instance_id.clone();
            let id_text = id.to_string();
            let existing_by_id = existing
                .iter()
                .find(|record| record.config.instance_id == id);
            let existing_by_account = candidate.account_key().and_then(|key| {
                existing.iter().find(|record| {
                    record.config.driver == candidate.driver
                        && record
                            .config
                            .account_identifier
                            .as_deref()
                            .map(|value| value.trim().to_lowercase() == key)
                            .unwrap_or(false)
                })
            });

            let (status, message) = if let Some(record) = existing_by_account {
                classify_existing(
                    record,
                    &candidate,
                    "same driver/account already imported as '{}'",
                    record.config.instance_id.as_str(),
                )
            } else if let Some(record) = existing_by_id {
                if same_driver_and_account(record, &candidate) {
                    classify_existing(
                        record,
                        &candidate,
                        "instance id '{}' is already imported",
                        id_text.as_str(),
                    )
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
                source: candidate.source,
                status,
                message,
            });
        }
        preview
    }

    /// Folds an absolute source path into an ADR-0020 portable anchor.
    pub(super) fn fold_path(&self, raw: &str) -> Result<PortablePath, ProviderServiceError> {
        self.anchors.fold_portable(Path::new(raw.trim()))
    }
}

/// True when `record` already describes exactly this candidate's driver and account.
fn same_driver_and_account(
    record: &ProviderInstanceRecord,
    candidate: &ExternalAccountCandidate,
) -> bool {
    if record.config.driver != candidate.driver {
        return false;
    }
    match (
        candidate.account_key(),
        record.config.account_identifier.as_deref(),
    ) {
        (Some(left), Some(right)) => left == right.trim().to_lowercase(),
        (None, None) => true,
        _ => false,
    }
}

/// Decides between "unchanged" and "moved upstream" for an already-imported candidate.
///
/// The persisted `import_source` is the neutral `kind:fingerprint` pair this module writes, so
/// a row imported before this field existed simply reads as `Refreshable` once: the first
/// re-import adopts the fingerprint, and every later one is a no-op.
fn classify_existing(
    record: &ProviderInstanceRecord,
    candidate: &ExternalAccountCandidate,
    template: &str,
    argument: &str,
) -> (AccountImportItemStatus, Option<String>) {
    let expected = format!("{}:{}", candidate.source_kind, candidate.source_fingerprint);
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

fn dedupe_candidates(candidates: Vec<ExternalAccountCandidate>) -> Vec<ExternalAccountCandidate> {
    let mut seen_ids = HashSet::new();
    let mut seen_accounts = HashSet::new();
    let mut deduped = Vec::new();
    for candidate in candidates {
        let id = candidate.instance_id.to_string();
        let account = candidate
            .account_key()
            .map(|key| format!("{}:{key}", candidate.driver));
        if seen_ids.contains(&id) {
            continue;
        }
        if let Some(account) = account.as_ref() {
            if !seen_accounts.insert(account.clone()) {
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

/// Resolves the source roots from environment overrides (used by the service facade).
pub(super) fn default_roots() -> AccountImportSourceRoots {
    AccountImportSourceRoots::from_env()
}

#[cfg(test)]
#[path = "account_import_tests.rs"]
mod tests;
