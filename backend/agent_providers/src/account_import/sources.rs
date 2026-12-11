//! Private, read-only adapters for third-party on-disk account stores.
//!
//! Everything vendor-specific about *where* and *how* an external tool keeps its accounts
//! lives here and nowhere else. The rest of `account_import` only ever sees the neutral
//! [`ExternalAccountCandidate`] this module produces.
//!
//! Two invariants are absolute:
//!
//! 1. **Read-only.** Nothing below opens a file for writing, renames, or deletes. A discovery
//!    pass over a source directory must leave it byte-identical.
//! 2. **No credential leaks into diagnostics.** The raw snapshot is carried in memory on the
//!    candidate and is redacted by its `Debug` impl; only the neutral fingerprint is ever
//!    persisted in SQLite.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    is_safe_identifier, normalize_auth_mode, sanitize_instance_id, AccountImportService,
    AccountImportSourceKind, ExternalAccountCandidate,
};
use crate::error::ProviderServiceError;

/// Directories an import pass reads, one per known source kind.
///
/// Every field is optional so a test can provide only the fixture it exercises, and a real
/// machine that has none of these tools installed discovers nothing instead of failing.
#[derive(Clone, Debug, Default)]
pub struct AccountImportSourceRoots {
    pub codex: Option<PathBuf>,
    pub claude: Option<PathBuf>,
    pub antigravity: Option<PathBuf>,
    pub codebuddy: Option<PathBuf>,
}

impl AccountImportSourceRoots {
    /// Builds roots from explicit directories (tests and sandboxes).
    pub fn new(
        codex: Option<PathBuf>,
        claude: Option<PathBuf>,
        antigravity: Option<PathBuf>,
        codebuddy: Option<PathBuf>,
    ) -> Self {
        Self {
            codex,
            claude,
            antigravity,
            codebuddy,
        }
    }

    /// Resolves default locations from environment overrides.
    ///
    /// Only an explicit environment override is honoured; there is no probing of well-known
    /// home directories, because guessing at a third-party install location is how an import
    /// starts reading a directory the user never pointed us at.
    pub fn from_env() -> Self {
        let root = |key: &str| {
            std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|path| !path.as_os_str().is_empty())
        };
        Self {
            codex: root("ASSETIWEAVE_IMPORT_CODEX_DIR"),
            claude: root("ASSETIWEAVE_IMPORT_CLAUDE_DIR"),
            antigravity: root("ASSETIWEAVE_IMPORT_ANTIGRAVITY_DIR"),
            codebuddy: root("ASSETIWEAVE_IMPORT_CODEBUDDY_DIR"),
        }
    }

    /// Returns the configured root for `kind`, if any.
    pub fn root_for(&self, kind: AccountImportSourceKind) -> Option<&Path> {
        match kind {
            AccountImportSourceKind::Codex => self.codex.as_deref(),
            AccountImportSourceKind::Claude => self.claude.as_deref(),
            AccountImportSourceKind::Antigravity => self.antigravity.as_deref(),
            AccountImportSourceKind::CodeBuddy => self.codebuddy.as_deref(),
        }
    }
}

/// Reads every account a single source root exposes.
pub(super) fn read_account_index(
    service: &AccountImportService,
    kind: AccountImportSourceKind,
    root: &Path,
) -> Result<Vec<ExternalAccountCandidate>, ProviderServiceError> {
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let accounts_dir = root.join("accounts");
    let account_ids = read_index_ids(root)?.unwrap_or_else(|| scan_account_ids(&accounts_dir));

    let mut candidates = Vec::new();
    for account_id in account_ids {
        if !is_safe_identifier(&account_id) {
            continue;
        }
        let account_path = accounts_dir.join(format!("{account_id}.json"));
        if !account_path.is_file() {
            continue;
        }
        let Ok(credential) = fs::read(&account_path) else {
            continue;
        };
        let account: Value = serde_json::from_slice(&credential).unwrap_or(Value::Null);
        let email = account
            .get("email")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let display_name = account
            .get("display_name")
            .or_else(|| account.get("displayName"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| email.clone());
        let auth_method = account
            .get("auth_mode")
            .or_else(|| account.get("authMode"))
            .and_then(Value::as_str)
            .map(normalize_auth_mode);
        let driver = kind.driver();
        // An external snapshot may name the home directory its account already uses. Folding it
        // through the control plane's anchors keeps it portable instead of pinning an absolute
        // host path into SQLite.
        let shared_home_dir = account
            .get("home_path")
            .or_else(|| account.get("homePath"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|raw| service.fold_path(raw))
            .transpose()?;

        candidates.push(ExternalAccountCandidate {
            source_kind: kind,
            driver: driver.clone(),
            instance_id: sanitize_instance_id(&account_id, &driver),
            display_name,
            account_identifier: email,
            auth_method,
            shared_home_dir,
            isolated_dir: None,
            binary_override_path: None,
            default_model: None,
            accent_color: None,
            launch_args: Vec::new(),
            env_overrides: Vec::new(),
            source_fingerprint: fingerprint(&credential),
            credential: Some(credential),
            source: format!("{}:{}", kind, account_path.display()),
        });
    }
    Ok(candidates)
}

/// Reads the optional `accounts.json` index; `None` means "no index, fall back to a scan".
fn read_index_ids(root: &Path) -> Result<Option<Vec<String>>, ProviderServiceError> {
    let index_path = root.join("accounts.json");
    if !index_path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&index_path)?;
    let Ok(index) = serde_json::from_str::<Value>(&raw) else {
        return Ok(None);
    };
    let Some(accounts) = index.get("accounts").and_then(Value::as_array) else {
        return Ok(Some(Vec::new()));
    };
    Ok(Some(
        accounts
            .iter()
            .filter_map(|account| account.get("id").and_then(Value::as_str))
            .map(str::to_string)
            .collect(),
    ))
}

/// Lists `<root>/accounts/*.json` deterministically.
fn scan_account_ids(accounts_dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(accounts_dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| path.file_stem().and_then(|stem| stem.to_str()))
        .map(str::to_string)
        .collect()
}

/// Hex SHA-256 of the raw upstream snapshot.
///
/// A digest, never the bytes: it is persisted in `import_source` so a later import can tell an
/// unchanged account from one whose upstream snapshot moved.
fn fingerprint(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut key = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
    }
    key
}
