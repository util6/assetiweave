use std::fmt;

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, StorageLayout,
};

use super::claude_api_key;
use super::identity::{self, format_import_source};
use super::matching::{native_home_anchor, overlay_anchor};

/// Which external account store a candidate was discovered in.
///
/// The variants name *our* engines, never a third-party product: a source is identified by
/// the engine whose account it describes, and the on-disk layout behind it stays private to
/// [`super::adapters`].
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
    pub instance_id: agent_contracts::ProviderInstanceId,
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
    pub(super) fn identity_key(&self) -> Option<String> {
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
    pub instance_id: agent_contracts::ProviderInstanceId,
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
    pub instance_id: agent_contracts::ProviderInstanceId,
    pub message: String,
}

/// Result of applying an import.
#[derive(Clone, Debug, Default)]
pub struct AccountImportReport {
    pub imported: Vec<agent_contracts::ProviderInstanceId>,
    pub refreshed: Vec<agent_contracts::ProviderInstanceId>,
    pub skipped: usize,
    pub failed: Vec<AccountImportFailure>,
    /// Instances whose native `AuthOverlay` credential was written and which the host must
    /// probe next.
    ///
    /// The two-stage lightweight handshake probe is **not** dispatched from this crate:
    /// `agent_providers` never links `asset_core`, so the host runs it as an ADR-0017 pipeline
    /// task with compile-time `stages::*` constants and RAII stage guards.
    pub probed: Vec<agent_contracts::ProviderInstanceId>,
}
